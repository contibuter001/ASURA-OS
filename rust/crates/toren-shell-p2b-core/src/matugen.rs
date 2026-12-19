//! Dynamic wallpaper palette pipeline, ported from `desktop/cmd/toren-shell/matugen.go`.
//!
//! When Match wallpaper is on and no fixed named theme is selected, a wallpaper
//! change (or a scheme-knob patch) runs `toren theme generate` against the
//! current image, writes the shell palette Quickshell reads, and fans that
//! palette into the terminal, window border, system monitor, Qt, and (when app
//! theming is on) the GTK / GUI app suite.

use crate::theme_palettes::THEME_PALETTES;
use crate::util;
use serde::Deserialize;
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::fs;
use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub const MATUGEN_SCHEME_TYPE: &str = "scheme-monochrome";
pub const ACHROMATIC_CHROMA: f64 = 0.05;
pub const GNOME_ACCENT_NEUTRAL_CHROMA: f64 = 0.03;
const LIVE_FRAME_KEEP: usize = 24;
const NL_TICK_EVERY: Duration = Duration::from_secs(5 * 60);
const WALL_TONE_COLS: usize = 8;
const WALL_TONE_ROWS: usize = 8;
const WALL_TONE_SUB: usize = 4;

const MATUGEN_PREFERS: &[&str] = &[
    "darkness",
    "lightness",
    "saturation",
    "less-saturation",
    "value",
    "closest-to-fallback",
];

const MATUGEN_SCHEMES: &[&str] = &[
    "scheme-tonal-spot",
    "scheme-vibrant",
    "scheme-expressive",
    "scheme-fidelity",
    "scheme-content",
    "scheme-fruit-salad",
    "scheme-rainbow",
    "scheme-neutral",
    "scheme-monochrome",
];

/// snake_case Material 3 role -> camelCase key Theme.qml resolves.
pub const MATUGEN_ROLE_KEYS: &[(&str, &str)] = &[
    ("surface", "surface"),
    ("surface_variant", "surfaceVariant"),
    ("surface_container_lowest", "surfaceContainerLowest"),
    ("surface_container_low", "surfaceContainerLow"),
    ("surface_container", "surfaceContainer"),
    ("surface_container_high", "surfaceContainerHigh"),
    ("surface_container_highest", "surfaceContainerHighest"),
    ("inverse_surface", "inverseSurface"),
    ("inverse_on_surface", "inverseOnSurface"),
    ("surface_tint", "surfaceTint"),
    ("primary", "primary"),
    ("primary_container", "primaryContainer"),
    ("secondary", "secondary"),
    ("secondary_container", "secondaryContainer"),
    ("tertiary", "tertiary"),
    ("tertiary_container", "tertiaryContainer"),
    ("error", "error"),
    ("error_container", "errorContainer"),
    ("outline", "outline"),
    ("outline_variant", "outlineVariant"),
    ("on_surface", "onSurface"),
    ("on_surface_variant", "onSurfaceVariant"),
    ("on_primary", "onPrimary"),
    ("on_primary_container", "onPrimaryContainer"),
    ("on_secondary", "onSecondary"),
    ("on_secondary_container", "onSecondaryContainer"),
    ("on_tertiary", "onTertiary"),
    ("on_tertiary_container", "onTertiaryContainer"),
    ("on_error", "onError"),
    ("on_error_container", "onErrorContainer"),
    ("shadow", "shadow"),
    ("scrim", "scrim"),
];

pub const GNOME_NAMED_ACCENTS: &[(&str, &str)] = &[
    ("blue", "#3584e4"),
    ("teal", "#2190a4"),
    ("green", "#3a944a"),
    ("yellow", "#c88800"),
    ("orange", "#ed5b00"),
    ("red", "#e62d42"),
    ("pink", "#d56199"),
    ("purple", "#9141ac"),
    ("slate", "#6f8396"),
];

#[derive(Clone, Debug, PartialEq)]
pub struct MatugenKnobs {
    pub mode: String,
    pub contrast: f64,
    pub lightness_dark: f64,
    pub lightness_light: f64,
    pub prefer: String,
    pub scheme_type: String,
    pub source_color_index: i32,
    pub theme_toren_apps: bool,
    pub templates: HashMap<String, bool>,
}

impl Default for MatugenKnobs {
    fn default() -> Self {
        default_matugen_knobs()
    }
}

#[derive(Clone, Debug)]
struct Raster {
    width: u32,
    height: u32,
    rgb: Vec<u8>,
}

struct SunInner {
    sunrise: SystemTime,
    sunset: SystemTime,
    observed: bool,
}

fn day_sun() -> &'static Mutex<SunInner> {
    static DAY_SUN: OnceLock<Mutex<SunInner>> = OnceLock::new();
    DAY_SUN.get_or_init(|| {
        Mutex::new(SunInner {
            sunrise: UNIX_EPOCH,
            sunset: UNIX_EPOCH,
            observed: false,
        })
    })
}

type CursorHook = Arc<dyn Fn() + Send + Sync>;
static CURSOR_REASSERT: Mutex<Option<CursorHook>> = Mutex::new(None);

pub fn set_cursor_reassert_hook(hook: Option<CursorHook>) {
    *CURSOR_REASSERT.lock().unwrap_or_else(|e| e.into_inner()) = hook;
}

pub fn observe_sun_window(sunrise: SystemTime, sunset: SystemTime) {
    let mut g = day_sun().lock().unwrap_or_else(|e| e.into_inner());
    g.sunrise = sunrise;
    g.sunset = sunset;
    g.observed = true;
}

pub fn reset_sun_window() {
    let mut g = day_sun().lock().unwrap_or_else(|e| e.into_inner());
    g.observed = false;
    g.sunrise = UNIX_EPOCH;
    g.sunset = UNIX_EPOCH;
}

fn sun_window() -> Option<(SystemTime, SystemTime)> {
    let g = day_sun().lock().unwrap_or_else(|e| e.into_inner());
    if g.observed {
        Some((g.sunrise, g.sunset))
    } else {
        None
    }
}

pub fn default_matugen_knobs() -> MatugenKnobs {
    MatugenKnobs {
        mode: "smart".into(),
        contrast: 0.0,
        lightness_dark: 0.0,
        lightness_light: 0.0,
        prefer: "saturation".into(),
        scheme_type: MATUGEN_SCHEME_TYPE.into(),
        source_color_index: 0,
        theme_toren_apps: true,
        templates: HashMap::new(),
    }
}

pub fn matugen_config_home() -> PathBuf {
    util::config_home()
}

pub fn matugen_cache_home() -> PathBuf {
    util::cache_home()
}

pub fn matugen_data_home() -> PathBuf {
    util::data_home()
}

pub fn matugen_knobs_path() -> PathBuf {
    util::toren_config_dir().join("matugen.json")
}

pub fn matugen_colors_path() -> PathBuf {
    matugen_cache_home().join("toren").join("colors.json")
}

pub fn matugen_tones_path() -> PathBuf {
    matugen_cache_home().join("toren").join("tones.json")
}

pub fn kdeglobals_path() -> PathBuf {
    matugen_config_home().join("kdeglobals")
}

pub fn matugen_kde_colors_path() -> PathBuf {
    matugen_cache_home()
        .join("toren")
        .join("kdeglobals-colors.conf")
}

pub fn matugen_template_dir() -> PathBuf {
    let materialised = util::toren_config_dir().join("shell").join("matugen");
    if materialised.join("config.toml").is_file() {
        return materialised;
    }
    PathBuf::from(util::shell_root()).join("matugen")
}

pub fn read_matugen_knobs() -> MatugenKnobs {
    let mut k = default_matugen_knobs();
    let Ok(b) = fs::read(matugen_knobs_path()) else {
        return k;
    };
    #[derive(Deserialize, Default)]
    struct Doc {
        mode: Option<String>,
        contrast: Option<f64>,
        #[serde(rename = "lightnessDark")]
        lightness_dark: Option<f64>,
        #[serde(rename = "lightnessLight")]
        lightness_light: Option<f64>,
        prefer: Option<String>,
        #[serde(rename = "schemeType")]
        scheme_type: Option<String>,
        #[serde(rename = "sourceColorIndex")]
        source_color_index: Option<i32>,
        #[serde(rename = "themeTorenApps")]
        theme_toren_apps: Option<bool>,
        templates: Option<HashMap<String, bool>>,
    }
    let Ok(doc) = serde_json::from_slice::<Doc>(&b) else {
        return k;
    };
    if let Some(mode) = doc.mode.filter(|s| !s.is_empty()) {
        k.mode = mode;
    }
    if let Some(scheme) = doc.scheme_type.filter(|s| !s.is_empty()) {
        k.scheme_type = scheme;
    }
    if let Some(c) = doc.contrast {
        k.contrast = c;
    }
    if let Some(v) = doc.lightness_dark {
        k.lightness_dark = v;
    }
    if let Some(v) = doc.lightness_light {
        k.lightness_light = v;
    }
    if let Some(prefer) = doc.prefer.filter(|s| !s.is_empty()) {
        k.prefer = prefer;
    }
    if let Some(i) = doc.source_color_index {
        k.source_color_index = i;
    }
    if let Some(v) = doc.theme_toren_apps {
        k.theme_toren_apps = v;
    }
    if let Some(t) = doc.templates {
        k.templates = t;
    }
    k
}

fn fmt2(v: f64) -> String {
    format!("{v:.2}")
}

pub fn matugen_args(img: &str, k: &MatugenKnobs, mode: &str) -> Result<Vec<String>, String> {
    if mode != "dark" && mode != "light" {
        return Err(format!("unresolved mode {mode:?} (want dark|light)"));
    }
    if !MATUGEN_PREFERS.contains(&k.prefer.as_str()) {
        return Err(format!("unknown prefer {:?}", k.prefer));
    }
    let scheme = if k.scheme_type.is_empty() {
        MATUGEN_SCHEME_TYPE
    } else {
        k.scheme_type.as_str()
    };
    if !MATUGEN_SCHEMES.contains(&scheme) {
        return Err(format!("unknown schemeType {scheme:?}"));
    }
    let mut c = k.contrast;
    if c < -1.0 {
        c = -1.0;
    } else if c > 1.0 {
        c = 1.0;
    }
    Ok(vec![
        "theme".into(),
        "generate".into(),
        "--image".into(),
        img.into(),
        "--mode".into(),
        mode.into(),
        "--scheme".into(),
        scheme.into(),
        "--contrast".into(),
        fmt2(c),
        "--lightness-dark".into(),
        fmt2(k.lightness_dark),
        "--lightness-light".into(),
        fmt2(k.lightness_light),
        "--source-color-index".into(),
        k.source_color_index.to_string(),
        "--prefer".into(),
        k.prefer.clone(),
        "--json".into(),
    ])
}

pub fn smart_mode(luma: f64) -> &'static str {
    if luma >= 0.5 {
        "light"
    } else {
        "dark"
    }
}

pub fn is_video(path: &str) -> bool {
    let ext = Path::new(path)
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    matches!(ext.as_str(), "mp4" | "webm" | "mkv" | "mov")
}

fn walls_tune() -> PathBuf {
    util::state_dir().join("toren-walls.json")
}

fn frame_offset(video: &str) -> String {
    let Ok(b) = fs::read(walls_tune()) else {
        return "1".into();
    };
    #[derive(Deserialize, Default)]
    struct Tune {
        #[serde(default)]
        image: String,
        #[serde(default)]
        frame: f64,
    }
    match serde_json::from_slice::<Tune>(&b) {
        Ok(t) if t.image == video && t.frame > 0.0 => format!("{:.2}", t.frame),
        _ => "1".into(),
    }
}

fn now_nanos() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0)
}

fn prune_live_frames(dir: &Path) {
    let _ = fs::remove_file(util::state_dir().join("toren-live-frame.png"));
    let Ok(ents) = fs::read_dir(dir) else {
        return;
    };
    let ents: Vec<_> = ents.flatten().collect();
    if ents.len() <= LIVE_FRAME_KEEP {
        return;
    }
    let mut stills: Vec<(PathBuf, SystemTime)> = Vec::new();
    for e in ents {
        let Ok(info) = e.metadata() else {
            continue;
        };
        if info.is_dir() {
            continue;
        }
        let Ok(mod_time) = info.modified() else {
            continue;
        };
        stills.push((e.path(), mod_time));
    }
    if stills.len() <= LIVE_FRAME_KEEP {
        return;
    }
    stills.sort_by(|a, b| b.1.cmp(&a.1));
    for (path, _) in stills.into_iter().skip(LIVE_FRAME_KEEP) {
        let _ = fs::remove_file(path);
    }
}

pub fn live_frame(video: &str) -> String {
    let Ok(st) = fs::metadata(video) else {
        return String::new();
    };
    let off = frame_offset(video);
    let dir = util::state_dir().join("toren-live-frames");
    let mtime = st
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let stem = Path::new(video)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("frame");
    let out = dir.join(format!("{stem}-{mtime}-{off}.png"));
    if util::is_file(&out) {
        return out.to_string_lossy().into_owned();
    }
    if fs::create_dir_all(&dir).is_err() {
        return String::new();
    }
    let out_str = out.to_string_lossy().into_owned();
    let tmp = format!("{out_str}.tmp.{}-{}.png", std::process::id(), now_nanos());
    let ran = Command::new("ffmpeg")
        .args(["-y", "-ss", &off, "-i", video, "-frames:v", "1", "-update", "1", &tmp])
        .status();
    if ran.map(|s| !s.success()).unwrap_or(true) || !util::is_file(Path::new(&tmp)) {
        let _ = fs::remove_file(&tmp);
        return String::new();
    }
    if fs::rename(&tmp, &out).is_err() {
        let _ = fs::remove_file(&tmp);
        return String::new();
    }
    prune_live_frames(&dir);
    out_str
}

fn decode_png(path: &Path) -> Option<Raster> {
    let file = fs::File::open(path).ok()?;
    let mut decoder = png::Decoder::new(BufReader::new(file));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().ok()?;
    let mut buf = vec![0; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut buf).ok()?;
    let bytes = &buf[..info.buffer_size()];
    let width = info.width;
    let height = info.height;
    let mut rgb = Vec::with_capacity((width as usize) * (height as usize) * 3);
    match info.color_type {
        png::ColorType::Rgb => rgb.extend_from_slice(bytes),
        png::ColorType::Rgba => {
            for px in bytes.chunks_exact(4) {
                rgb.extend_from_slice(&px[..3]);
            }
        }
        png::ColorType::Grayscale => {
            for &g in bytes {
                rgb.extend_from_slice(&[g, g, g]);
            }
        }
        png::ColorType::GrayscaleAlpha => {
            for px in bytes.chunks_exact(2) {
                rgb.extend_from_slice(&[px[0], px[0], px[0]]);
            }
        }
        png::ColorType::Indexed => return None,
    }
    Some(Raster { width, height, rgb })
}

impl Raster {
    fn pixel(&self, x: u32, y: u32) -> (u8, u8, u8) {
        let i = ((y * self.width + x) as usize) * 3;
        (self.rgb[i], self.rgb[i + 1], self.rgb[i + 2])
    }
}

fn mean_luma(img: &Raster) -> f64 {
    if img.width == 0 || img.height == 0 {
        return 0.0;
    }
    const GRID: u32 = 64;
    let sx = (img.width / GRID).max(1);
    let sy = (img.height / GRID).max(1);
    let mut sum = 0.0;
    let mut n = 0.0;
    let mut y = 0;
    while y < img.height {
        let mut x = 0;
        while x < img.width {
            let (r, g, b) = img.pixel(x, y);
            sum += 0.299 * f64::from(r) + 0.587 * f64::from(g) + 0.114 * f64::from(b);
            n += 1.0;
            x += sx;
        }
        y += sy;
    }
    if n == 0.0 {
        0.0
    } else {
        (sum / n) / 255.0
    }
}

fn mean_chroma(img: &Raster) -> f64 {
    if img.width == 0 || img.height == 0 {
        return 0.0;
    }
    const GRID: u32 = 64;
    let sx = (img.width / GRID).max(1);
    let sy = (img.height / GRID).max(1);
    let mut sum = 0.0;
    let mut n = 0.0;
    let mut y = 0;
    while y < img.height {
        let mut x = 0;
        while x < img.width {
            let (r, g, b) = img.pixel(x, y);
            let mx = r.max(g).max(b);
            if mx >= 24 {
                let mn = r.min(g).min(b);
                sum += f64::from(mx - mn) / f64::from(mx);
                n += 1.0;
            }
            x += sx;
        }
        y += sy;
    }
    if n == 0.0 {
        0.0
    } else {
        sum / n
    }
}

fn run_out(name: &str, args: &[&str]) -> Result<Vec<u8>, String> {
    let args: Vec<String> = args.iter().map(|s| (*s).to_string()).collect();
    util::run_command_output(name, &args)
}

fn run_cmd(name: &str, args: &[&str]) -> Result<(), String> {
    let args: Vec<String> = args.iter().map(|s| (*s).to_string()).collect();
    util::run_command(name, &args)
}

fn ffmpeg_luma(img: &str) -> Option<f64> {
    let out = run_out(
        "ffmpeg",
        &[
            "-v",
            "error",
            "-i",
            img,
            "-vf",
            "scale=1:1:flags=area",
            "-frames:v",
            "1",
            "-pix_fmt",
            "rgb24",
            "-f",
            "rawvideo",
            "-",
        ],
    )
    .ok()?;
    if out.len() < 3 {
        return None;
    }
    let r = f64::from(out[0]);
    let g = f64::from(out[1]);
    let b = f64::from(out[2]);
    Some((0.299 * r + 0.587 * g + 0.114 * b) / 255.0)
}

fn ffmpeg_chroma(img: &str) -> Option<f64> {
    const N: usize = 32;
    let vf = format!("scale={N}:{N}:flags=area");
    let out = run_out(
        "ffmpeg",
        &[
            "-v",
            "error",
            "-i",
            img,
            "-vf",
            &vf,
            "-frames:v",
            "1",
            "-pix_fmt",
            "rgb24",
            "-f",
            "rawvideo",
            "-",
        ],
    )
    .ok()?;
    if out.len() < N * N * 3 {
        return None;
    }
    let mut sum = 0.0;
    let mut cnt = 0.0;
    let mut i = 0;
    while i + 2 < out.len() {
        let mx = out[i].max(out[i + 1]).max(out[i + 2]);
        if mx >= 24 {
            let mn = out[i].min(out[i + 1]).min(out[i + 2]);
            sum += f64::from(mx - mn) / f64::from(mx);
            cnt += 1.0;
        }
        i += 3;
    }
    if cnt == 0.0 {
        Some(0.0)
    } else {
        Some(sum / cnt)
    }
}

pub fn matugen_image_luma(img: &str) -> Option<f64> {
    if let Some(raster) = decode_png(Path::new(img)) {
        return Some(mean_luma(&raster));
    }
    ffmpeg_luma(img)
}

pub fn video_luma(video: &str) -> Option<f64> {
    let out = Command::new("ffmpeg")
        .args([
            "-v",
            "error",
            "-t",
            "60",
            "-i",
            video,
            "-vf",
            "fps=1,scale=32:18",
            "-f",
            "rawvideo",
            "-pix_fmt",
            "gray",
            "-",
        ])
        .output()
        .ok()?;
    if !out.status.success() || out.stdout.is_empty() {
        return None;
    }
    let sum: i64 = out.stdout.iter().map(|b| i64::from(*b)).sum();
    Some(sum as f64 / out.stdout.len() as f64 / 255.0)
}

pub fn image_achromatic(img: &str) -> bool {
    if let Some(raster) = decode_png(Path::new(img)) {
        return mean_chroma(&raster) < ACHROMATIC_CHROMA;
    }
    if let Some(c) = ffmpeg_chroma(img) {
        return c < ACHROMATIC_CHROMA;
    }
    false
}

fn is_daytime(now: SystemTime, sunrise: SystemTime, sunset: SystemTime) -> bool {
    now >= sunrise && now < sunset
}

pub fn resolve_mode(mode: &str, img: &str) -> String {
    match mode {
        "light" | "dark" => return mode.to_string(),
        "sun" => return sun_mode(img),
        _ => {}
    }
    let luma = if is_video(img) {
        video_luma(img)
    } else {
        matugen_image_luma(img)
    };
    match luma {
        Some(v) => smart_mode(v).to_string(),
        None => "dark".into(),
    }
}

fn sun_mode(img: &str) -> String {
    let Some((sunrise, sunset)) = sun_window() else {
        return resolve_mode("smart", img);
    };
    if is_daytime(SystemTime::now(), sunrise, sunset) {
        "light".into()
    } else {
        "dark".into()
    }
}

pub fn static_name(name: &str) -> bool {
    !matches!(name, "" | "Default" | "Wallpaper")
}

pub fn static_theme_name() -> String {
    let path = util::toren_config_dir().join("shell.json");
    let Ok(b) = fs::read(path) else {
        return String::new();
    };
    let Ok(v) = serde_json::from_slice::<Value>(&b) else {
        return String::new();
    };
    let name = v
        .get("theme")
        .and_then(|t| t.get("theme"))
        .and_then(|t| t.as_str())
        .unwrap_or("");
    if static_name(name) {
        name.to_string()
    } else {
        String::new()
    }
}

pub fn static_theme_active() -> bool {
    !static_theme_name().is_empty()
}

pub fn match_wallpaper_on() -> bool {
    let path = util::toren_config_dir().join("theme.json");
    let Ok(b) = fs::read(path) else {
        return true;
    };
    #[derive(Deserialize)]
    struct Doc {
        #[serde(rename = "followWallpaper")]
        follow_wallpaper: Option<bool>,
    }
    match serde_json::from_slice::<Doc>(&b) {
        Ok(s) => s.follow_wallpaper.unwrap_or(true),
        Err(_) => true,
    }
}

pub fn matugen_follows() -> bool {
    match_wallpaper_on() && !static_theme_active()
}

pub fn sync_follow_wallpaper(theme_name: &str) {
    let path = util::toren_config_dir().join("theme.json");
    let mut doc: Map<String, Value> = fs::read(&path)
        .ok()
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
        .and_then(|v| v.as_object().cloned())
        .unwrap_or_default();
    let scheme = doc.get("scheme").and_then(|v| v.as_str()).unwrap_or("");
    let locked = scheme == "light" || scheme == "dark";
    let follow = !static_name(theme_name) && !locked;
    if doc.get("followWallpaper").and_then(|v| v.as_bool()) == Some(follow) {
        return;
    }
    doc.insert("followWallpaper".into(), Value::Bool(follow));
    let _ = util::write_json_file(&path, &Value::Object(doc));
}

fn gtk_theme_setting() -> String {
    let path = util::toren_config_dir().join("theme.json");
    let Ok(b) = fs::read(path) else {
        return "adw".into();
    };
    #[derive(Deserialize, Default)]
    struct Doc {
        #[serde(default, rename = "gtkTheme")]
        gtk_theme: String,
    }
    let Ok(s) = serde_json::from_slice::<Doc>(&b) else {
        return "adw".into();
    };
    match s.gtk_theme.as_str() {
        "adw" | "adwaita" | "system" => s.gtk_theme,
        _ => "adw".into(),
    }
}

pub fn resolve_gtk_theme(mode: &str) -> String {
    let dark = mode != "light";
    match gtk_theme_setting().as_str() {
        "system" => String::new(),
        "adwaita" => {
            if dark {
                "Adwaita-dark".into()
            } else {
                "Adwaita".into()
            }
        }
        _ => {
            if dark {
                "adw-gtk3-dark".into()
            } else {
                "adw-gtk3".into()
            }
        }
    }
}

fn gnome_accent_on() -> bool {
    let path = util::toren_config_dir().join("theme.json");
    let Ok(b) = fs::read(path) else {
        return true;
    };
    #[derive(Deserialize)]
    struct Doc {
        #[serde(rename = "gnomeAccent")]
        gnome_accent: Option<bool>,
    }
    match serde_json::from_slice::<Doc>(&b) {
        Ok(s) => s.gnome_accent.unwrap_or(true),
        Err(_) => true,
    }
}

fn theme_apps_enabled() -> bool {
    let path = util::toren_config_dir().join("theme.json");
    let Ok(b) = fs::read(path) else {
        return true;
    };
    #[derive(Deserialize)]
    struct Doc {
        #[serde(rename = "themeApps")]
        theme_apps: Option<bool>,
    }
    match serde_json::from_slice::<Doc>(&b) {
        Ok(s) => s.theme_apps.unwrap_or(true),
        Err(_) => true,
    }
}

fn blank_gtk(cfg_base: &Path) {
    const OFF: &str =
        "@import url(\"toren-corners.css\");\n/* Toren: app theming is off; apps use their own colours. */\n";
    for rel in ["gtk-3.0/gtk.css", "gtk-4.0/gtk.css"] {
        let p = cfg_base.join(rel);
        if let Some(parent) = p.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let _ = fs::write(p, OFF);
    }
}

fn parse_hex_rgb(hex: &str) -> Option<(i32, i32, i32)> {
    let h = hex.strip_prefix('#').unwrap_or(hex);
    if h.len() != 6 {
        return None;
    }
    let r = i32::from_str_radix(&h[0..2], 16).ok()?;
    let g = i32::from_str_radix(&h[2..4], 16).ok()?;
    let b = i32::from_str_radix(&h[4..6], 16).ok()?;
    Some((r, g, b))
}

pub fn hex_luma(hex: &str) -> Option<f64> {
    let (r, g, b) = parse_hex_rgb(hex)?;
    Some((0.299 * f64::from(r) + 0.587 * f64::from(g) + 0.114 * f64::from(b)) / 255.0)
}

fn mix_hex(a: &str, b: &str, t: f64) -> String {
    let (Some((ar, ag, ab)), Some((br, bg, bb))) = (parse_hex_rgb(a), parse_hex_rgb(b)) else {
        return a.to_string();
    };
    let m = |x: i32, y: i32| -> i32 {
        let mut v = f64::from(x) + (f64::from(y) - f64::from(x)) * t;
        if v < 0.0 {
            v = 0.0;
        } else if v > 255.0 {
            v = 255.0;
        }
        (v + 0.5) as i32
    };
    format!("#{:02x}{:02x}{:02x}", m(ar, br), m(ag, bg), m(ab, bb))
}

fn srgb_to_linear(c: f64) -> f64 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn srgb_from_linear(u: f64) -> f64 {
    if u <= 0.0031308 {
        u * 12.92
    } else {
        1.055 * u.powf(1.0 / 2.4) - 0.055
    }
}

pub fn rel_luminance(r8: u8, g8: u8, b8: u8) -> f64 {
    0.2126 * srgb_to_linear(f64::from(r8) / 255.0)
        + 0.7152 * srgb_to_linear(f64::from(g8) / 255.0)
        + 0.0722 * srgb_to_linear(f64::from(b8) / 255.0)
}

pub fn neutralize_hex(hex: &str) -> String {
    let h = hex.strip_prefix('#').unwrap_or(hex);
    if h.len() != 6 {
        return hex.to_string();
    }
    let Ok(v) = i64::from_str_radix(h, 16) else {
        return hex.to_string();
    };
    let y = rel_luminance(((v >> 16) & 0xff) as u8, ((v >> 8) & 0xff) as u8, (v & 0xff) as u8);
    let mut n = (srgb_from_linear(y) * 255.0).round() as i32;
    if n < 0 {
        n = 0;
    } else if n > 255 {
        n = 255;
    }
    format!("#{n:02x}{n:02x}{n:02x}")
}

pub fn neutralize_palette(pal: &mut HashMap<String, String>) {
    for v in pal.values_mut() {
        *v = neutralize_hex(v);
    }
}

pub fn neutralize_tones(tones: &mut Option<HashMap<String, HashMap<String, String>>>) {
    if let Some(ramps) = tones {
        for ramp in ramps.values_mut() {
            for v in ramp.values_mut() {
                *v = neutralize_hex(v);
            }
        }
    }
}

fn pick<'a>(pal: &'a HashMap<String, String>, k: &str, fallback: &'a str) -> &'a str {
    match pal.get(k) {
        Some(v) if !v.is_empty() => v.as_str(),
        _ => fallback,
    }
}

pub fn matugen_base16(pal: &HashMap<String, String>) -> HashMap<String, String> {
    let bg = pick(pal, "surface", pick(pal, "background", "#121212")).to_string();
    let fg = pick(pal, "on_surface", pick(pal, "on_background", "#e6e6e6")).to_string();
    let primary = pick(pal, "primary", "#a8c7fa").to_string();
    let secondary = pick(pal, "secondary", "#7cacf8").to_string();
    let tertiary = pick(pal, "tertiary", "#ffb4a9").to_string();
    let errc = pick(pal, "error", "#ffb4ab").to_string();
    let outline = pick(pal, "outline", "#8e918f").to_string();
    let mut out = HashMap::new();
    out.insert("background".into(), bg.clone());
    out.insert("foreground".into(), fg.clone());
    out.insert("cursor".into(), fg.clone());
    out.insert("color0".into(), bg);
    out.insert("color1".into(), errc.clone());
    out.insert("color2".into(), primary.clone());
    out.insert("color3".into(), tertiary.clone());
    out.insert("color4".into(), secondary.clone());
    out.insert("color5".into(), primary.clone());
    out.insert("color6".into(), tertiary.clone());
    out.insert("color7".into(), fg.clone());
    out.insert("color8".into(), outline.clone());
    out.insert("color9".into(), errc);
    out.insert("color10".into(), primary.clone());
    out.insert("color11".into(), tertiary);
    out.insert("color12".into(), secondary);
    out.insert("color13".into(), primary);
    out.insert("color14".into(), outline);
    out.insert(
        "color15".into(),
        pick(pal, "on_primary_container", &fg).to_string(),
    );
    out
}

pub fn matugen_shell_palette(pal: &HashMap<String, String>) -> HashMap<String, String> {
    let mut m = matugen_base16(pal);
    for (k, v) in pal {
        if !v.is_empty() {
            m.insert(k.clone(), v.clone());
        }
    }
    m
}

pub fn matugen_colors_json(pal: &HashMap<String, String>) -> HashMap<String, String> {
    let mut out = matugen_base16(pal);
    for (snake, camel) in MATUGEN_ROLE_KEYS {
        if let Some(v) = pal.get(*snake) {
            if !v.is_empty() {
                out.insert((*camel).to_string(), v.clone());
            }
        }
    }
    out
}

fn rgb_to_hsl(r: i64, g: i64, b: i64) -> (i32, i32, i32) {
    let rf = r as f64 / 255.0;
    let gf = g as f64 / 255.0;
    let bf = b as f64 / 255.0;
    let max = rf.max(gf).max(bf);
    let min = rf.min(gf).min(bf);
    let l = (max + min) / 2.0;
    if max == min {
        return (0, 0, (l * 100.0).round() as i32);
    }
    let d = max - min;
    let s = if l > 0.5 {
        d / (2.0 - max - min)
    } else {
        d / (max + min)
    };
    let mut h = if max == rf {
        let mut h = (gf - bf) / d;
        if gf < bf {
            h += 6.0;
        }
        h
    } else if max == gf {
        (bf - rf) / d + 2.0
    } else {
        (rf - gf) / d + 4.0
    };
    h /= 6.0;
    (
        (h * 360.0).round() as i32,
        (s * 100.0).round() as i32,
        (l * 100.0).round() as i32,
    )
}

pub fn matugen_carrier(pal: &HashMap<String, String>) -> Value {
    let mut colors = Map::new();
    let mut put = |name: &str, hex: &str| {
        if hex.is_empty() {
            return;
        }
        let stripped = hex.strip_prefix('#').unwrap_or(hex);
        let (r, g, b) = if stripped.len() == 6 {
            (
                i64::from_str_radix(&stripped[0..2], 16).unwrap_or(0),
                i64::from_str_radix(&stripped[2..4], 16).unwrap_or(0),
                i64::from_str_radix(&stripped[4..6], 16).unwrap_or(0),
            )
        } else {
            (0, 0, 0)
        };
        let (h, s, l) = rgb_to_hsl(r, g, b);
        let co = json!({
            "hex": hex,
            "hex_stripped": stripped,
            "red": r.to_string(),
            "green": g.to_string(),
            "blue": b.to_string(),
            "rgb": format!("{r}, {g}, {b}"),
            "hue": h.to_string(),
            "saturation": s.to_string(),
            "lightness": l.to_string(),
            "hsl": format!("hsl({h}, {s}%, {l}%)"),
        });
        let mut entry = Map::new();
        entry.insert("default".into(), co.clone());
        entry.insert("dark".into(), co.clone());
        entry.insert("light".into(), co.clone());
        if let Some(obj) = co.as_object() {
            for (k, v) in obj {
                entry.insert(k.clone(), v.clone());
            }
        }
        colors.insert(name.to_string(), Value::Object(entry));
    };
    for (k, v) in pal {
        put(k, v);
        put(&format!("{k}_argb"), &format!("#ff{}", v.strip_prefix('#').unwrap_or(v)));
    }
    json!({ "colors": colors })
}

pub fn parse_matugen_palette(out: &[u8], mode_key: &str) -> Result<HashMap<String, String>, String> {
    let doc: Value = serde_json::from_slice(out).map_err(|e| format!("matugen json: {e}"))?;
    let Some(colors) = doc.get("colors").and_then(|v| v.as_object()) else {
        return Err("matugen output carried no colors".into());
    };
    if colors.is_empty() {
        return Err("matugen output carried no colors".into());
    }
    let order = [mode_key, "default", "dark", "light"];
    let mut pal = HashMap::new();
    for (role, buckets) in colors {
        let Some(buckets) = buckets.as_object() else {
            continue;
        };
        for m in order {
            let Some(e) = buckets.get(m) else {
                continue;
            };
            let color = e.get("color").and_then(|v| v.as_str()).unwrap_or("");
            let hex = e.get("hex").and_then(|v| v.as_str()).unwrap_or("");
            if !color.is_empty() {
                pal.insert(role.clone(), color.to_string());
                break;
            }
            if !hex.is_empty() {
                pal.insert(role.clone(), hex.to_string());
                break;
            }
        }
    }
    if pal.is_empty() {
        return Err("matugen output had no usable colors".into());
    }
    Ok(pal)
}

fn matugen_ramp_name(name: &str) -> String {
    if name == "neutral_variant" {
        "neutralVariant".into()
    } else {
        name.to_string()
    }
}

pub fn parse_matugen_tones(out: &[u8]) -> Option<HashMap<String, HashMap<String, String>>> {
    let doc: Value = serde_json::from_slice(out).ok()?;
    let palettes = doc.get("palettes")?.as_object()?;
    if palettes.is_empty() {
        return None;
    }
    let mut ramps = HashMap::new();
    for (name, tones) in palettes {
        let Some(tones) = tones.as_object() else {
            continue;
        };
        let mut ramp = HashMap::new();
        for (tone, e) in tones {
            let color = e.get("color").and_then(|v| v.as_str()).unwrap_or("");
            let hex = e.get("hex").and_then(|v| v.as_str()).unwrap_or("");
            if !color.is_empty() {
                ramp.insert(tone.clone(), color.to_string());
            } else if !hex.is_empty() {
                ramp.insert(tone.clone(), hex.to_string());
            }
        }
        if !ramp.is_empty() {
            ramps.insert(matugen_ramp_name(name), ramp);
        }
    }
    if ramps.is_empty() {
        None
    } else {
        Some(ramps)
    }
}

pub fn run_palette(args: &[String]) -> Result<Vec<u8>, String> {
    let out = Command::new("toren")
        .args(args)
        .output()
        .map_err(|e| format!("toren {}: {e}", args.iter().take(2).cloned().collect::<Vec<_>>().join(" ")))?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        return Err(format!(
            "toren {}: {}: {}",
            args.iter().take(2).cloned().collect::<Vec<_>>().join(" "),
            out.status,
            stderr.trim()
        ));
    }
    Ok(out.stdout)
}

pub fn generate_palette_still(
    img: &str,
    source: &str,
) -> Result<(HashMap<String, String>, Option<HashMap<String, HashMap<String, String>>>, String), String>
{
    let k = read_matugen_knobs();
    let mode = resolve_mode(&k.mode, source);
    let args = matugen_args(img, &k, &mode)?;
    let out = run_palette(&args)?;
    let mut pal = parse_matugen_palette(&out, &mode)?;
    let mut tones = parse_matugen_tones(&out);
    if image_achromatic(img) {
        neutralize_palette(&mut pal);
        neutralize_tones(&mut tones);
    }
    Ok((pal, tones, mode))
}

fn lstar_from_y(y: f64) -> f64 {
    if y <= 216.0 / 24389.0 {
        y * 24389.0 / 27.0
    } else {
        y.cbrt() * 116.0 - 16.0
    }
}

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

fn cell_stats(vs: &[f64]) -> (f64, f64) {
    if vs.is_empty() {
        return (0.0, 0.0);
    }
    let mean = vs.iter().sum::<f64>() / vs.len() as f64;
    let ss: f64 = vs.iter().map(|v| (v - mean) * (v - mean)).sum();
    (mean, (ss / vs.len() as f64).sqrt())
}

fn wall_tone_reduce(sub_l: &[f64]) -> (Vec<f64>, Vec<f64>) {
    let sc = WALL_TONE_COLS * WALL_TONE_SUB;
    let n = WALL_TONE_COLS * WALL_TONE_ROWS;
    let mut grid = vec![0.0; n];
    let mut detail = vec![0.0; n];
    let mut sub = [0.0f64; WALL_TONE_SUB * WALL_TONE_SUB];
    for cy in 0..WALL_TONE_ROWS {
        for cx in 0..WALL_TONE_COLS {
            let mut i = 0;
            for sy in 0..WALL_TONE_SUB {
                for sx in 0..WALL_TONE_SUB {
                    sub[i] = sub_l[(cy * WALL_TONE_SUB + sy) * sc + cx * WALL_TONE_SUB + sx];
                    i += 1;
                }
            }
            let (mean, sd) = cell_stats(&sub);
            let cell = cy * WALL_TONE_COLS + cx;
            grid[cell] = round2(mean);
            detail[cell] = round2(sd);
        }
    }
    (grid, detail)
}

pub fn wall_tone_map(img: &str) -> Option<Map<String, Value>> {
    let sc = WALL_TONE_COLS * WALL_TONE_SUB;
    let sr = WALL_TONE_ROWS * WALL_TONE_SUB;
    let vf = format!("scale={sc}:{sr}:flags=area");
    let out = run_out(
        "ffmpeg",
        &[
            "-v",
            "error",
            "-i",
            img,
            "-vf",
            &vf,
            "-frames:v",
            "1",
            "-pix_fmt",
            "rgb24",
            "-f",
            "rawvideo",
            "-",
        ],
    )
    .ok()?;
    if out.len() < sc * sr * 3 {
        return None;
    }
    let mut sub_l = Vec::with_capacity(sc * sr);
    for i in 0..sc * sr {
        sub_l.push(lstar_from_y(rel_luminance(
            out[i * 3],
            out[i * 3 + 1],
            out[i * 3 + 2],
        )));
    }
    let (grid, detail) = wall_tone_reduce(&sub_l);
    let sum: f64 = grid.iter().sum();
    let lstar = round2(sum / grid.len() as f64);
    let mut map = Map::new();
    map.insert("cols".into(), Value::from(WALL_TONE_COLS as u64));
    map.insert("rows".into(), Value::from(WALL_TONE_ROWS as u64));
    map.insert("lstar".into(), Value::from(lstar));
    map.insert(
        "grid".into(),
        Value::Array(grid.into_iter().map(Value::from).collect()),
    );
    map.insert(
        "detail".into(),
        Value::Array(detail.into_iter().map(Value::from).collect()),
    );
    Some(map)
}

pub fn matugen_preview(img: &str) -> Result<Value, String> {
    let source = img.to_string();
    let still;
    let img = if is_video(img) {
        still = live_frame(img);
        if still.is_empty() {
            return Err(format!("matugen-preview: could not sample a still from {img:?}"));
        }
        still.as_str()
    } else {
        img
    };
    let (pal, tones, _) = generate_palette_still(img, &source)?;
    let mut out = Map::new();
    out.insert(
        "colors".into(),
        serde_json::to_value(matugen_colors_json(&pal)).unwrap_or(Value::Null),
    );
    out.insert(
        "tones".into(),
        serde_json::to_value(tones).unwrap_or(Value::Null),
    );
    if let Some(m) = wall_tone_map(img) {
        for (k, v) in m {
            out.insert(k, v);
        }
    }
    Ok(Value::Object(out))
}

pub fn template_group(block: &str) -> &str {
    match block {
        "gtk3" | "gtk4" => "gtk",
        "vesktop" | "equibop" => "discord",
        "qt6ct" | "kde" => "qt",
        "hypr" => "hyprland",
        "ghostty" | "ghostty_user" => "ghostty",
        other => other,
    }
}

pub fn filter_matugen_config(toml: &str, enabled: impl Fn(&str) -> bool) -> String {
    let mut out = Vec::new();
    let mut keep = true;
    for ln in toml.split('\n') {
        let t = ln.trim();
        if let Some(rest) = t.strip_prefix("[templates.") {
            let block = rest.strip_suffix(']').unwrap_or(rest);
            keep = enabled(template_group(block));
        } else if t.starts_with("[config") {
            keep = true;
        }
        if keep {
            out.push(ln);
        }
    }
    out.join("\n")
}

fn nudge_obsidian() {
    let path = matugen_config_home().join("obsidian").join("obsidian.json");
    let Ok(b) = fs::read(path) else {
        return;
    };
    let Ok(doc) = serde_json::from_slice::<Value>(&b) else {
        return;
    };
    let Some(vaults) = doc.get("vaults").and_then(|v| v.as_object()) else {
        return;
    };
    let generated = matugen_config_home()
        .join("matugen")
        .join("generated")
        .join("obsidian.css");
    for v in vaults.values() {
        let vault = v
            .get("path")
            .and_then(|p| p.as_str())
            .unwrap_or("")
            .trim();
        if vault.is_empty() {
            continue;
        }
        let link = PathBuf::from(vault)
            .join(".obsidian")
            .join("snippets")
            .join("toren.css");
        let Ok(meta) = fs::symlink_metadata(&link) else {
            continue;
        };
        if !meta.file_type().is_symlink() {
            continue;
        }
        let tmp = PathBuf::from(format!("{}.toren-tmp", link.display()));
        let _ = fs::remove_file(&tmp);
        if std::os::unix::fs::symlink(&generated, &tmp).is_err() {
            continue;
        }
        if fs::rename(&tmp, &link).is_err() {
            let _ = fs::remove_file(&tmp);
        }
    }
}

fn matugen_render(config: &Path, carrier: &Path) {
    if !config.exists() {
        return;
    }
    let out = Command::new("toren")
        .args([
            "theme",
            "render",
            "--config",
            &config.to_string_lossy(),
            "--palette",
            &carrier.to_string_lossy(),
        ])
        .output();
    if let Ok(out) = out {
        if !out.status.success() {
            let text = String::from_utf8_lossy(&out.stdout);
            let err = String::from_utf8_lossy(&out.stderr);
            eprintln!(
                "theme render {}: {}: {}",
                config.file_name().and_then(|s| s.to_str()).unwrap_or(""),
                out.status,
                format!("{text}{err}").trim()
            );
        }
    }
}

fn matugen_render_filtered(config: &Path, carrier: &Path, enabled: impl Fn(&str) -> bool) {
    let Ok(b) = fs::read(config) else {
        return;
    };
    let active = matugen_cache_home().join("toren").join(format!(
        "active-{}",
        config.file_name().and_then(|s| s.to_str()).unwrap_or("config.toml")
    ));
    if let Some(parent) = active.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if fs::write(&active, filter_matugen_config(&String::from_utf8_lossy(&b), enabled)).is_err() {
        return;
    }
    matugen_render(&active, carrier);
}

pub fn matugen_render_templates(shell: &HashMap<String, String>, k: &MatugenKnobs) {
    let dir = matugen_template_dir();
    let carrier_path = matugen_cache_home()
        .join("toren")
        .join("matugen-carrier.json");
    if let Err(e) = util::write_json_file(&carrier_path, &matugen_carrier(shell)) {
        eprintln!("matugen carrier: {e}");
        return;
    }
    let enabled = |group: &str| k.templates.get(group).copied().unwrap_or(true);
    matugen_render_filtered(&dir.join("config.toml"), &carrier_path, enabled);
    if k.theme_toren_apps && theme_apps_enabled() {
        matugen_render_filtered(&dir.join("apps.toml"), &carrier_path, enabled);
        if enabled("obsidian") {
            nudge_obsidian();
        }
    } else {
        blank_gtk(&matugen_config_home());
    }
}

fn ipc_call_n(path: &str, target: &str, func: &str) -> String {
    let argv = ["ipc", "-p", path, "call", target, func];
    let mut last = String::new();
    for _ in 0..10 {
        match run_cmd("quickshell", &argv) {
            Ok(()) => return "ok".into(),
            Err(e) => last = e,
        }
        thread::sleep(Duration::from_millis(150));
    }
    if last.is_empty() {
        last = "quickshell ipc failed".into();
    }
    format!("err quickshell ipc {target}.{func}: {last}")
}

fn nudge_palette() {
    let _ = ipc_call_n(&util::shell_root(), "theme", "reload");
}

fn matugen_nudge_gtk(want: &str) {
    let placeholder = if want == "Adwaita" {
        "Adwaita-dark"
    } else {
        "Adwaita"
    };
    let _ = run_cmd(
        "gsettings",
        &[
            "set",
            "org.gnome.desktop.interface",
            "gtk-theme",
            placeholder,
        ],
    );
    let _ = run_cmd(
        "gsettings",
        &["set", "org.gnome.desktop.interface", "gtk-theme", want],
    );
}

fn hue_distance(a: f64, b: f64) -> f64 {
    let mut d = (a - b).abs();
    if d > std::f64::consts::PI {
        d = 2.0 * std::f64::consts::PI - d;
    }
    d
}

fn oklab(hex: &str) -> Option<(f64, f64, f64)> {
    let (r, g, b) = parse_hex_rgb(hex)?;
    let lr = srgb_to_linear(f64::from(r) / 255.0);
    let lg = srgb_to_linear(f64::from(g) / 255.0);
    let lb = srgb_to_linear(f64::from(b) / 255.0);
    let lms0 = 0.4122214708 * lr + 0.5363325363 * lg + 0.0514459929 * lb;
    let lms1 = 0.2119034982 * lr + 0.6806995451 * lg + 0.1073969566 * lb;
    let lms2 = 0.0883024619 * lr + 0.2817188376 * lg + 0.6299787005 * lb;
    let c0 = lms0.cbrt();
    let c1 = lms1.cbrt();
    let c2 = lms2.cbrt();
    let l = 0.2104542553 * c0 + 0.7936177850 * c1 - 0.0040720468 * c2;
    let a = 1.9779984951 * c0 - 2.4285922050 * c1 + 0.4505937099 * c2;
    let b = 0.0259040371 * c0 + 0.7827717662 * c1 - 0.8086757660 * c2;
    Some((l, a, b))
}

pub fn nearest_gnome_accent(hex: &str) -> Option<String> {
    let (_, pa, pb) = oklab(hex)?;
    if pa.hypot(pb) < GNOME_ACCENT_NEUTRAL_CHROMA {
        return Some("slate".into());
    }
    let phue = pb.atan2(pa);
    let mut best = String::new();
    let mut best_dist = f64::MAX;
    for (name, accent) in GNOME_NAMED_ACCENTS {
        if let Some((_, aa, ab)) = oklab(accent) {
            let d = hue_distance(phue, ab.atan2(aa));
            if d < best_dist {
                best_dist = d;
                best = (*name).to_string();
            }
        }
    }
    Some(best)
}

fn apply_gnome_accent() {
    if !gnome_accent_on() {
        return;
    }
    let Ok(b) = fs::read(matugen_colors_path()) else {
        return;
    };
    #[derive(Deserialize, Default)]
    struct Doc {
        #[serde(default)]
        primary: String,
    }
    let Ok(s) = serde_json::from_slice::<Doc>(&b) else {
        return;
    };
    let Some(name) = nearest_gnome_accent(&s.primary) else {
        return;
    };
    let _ = run_cmd(
        "gsettings",
        &[
            "set",
            "org.gnome.desktop.interface",
            "accent-color",
            &name,
        ],
    );
}

#[derive(Clone, Debug)]
struct IniGroup {
    name: String,
    rows: Vec<(String, String)>,
}

fn kde_owned_group(name: &str) -> bool {
    name.starts_with("Colors:") || name.starts_with("ColorEffects:") || name == "WM"
}

fn parse_ini_groups(s: &str) -> Vec<IniGroup> {
    let mut groups = Vec::new();
    let mut cur: Option<usize> = None;
    for line in s.split('\n') {
        let t = line.trim();
        if t.is_empty() || t.starts_with('#') {
            continue;
        }
        if t.starts_with('[') && t.ends_with(']') {
            groups.push(IniGroup {
                name: t[1..t.len() - 1].to_string(),
                rows: Vec::new(),
            });
            cur = Some(groups.len() - 1);
        } else if let Some(i) = cur {
            if let Some((k, v)) = t.split_once('=') {
                groups[i].rows.push((k.to_string(), v.to_string()));
            }
        }
    }
    groups
}

fn set_ini_row(rows: &mut Vec<(String, String)>, key: &str, value: &str) {
    for row in rows.iter_mut() {
        if row.0 == key {
            row.1 = value.to_string();
            return;
        }
    }
    rows.push((key.to_string(), value.to_string()));
}

fn render_ini_group(g: &IniGroup) -> String {
    let mut b = format!("[{}]\n", g.name);
    for (k, v) in &g.rows {
        b.push_str(&format!("{k}={v}\n"));
    }
    b
}

pub fn apply_kde_colors() {
    let Ok(rendered) = fs::read(matugen_kde_colors_path()) else {
        return;
    };
    let existing = match fs::read(kdeglobals_path()) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
        Err(_) => return,
    };
    let mut out = Vec::new();
    for mut group in parse_ini_groups(&String::from_utf8_lossy(&existing)) {
        if kde_owned_group(&group.name) {
            continue;
        }
        if group.name == "General" {
            set_ini_row(&mut group.rows, "ColorScheme", "Toren");
        }
        out.push(render_ini_group(&group));
    }
    for group in parse_ini_groups(&String::from_utf8_lossy(&rendered)) {
        out.push(render_ini_group(&group));
    }
    let path = kdeglobals_path();
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let tmp = PathBuf::from(format!("{}.tmp", path.display()));
    if fs::write(&tmp, out.join("\n")).is_err() {
        return;
    }
    if fs::rename(&tmp, &path).is_err() {
        let _ = fs::remove_file(&tmp);
    }
}

pub fn palette_border_colors() -> Option<(String, String)> {
    let b = fs::read(matugen_colors_path()).ok()?;
    #[derive(Deserialize, Default)]
    struct Doc {
        #[serde(default)]
        color4: String,
        #[serde(default)]
        background: String,
    }
    let c = serde_json::from_slice::<Doc>(&b).ok()?;
    if c.color4.is_empty() && c.background.is_empty() {
        return None;
    }
    Some((c.color4, c.background))
}

pub fn matugen_reload(mode: &str) {
    let scheme = if mode == "light" {
        "prefer-light"
    } else {
        "prefer-dark"
    };
    let _ = run_cmd(
        "gsettings",
        &[
            "set",
            "org.gnome.desktop.interface",
            "color-scheme",
            scheme,
        ],
    );
    apply_gnome_accent();
    apply_kde_colors();
    let name = resolve_gtk_theme(mode);
    if !name.is_empty() {
        matugen_nudge_gtk(&name);
    }
    let _ = run_cmd("pkill", &["-USR1", "-x", "kitty"]);
    nudge_palette();
}

pub fn matugen_theme_sig(frame: &[u8]) -> String {
    let Ok(v) = serde_json::from_slice::<Value>(frame) else {
        return String::new();
    };
    v.get("theme")
        .and_then(|t| t.get("theme"))
        .and_then(|t| t.as_str())
        .unwrap_or("")
        .to_string()
}

pub fn font_sig(frame: &[u8]) -> String {
    #[derive(Deserialize, Default)]
    struct Doc {
        #[serde(rename = "fontFamily", default)]
        font_family: String,
        #[serde(rename = "fontSize", default)]
        font_size: f64,
    }
    let Ok(doc) = serde_json::from_slice::<Doc>(frame) else {
        return String::new();
    };
    let size = if doc.font_size == 0.0 {
        "0".into()
    } else if doc.font_size.fract() == 0.0 {
        format!("{}", doc.font_size as i64)
    } else {
        format!("{}", doc.font_size)
    };
    format!("{}\x1f{}", doc.font_family, size)
}

fn font_choice(frame: &[u8]) -> (String, String, i32) {
    #[derive(Deserialize, Default)]
    struct Doc {
        #[serde(rename = "fontFamily", default)]
        font_family: String,
        #[serde(rename = "fontSize", default)]
        font_size: f64,
    }
    let doc = serde_json::from_slice::<Doc>(frame).unwrap_or_default();
    let family = doc.font_family.trim().to_string();
    let (family, mono) = if family.is_empty() {
        ("Space Grotesk".into(), "SpaceMono Nerd Font".into())
    } else {
        (family.clone(), family)
    };
    let size = if doc.font_size as i32 <= 0 {
        11
    } else {
        doc.font_size as i32
    };
    (family, mono, size)
}

fn write_qt6ct_font(family: &str, size: i32) {
    let path = matugen_config_home().join("qt6ct").join("qt6ct.conf");
    let Ok(b) = fs::read(&path) else {
        return;
    };
    let mut lines: Vec<String> = String::from_utf8_lossy(&b)
        .split('\n')
        .map(|s| s.to_string())
        .collect();
    for i in 0..lines.len() {
        if !lines[i].starts_with("general=") {
            continue;
        }
        let rest = lines[i]
            .trim_start_matches("general=")
            .trim_matches('"')
            .to_string();
        let parts: Vec<&str> = rest.splitn(3, ',').collect();
        if parts.len() < 3 {
            return;
        }
        lines[i] = format!("general=\"{family},{size},{}\"", parts[2]);
        let _ = fs::write(&path, lines.join("\n"));
        return;
    }
}

fn write_kitty_font(mono: &str, size: i32) {
    let dir = matugen_config_home().join("kitty");
    if !util::is_dir(&dir) {
        return;
    }
    let body = format!("font_family {mono}\nfont_size {size}\n");
    let _ = fs::write(dir.join("current-font.conf"), body);
}

pub fn apply_font(frame: &[u8]) {
    let (family, mono, size) = font_choice(frame);
    let spec = format!("{family} {size}");
    let mono_spec = format!("{mono} {size}");
    let _ = run_cmd(
        "gsettings",
        &["set", "org.gnome.desktop.interface", "font-name", &spec],
    );
    let _ = run_cmd(
        "gsettings",
        &[
            "set",
            "org.gnome.desktop.interface",
            "document-font-name",
            &spec,
        ],
    );
    let _ = run_cmd(
        "gsettings",
        &[
            "set",
            "org.gnome.desktop.interface",
            "monospace-font-name",
            &mono_spec,
        ],
    );
    write_qt6ct_font(&family, size);
    write_kitty_font(&mono, size);
    let _ = run_cmd("pkill", &["-USR1", "-x", "kitty"]);
}

fn builtin_palette(name: &str) -> Option<HashMap<String, String>> {
    THEME_PALETTES.iter().find(|(n, _)| *n == name).map(|(_, pal)| {
        pal.iter()
            .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
            .collect()
    })
}

fn user_theme_dir() -> PathBuf {
    matugen_data_home().join("toren").join("themes")
}

#[derive(Deserialize, Default)]
struct NoctaliaColors {
    #[serde(default, rename = "mPrimary")]
    primary: String,
    #[serde(default, rename = "mOnPrimary")]
    on_primary: String,
    #[serde(default, rename = "mSecondary")]
    secondary: String,
    #[serde(default, rename = "mOnSecondary")]
    on_secondary: String,
    #[serde(default, rename = "mTertiary")]
    tertiary: String,
    #[serde(default, rename = "mOnTertiary")]
    on_tertiary: String,
    #[serde(default, rename = "mError")]
    error: String,
    #[serde(default, rename = "mOnError")]
    on_error: String,
    #[serde(default, rename = "mSurface")]
    surface: String,
    #[serde(default, rename = "mOnSurface")]
    on_surface: String,
    #[serde(default, rename = "mSurfaceVariant")]
    surface_variant: String,
    #[serde(default, rename = "mOnSurfaceVariant")]
    on_surface_variant: String,
    #[serde(default, rename = "mOutline")]
    outline: String,
    #[serde(default, rename = "mShadow")]
    shadow: String,
}

#[derive(Deserialize, Default)]
struct NoctaliaScheme {
    dark: Option<NoctaliaColors>,
    light: Option<NoctaliaColors>,
}

fn noctalia_to_34(c: &NoctaliaColors) -> Option<HashMap<String, String>> {
    if c.surface.is_empty() || c.on_surface.is_empty() || c.primary.is_empty() {
        return None;
    }
    let role = |v: &str, fallback: String| {
        if v.is_empty() {
            fallback
        } else {
            v.to_string()
        }
    };
    let sv = role(
        &c.surface_variant,
        mix_hex(&c.surface, &c.on_surface, 0.12),
    );
    let outline = role(&c.outline, mix_hex(&c.surface, &c.on_surface, 0.4));
    let shadow = role(&c.shadow, "#000000".into());
    let mut out = HashMap::new();
    let mut put = |k: &str, v: String| {
        out.insert(k.to_string(), v);
    };
    put("surface", c.surface.clone());
    put("background", c.surface.clone());
    put("scrim", shadow.clone());
    put("shadow", shadow);
    put("surfaceContainerLowest", c.surface.clone());
    put("inverseOnSurface", c.surface.clone());
    put("onSurface", c.on_surface.clone());
    put("onBackground", c.on_surface.clone());
    put("inverseSurface", c.on_surface.clone());
    put("surfaceVariant", sv.clone());
    put(
        "onSurfaceVariant",
        role(&c.on_surface_variant, c.on_surface.clone()),
    );
    put("surfaceContainerLow", mix_hex(&c.surface, &sv, 0.5));
    put("surfaceContainer", sv.clone());
    put("surfaceContainerHigh", mix_hex(&sv, &outline, 0.35));
    put("surfaceContainerHighest", mix_hex(&sv, &outline, 0.6));
    put("surfaceTint", c.primary.clone());
    put("primary", c.primary.clone());
    put("onPrimary", role(&c.on_primary, c.surface.clone()));
    put("primaryContainer", sv.clone());
    put("onPrimaryContainer", c.primary.clone());
    put("secondary", role(&c.secondary, c.primary.clone()));
    put("onSecondary", role(&c.on_secondary, c.surface.clone()));
    put("secondaryContainer", sv.clone());
    put(
        "onSecondaryContainer",
        role(&c.secondary, c.primary.clone()),
    );
    put("tertiary", role(&c.tertiary, c.primary.clone()));
    put("onTertiary", role(&c.on_tertiary, c.surface.clone()));
    put("tertiaryContainer", sv.clone());
    put(
        "onTertiaryContainer",
        role(&c.tertiary, c.primary.clone()),
    );
    put("error", role(&c.error, c.primary.clone()));
    put("onError", role(&c.on_error, c.surface.clone()));
    put("errorContainer", sv);
    put("onErrorContainer", role(&c.error, c.primary.clone()));
    put("outline", outline.clone());
    put("outlineVariant", mix_hex(&outline, &c.surface, 0.5));
    Some(out)
}

fn user_theme_ids() -> Vec<String> {
    let Ok(entries) = fs::read_dir(user_theme_dir()) else {
        return Vec::new();
    };
    let mut ids = Vec::new();
    for entry in entries.flatten() {
        if !entry.file_type().map(|t| t.is_dir()).unwrap_or(false) {
            continue;
        }
        let Some(id) = entry.file_name().to_str().map(str::to_string) else {
            continue;
        };
        if builtin_palette(&id).is_some() {
            continue;
        }
        let dir = user_theme_dir().join(&id);
        let Ok(raw) = fs::read(dir.join("scheme.json")) else {
            continue;
        };
        let Ok(scheme) = serde_json::from_slice::<NoctaliaScheme>(&raw) else {
            continue;
        };
        let Some(block) = scheme.dark.as_ref().or(scheme.light.as_ref()) else {
            continue;
        };
        if noctalia_to_34(block).is_some() {
            ids.push(id);
        }
    }
    ids.sort();
    ids
}

pub fn lookup_theme_palette(name: &str) -> Option<HashMap<String, String>> {
    if let Some(pal) = builtin_palette(name) {
        return Some(pal);
    }
    let dir = user_theme_dir().join(name);
    let raw = fs::read(dir.join("scheme.json")).ok()?;
    let scheme = serde_json::from_slice::<NoctaliaScheme>(&raw).ok()?;
    let block = scheme.dark.as_ref().or(scheme.light.as_ref())?;
    noctalia_to_34(block)
}

pub fn effective_theme_theme_values() -> Vec<String> {
    let mut vals = crate::settings::theme_theme_values();
    let ids = user_theme_ids();
    if !ids.is_empty() {
        vals.extend(ids);
    }
    vals
}

pub fn static_theme_palette(pal: &HashMap<String, String>) -> HashMap<String, String> {
    let mut conv = HashMap::new();
    conv.insert("background".to_string(), "background".to_string());
    conv.insert("onBackground".to_string(), "on_background".to_string());
    for (snake, camel) in MATUGEN_ROLE_KEYS {
        conv.insert((*camel).to_string(), (*snake).to_string());
    }
    let mut out = HashMap::new();
    for (camel, hex) in pal {
        if let Some(snake) = conv.get(camel) {
            if !hex.is_empty() {
                out.insert(snake.clone(), hex.clone());
            }
        }
    }
    let fill = |out: &mut HashMap<String, String>, k: &str, from: &str| {
        if out.get(k).map(|s| s.is_empty()).unwrap_or(true) {
            if let Some(v) = out.get(from).cloned() {
                out.insert(k.to_string(), v);
            }
        }
    };
    fill(&mut out, "surface_bright", "surface_container_high");
    fill(&mut out, "surface_dim", "surface_container_low");
    fill(&mut out, "primary_fixed", "primary");
    fill(&mut out, "primary_fixed_dim", "primary");
    fill(&mut out, "secondary_fixed", "secondary");
    fill(&mut out, "secondary_fixed_dim", "secondary");
    fill(&mut out, "tertiary_fixed", "tertiary");
    fill(&mut out, "tertiary_fixed_dim", "tertiary");
    fill(&mut out, "inverse_primary", "primary");
    fill(&mut out, "on_primary_fixed", "on_primary_container");
    fill(&mut out, "on_primary_fixed_variant", "on_surface_variant");
    fill(&mut out, "on_secondary_fixed", "on_secondary_container");
    fill(&mut out, "on_secondary_fixed_variant", "on_surface_variant");
    fill(&mut out, "on_tertiary_fixed", "on_tertiary_container");
    fill(&mut out, "on_tertiary_fixed_variant", "on_surface_variant");
    out
}

pub fn static_palette_mode(shell: &HashMap<String, String>) -> String {
    if let Some(l) = shell.get("surface").and_then(|s| hex_luma(s)) {
        if l >= 0.5 {
            return "light".into();
        }
    }
    "dark".into()
}

pub fn matugen_apply(img: &str) -> Result<(), String> {
    let source = img.to_string();
    let still;
    let img = if is_video(img) {
        still = live_frame(img);
        if still.is_empty() {
            return Err(format!("matugen: could not sample a still frame from {img:?}"));
        }
        still.as_str()
    } else {
        img
    };
    let (pal, tones, mode) = generate_palette_still(img, &source)?;
    util::write_json_file(&matugen_colors_path(), &matugen_colors_json(&pal))
        .map_err(|e| format!("matugen colors.json: {e}"))?;

    let cursor = thread::spawn(|| {
        if run_cmd("toren-cursor-material-recolor", &[]).is_err() {
            return;
        }
        if let Some(hook) = CURSOR_REASSERT
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
        {
            hook();
        }
    });

    if let Some(tones) = tones {
        if let Err(e) = util::write_json_file(&matugen_tones_path(), &tones) {
            eprintln!("matugen tones.json: {e}");
        }
    }
    matugen_render_templates(&matugen_shell_palette(&pal), &read_matugen_knobs());
    matugen_reload(&mode);
    let _ = cursor.join();
    Ok(())
}

pub fn matugen_apply_static(name: &str) -> Result<(), String> {
    let pal = lookup_theme_palette(name)
        .ok_or_else(|| format!("no palette for static theme {name:?}"))?;
    let shell = static_theme_palette(&pal);
    util::write_json_file(&matugen_colors_path(), &matugen_colors_json(&shell))
        .map_err(|e| format!("matugen colors.json (static): {e}"))?;
    let k = read_matugen_knobs();
    matugen_render_templates(&matugen_shell_palette(&shell), &k);
    matugen_reload(&static_palette_mode(&shell));
    let _ = fs::remove_file(matugen_tones_path());
    Ok(())
}

pub fn watch_sun_mode(stop: Arc<AtomicBool>, on_flip: impl Fn() + Send + 'static) {
    thread::spawn(move || {
        let mut last = String::new();
        while !stop.load(Ordering::SeqCst) {
            thread::sleep(NL_TICK_EVERY);
            if stop.load(Ordering::SeqCst) {
                break;
            }
            if read_matugen_knobs().mode != "sun" {
                last.clear();
                continue;
            }
            let Some((sunrise, sunset)) = sun_window() else {
                continue;
            };
            let got = if is_daytime(SystemTime::now(), sunrise, sunset) {
                "light"
            } else {
                "dark"
            };
            if last.is_empty() {
                last = got.into();
                continue;
            }
            if got != last {
                last = got.into();
                on_flip();
            }
        }
    });
}

pub fn watch_matugen_knobs(stop: Arc<AtomicBool>, on_change: impl Fn() + Send + 'static) {
    thread::spawn(move || {
        let path = matugen_knobs_path();
        let mut last = fs::metadata(&path).and_then(|m| m.modified()).ok();
        while !stop.load(Ordering::SeqCst) {
            thread::sleep(Duration::from_millis(500));
            if stop.load(Ordering::SeqCst) {
                break;
            }
            let Ok(mtime) = fs::metadata(&path).and_then(|m| m.modified()) else {
                continue;
            };
            if last != Some(mtime) {
                last = Some(mtime);
                on_change();
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{isolated_env, lock, temp_dir, write_file, write_shim, EnvGuard};
    use std::sync::Mutex as StdMutex;

    struct RunnerGuard;
    impl Drop for RunnerGuard {
        fn drop(&mut self) {
            util::set_command_runner(None, None);
            reset_sun_window();
        }
    }

    fn solid_raster(w: u32, h: u32, r: u8, g: u8, b: u8) -> Raster {
        let mut rgb = Vec::with_capacity((w * h * 3) as usize);
        for _ in 0..(w * h) {
            rgb.extend_from_slice(&[r, g, b]);
        }
        Raster {
            width: w,
            height: h,
            rgb,
        }
    }

    fn write_png(path: &Path, w: u32, h: u32, rgb: &[u8]) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        let file = fs::File::create(path).unwrap();
        let mut encoder = png::Encoder::new(file, w, h);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().unwrap();
        writer.write_image_data(rgb).unwrap();
    }

    fn write_solid_png(path: &Path, gray: u8) {
        let rgb = vec![gray; 16 * 16 * 3];
        write_png(path, 16, 16, &rgb);
    }

    fn write_solid_colour_png(path: &Path, r: u8, g: u8, b: u8) {
        let mut rgb = Vec::with_capacity(16 * 16 * 3);
        for _ in 0..(16 * 16) {
            rgb.extend_from_slice(&[r, g, b]);
        }
        write_png(path, 16, 16, &rgb);
    }

    fn fake_matugen_json(dark: &str, def: &str, light: &str) -> String {
        let roles = [
            "surface",
            "surface_variant",
            "surface_container_lowest",
            "surface_container_low",
            "surface_container",
            "surface_container_high",
            "surface_container_highest",
            "inverse_surface",
            "inverse_on_surface",
            "surface_tint",
            "primary",
            "primary_container",
            "secondary",
            "secondary_container",
            "tertiary",
            "tertiary_container",
            "error",
            "error_container",
            "outline",
            "outline_variant",
            "on_surface",
            "on_surface_variant",
            "on_primary",
            "on_primary_container",
            "on_secondary",
            "on_secondary_container",
            "on_tertiary",
            "on_tertiary_container",
            "on_error",
            "on_error_container",
            "shadow",
            "scrim",
            "background",
            "on_background",
            "inverse_primary",
        ];
        let mut colors = Map::new();
        for r in roles {
            colors.insert(
                r.into(),
                json!({
                    "dark": {"color": dark},
                    "default": {"color": def},
                    "light": {"color": light},
                }),
            );
        }
        json!({ "colors": colors }).to_string()
    }

    fn blue_matugen_json() -> String {
        let mut doc: Value = serde_json::from_str(&fake_matugen_json("#adc6ff", "#adc6ff", "#445e91")).unwrap();
        doc["palettes"] = json!({
            "primary": {"40": {"color": "#005ac1"}, "80": {"color": "#adc6ff"}},
            "secondary": {"80": {"color": "#bfc6dc"}},
        });
        doc.to_string()
    }

    fn prepend_path(env: &mut EnvGuard, bin: &Path) {
        let old = std::env::var("PATH").unwrap_or_default();
        env.set("PATH", format!("{}:{old}", bin.display()));
    }

    fn desktop_shims(bin: &Path) {
        write_shim(&bin.join("gsettings"), ":");
        write_shim(&bin.join("pkill"), ":");
        write_shim(&bin.join("quickshell"), "exit 0");
        write_shim(&bin.join("toren-cursor-material-recolor"), "exit 1");
    }

    fn record_runner() -> (RunnerGuard, Arc<StdMutex<Vec<Vec<String>>>>) {
        let got = Arc::new(StdMutex::new(Vec::new()));
        let g2 = got.clone();
        util::set_command_runner(
            Some(Arc::new(move |name, args| {
                let mut v = vec![name.to_string()];
                v.extend(args.iter().cloned());
                g2.lock().unwrap().push(v);
                Ok(())
            })),
            Some(Arc::new(|_, _| Ok(b"'Adwaita-dark'\n".to_vec()))),
        );
        (RunnerGuard, got)
    }

    fn has_call(got: &[Vec<String>], want: &[&str]) -> bool {
        got.iter().any(|c| c.iter().map(String::as_str).eq(want.iter().copied()))
    }

    #[test]
    fn test_matugen_args() {
        let cases: Vec<(&str, MatugenKnobs, &str, Vec<&str>)> = vec![
            (
                "dark / saturation / 0.2, default scheme",
                MatugenKnobs {
                    prefer: "saturation".into(),
                    contrast: 0.2,
                    ..default_matugen_knobs()
                },
                "dark",
                vec![
                    "theme",
                    "generate",
                    "--image",
                    "/w.png",
                    "--mode",
                    "dark",
                    "--scheme",
                    "scheme-monochrome",
                    "--contrast",
                    "0.20",
                    "--lightness-dark",
                    "0.00",
                    "--lightness-light",
                    "0.00",
                    "--source-color-index",
                    "0",
                    "--prefer",
                    "saturation",
                    "--json",
                ],
            ),
            (
                "light / value / +0.5 / ld+0.3 / ll-0.2 / idx2",
                MatugenKnobs {
                    prefer: "value".into(),
                    contrast: 0.5,
                    lightness_dark: 0.3,
                    lightness_light: -0.2,
                    source_color_index: 2,
                    ..default_matugen_knobs()
                },
                "light",
                vec![
                    "theme",
                    "generate",
                    "--image",
                    "/w.png",
                    "--mode",
                    "light",
                    "--scheme",
                    "scheme-monochrome",
                    "--contrast",
                    "0.50",
                    "--lightness-dark",
                    "0.30",
                    "--lightness-light",
                    "-0.20",
                    "--source-color-index",
                    "2",
                    "--prefer",
                    "value",
                    "--json",
                ],
            ),
            (
                "contrast clamp high",
                MatugenKnobs {
                    prefer: "darkness".into(),
                    contrast: 5.0,
                    ..default_matugen_knobs()
                },
                "dark",
                vec![
                    "theme",
                    "generate",
                    "--image",
                    "/w.png",
                    "--mode",
                    "dark",
                    "--scheme",
                    "scheme-monochrome",
                    "--contrast",
                    "1.00",
                    "--lightness-dark",
                    "0.00",
                    "--lightness-light",
                    "0.00",
                    "--source-color-index",
                    "0",
                    "--prefer",
                    "darkness",
                    "--json",
                ],
            ),
            (
                "contrast clamp low",
                MatugenKnobs {
                    prefer: "less-saturation".into(),
                    contrast: -5.0,
                    ..default_matugen_knobs()
                },
                "light",
                vec![
                    "theme",
                    "generate",
                    "--image",
                    "/w.png",
                    "--mode",
                    "light",
                    "--scheme",
                    "scheme-monochrome",
                    "--contrast",
                    "-1.00",
                    "--lightness-dark",
                    "0.00",
                    "--lightness-light",
                    "0.00",
                    "--source-color-index",
                    "0",
                    "--prefer",
                    "less-saturation",
                    "--json",
                ],
            ),
            (
                "dark / vibrant variant",
                MatugenKnobs {
                    prefer: "saturation".into(),
                    scheme_type: "scheme-vibrant".into(),
                    ..default_matugen_knobs()
                },
                "dark",
                vec![
                    "theme",
                    "generate",
                    "--image",
                    "/w.png",
                    "--mode",
                    "dark",
                    "--scheme",
                    "scheme-vibrant",
                    "--contrast",
                    "0.00",
                    "--lightness-dark",
                    "0.00",
                    "--lightness-light",
                    "0.00",
                    "--source-color-index",
                    "0",
                    "--prefer",
                    "saturation",
                    "--json",
                ],
            ),
            (
                "tonal-spot is a choice, not the default",
                MatugenKnobs {
                    prefer: "saturation".into(),
                    scheme_type: "scheme-tonal-spot".into(),
                    ..default_matugen_knobs()
                },
                "dark",
                vec![
                    "theme",
                    "generate",
                    "--image",
                    "/w.png",
                    "--mode",
                    "dark",
                    "--scheme",
                    "scheme-tonal-spot",
                    "--contrast",
                    "0.00",
                    "--lightness-dark",
                    "0.00",
                    "--lightness-light",
                    "0.00",
                    "--source-color-index",
                    "0",
                    "--prefer",
                    "saturation",
                    "--json",
                ],
            ),
        ];
        for (name, k, mode, want) in cases {
            let got = matugen_args("/w.png", &k, mode).unwrap_or_else(|e| panic!("{name}: {e}"));
            let want: Vec<String> = want.into_iter().map(str::to_string).collect();
            assert_eq!(got, want, "{name}");
        }
    }

    #[test]
    fn test_matugen_args_rejects_unknown() {
        let cases = [
            (
                "unresolved smart mode",
                MatugenKnobs {
                    prefer: "saturation".into(),
                    ..default_matugen_knobs()
                },
                "smart",
            ),
            (
                "unknown prefer",
                MatugenKnobs {
                    prefer: "nope".into(),
                    ..default_matugen_knobs()
                },
                "dark",
            ),
            (
                "unknown schemeType",
                MatugenKnobs {
                    prefer: "saturation".into(),
                    scheme_type: "scheme-nope".into(),
                    ..default_matugen_knobs()
                },
                "dark",
            ),
        ];
        for (name, k, mode) in cases {
            assert!(
                matugen_args("/w.png", &k, mode).is_err(),
                "{name}: expected error"
            );
        }
    }

    #[test]
    fn test_stored_scheme_type_is_honored() {
        let (_g, _env) = (lock(), isolated_env());
        let toren = util::toren_config_dir();
        fs::create_dir_all(&toren).unwrap();
        write_file(
            &toren.join("matugen.json"),
            r#"{"schemeType":"scheme-vibrant","mode":"dark","prefer":"saturation"}"#,
        );
        let args = matugen_args("/w.png", &read_matugen_knobs(), "dark").unwrap();
        let mut got = String::new();
        for i in 0..args.len() {
            if args[i] == "--scheme" && i + 1 < args.len() {
                got = args[i + 1].clone();
            }
        }
        assert_eq!(got, "scheme-vibrant");
    }

    #[test]
    fn test_read_matugen_knobs() {
        let (_g, _env) = (lock(), isolated_env());
        let toren = util::toren_config_dir();
        fs::create_dir_all(&toren).unwrap();
        let k = read_matugen_knobs();
        assert_eq!(k.mode, "smart");
        assert_eq!(k.prefer, "saturation");
        assert!(k.theme_toren_apps);
        assert_eq!(k.scheme_type, "scheme-monochrome");

        write_file(
            &toren.join("matugen.json"),
            r#"{"engine":"matugen","schemeType":"scheme-vibrant","mode":"dark","contrast":0.2,"lightnessDark":0.1,"lightnessLight":-0.1,"prefer":"value","sourceColorIndex":3,"themeTorenApps":false,"templates":{"kitty":true,"btop":false,"gtk":true}}"#,
        );
        let k = read_matugen_knobs();
        assert_eq!(k.mode, "dark");
        assert_eq!(k.contrast, 0.2);
        assert_eq!(k.lightness_dark, 0.1);
        assert_eq!(k.lightness_light, -0.1);
        assert_eq!(k.prefer, "value");
        assert_eq!(k.scheme_type, "scheme-vibrant");
        assert_eq!(k.source_color_index, 3);
        assert!(!k.theme_toren_apps);
        assert_eq!(k.templates.get("kitty"), Some(&true));
        assert_eq!(k.templates.get("btop"), Some(&false));
        assert_eq!(k.templates.get("gtk"), Some(&true));
    }

    #[test]
    fn test_smart_mode() {
        let cases = [
            (0.00, "dark"),
            (0.10, "dark"),
            (0.4999, "dark"),
            (0.50, "light"),
            (0.90, "light"),
            (1.00, "light"),
        ];
        for (luma, want) in cases {
            assert_eq!(smart_mode(luma), want, "smartMode({luma})");
        }
    }

    #[test]
    fn test_resolve_mode_both_branches() {
        let (_g, _env) = (lock(), isolated_env());
        let home = temp_dir();
        let dark = home.join("dark.png");
        let light = home.join("light.png");
        write_solid_png(&dark, 12);
        write_solid_png(&light, 240);
        assert!(mean_luma(&solid_raster(4, 4, 0, 0, 0)) < 0.01);
        assert!(mean_luma(&solid_raster(4, 4, 255, 255, 255)) > 0.99);
        let cases = [
            ("smart + dark wallpaper -> dark", "smart", dark.to_str().unwrap(), "dark"),
            ("smart + light wallpaper -> light", "smart", light.to_str().unwrap(), "light"),
            ("explicit dark ignores a light wallpaper", "dark", light.to_str().unwrap(), "dark"),
            ("explicit light ignores a dark wallpaper", "light", dark.to_str().unwrap(), "light"),
        ];
        for (name, mode, img, want) in cases {
            assert_eq!(resolve_mode(mode, img), want, "{name}");
        }
    }

    #[test]
    fn test_resolve_mode_video_reads_the_clip() {
        let _g = lock();
        let mut env = EnvGuard::new(&["PATH", "HOME", "XDG_CONFIG_HOME"]);
        let bin = temp_dir();
        write_shim(
            &bin.join("ffmpeg"),
            r#"case "$*" in
  *white.mp4*) head -c 128 /dev/zero | tr '\0' '\377' ;;
  *black.mp4*) head -c 128 /dev/zero ;;
  *) exit 1 ;;
esac"#,
        );
        prepend_path(&mut env, &bin);
        let cases = [
            ("bright clip", "/clips/white.mp4", "light"),
            ("dark clip", "/clips/black.mp4", "dark"),
            ("unreadable clip", "/clips/broken.mp4", "dark"),
        ];
        for (name, clip, want) in cases {
            assert_eq!(resolve_mode("smart", clip), want, "{name}");
        }
        assert_eq!(resolve_mode("dark", "/clips/white.mp4"), "dark");
    }

    #[test]
    fn test_matugen_base16_color8_is_legible_foreground() {
        let mut pal = HashMap::new();
        pal.insert("surface".into(), "#13140d".into());
        pal.insert("on_surface".into(), "#e4e3d7".into());
        pal.insert("outline".into(), "#909283".into());
        pal.insert("surface_variant".into(), "#46483c".into());
        pal.insert("primary".into(), "#bdce80".into());
        pal.insert("secondary".into(), "#c4caa9".into());
        pal.insert("tertiary".into(), "#a1d0c5".into());
        pal.insert("error".into(), "#ffb4ab".into());
        let b16 = matugen_base16(&pal);
        assert_eq!(b16.get("color8").map(String::as_str), Some("#909283"));
        assert_ne!(b16.get("color8").map(String::as_str), Some("#46483c"));
        assert_eq!(b16.get("color0").map(String::as_str), Some("#13140d"));
        assert_eq!(b16.get("background").map(String::as_str), Some("#13140d"));
        assert_eq!(b16.get("color7").map(String::as_str), Some("#e4e3d7"));
        assert_eq!(b16.get("foreground").map(String::as_str), Some("#e4e3d7"));
    }

    #[test]
    fn test_template_group() {
        let cases = [
            ("gtk3", "gtk"),
            ("gtk4", "gtk"),
            ("vesktop", "discord"),
            ("equibop", "discord"),
            ("qt6ct", "qt"),
            ("kde", "qt"),
            ("hypr", "hyprland"),
            ("kitty", "kitty"),
            ("btop", "btop"),
            ("papirus", "papirus"),
            ("cava", "cava"),
        ];
        for (block, want) in cases {
            assert_eq!(template_group(block), want);
        }
    }

    #[test]
    fn test_apply_kde_colors() {
        let (_g, _env) = (lock(), isolated_env());
        write_file(
            &kdeglobals_path(),
            "[General]\nColorScheme=SomethingElse\nfont=Comic Sans,11\n\n[Icons]\nTheme=breeze-dark\n\n[KDE]\nwidgetStyle=Darkly\n\n[Colors:View]\nBackgroundNormal=#ffffff\n\n[Colors:Header][Inactive]\nBackgroundNormal=#ffffff\n",
        );
        write_file(
            &matugen_kde_colors_path(),
            "[Colors:View]\nBackgroundNormal=#101010\nBackgroundAlternate=#181818\n\n[Colors:Header][Inactive]\nBackgroundNormal=#101010\n\n[WM]\nactiveBackground=#202020\n",
        );
        apply_kde_colors();
        let out = fs::read_to_string(kdeglobals_path()).unwrap();
        for want in [
            "font=Comic Sans,11",
            "Theme=breeze-dark",
            "widgetStyle=Darkly",
            "ColorScheme=Toren",
            "BackgroundNormal=#101010",
            "BackgroundAlternate=#181818",
            "[Colors:Header][Inactive]",
            "activeBackground=#202020",
        ] {
            assert!(out.contains(want), "kdeglobals missing {want}; got:\n{out}");
        }
        assert!(!out.contains("#ffffff"), "stale colour survived:\n{out}");
        assert!(
            !out.contains("ColorScheme=SomethingElse"),
            "stale scheme survived:\n{out}"
        );
    }

    #[test]
    fn test_apply_kde_colors_without_kdeglobals() {
        let (_g, _env) = (lock(), isolated_env());
        write_file(
            &matugen_kde_colors_path(),
            "[Colors:View]\nBackgroundNormal=#101010\n",
        );
        fs::create_dir_all(kdeglobals_path().parent().unwrap()).unwrap();
        apply_kde_colors();
        let b = fs::read_to_string(kdeglobals_path()).expect("kdeglobals not created");
        assert!(b.contains("BackgroundNormal=#101010"), "colours not written; got:\n{b}");
    }

    #[test]
    fn test_apply_kde_colors_foreign_section_survives() {
        let (_g, _env) = (lock(), isolated_env());
        write_file(
            &kdeglobals_path(),
            "[General]\nfont=Comic Sans,11\n\n[SomeSection]\nkey=value\n\n[Colors:View]\nBackgroundNormal=#ffffff\n",
        );
        write_file(
            &matugen_kde_colors_path(),
            "[Colors:View]\nBackgroundNormal=#101010\n",
        );
        apply_kde_colors();
        let out = fs::read_to_string(kdeglobals_path()).unwrap();
        for want in [
            "[SomeSection]",
            "key=value",
            "font=Comic Sans,11",
            "BackgroundNormal=#101010",
        ] {
            assert!(out.contains(want), "kdeglobals missing {want}; got:\n{out}");
        }
        assert!(!out.contains("#ffffff"), "stale colour survived:\n{out}");
    }

    #[test]
    fn test_filter_matugen_config() {
        let core = "[config]\n# preamble kept always\n\n[templates.kitty]\ninput_path = \"~/a\"\noutput_path = \"~/b\"\n\n[templates.hypr]\ninput_path = \"~/c\"\noutput_path = \"~/d\"\n\n[templates.qt6ct]\ninput_path = \"~/e\"\noutput_path = \"~/f\"\npost_hook = \"recolor-folders\"\n";
        let roster = HashMap::from([
            ("kitty".to_string(), true),
            ("hyprland".to_string(), false),
            ("qt".to_string(), true),
        ]);
        let out = filter_matugen_config(core, |g| roster.get(g).copied().unwrap_or(false));
        assert!(out.contains("[config]"));
        assert!(out.contains("preamble kept always"));
        assert!(out.contains("[templates.kitty]"));
        assert!(!out.contains("[templates.hypr]"));
        assert!(out.contains("[templates.qt6ct]"));
        assert!(out.contains("post_hook = \"recolor-folders\""));

        let apps = "[config]\n[templates.gtk3]\noutput_path = \"~/g3\"\n[templates.gtk4]\noutput_path = \"~/g4\"\n[templates.vesktop]\noutput_path = \"~/v\"\n[templates.kde]\noutput_path = \"~/kde\"\n";
        let on = HashMap::from([
            ("gtk".to_string(), false),
            ("discord".to_string(), true),
            ("qt".to_string(), true),
        ]);
        let got = filter_matugen_config(apps, |g| on.get(g).copied().unwrap_or(false));
        assert!(!got.contains("[templates.gtk3]"));
        assert!(!got.contains("[templates.gtk4]"));
        assert!(got.contains("[templates.vesktop]"));
        assert!(got.contains("[templates.kde]"));
    }

    #[test]
    fn test_matugen_reload() {
        let (_g, _env) = (lock(), isolated_env());
        let _rg = RunnerGuard;
        write_file(
            &util::toren_config_dir().join("theme.json"),
            r#"{"gtkTheme":"adw","gnomeAccent":true}"#,
        );
        write_file(&matugen_colors_path(), r##"{"primary":"#ffb59b"}"##);
        let (_guard, got) = record_runner();
        matugen_reload("dark");
        {
            let calls = got.lock().unwrap();
            assert!(has_call(
                &calls,
                &[
                    "gsettings",
                    "set",
                    "org.gnome.desktop.interface",
                    "color-scheme",
                    "prefer-dark"
                ]
            ));
            assert!(has_call(
                &calls,
                &[
                    "gsettings",
                    "set",
                    "org.gnome.desktop.interface",
                    "accent-color",
                    "orange"
                ]
            ));
            assert!(has_call(
                &calls,
                &[
                    "gsettings",
                    "set",
                    "org.gnome.desktop.interface",
                    "gtk-theme",
                    "Adwaita"
                ]
            ));
            assert!(has_call(
                &calls,
                &[
                    "gsettings",
                    "set",
                    "org.gnome.desktop.interface",
                    "gtk-theme",
                    "adw-gtk3-dark"
                ]
            ));
            assert!(!has_call(
                &calls,
                &[
                    "gsettings",
                    "set",
                    "org.gnome.desktop.interface",
                    "gtk-theme",
                    ""
                ]
            ));
            assert!(has_call(&calls, &["pkill", "-USR1", "-x", "kitty"]));
        }
        got.lock().unwrap().clear();
        matugen_reload("light");
        let calls = got.lock().unwrap();
        assert!(has_call(
            &calls,
            &[
                "gsettings",
                "set",
                "org.gnome.desktop.interface",
                "color-scheme",
                "prefer-light"
            ]
        ));
        assert!(has_call(
            &calls,
            &[
                "gsettings",
                "set",
                "org.gnome.desktop.interface",
                "gtk-theme",
                "adw-gtk3"
            ]
        ));
    }

    #[test]
    fn test_matugen_reload_system_no_gtk_theme() {
        let (_g, _env) = (lock(), isolated_env());
        write_file(
            &util::toren_config_dir().join("theme.json"),
            r#"{"gtkTheme":"system","gnomeAccent":false}"#,
        );
        write_file(&matugen_colors_path(), r##"{"primary":"#3584e4"}"##);
        let (_guard, got) = record_runner();
        matugen_reload("light");
        let calls = got.lock().unwrap();
        for c in calls.iter() {
            if c.len() >= 5 && c[0] == "gsettings" && c[4] == "gtk-theme" {
                panic!("system: wrote gtk-theme {c:?}");
            }
            if c.len() >= 5 && c[0] == "gsettings" && c[4] == "accent-color" {
                panic!("accent off: wrote accent-color {c:?}");
            }
        }
        assert!(has_call(
            &calls,
            &[
                "gsettings",
                "set",
                "org.gnome.desktop.interface",
                "color-scheme",
                "prefer-light"
            ]
        ));
        assert!(has_call(&calls, &["pkill", "-USR1", "-x", "kitty"]));
    }

    #[test]
    fn test_resolve_gtk_theme() {
        let (_g, _env) = (lock(), isolated_env());
        let toren = util::toren_config_dir();
        fs::create_dir_all(&toren).unwrap();
        let path = toren.join("theme.json");
        let cases = [
            (Some(r#"{"gtkTheme":"adw"}"#), "adw-gtk3-dark", "adw-gtk3"),
            (Some(r#"{"gtkTheme":"adwaita"}"#), "Adwaita-dark", "Adwaita"),
            (Some(r#"{"gtkTheme":"system"}"#), "", ""),
            (Some(r#"{"gtkTheme":"nonsense"}"#), "adw-gtk3-dark", "adw-gtk3"),
            (Some("{}"), "adw-gtk3-dark", "adw-gtk3"),
            (None, "adw-gtk3-dark", "adw-gtk3"),
        ];
        for (theme, dark, light) in cases {
            match theme {
                Some(body) => write_file(&path, body),
                None => {
                    let _ = fs::remove_file(&path);
                }
            }
            assert_eq!(resolve_gtk_theme("dark"), dark, "{theme:?} dark");
            assert_eq!(resolve_gtk_theme("light"), light, "{theme:?} light");
        }
    }

    #[test]
    fn test_nearest_gnome_accent() {
        let probes = [
            ("#ffb59b", "orange"),
            ("#3584e4", "blue"),
            ("#9141ac", "purple"),
            ("#8a8f98", "slate"),
        ];
        for (hex, want) in probes {
            assert_eq!(nearest_gnome_accent(hex).as_deref(), Some(want), "{hex}");
        }
        for (name, hex) in GNOME_NAMED_ACCENTS {
            assert_eq!(
                nearest_gnome_accent(hex).as_deref(),
                Some(*name),
                "accent {name}"
            );
        }
        assert!(nearest_gnome_accent("not-a-colour").is_none());
    }

    #[test]
    fn test_apply_font() {
        let (_g, _env) = (lock(), isolated_env());
        let (_guard, got) = record_runner();
        apply_font(br#"{"fontFamily":"Maple Mono NF","fontSize":13}"#);
        {
            let calls = got.lock().unwrap();
            assert!(has_call(
                &calls,
                &[
                    "gsettings",
                    "set",
                    "org.gnome.desktop.interface",
                    "font-name",
                    "Maple Mono NF 13"
                ]
            ));
            assert!(has_call(
                &calls,
                &[
                    "gsettings",
                    "set",
                    "org.gnome.desktop.interface",
                    "monospace-font-name",
                    "Maple Mono NF 13"
                ]
            ));
        }
        got.lock().unwrap().clear();
        apply_font(b"{}");
        {
            let calls = got.lock().unwrap();
            assert!(has_call(
                &calls,
                &[
                    "gsettings",
                    "set",
                    "org.gnome.desktop.interface",
                    "font-name",
                    "Space Grotesk 11"
                ]
            ));
            assert!(has_call(
                &calls,
                &[
                    "gsettings",
                    "set",
                    "org.gnome.desktop.interface",
                    "monospace-font-name",
                    "SpaceMono Nerd Font 11"
                ]
            ));
        }
        assert_eq!(
            font_sig(br#"{"fontFamily":"Fira Sans","fontSize":12}"#),
            "Fira Sans\x1f12"
        );
        assert_eq!(font_sig(b"{}"), "\x1f0");
    }

    #[test]
    fn test_matugen_follows() {
        let (_g, _env) = (lock(), isolated_env());
        let toren = util::toren_config_dir();
        fs::create_dir_all(&toren).unwrap();
        let cases = [
            ("match on + wallpaper theme -> run", true, "Wallpaper", true),
            ("match on + default theme -> run", true, "Default", true),
            ("match on + no theme key -> run", true, "", true),
            ("match off -> idle", false, "Wallpaper", false),
            ("match on + static named theme -> idle", true, "Nord Dark", false),
        ];
        for (name, follow, theme, want) in cases {
            write_file(
                &toren.join("theme.json"),
                format!(r#"{{"followWallpaper":{follow}}}"#),
            );
            write_file(
                &toren.join("shell.json"),
                format!(r#"{{"theme":{{"theme":"{theme}"}}}}"#),
            );
            assert_eq!(matugen_follows(), want, "{name}");
        }
    }

    #[test]
    fn test_matugen_apply_invokes_binary() {
        let _g = lock();
        let mut env = isolated_env();
        env.set("PATH", std::env::var("PATH").unwrap_or_default());
        let home = util::home_dir();
        let bin = temp_dir();
        let log_file = home.join("matugen.argv");
        let json_dark = home.join("dark.json");
        let json_light = home.join("light.json");
        write_file(&json_dark, fake_matugen_json("#0a0a0a", "#0b0b0b", "#0c0c0c"));
        write_file(&json_light, fake_matugen_json("#f0f0f0", "#f1f1f1", "#f2f2f2"));
        write_shim(
            &bin.join("toren"),
            &format!(
                r#"printf '%s\n' "$*" >> "{}"
mode=dark
prev=
for a in "$@"; do case "$prev" in --mode) mode="$a";; esac; prev="$a"; done
case "$2" in
  generate) if [ "$mode" = light ]; then cat "{}"; else cat "{}"; fi ;;
esac"#,
                log_file.display(),
                json_light.display(),
                json_dark.display()
            ),
        );
        desktop_shims(&bin);
        prepend_path(&mut env, &bin);
        let mg = util::toren_config_dir().join("shell").join("matugen");
        fs::create_dir_all(&mg).unwrap();
        write_file(&mg.join("config.toml"), "[config]\n");
        write_file(&mg.join("apps.toml"), "[config]\n");
        let dark_wall = home.join("dark-wall.png");
        let light_wall = home.join("light-wall.png");
        write_solid_png(&dark_wall, 12);
        write_solid_png(&light_wall, 240);
        let colors_path = matugen_colors_path();
        let combos = [
            (
                "smart + dark wallpaper resolves -m dark",
                "smart",
                "saturation",
                dark_wall.clone(),
                0.0,
                format!(
                    "theme generate --image {} --mode dark --scheme scheme-monochrome --contrast 0.00 --lightness-dark 0.00 --lightness-light 0.00 --source-color-index 0 --prefer saturation --json",
                    dark_wall.display()
                ),
                "#0a0a0a",
            ),
            (
                "smart + light wallpaper resolves -m light",
                "smart",
                "saturation",
                light_wall.clone(),
                0.0,
                format!(
                    "theme generate --image {} --mode light --scheme scheme-monochrome --contrast 0.00 --lightness-dark 0.00 --lightness-light 0.00 --source-color-index 0 --prefer saturation --json",
                    light_wall.display()
                ),
                "#f2f2f2",
            ),
            (
                "explicit light / value / +0.5",
                "light",
                "value",
                dark_wall.clone(),
                0.5,
                format!(
                    "theme generate --image {} --mode light --scheme scheme-monochrome --contrast 0.50 --lightness-dark 0.00 --lightness-light 0.00 --source-color-index 0 --prefer value --json",
                    dark_wall.display()
                ),
                "#f2f2f2",
            ),
        ];
        for (name, mode, prefer, img, contrast, want_args, want_surface) in combos {
            let _ = fs::remove_file(&log_file);
            let _ = fs::remove_file(&colors_path);
            write_file(
                &util::toren_config_dir().join("matugen.json"),
                format!(
                    r#"{{"engine":"matugen","mode":"{mode}","prefer":"{prefer}","contrast":{contrast},"themeTorenApps":true}}"#
                ),
            );
            matugen_apply(img.to_str().unwrap()).unwrap_or_else(|e| panic!("{name}: {e}"));
            let logged = fs::read_to_string(&log_file).unwrap();
            assert!(
                logged.contains(&want_args),
                "{name}: argv log missing expected image call\n want line: {want_args}\n got:\n{logged}"
            );
            let cache = util::cache_home().join("toren");
            let want_render = format!(
                "theme render --config {} --palette {}",
                cache.join("active-config.toml").display(),
                cache.join("matugen-carrier.json").display()
            );
            assert!(
                logged.contains(&want_render),
                "{name}: argv log missing the render call\n want line: {want_render}\n got:\n{logged}"
            );
            let pal: HashMap<String, String> =
                serde_json::from_slice(&fs::read(&colors_path).unwrap()).unwrap();
            for k in ["background", "foreground", "color0", "color4", "color8"] {
                assert!(pal.get(k).map(|s| !s.is_empty()).unwrap_or(false), "{name}: missing {k}");
            }
            for k in [
                "surface",
                "onSurface",
                "primary",
                "onPrimary",
                "surfaceContainerHigh",
                "outline",
                "shadow",
                "scrim",
            ] {
                assert!(pal.get(k).map(|s| !s.is_empty()).unwrap_or(false), "{name}: missing {k}");
            }
            assert_eq!(pal.get("surface").map(String::as_str), Some(want_surface), "{name}");
        }
    }

    #[test]
    fn test_matugen_colors_json_aligns_with_theme_qml() {
        let mut pal = HashMap::new();
        for (snake, _) in MATUGEN_ROLE_KEYS {
            pal.insert((*snake).to_string(), "#123456".into());
        }
        let out = matugen_colors_json(&pal);
        let want = [
            "surface",
            "surfaceVariant",
            "surfaceContainerLowest",
            "surfaceContainerLow",
            "surfaceContainer",
            "surfaceContainerHigh",
            "surfaceContainerHighest",
            "inverseSurface",
            "inverseOnSurface",
            "surfaceTint",
            "primary",
            "primaryContainer",
            "secondary",
            "secondaryContainer",
            "tertiary",
            "tertiaryContainer",
            "error",
            "errorContainer",
            "outline",
            "outlineVariant",
            "onSurface",
            "onSurfaceVariant",
            "onPrimary",
            "onPrimaryContainer",
            "onSecondary",
            "onSecondaryContainer",
            "onTertiary",
            "onTertiaryContainer",
            "onError",
            "onErrorContainer",
            "shadow",
            "scrim",
        ];
        for k in want {
            assert!(
                out.get(k).map(|s| !s.is_empty()).unwrap_or(false),
                "colors.json missing role {k}"
            );
        }
    }

    #[test]
    fn test_sync_follow_wallpaper() {
        let (_g, _env) = (lock(), isolated_env());
        let path = util::toren_config_dir().join("theme.json");
        write_file(&path, r#"{"followWallpaper":false,"themeApps":true}"#);
        let read = || -> Value { serde_json::from_slice(&fs::read(&path).unwrap()).unwrap() };
        sync_follow_wallpaper("Wallpaper");
        let got = read();
        assert_eq!(got["followWallpaper"], true);
        assert_eq!(got["themeApps"], true);
        sync_follow_wallpaper("Dracula");
        assert_eq!(read()["followWallpaper"], false);
        sync_follow_wallpaper("Default");
        assert_eq!(read()["followWallpaper"], true);
        write_file(&path, r#"{"scheme":"dark","themeApps":true}"#);
        sync_follow_wallpaper("Default");
        assert_eq!(read()["followWallpaper"], false);
    }

    #[test]
    fn test_roster_defaults_new_apps_on() {
        let toml = "[config]\n\n[templates.kitty]\ni = 1\n\n[templates.fish]\ni = 2\n\n[templates.btop]\ni = 3\n";
        let roster = HashMap::from([("kitty".to_string(), true), ("btop".to_string(), false)]);
        let got = filter_matugen_config(toml, |g| roster.get(g).copied().unwrap_or(true));
        assert!(got.contains("[templates.fish]"));
        assert!(got.contains("[templates.kitty]"));
        assert!(!got.contains("[templates.btop]"));
    }

    #[test]
    fn test_neutralize_hex() {
        let gray_val = |hex: &str| -> i32 {
            let out = neutralize_hex(hex);
            let h = out.strip_prefix('#').unwrap();
            let r = i32::from_str_radix(&h[0..2], 16).unwrap();
            let g = i32::from_str_radix(&h[2..4], 16).unwrap();
            let b = i32::from_str_radix(&h[4..6], 16).unwrap();
            assert_eq!(r, g);
            assert_eq!(g, b);
            r
        };
        assert_eq!(gray_val("#000000"), 0);
        assert_eq!(gray_val("#ffffff"), 255);
        let dark = gray_val("#005ac1");
        let light = gray_val("#adc6ff");
        assert!(dark < light, "ordering: {dark} not < {light}");
        assert_eq!(neutralize_hex("nope"), "nope");
    }

    #[test]
    fn test_mean_chroma_separates_gray_from_colour() {
        let gray = mean_chroma(&solid_raster(16, 16, 128, 128, 128));
        assert!(gray < ACHROMATIC_CHROMA, "meanChroma(gray) = {gray}");
        let red = mean_chroma(&solid_raster(16, 16, 200, 40, 40));
        assert!(red > ACHROMATIC_CHROMA, "meanChroma(red) = {red}");
    }

    #[test]
    fn test_matugen_apply_neutralizes_achromatic_wallpaper() {
        let _g = lock();
        let mut env = isolated_env();
        env.set("PATH", std::env::var("PATH").unwrap_or_default());
        let home = util::home_dir();
        let bin = temp_dir();
        let blue = home.join("blue.json");
        write_file(&blue, blue_matugen_json());
        write_shim(
            &bin.join("toren"),
            &format!(
                r#"case "$2" in generate) cat "{}";; esac"#,
                blue.display()
            ),
        );
        desktop_shims(&bin);
        prepend_path(&mut env, &bin);
        let mg = util::toren_config_dir().join("shell").join("matugen");
        fs::create_dir_all(&mg).unwrap();
        write_file(&mg.join("config.toml"), "[config]\n");
        write_file(&mg.join("apps.toml"), "[config]\n");
        write_file(
            &util::toren_config_dir().join("matugen.json"),
            r#"{"mode":"dark","prefer":"saturation","themeTorenApps":true}"#,
        );
        let gray = home.join("gray.png");
        write_solid_png(&gray, 30);
        let colour = home.join("colour.png");
        write_solid_colour_png(&colour, 200, 40, 40);
        let is_gray = |hex: &str| {
            let Some(h) = hex.strip_prefix('#') else {
                return false;
            };
            h.len() == 6 && h[0..2] == h[2..4] && h[2..4] == h[4..6]
        };
        matugen_apply(gray.to_str().unwrap()).unwrap();
        let pal: HashMap<String, String> =
            serde_json::from_slice(&fs::read(matugen_colors_path()).unwrap()).unwrap();
        assert!(is_gray(pal.get("primary").unwrap()), "achromatic primary {}", pal["primary"]);
        let tones: HashMap<String, HashMap<String, String>> =
            serde_json::from_slice(&fs::read(matugen_tones_path()).unwrap()).unwrap();
        assert!(is_gray(&tones["primary"]["80"]));
        matugen_apply(colour.to_str().unwrap()).unwrap();
        let pal: HashMap<String, String> =
            serde_json::from_slice(&fs::read(matugen_colors_path()).unwrap()).unwrap();
        assert!(!is_gray(pal.get("primary").unwrap()), "chromatic primary kept gray");
    }

    #[test]
    fn test_palette_border_colors() {
        let (_g, _env) = (lock(), isolated_env());
        assert!(palette_border_colors().is_none());
        write_file(
            &matugen_colors_path(),
            r##"{"color4":"#12ab34","background":"#010203"}"##,
        );
        let (active, inactive) = palette_border_colors().unwrap();
        assert_eq!(active, "#12ab34");
        assert_eq!(inactive, "#010203");
    }

    #[test]
    fn test_resolve_mode_sun_follows_the_window() {
        let (_g, _env) = (lock(), isolated_env());
        let _rg = RunnerGuard;
        let home = temp_dir();
        let dark = home.join("dark.png");
        write_solid_png(&dark, 12);
        let now = SystemTime::now();
        observe_sun_window(
            now - Duration::from_secs(3600),
            now + Duration::from_secs(3600),
        );
        assert_eq!(resolve_mode("sun", dark.to_str().unwrap()), "light");
        let light = home.join("light.png");
        write_solid_png(&light, 240);
        observe_sun_window(
            now + Duration::from_secs(3600),
            now + Duration::from_secs(3 * 3600),
        );
        assert_eq!(resolve_mode("sun", light.to_str().unwrap()), "dark");
        reset_sun_window();
        assert_eq!(resolve_mode("sun", dark.to_str().unwrap()), "dark");
    }

    #[test]
    fn test_matugen_template_dir() {
        let _g = lock();
        let mut env = isolated_env();
        let packaged = temp_dir().join("packaged");
        env.set("ASURA_SHELL_DIR", &packaged);
        assert_eq!(
            matugen_template_dir(),
            packaged.join("matugen")
        );
        let materialised = util::toren_config_dir().join("shell").join("matugen");
        fs::create_dir_all(&materialised).unwrap();
        write_file(&materialised.join("config.toml"), "[config]\n");
        assert_eq!(matugen_template_dir(), materialised);
    }

    #[test]
    fn test_theme_round_trip_with_real_cli() {
        let Ok(bin) = std::env::var("ASURA_BIN") else {
            return;
        };
        if bin.is_empty() {
            return;
        }
        let _g = lock();
        let mut env = isolated_env();
        env.set("PATH", std::env::var("PATH").unwrap_or_default());
        env.set("XDG_RUNTIME_DIR", temp_dir());
        let bins = temp_dir();
        std::os::unix::fs::symlink(&bin, bins.join("toren")).unwrap();
        write_shim(&bins.join("gsettings"), ":");
        write_shim(&bins.join("pkill"), ":");
        write_shim(&bins.join("quickshell"), "exit 0");
        prepend_path(&mut env, &bins);
        let dest = util::toren_config_dir().join("shell").join("matugen");
        let src = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../shell/matugen");
        copy_dir(&src, &dest);
        let img = util::home_dir().join("wall.png");
        let mut rgb = Vec::new();
        for y in 0..64u32 {
            for x in 0..64u32 {
                rgb.extend_from_slice(&[(x * 4) as u8, (y * 4) as u8, ((x + y) * 2) as u8]);
            }
        }
        write_png(&img, 64, 64, &rgb);
        matugen_apply(img.to_str().unwrap()).unwrap();
        let pal: HashMap<String, String> =
            serde_json::from_slice(&fs::read(matugen_colors_path()).unwrap()).unwrap();
        for (_, camel) in MATUGEN_ROLE_KEYS {
            let v = pal.get(*camel).cloned().unwrap_or_default();
            assert!(
                v.len() == 7 && v.starts_with('#') && v[1..].chars().all(|c| c.is_ascii_hexdigit()),
                "role {camel} = {v}"
            );
        }
        for k in ["background", "foreground", "color0", "color15"] {
            assert!(pal.get(k).map(|s| !s.is_empty()).unwrap_or(false), "missing {k}");
        }
        assert!(matugen_tones_path().is_file());
    }

    fn copy_dir(src: &Path, dest: &Path) {
        fs::create_dir_all(dest).unwrap();
        for entry in fs::read_dir(src).unwrap() {
            let entry = entry.unwrap();
            let to = dest.join(entry.file_name());
            if entry.file_type().unwrap().is_dir() {
                copy_dir(&entry.path(), &to);
            } else {
                fs::copy(entry.path(), to).unwrap();
            }
        }
    }
}
