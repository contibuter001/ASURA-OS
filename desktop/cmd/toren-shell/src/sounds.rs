use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::Mutex;
use std::thread;
use std::time::Duration;

pub const SOUND_SHUTTER: &str = "shutter";
pub const SOUND_VOLUME_CHANGE: &str = "volume-change";
pub const SOUND_BATTERY_LOW: &str = "battery-low";
pub const SOUND_POWER_PLUG: &str = "power-plug";
pub const SOUND_POWER_UNPLUG: &str = "power-unplug";

pub fn known_sound(name: &str) -> bool {
    matches!(
        name,
        SOUND_SHUTTER | SOUND_VOLUME_CHANGE | SOUND_BATTERY_LOW | SOUND_POWER_PLUG | SOUND_POWER_UNPLUG
    )
}

fn sound_ready() -> &'static Mutex<HashMap<String, String>> {
    static M: std::sync::OnceLock<Mutex<HashMap<String, String>>> = std::sync::OnceLock::new();
    M.get_or_init(|| Mutex::new(HashMap::new()))
}

fn sound_names(name: &str) -> &'static [&'static str] {
    match name {
        SOUND_SHUTTER => &["camera-shutter", "screen-capture"],
        SOUND_VOLUME_CHANGE => &["audio-volume-change"],
        SOUND_BATTERY_LOW => &["battery-low", "dialog-warning"],
        SOUND_POWER_PLUG => &["power-plug"],
        SOUND_POWER_UNPLUG => &["power-unplug"],
        _ => &[],
    }
}

pub fn sound_file(name: &str) -> Option<String> {
    let mut cache = sound_ready().lock().unwrap();
    if let Some(p) = cache.get(name) {
        return Some(p.clone());
    }
    let dirs = std::env::var("XDG_DATA_DIRS").unwrap_or_else(|_| "/usr/local/share:/usr/share".into());
    for theme in ["Yaru", "freedesktop"] {
        for n in sound_names(name) {
            for dir in dirs.split(':') {
                for ext in [".oga", ".ogg", ".wav"] {
                    let p = PathBuf::from(dir)
                        .join("sounds")
                        .join(theme)
                        .join("stereo")
                        .join(format!("{n}{ext}"));
                    if p.exists() {
                        let s = p.to_string_lossy().into_owned();
                        cache.insert(name.to_string(), s.clone());
                        return Some(s);
                    }
                }
            }
        }
    }
    None
}

pub fn sound_player_argv(file: &str) -> Option<Vec<String>> {
    if let Some(p) = look_path("pw-play") {
        return Some(vec![p, file.to_string()]);
    }
    if let Some(p) = look_path("paplay") {
        return Some(vec![p, file.to_string()]);
    }
    None
}

pub fn look_path(name: &str) -> Option<String> {
    let path = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path) {
        let p = dir.join(name);
        if p.is_file() {
            return Some(p.to_string_lossy().into_owned());
        }
    }
    None
}

pub fn play_sound(name: &str) {
    let name = name.to_string();
    thread::spawn(move || {
        if name == SOUND_VOLUME_CHANGE {
            thread::sleep(Duration::from_millis(50));
        }
        let Some(file) = sound_file(&name) else {
            return;
        };
        let Some(argv) = sound_player_argv(&file) else {
            return;
        };
        let _ = Command::new(&argv[0]).args(&argv[1..]).status();
    });
}

pub fn read_trim(path: &std::path::Path) -> String {
    fs::read_to_string(path)
        .map(|s| s.trim().to_string())
        .unwrap_or_default()
}
