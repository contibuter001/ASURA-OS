use serde::Deserialize;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::error::WmResult;

static TMP_SEQ: AtomicU64 = AtomicU64::new(0);

pub fn config_home() -> PathBuf {
    match std::env::var("XDG_CONFIG_HOME") {
        Ok(base) if !base.is_empty() => PathBuf::from(base),
        _ => PathBuf::from(std::env::var("HOME").unwrap_or_default()).join(".config"),
    }
}

pub fn toren_config_dir() -> PathBuf {
    config_home().join("toren")
}

/// Neutral settings store the Hub writes and this package reads.
pub fn desktop_store_path() -> PathBuf {
    toren_config_dir().join("desktop.json")
}

/// Where the generated hyprlang lives: beside the hyprland.conf the session loads.
pub fn hypr_config_dir() -> PathBuf {
    toren_config_dir().join("hyprland")
}

pub fn user_edits_hypr_dir() -> PathBuf {
    toren_config_dir().join("user_edits").join("hyprland")
}

pub fn shell_store_path() -> PathBuf {
    toren_config_dir().join("shell.json")
}

/// Path to user session environment variables.
pub fn session_env_path() -> PathBuf {
    toren_config_dir().join("session").join("toren-session.env")
}

pub fn file_exists(p: impl AsRef<Path>) -> bool {
    fs::metadata(p).is_ok()
}

pub fn atomic_write(path: impl AsRef<Path>, b: &[u8], mode: u32) -> WmResult<()> {
    let path = path.as_ref();
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let dir = path.parent().unwrap_or_else(|| Path::new("."));
    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = dir.join(format!(".tmp-{}-{}", std::process::id(), seq));
    let write = (|| -> WmResult<()> {
        let mut f = OpenOptions::new().write(true).create_new(true).open(&tmp)?;
        f.write_all(b)?;
        f.set_permissions(fs::Permissions::from_mode(mode))?;
        f.sync_all()?;
        drop(f);
        fs::rename(&tmp, path)?;
        Ok(())
    })();
    if write.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    write
}

/// Authors a generated file in the user_edits overlay and reflects the same bytes
/// into the live hyprland directory.
pub fn write_overlay(name: &str, body: &[u8]) -> WmResult<()> {
    atomic_write(user_edits_hypr_dir().join(name), body, 0o644)?;
    atomic_write(hypr_config_dir().join(name), body, 0o644)
}

/// Reports whether shell.json names a fixed catalogue palette rather than the
/// dynamic Default/Wallpaper variants.
pub fn static_theme_active() -> bool {
    let Ok(b) = fs::read(shell_store_path()) else {
        return false;
    };
    #[derive(Deserialize)]
    struct Shell {
        #[serde(default)]
        theme: Theme,
    }
    #[derive(Default, Deserialize)]
    struct Theme {
        #[serde(default)]
        theme: String,
    }
    let Ok(s) = serde_json::from_slice::<Shell>(&b) else {
        return false;
    };
    !matches!(s.theme.theme.as_str(), "" | "Default" | "Wallpaper")
}

pub fn parse_float(s: &str, fallback: f64) -> f64 {
    s.trim().parse::<f64>().unwrap_or(fallback)
}

/// "1500x850" (or "1500 850" / "1500,850") -> two ints.
pub fn parse_wxh(s: &str) -> (i32, i32) {
    let s = s.replace(['x', 'X', ','], " ");
    let mut parts = s.split_whitespace();
    let a = parts.next().and_then(|p| p.parse().ok()).unwrap_or(0);
    let b = parts.next().and_then(|p| p.parse().ok()).unwrap_or(0);
    (a, b)
}

pub fn theme_state_path() -> PathBuf {
    toren_config_dir().join("theme.json")
}

pub fn getenv(k: &str) -> String {
    std::env::var(k).unwrap_or_default()
}
