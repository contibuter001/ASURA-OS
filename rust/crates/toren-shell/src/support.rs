//! Small shared helpers ported from the daemon's Go support functions.

use crate::themes_gen::theme_palettes;
use crate::timeutil::now_unix;
use serde::Serialize;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

/// `$XDG_CONFIG_HOME` (fallback `$HOME/.config`), matching matugenConfigHome.
pub fn config_home() -> PathBuf {
    if let Ok(d) = std::env::var("XDG_CONFIG_HOME") {
        if !d.is_empty() {
            return PathBuf::from(d);
        }
    }
    PathBuf::from(std::env::var("HOME").unwrap_or_default()).join(".config")
}

/// `$XDG_CACHE_HOME` (fallback `$HOME/.cache`).
pub fn matugen_cache_home() -> PathBuf {
    if let Ok(d) = std::env::var("XDG_CACHE_HOME") {
        if !d.is_empty() {
            return PathBuf::from(d);
        }
    }
    PathBuf::from(std::env::var("HOME").unwrap_or_default()).join(".cache")
}

/// `$XDG_DATA_HOME` (fallback `$HOME/.local/share`).
pub fn matugen_data_home() -> PathBuf {
    if let Ok(d) = std::env::var("XDG_DATA_HOME") {
        if !d.is_empty() {
            return PathBuf::from(d);
        }
    }
    PathBuf::from(std::env::var("HOME").unwrap_or_default()).join(".local/share")
}

/// Write JSON atomically (indented + trailing newline), matching writeJSONFile.
pub fn write_json_file<T: Serialize>(path: &Path, v: &T) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let mut b = serde_json::to_vec_pretty(v).map_err(|e| e.to_string())?;
    b.push(b'\n');
    let tmp = PathBuf::from(format!("{}.tmp", path.display()));
    fs::write(&tmp, b).map_err(|e| e.to_string())?;
    fs::rename(&tmp, path).map_err(|e| e.to_string())
}

/// Run a command and capture stdout; error carries the exit status description.
pub fn run_command_output(name: &str, args: &[&str]) -> Result<Vec<u8>, String> {
    let out = Command::new(name)
        .args(args)
        .output()
        .map_err(|e| e.to_string())?;
    if !out.status.success() {
        let msg = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(if msg.is_empty() {
            format!("{name} exited with {}", out.status)
        } else {
            msg
        });
    }
    Ok(out.stdout)
}

/// A `#rrggbb` colour's mean perceptual luma in 0..1.
pub fn hex_luma(hex: &str) -> Option<f64> {
    let h = hex.strip_prefix('#').unwrap_or(hex);
    if h.len() != 6 {
        return None;
    }
    let v = u32::from_str_radix(h, 16).ok()?;
    let r = f64::from((v >> 16) & 0xff);
    let g = f64::from((v >> 8) & 0xff);
    let b = f64::from(v & 0xff);
    Some((0.299 * r + 0.587 * g + 0.114 * b) / 255.0)
}

/// Split `#rrggbb` into channels.
pub fn parse_hex_rgb(hex: &str) -> Option<(i32, i32, i32)> {
    let h = hex.strip_prefix('#').unwrap_or(hex);
    if h.len() != 6 {
        return None;
    }
    let r = i32::from_str_radix(&h[0..2], 16).ok()?;
    let g = i32::from_str_radix(&h[2..4], 16).ok()?;
    let b = i32::from_str_radix(&h[4..6], 16).ok()?;
    Some((r, g, b))
}

/// Linearly blend two hex colours by t in [0,1].
pub fn mix_hex(a: &str, b: &str, t: f64) -> String {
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

/// Parse the tonal palettes out of matugen's `--json` document.
pub fn parse_matugen_tones(out: &[u8]) -> Option<HashMap<String, HashMap<String, String>>> {
    let doc: serde_json::Value = serde_json::from_slice(out).ok()?;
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
            let rn = if name == "neutral_variant" {
                "neutralVariant".to_string()
            } else {
                name.clone()
            };
            ramps.insert(rn, ramp);
        }
    }
    if ramps.is_empty() {
        None
    } else {
        Some(ramps)
    }
}

pub fn static_name(name: &str) -> bool {
    !matches!(name, "" | "Default" | "Wallpaper")
}

pub fn static_theme_name() -> String {
    let path = crate::paths::toren_config_dir().join("shell.json");
    let Ok(b) = fs::read(&path) else {
        return String::new();
    };
    let Ok(v) = serde_json::from_slice::<serde_json::Value>(&b) else {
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

/// Keep theme.json's `followWallpaper` shadow in step with theme.theme.
pub fn sync_follow_wallpaper(theme_name: &str) {
    let path = crate::paths::toren_config_dir().join("theme.json");
    let mut doc: serde_json::Map<String, serde_json::Value> = fs::read(&path)
        .ok()
        .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
        .and_then(|v| v.as_object().cloned())
        .unwrap_or_default();
    let scheme = doc.get("scheme").and_then(|v| v.as_str()).unwrap_or("");
    let locked = scheme == "light" || scheme == "dark";
    let follow = !static_name(theme_name) && !locked;
    if doc.get("followWallpaper").and_then(|v| v.as_bool()) == Some(follow) {
        return;
    }
    doc.insert("followWallpaper".into(), serde_json::Value::Bool(follow));
    let _ = write_json_file(&path, &serde_json::Value::Object(doc));
}

/// Current unix nanoseconds helper for cache filenames.
pub fn now_nanos() -> u128 {
    let _ = now_unix();
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0)
}

/// Return whether a palette name is one of the static built-ins.
pub fn builtin_palette(name: &str) -> bool {
    theme_palettes().contains_key(name)
}
