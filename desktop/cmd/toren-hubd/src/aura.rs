//! ASUS Aura lighting via asusd D-Bus (busctl). Tests mock the read/write hooks.

use crate::error::{err, Result};
use crate::openrgb::{
    OrgbDevice, OrgbMode, ORGB_DIRECTIONS, MODE_HAS_BRIGHTNESS, MODE_HAS_DIR_LR, MODE_HAS_DIR_UD,
    MODE_HAS_MODE_COLOR, MODE_HAS_SPEED,
};
use crate::util::look_path;
use std::collections::HashMap;
use std::fs;
use std::process::Command;
use std::sync::Mutex;

pub const AURA_PROVIDER: &str = "asus-aura";
const AURA_SERVICE: &str = "xyz.ljones.Asusd";
const AURA_ROOT: &str = "/xyz/ljones/aura";
pub const AURA_LEGACY_PATH: &str = "/xyz/ljones/Aura";
const AURA_IFACE: &str = "xyz.ljones.Aura";

pub const AURA_STATIC: u32 = 0;
pub const AURA_BREATHE: u32 = 1;
pub const AURA_RAINBOW_CYCLE: u32 = 2;
pub const AURA_RAINBOW_WAVE: u32 = 3;
pub const AURA_STARS: u32 = 4;
pub const AURA_RAIN: u32 = 5;
pub const AURA_HIGHLIGHT: u32 = 6;
pub const AURA_LASER: u32 = 7;
pub const AURA_RIPPLE: u32 = 8;
pub const AURA_PULSE: u32 = 10;
pub const AURA_COMET: u32 = 11;
pub const AURA_FLASH: u32 = 12;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AuraColour {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

#[derive(Clone, Debug, Default)]
pub struct AuraEffect {
    pub mode: u32,
    pub zone: u32,
    pub colour1: AuraColour,
    pub colour2: AuraColour,
    pub speed: String,
    pub direction: String,
}

#[derive(Clone, Debug, Default)]
pub struct AuraState {
    pub path: String,
    pub name: String,
    pub device_type: u32,
    pub mode: u32,
    pub modes: Vec<u32>,
    pub brightness: u32,
    pub mode_data: HashMap<u32, AuraEffect>,
}

type AuraReadFn = Box<dyn Fn() -> Result<Vec<AuraState>> + Send>;
type AuraWriteFn = Box<dyn Fn(&str, AuraEffect, i32) -> Result<()> + Send>;
type AuraRestoreFn = Box<dyn Fn(&str, u32) -> Result<()> + Send>;

static AURA_READ: Mutex<Option<AuraReadFn>> = Mutex::new(None);
static AURA_WRITE: Mutex<Option<AuraWriteFn>> = Mutex::new(None);
static AURA_RESTORE: Mutex<Option<AuraRestoreFn>> = Mutex::new(None);

pub fn set_aura_read(f: Option<AuraReadFn>) {
    *AURA_READ.lock().unwrap_or_else(|e| e.into_inner()) = f;
}
pub fn set_aura_write(f: Option<AuraWriteFn>) {
    *AURA_WRITE.lock().unwrap_or_else(|e| e.into_inner()) = f;
}
pub fn set_aura_restore(f: Option<AuraRestoreFn>) {
    *AURA_RESTORE.lock().unwrap_or_else(|e| e.into_inner()) = f;
}

pub fn aura_installed() -> bool {
    look_path("asusd").is_some()
}

pub fn aura_server_up() -> bool {
    Command::new("systemctl")
        .args(["is-active", "--quiet", "asusd.service"])
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

fn aura_read_now() -> Result<Vec<AuraState>> {
    let hook = AURA_READ.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(f) = hook.as_ref() {
        return f();
    }
    drop(hook);
    read_aura_state()
}

pub fn aura_write(path: &str, effect: AuraEffect, brightness: i32) -> Result<()> {
    let hook = AURA_WRITE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(f) = hook.as_ref() {
        return f(path, effect, brightness);
    }
    drop(hook);
    write_aura_effect(path, effect, brightness)
}

pub fn aura_restore(path: &str, mode: u32) -> Result<()> {
    let hook = AURA_RESTORE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(f) = hook.as_ref() {
        return f(path, mode);
    }
    drop(hook);
    write_aura_mode(path, mode)
}

fn busctl(args: &[&str]) -> Result<String> {
    let out = Command::new("busctl")
        .args(args)
        .output()
        .map_err(|e| err(e.to_string()))?;
    if !out.status.success() {
        return Err(err(String::from_utf8_lossy(&out.stderr).trim().to_string()));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

fn read_aura_state() -> Result<Vec<AuraState>> {
    let paths = aura_object_paths();
    let mut states = Vec::new();
    let mut last_err = None;
    for path in paths {
        match read_aura_at(&path) {
            Ok(s) => states.push(s),
            Err(e) => last_err = Some(e),
        }
    }
    if states.is_empty() {
        if let Some(e) = last_err {
            return Err(e);
        }
    }
    Ok(states)
}

fn aura_object_paths() -> Vec<String> {
    if let Ok(raw) = busctl(&[
        "call",
        AURA_SERVICE,
        AURA_ROOT,
        "org.freedesktop.DBus.Introspectable",
        "Introspect",
    ]) {
        let mut paths = Vec::new();
        for cap in raw.split("<node name=\"").skip(1) {
            if let Some(end) = cap.find('"') {
                let name = &cap[..end];
                if !name.is_empty() && !name.contains('/') {
                    paths.push(format!("{AURA_ROOT}/{name}"));
                }
            }
        }
        if !paths.is_empty() {
            return paths;
        }
    }
    vec![AURA_LEGACY_PATH.to_string()]
}

fn parse_u32_line(s: &str) -> Option<u32> {
    s.split_whitespace().last()?.parse().ok()
}

fn parse_au(s: &str) -> Vec<u32> {
    s.split_whitespace()
        .skip(1)
        .filter_map(|t| t.parse().ok())
        .collect()
}

fn read_prop(path: &str, prop: &str) -> Result<String> {
    busctl(&[
        "get-property",
        AURA_SERVICE,
        path,
        AURA_IFACE,
        prop,
    ])
}

fn read_aura_at(path: &str) -> Result<AuraState> {
    let modes = parse_au(&read_prop(path, "SupportedBasicModes")?);
    let mode = parse_u32_line(&read_prop(path, "LedMode")?).unwrap_or(0);
    let brightness = parse_u32_line(&read_prop(path, "Brightness")?).unwrap_or(0);
    let device_type = parse_u32_line(&read_prop(path, "DeviceType")?).unwrap_or(0);
    let mut effect = AuraEffect {
        mode,
        speed: "Med".into(),
        direction: "Right".into(),
        ..Default::default()
    };
    if let Ok(raw) = read_prop(path, "LedModeData") {
        if let Some(e) = parse_effect_tokens(&raw) {
            effect = e;
        }
    }
    let mut mode_data = HashMap::new();
    if let Ok(raw) = busctl(&["call", AURA_SERVICE, path, AURA_IFACE, "AllModeData"]) {
        let _ = raw;
    }
    mode_data.insert(mode, effect);
    Ok(AuraState {
        path: path.to_string(),
        name: aura_device_name(device_type),
        device_type,
        mode,
        modes,
        brightness,
        mode_data,
    })
}

fn parse_effect_tokens(raw: &str) -> Option<AuraEffect> {
    let nums: Vec<&str> = raw.split_whitespace().collect();
    if nums.len() < 8 {
        return None;
    }
    Some(AuraEffect {
        mode: nums.get(1).and_then(|s| s.parse().ok()).unwrap_or(0),
        zone: nums.get(2).and_then(|s| s.parse().ok()).unwrap_or(0),
        colour1: AuraColour {
            r: nums.get(3).and_then(|s| s.parse().ok()).unwrap_or(0),
            g: nums.get(4).and_then(|s| s.parse().ok()).unwrap_or(0),
            b: nums.get(5).and_then(|s| s.parse().ok()).unwrap_or(0),
        },
        colour2: AuraColour {
            r: nums.get(6).and_then(|s| s.parse().ok()).unwrap_or(0),
            g: nums.get(7).and_then(|s| s.parse().ok()).unwrap_or(0),
            b: nums.get(8).and_then(|s| s.parse().ok()).unwrap_or(0),
        },
        speed: nums.get(9).unwrap_or(&"Med").trim_matches('"').to_string(),
        direction: nums.get(10).unwrap_or(&"Right").trim_matches('"').to_string(),
    })
}

fn write_aura_effect(path: &str, effect: AuraEffect, brightness: i32) -> Result<()> {
    let speed = if effect.speed.is_empty() {
        "Med"
    } else {
        &effect.speed
    };
    let direction = if effect.direction.is_empty() {
        "Right"
    } else {
        &effect.direction
    };
    busctl(&[
        "set-property",
        AURA_SERVICE,
        path,
        AURA_IFACE,
        "LedModeData",
        "(uu(yyy)(yyy)ss)",
        &effect.mode.to_string(),
        &effect.zone.to_string(),
        &effect.colour1.r.to_string(),
        &effect.colour1.g.to_string(),
        &effect.colour1.b.to_string(),
        &effect.colour2.r.to_string(),
        &effect.colour2.g.to_string(),
        &effect.colour2.b.to_string(),
        speed,
        direction,
    ])?;
    if brightness >= 0 {
        let level = (clamp_percent(brightness) * 3 + 50) / 100;
        busctl(&[
            "set-property",
            AURA_SERVICE,
            path,
            AURA_IFACE,
            "Brightness",
            "u",
            &level.to_string(),
        ])?;
    }
    Ok(())
}

fn write_aura_mode(path: &str, mode: u32) -> Result<()> {
    busctl(&[
        "set-property",
        AURA_SERVICE,
        path,
        AURA_IFACE,
        "LedMode",
        "u",
        &mode.to_string(),
    ])?;
    Ok(())
}

fn clamp_percent(v: i32) -> i32 {
    v.clamp(0, 100)
}

pub fn aura_device_name(device_type: u32) -> String {
    let mut base = "ASUS".to_string();
    for path in [
        "/sys/class/dmi/id/product_family",
        "/sys/class/dmi/id/product_name",
    ] {
        if let Ok(raw) = fs::read_to_string(path) {
            let name = raw.trim();
            if !name.is_empty() {
                base = name.to_string();
                break;
            }
        }
    }
    match device_type {
        0 | 1 | 2 => format!("{base} keyboard"),
        3 => format!("{base} external lighting"),
        4 => format!("{base} handheld lighting"),
        _ => format!("{base} Aura lighting"),
    }
}

pub fn aura_device_view(state: AuraState) -> OrgbDevice {
    let mut modes = Vec::new();
    let mut active = 0usize;
    for id in &state.modes {
        let mode = aura_mode_view(*id, &state);
        if *id == state.mode {
            active = modes.len();
        }
        modes.push(mode);
    }
    let path = if state.path.is_empty() {
        AURA_LEGACY_PATH.to_string()
    } else {
        state.path.clone()
    };
    let name = if state.name.is_empty() {
        aura_device_name(state.device_type)
    } else {
        state.name.clone()
    };
    let class = aura_device_class(state.device_type);
    let mut serial = format!("{AURA_PROVIDER}:{path}");
    let mut aliases = Vec::new();
    if class == "Keyboard" {
        aliases = vec![format!("{name}#{serial}")];
        serial = format!("{AURA_PROVIDER}:keyboard");
    }
    OrgbDevice {
        provider: AURA_PROVIDER.into(),
        provider_path: path,
        aliases,
        type_: class,
        name,
        vendor: "ASUS".into(),
        description: "ASUS Aura lighting".into(),
        serial,
        location: "asusd".into(),
        active_mode: active as i32,
        modes,
        ..Default::default()
    }
}

fn aura_device_class(device_type: u32) -> String {
    if device_type <= 2 {
        "Keyboard".into()
    } else {
        "Lighting".into()
    }
}

pub fn aura_mode_view(id: u32, state: &AuraState) -> OrgbMode {
    let mut flags = MODE_HAS_MODE_COLOR | MODE_HAS_BRIGHTNESS;
    let mut colors = 1u32;
    if id != AURA_STATIC {
        flags |= MODE_HAS_SPEED;
    }
    if id == AURA_BREATHE || id == AURA_STARS {
        colors = 2;
    }
    if id == AURA_RAINBOW_WAVE {
        flags |= MODE_HAS_DIR_LR | MODE_HAS_DIR_UD;
    }
    let mut effect = AuraEffect {
        speed: "Med".into(),
        direction: "Right".into(),
        ..Default::default()
    };
    if let Some(stored) = state.mode_data.get(&id) {
        effect = stored.clone();
    }
    let mut m = OrgbMode {
        name: aura_mode_name(id),
        value: id as i32,
        flags,
        speed_min: 0,
        speed_max: 100,
        bri_min: 0,
        bri_max: 100,
        colors_min: colors,
        colors_max: colors,
        speed: aura_speed_percent(&effect.speed),
        bri: state.brightness * 100 / 3,
        direction: aura_direction_value(&effect.direction),
        color_mode: 2,
        colors: vec![aura_packed_colour(effect.colour1)],
    };
    if colors == 2 {
        m.colors.push(aura_packed_colour(effect.colour2));
    }
    m
}

pub fn aura_mode_name(id: u32) -> String {
    match id {
        AURA_BREATHE => "Breathe",
        AURA_RAINBOW_CYCLE => "RainbowCycle",
        AURA_RAINBOW_WAVE => "RainbowWave",
        AURA_STARS => "Stars",
        AURA_RAIN => "Rain",
        AURA_HIGHLIGHT => "Highlight",
        AURA_LASER => "Laser",
        AURA_RIPPLE => "Ripple",
        AURA_PULSE => "Pulse",
        AURA_COMET => "Comet",
        AURA_FLASH => "Flash",
        _ => "Static",
    }
    .into()
}

pub fn aura_mode_for_effect(effect: &str, device: &OrgbDevice) -> String {
    let mode = match effect {
        "breathe" => "Breathe",
        "pulse" => "Pulse",
        "spectrum" => "RainbowCycle",
        "wave" => "RainbowWave",
        "comet" => "Comet",
        "scanner" => "Laser",
        _ => "Static",
    };
    supported_aura_mode(mode, device)
}

pub fn aura_mode_for_legacy_mode(mode: &str, device: &OrgbDevice) -> String {
    let mapped = match mode {
        "Breathing" => "Breathe",
        "Flashing" => "Pulse",
        "Spectrum Cycle" => "RainbowCycle",
        "Rainbow Wave" => "RainbowWave",
        "Starry Night" => "Stars",
        "Reactive - Fade" => "Highlight",
        "Reactive - Laser" => "Laser",
        "Reactive - Ripple" => "Ripple",
        "Flash N Dash" => "Flash",
        "Direct" | "Off" | "Keystone" | "" => "Static",
        other => other,
    };
    supported_aura_mode(mapped, device)
}

fn supported_aura_mode(mode: &str, device: &OrgbDevice) -> String {
    if device.mode(mode).is_some() {
        return mode.to_string();
    }
    if device.mode("Static").is_some() {
        return "Static".into();
    }
    if let Some(m) = device.modes.first() {
        return m.name.clone();
    }
    String::new()
}

pub fn aura_effect_from_mode(mode: &OrgbMode) -> AuraEffect {
    let mut effect = AuraEffect {
        mode: mode.value as u32,
        speed: aura_speed_name(mode.speed),
        direction: aura_direction_name(mode.direction),
        ..Default::default()
    };
    if let Some(c) = mode.colors.first() {
        effect.colour1 = aura_unpack_colour(*c);
    }
    if mode.colors.len() > 1 {
        effect.colour2 = aura_unpack_colour(mode.colors[1]);
    }
    effect
}

pub fn aura_packed_colour(c: AuraColour) -> u32 {
    (c.r as u32) | ((c.g as u32) << 8) | ((c.b as u32) << 16)
}

pub fn aura_unpack_colour(v: u32) -> AuraColour {
    AuraColour {
        r: v as u8,
        g: (v >> 8) as u8,
        b: (v >> 16) as u8,
    }
}

fn aura_speed_percent(speed: &str) -> u32 {
    match speed {
        "Low" => 0,
        "High" => 100,
        _ => 50,
    }
}

fn aura_speed_name(percent: u32) -> String {
    if percent < 34 {
        "Low".into()
    } else if percent > 66 {
        "High".into()
    } else {
        "Med".into()
    }
}

fn aura_direction_value(direction: &str) -> u32 {
    for d in ORGB_DIRECTIONS {
        if d.name == direction {
            return d.val;
        }
    }
    1
}

pub fn aura_direction_name(value: u32) -> String {
    for d in ORGB_DIRECTIONS {
        if d.val == value {
            return d.name.to_string();
        }
    }
    "Right".into()
}

pub fn combine_lighting_devices(openrgb: Vec<OrgbDevice>, aura: Vec<OrgbDevice>) -> Vec<OrgbDevice> {
    let has_aura_keyboard = aura.iter().any(|d| d.type_ == "Keyboard");
    let mut aliases = Vec::new();
    let mut out = Vec::new();
    for device in openrgb {
        if has_aura_keyboard && is_openrgb_asus_laptop_alias(&device) {
            aliases.push(crate::lighting::device_key(&device));
            continue;
        }
        out.push(device);
    }
    for mut device in aura {
        if device.type_ == "Keyboard" {
            device.aliases.extend(aliases.clone());
        }
        out.push(device);
    }
    out
}

fn is_openrgb_asus_laptop_alias(device: &OrgbDevice) -> bool {
    if !device.vendor.eq_ignore_ascii_case("ASUS") {
        return false;
    }
    device.type_ == "Laptop" || device.description.to_uppercase().contains("N-KEY")
}

pub fn read_aura_devices() -> Result<Vec<OrgbDevice>> {
    if !aura_installed() {
        return Ok(Vec::new());
    }
    let states = aura_read_now().map_err(|e| err(format!("ASUS Aura: {e}")))?;
    Ok(states.into_iter().map(aura_device_view).collect())
}
