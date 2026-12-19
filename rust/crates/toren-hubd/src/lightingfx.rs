//! Effects Toren paints itself through a device's per-LED mode.

use crate::error::{err, Result};
use crate::lighting::{
    accent_color, color_values, device_key, lighting_path, load_lighting, palette_path,
};
use crate::openrgb::{orgb_dial, OrgbDevice, OrgbMode, MODE_HAS_BRIGHTNESS, MODE_HAS_PER_LED_COLOR};
use crate::util::look_path;
use std::os::unix::process::CommandExt;
use std::process::Command;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const FX_UNIT: &str = "toren-lighting-fx";
const FX_FPS: u64 = 30;

#[derive(Clone, Debug)]
pub struct FxEffect {
    pub id: &'static str,
    pub label: &'static str,
    pub speed: bool,
}

pub const FX_EFFECTS: &[FxEffect] = &[
    FxEffect {
        id: "solid",
        label: "Solid",
        speed: false,
    },
    FxEffect {
        id: "breathe",
        label: "Breathe",
        speed: true,
    },
    FxEffect {
        id: "pulse",
        label: "Pulse",
        speed: true,
    },
    FxEffect {
        id: "spectrum",
        label: "Spectrum",
        speed: true,
    },
    FxEffect {
        id: "wave",
        label: "Rainbow Wave",
        speed: true,
    },
    FxEffect {
        id: "comet",
        label: "Comet",
        speed: true,
    },
    FxEffect {
        id: "scanner",
        label: "Scanner",
        speed: true,
    },
];

pub fn fx_by_id(id: &str) -> Option<FxEffect> {
    FX_EFFECTS.iter().find(|e| e.id == id).cloned()
}

pub fn paint_mode(d: &OrgbDevice) -> Option<(usize, OrgbMode)> {
    for want in ["Direct", "Custom", "Static"] {
        if let Some((idx, m)) = d.mode(want) {
            if m.has(MODE_HAS_PER_LED_COLOR) {
                return Some((idx, m));
            }
        }
    }
    d.modes
        .iter()
        .enumerate()
        .find(|(_, m)| m.has(MODE_HAS_PER_LED_COLOR))
        .map(|(i, m)| (i, m.clone()))
}

pub fn can_paint(d: &OrgbDevice) -> bool {
    paint_mode(d).is_some()
}

pub fn led_positions(d: &OrgbDevice) -> Vec<f64> {
    let n = d.led_count.max(0) as usize;
    let mut pos = vec![0.0; n];
    for i in 0..n {
        if n > 1 {
            pos[i] = i as f64 / (n - 1) as f64;
        }
    }
    for z in &d.zones {
        if z.map.is_empty() || z.w < 2 {
            continue;
        }
        for row in 0..z.h as usize {
            for col in 0..z.w as usize {
                let idx = row * z.w as usize + col;
                if idx >= z.map.len() {
                    continue;
                }
                let led = z.map[idx];
                if led == 0xFFFF_FFFF || (led as usize) >= pos.len() {
                    continue;
                }
                pos[led as usize] = col as f64 / (z.w - 1) as f64;
            }
        }
    }
    pos
}

pub fn fx_frame(id: &str, pos: &[f64], t: f64, speed: f64, bri: f64, base: u32) -> Vec<u32> {
    let mut out = vec![0u32; pos.len()];
    let (r, g, b) = unpack_rgb(base);
    let (mut h, mut s, _) = rgb_to_hsv(r, g, b);
    if s < 0.05 {
        s = 1.0;
    }
    let rate = 0.25 + speed * 1.75;
    match id {
        "breathe" => {
            let k = 0.15 + 0.85 * (0.5 - 0.5 * (2.0 * std::f64::consts::PI * t * rate * 0.5).cos());
            fill(&mut out, scale_rgb(base, k * bri));
        }
        "pulse" => {
            let mut k = 0.1;
            if (t * rate) % 1.0 < 0.5 {
                k = 1.0;
            }
            fill(&mut out, scale_rgb(base, k * bri));
        }
        "spectrum" => {
            h = (h + t * rate * 0.15) % 1.0;
            if h < 0.0 {
                h += 1.0;
            }
            fill(&mut out, scale_rgb(pack_hsv(h, s, 1.0), bri));
        }
        "wave" => {
            for (i, p) in pos.iter().enumerate() {
                let mut hue = (h + t * rate * 0.15 + p * 0.9) % 1.0;
                if hue < 0.0 {
                    hue += 1.0;
                }
                out[i] = scale_rgb(pack_hsv(hue, s, 1.0), bri);
            }
        }
        "comet" => {
            let head = (t * rate * 0.4) % 1.3 - 0.15;
            for (i, p) in pos.iter().enumerate() {
                let d = head - p;
                let mut k = 0.0;
                if d >= 0.0 && d < 0.35 {
                    k = 1.0 - d / 0.35;
                }
                out[i] = scale_rgb(base, k * k * bri);
            }
        }
        "scanner" => {
            let phase = (t * rate * 0.4) % 2.0;
            let head = if phase > 1.0 { 2.0 - phase } else { phase };
            for (i, p) in pos.iter().enumerate() {
                let d = (head - p).abs();
                let mut k = 0.0;
                if d < 0.18 {
                    k = 1.0 - d / 0.18;
                }
                out[i] = scale_rgb(base, k * k * bri);
            }
        }
        _ => {
            fill(&mut out, scale_rgb(base, bri));
        }
    }
    out
}

fn fill(out: &mut [u32], c: u32) -> Vec<u32> {
    for v in out.iter_mut() {
        *v = c;
    }
    out.to_vec()
}

pub fn unpack_rgb(c: u32) -> (f64, f64, f64) {
    (
        (c & 0xFF) as f64 / 255.0,
        ((c >> 8) & 0xFF) as f64 / 255.0,
        ((c >> 16) & 0xFF) as f64 / 255.0,
    )
}

pub fn scale_rgb(c: u32, mut k: f64) -> u32 {
    if k <= 0.0 {
        return 0;
    }
    if k > 1.0 {
        k = 1.0;
    }
    let r = ((c & 0xFF) as f64 * k + 0.5) as u32;
    let g = (((c >> 8) & 0xFF) as f64 * k + 0.5) as u32;
    let b = (((c >> 16) & 0xFF) as f64 * k + 0.5) as u32;
    r | g << 8 | b << 16
}

pub fn rgb_to_hsv(r: f64, g: f64, b: f64) -> (f64, f64, f64) {
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let d = max - min;
    let mut h = 0.0;
    if d != 0.0 {
        if max == r {
            h = (((g - b) / d) / 6.0 + 1.0) % 1.0;
        } else if max == g {
            h = ((b - r) / d + 2.0) / 6.0;
        } else {
            h = ((r - g) / d + 4.0) / 6.0;
        }
    }
    let s = if max > 0.0 { d / max } else { 0.0 };
    (h, s, max)
}

pub fn pack_hsv(mut h: f64, s: f64, v: f64) -> u32 {
    h = ((h % 1.0) + 1.0) % 1.0 * 6.0;
    let i = h.floor();
    let f = h - i;
    let p = v * (1.0 - s);
    let q = v * (1.0 - s * f);
    let t = v * (1.0 - s * (1.0 - f));
    let (r, g, b) = match (i as i32) % 6 {
        0 => (v, t, p),
        1 => (q, v, p),
        2 => (p, v, t),
        3 => (p, q, v),
        4 => (t, p, v),
        _ => (v, p, q),
    };
    ((r * 255.0 + 0.5) as u32) | (((g * 255.0 + 0.5) as u32) << 8) | (((b * 255.0 + 0.5) as u32) << 16)
}

pub fn run_animate() -> Result<()> {
    let mut o = orgb_dial(Duration::from_secs(3)).map_err(|_| err("OpenRGB is not running"))?;
    let live = o.devices()?;
    let mut by_key = std::collections::HashMap::new();
    for d in live {
        let pos = led_positions(&d);
        by_key.insert(device_key(&d), (d, pos));
    }
    let mut st = load_lighting();
    let mut stamp = fx_stamp();
    let mut accent = accent_color();
    let mut seated: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    let start = Instant::now();
    loop {
        std::thread::sleep(Duration::from_millis(1000 / FX_FPS));
        let s = fx_stamp();
        if s != stamp {
            stamp = s;
            st = load_lighting();
            accent = accent_color();
        }
        let mut work = 0;
        let keys: Vec<String> = st.devices.keys().cloned().collect();
        for key in keys {
            let Some(set) = st.devices.get(&key) else {
                continue;
            };
            if !st.enabled || !set.managed || set.effect.is_empty() {
                seated.remove(&key);
                continue;
            }
            let Some((dev, pos)) = by_key.get(&key) else {
                continue;
            };
            work += 1;
            if seated.get(&key).map(|s| s.as_str()) != Some(set.effect.as_str()) {
                let Some((idx, mut m)) = paint_mode(dev) else {
                    continue;
                };
                if m.has(MODE_HAS_BRIGHTNESS) {
                    m.bri = m.bri_max;
                }
                o.set_mode(dev.index, idx, &m)?;
                seated.insert(key.clone(), set.effect.clone());
            }
            let mut base = 0xFFFFFFu32;
            let cols = color_values(set, &accent, 1);
            if !cols.is_empty() {
                base = cols[0];
            }
            let mut bri = 1.0;
            let mut speed = 0.5;
            if set.brightness >= 0 {
                bri = set.brightness as f64 / 100.0;
            }
            if set.speed >= 0 {
                speed = set.speed as f64 / 100.0;
            }
            let frame = fx_frame(
                &set.effect,
                pos,
                start.elapsed().as_secs_f64(),
                speed,
                bri,
                base,
            );
            o.set_leds(dev.index, &frame)?;
        }
        if work == 0 {
            return Ok(());
        }
    }
}

fn fx_stamp() -> String {
    let mut out = String::new();
    for p in [lighting_path(), palette_path()] {
        if let Ok(fi) = std::fs::metadata(&p) {
            let m = fi
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_nanos())
                .unwrap_or(0);
            out.push_str(&format!("{m}/{};", fi.len()));
        }
    }
    let _ = SystemTime::now();
    out
}

pub fn ensure_animator(st: &crate::lighting::LightingState) {
    let mut want = false;
    for s in st.devices.values() {
        if st.enabled && s.managed && !s.effect.is_empty() {
            want = true;
            break;
        }
    }
    if !want || animator_running() {
        return;
    }
    let self_exe = std::env::current_exe()
        .ok()
        .and_then(|p| p.into_os_string().into_string().ok())
        .unwrap_or_else(|| "toren-hubd".into());
    if look_path("systemd-run").is_none() {
        let mut cmd = Command::new(&self_exe);
        cmd.args(["lighting", "animate"]);
        unsafe {
            cmd.pre_exec(|| {
                libc::setsid();
                Ok(())
            });
        }
        let _ = cmd.spawn();
        return;
    }
    let _ = Command::new("systemd-run")
        .args([
            "--user",
            "--collect",
            &format!("--unit={FX_UNIT}"),
            "--description=Toren lighting effects",
            &self_exe,
            "lighting",
            "animate",
        ])
        .status();
}

fn animator_running() -> bool {
    match Command::new("systemctl")
        .args(["--user", "is-active", &format!("{FX_UNIT}.service")])
        .output()
    {
        Ok(out) => String::from_utf8_lossy(&out.stdout).trim() == "active",
        Err(_) => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::openrgb::{OrgbZone, MODE_HAS_MODE_COLOR};

    fn grid_device() -> OrgbDevice {
        OrgbDevice {
            name: "Grid".into(),
            led_count: 6,
            modes: vec![
                OrgbMode {
                    name: "Direct".into(),
                    flags: MODE_HAS_PER_LED_COLOR | MODE_HAS_BRIGHTNESS,
                    bri_max: 3,
                    ..Default::default()
                },
                OrgbMode {
                    name: "Static".into(),
                    flags: MODE_HAS_MODE_COLOR,
                    colors_min: 1,
                    colors_max: 1,
                    ..Default::default()
                },
            ],
            zones: vec![OrgbZone {
                name: "Keys".into(),
                leds: 6,
                w: 3,
                h: 2,
                map: vec![0, 1, 2, 3, 4, 5],
                ..Default::default()
            }],
            ..Default::default()
        }
    }

    #[test]
    fn paint_mode_prefers_direct() {
        let (idx, m) = paint_mode(&grid_device()).unwrap();
        assert_eq!(idx, 0);
        assert_eq!(m.name, "Direct");
        let plain = OrgbDevice {
            modes: vec![OrgbMode {
                name: "Static".into(),
                flags: MODE_HAS_MODE_COLOR,
                ..Default::default()
            }],
            ..Default::default()
        };
        assert!(!can_paint(&plain));
    }

    #[test]
    fn led_positions_follow_the_grid() {
        let pos = led_positions(&grid_device());
        let want = [0.0, 0.5, 1.0, 0.0, 0.5, 1.0];
        for (i, w) in want.iter().enumerate() {
            assert_eq!(pos[i], *w);
        }
        let flat = led_positions(&OrgbDevice {
            led_count: 3,
            ..Default::default()
        });
        assert_eq!(flat[0], 0.0);
        assert_eq!(flat[2], 1.0);
    }

    #[test]
    fn solid_paints_one_colour_scaled_by_brightness() {
        let pos = led_positions(&grid_device());
        let full = fx_frame("solid", &pos, 0.0, 0.0, 1.0, 0x2356F2);
        for c in full {
            assert_eq!(c, 0x2356F2);
        }
        let half = fx_frame("solid", &pos, 0.0, 0.0, 0.5, 0x2356F2);
        assert_eq!(half[0], 0x122B79);
        let dark = fx_frame("solid", &pos, 0.0, 0.0, 0.0, 0x2356F2);
        assert_eq!(dark[0], 0);
    }

    #[test]
    fn wave_varies_across_the_device_and_over_time() {
        let pos = led_positions(&grid_device());
        let a = fx_frame("wave", &pos, 0.0, 0.5, 1.0, 0x0000FF);
        assert_ne!(a[0], a[1]);
        assert_ne!(a[1], a[2]);
        assert_eq!(a[0], a[3]);
        assert_eq!(a[2], a[5]);
        let b = fx_frame("wave", &pos, 1.5, 0.5, 1.0, 0x0000FF);
        assert_ne!(a[0], b[0]);
    }

    #[test]
    fn breathe_rises_to_the_base_colour_and_falls_back() {
        let base = 0x2356F2u32;
        let mut brightest = 0u32;
        let mut dimmest = 0xFFFFFFu32;
        for step in 0..200 {
            let c = fx_frame("breathe", &[0.0], step as f64 * 0.02, 0.5, 1.0, base)[0];
            if c & 0xFF > brightest & 0xFF {
                brightest = c;
            }
            if c & 0xFF < dimmest & 0xFF {
                dimmest = c;
            }
        }
        assert_eq!(brightest, base);
        assert_ne!(dimmest, base);
        assert_ne!(dimmest, 0);
    }

    #[test]
    fn comet_and_scanner_light_only_a_band() {
        let pos: Vec<f64> = (0..20).map(|i| i as f64 / 19.0).collect();
        for id in ["comet", "scanner"] {
            let frame = fx_frame(id, &pos, 0.8, 1.0, 1.0, 0x0000FF);
            let lit = frame.iter().filter(|c| **c != 0).count();
            assert!(lit > 0 && lit < frame.len(), "{id} lit {lit}");
        }
    }

    #[test]
    fn spectrum_is_one_colour_that_cycles() {
        let pos = [0.0, 0.5, 1.0];
        let a = fx_frame("spectrum", &pos, 0.0, 1.0, 1.0, 0x0000FF);
        assert_eq!(a[0], a[1]);
        assert_eq!(a[1], a[2]);
        let b = fx_frame("spectrum", &pos, 2.0, 1.0, 1.0, 0x0000FF);
        assert_ne!(a[0], b[0]);
    }

    #[test]
    fn unknown_effect_falls_back_to_solid() {
        let got = fx_frame("nonsense", &[0.0, 1.0], 3.0, 1.0, 1.0, 0x2356F2);
        assert_eq!(got[0], 0x2356F2);
        assert_eq!(got[1], 0x2356F2);
    }

    #[test]
    fn hue_round_trip() {
        for c in [0x0000FFu32, 0x00FF00, 0xFF0000, 0x2356F2] {
            let (r, g, b) = unpack_rgb(c);
            let (h, s, v) = rgb_to_hsv(r, g, b);
            assert_eq!(pack_hsv(h, s, v), c);
        }
    }

    #[test]
    fn effect_catalogue_is_self_consistent() {
        let mut seen = std::collections::HashSet::new();
        for e in FX_EFFECTS {
            assert!(!e.id.is_empty() && !e.label.is_empty());
            assert!(seen.insert(e.id));
            assert!(fx_by_id(e.id).is_some());
        }
        assert!(fx_by_id("solid").is_some());
        assert!(fx_by_id("does-not-exist").is_none());
    }
}
