//! Wallpaper-adjacent shell helpers: hub binary lookup, live-frame still cache,
//! GTK blanking and app-theming toggle. Ported from Go theming.go (the daemon
//! paint/LED workers are Phase 2B).

use crate::paths::state_dir;
use crate::support::{config_home, run_command_output};
use serde::Deserialize;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

const LIVE_FRAME_KEEP: usize = 24;

/// Locate `toren-hubd` the way exec.LookPath plus fixed fallbacks did.
pub fn find_hub_bin() -> String {
    let exe = "toren-hubd";
    if let Some(path) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path) {
            let dir = if dir.as_os_str().is_empty() {
                PathBuf::from(".")
            } else {
                dir
            };
            let cand = dir.join(exe);
            if is_executable_file(&cand) {
                return cand.to_string_lossy().into_owned();
            }
        }
    }
    let home = std::env::var("HOME").unwrap_or_default();
    let candidates = [
        PathBuf::from(&home).join(".local").join("bin").join(exe),
        PathBuf::from("/usr/local/bin").join(exe),
        PathBuf::from("/usr/bin").join(exe),
    ];
    for cand in candidates {
        if fs::metadata(&cand).is_ok() {
            return cand.to_string_lossy().into_owned();
        }
    }
    exe.to_string()
}

fn is_executable_file(p: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    fs::metadata(p)
        .map(|m| m.is_file() && (m.permissions().mode() & 0o111) != 0)
        .unwrap_or(false)
}

/// A regular file exists at `p`.
pub fn is_file<P: AsRef<Path>>(p: P) -> bool {
    fs::metadata(p.as_ref())
        .map(|m| !m.is_dir())
        .unwrap_or(false)
}

/// Whether `p` has a supported video extension (case-insensitive).
pub fn is_video<P: AsRef<Path>>(p: P) -> bool {
    let Some(name) = p.as_ref().file_name().and_then(|s| s.to_str()) else {
        return false;
    };
    let ext = match name.rfind('.') {
        Some(i) => name[i..].to_ascii_lowercase(),
        None => return false,
    };
    matches!(ext.as_str(), ".mp4" | ".webm" | ".mkv" | ".mov")
}

/// The per-wallpaper tune file (`toren-walls.json`).
pub fn walls_tune() -> PathBuf {
    state_dir().join("toren-walls.json")
}

/// Seconds into the video that matugen samples, from the per-video sticky
/// tune; `"1"` by default.
pub fn frame_offset(video: &str) -> String {
    let Ok(b) = fs::read(walls_tune()) else {
        return "1".into();
    };
    #[derive(Default, Deserialize)]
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

fn live_frame_stem(video: &str) -> String {
    let base = Path::new(video)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("");
    match base.rfind('.') {
        Some(i) => base[..i].to_string(),
        None => base.to_string(),
    }
}

/// One still from a video, cached per clip, mtime and offset.
pub fn live_frame(video: &str) -> String {
    let Ok(st) = fs::metadata(video) else {
        return String::new();
    };
    let off = frame_offset(video);
    let dir = state_dir().join("toren-live-frames");
    let mtime = st
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let name = live_frame_stem(video);
    let out = dir.join(format!("{name}-{mtime}-{off}.png"));
    if is_file(&out) {
        return out.to_string_lossy().into_owned();
    }
    if fs::create_dir_all(&dir).is_err() {
        return String::new();
    }
    let out_str = out.to_string_lossy().into_owned();
    let tmp = format!(
        "{out_str}.tmp.{}-{}.png",
        std::process::id(),
        now_nanos()
    );
    let args = [
        "-y",
        "-ss",
        off.as_str(),
        "-i",
        video,
        "-frames:v",
        "1",
        "-update",
        "1",
        tmp.as_str(),
    ];
    let ran = run_command_output("ffmpeg", &args);
    if ran.is_err() || !is_file(&tmp) {
        let _ = fs::remove_file(&tmp);
        return String::new();
    }
    if fs::rename(&tmp, &out).is_err() {
        let _ = fs::remove_file(&tmp);
        return String::new();
    }
    prune_live_frames(&dir);
    out.to_string_lossy().into_owned()
}

/// Bound the still cache to 24 newest files and remove the legacy shared still.
pub fn prune_live_frames<P: AsRef<Path>>(dir: P) {
    let dir = dir.as_ref();
    let _ = fs::remove_file(state_dir().join("toren-live-frame.png"));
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

/// Whether the palette should reach GTK / GUI apps. A missing or malformed
/// theme.json reads as on.
pub fn theme_apps_enabled() -> bool {
    let path = config_home().join("toren").join("theme.json");
    let Ok(b) = fs::read(path) else {
        return true;
    };
    #[derive(Deserialize)]
    struct ThemeApps {
        #[serde(default, rename = "themeApps")]
        theme_apps: Option<bool>,
    }
    match serde_json::from_slice::<ThemeApps>(&b) {
        Ok(s) => s.theme_apps.unwrap_or(true),
        Err(_) => true,
    }
}

/// Drop the Toren palette from generated GTK stylesheets so apps use stock
/// colours when app theming is off.
pub fn blank_gtk(cfg_base: &Path) {
    const OFF: &str = "@import url(\"toren-corners.css\");\n/* Toren: app theming is off; apps use their own colours. */\n";
    for rel in ["gtk-3.0/gtk.css", "gtk-4.0/gtk.css"] {
        let p = cfg_base.join(rel);
        if let Some(parent) = p.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let _ = fs::write(p, OFF);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{temp_dir, test_lock};
    use std::ffi::OsString;
    use std::os::unix::fs::PermissionsExt;

    struct EnvGuard {
        saved: Vec<(&'static str, Option<OsString>)>,
    }

    impl EnvGuard {
        fn new() -> Self {
            Self { saved: Vec::new() }
        }
        fn set(&mut self, key: &'static str, val: impl AsRef<std::ffi::OsStr>) {
            if !self.saved.iter().any(|(k, _)| *k == key) {
                self.saved.push((key, std::env::var_os(key)));
            }
            std::env::set_var(key, val);
        }
    }

    impl Drop for EnvGuard {
        fn drop(&mut self) {
            for (key, val) in self.saved.drain(..) {
                match val {
                    Some(v) => std::env::set_var(key, v),
                    None => std::env::remove_var(key),
                }
            }
        }
    }

    #[test]
    fn is_video_cases() {
        let cases = [
            ("/x/a.mp4", true),
            ("/x/a.MP4", true),
            ("/x/a.webm", true),
            ("/x/a.mkv", true),
            ("/x/a.mov", true),
            ("/x/a.jpg", false),
            ("/x/a.png", false),
            ("/x/a.gif", false),
            ("/x/plain", false),
        ];
        for (p, want) in cases {
            assert_eq!(is_video(p), want, "is_video({p:?})");
        }
    }

    #[test]
    fn frame_offset_tune() {
        let _g = test_lock();
        let mut env = EnvGuard::new();
        let dir = temp_dir();
        env.set("XDG_STATE_HOME", &dir);
        let tune = dir.join("toren-walls.json");
        let video = "/home/x/Pictures/livewalls/clip.mp4";

        assert_eq!(frame_offset(video), "1");
        fs::write(
            &tune,
            format!("{{\"image\":\"{video}\",\"frame\":3.5}}"),
        )
        .unwrap();
        assert_eq!(frame_offset(video), "3.50");
        assert_eq!(frame_offset("/home/x/other.mp4"), "1");
        fs::write(
            &tune,
            format!("{{\"image\":\"{video}\",\"frame\":0}}"),
        )
        .unwrap();
        assert_eq!(frame_offset(video), "1");
    }

    #[test]
    fn live_frame_per_clip() {
        let _g = test_lock();
        let mut env = EnvGuard::new();
        let state = temp_dir();
        env.set("XDG_STATE_HOME", &state);
        let bin = temp_dir();
        let runs = state.join("ffmpeg.runs");
        let body = format!(
            "#!/bin/sh\nprintf x >> \"{}\"\nfor a in \"$@\"; do o=\"$a\"; done\n: > \"$o\"\n",
            runs.display()
        );
        let ffmpeg = bin.join("ffmpeg");
        fs::write(&ffmpeg, body).unwrap();
        fs::set_permissions(&ffmpeg, fs::Permissions::from_mode(0o755)).unwrap();
        let old_path = std::env::var("PATH").unwrap_or_default();
        let new_path = format!("{}:{}", bin.display(), old_path);
        env.set("PATH", &new_path);

        let clips = temp_dir();
        let one = clips.join("one.mp4");
        let two = clips.join("two.mp4");
        for c in [&one, &two] {
            fs::write(c, b"x").unwrap();
        }
        let one_s = one.to_string_lossy().into_owned();
        let two_s = two.to_string_lossy().into_owned();

        let first = live_frame(&one_s);
        assert!(
            !first.is_empty() && first.contains("toren-live-frames"),
            "still for one.mp4 = {first:?}"
        );
        assert_eq!(live_frame(&one_s), first);
        assert_eq!(
            fs::read(&runs).map(|b| b.len()).unwrap_or(0),
            1,
            "ffmpeg ran once for one clip"
        );
        let other = live_frame(&two_s);
        assert_ne!(other, first, "two.mp4 reused one.mp4's still");
        assert!(!other.is_empty());

        let tune = state.join("toren-walls.json");
        fs::write(
            &tune,
            format!("{{\"image\":\"{one_s}\",\"frame\":4}}"),
        )
        .unwrap();
        let moved = live_frame(&one_s);
        assert_ne!(moved, first, "offset 4 reused the offset 1 still");
        assert!(!moved.is_empty());
    }

    #[test]
    fn prune_live_frames_keeps_newest_and_removes_legacy() {
        let _g = test_lock();
        let mut env = EnvGuard::new();
        let state = temp_dir();
        env.set("XDG_STATE_HOME", &state);
        let dir = state.join("toren-live-frames");
        fs::create_dir_all(&dir).unwrap();
        let legacy = state.join("toren-live-frame.png");
        fs::write(&legacy, b"x").unwrap();
        // Create 30 stills with strictly increasing mtimes.
        for i in 0..30 {
            let p = dir.join(format!("still-{i}.png"));
            fs::write(&p, b"x").unwrap();
            let t = UNIX_EPOCH + std::time::Duration::from_secs(1000 + i);
            let times = fs::FileTimes::new().set_modified(t);
            fs::OpenOptions::new()
                .write(true)
                .open(&p)
                .unwrap()
                .set_times(times)
                .unwrap();
        }
        prune_live_frames(&dir);
        assert!(!legacy.exists(), "legacy shared still removed");
        let remaining = fs::read_dir(&dir).unwrap().count();
        assert_eq!(remaining, LIVE_FRAME_KEEP);
        assert!(!dir.join("still-0.png").exists());
        assert!(dir.join("still-29.png").exists());
    }

    #[test]
    fn theme_apps_toggle_reads_config() {
        let _g = test_lock();
        let mut env = EnvGuard::new();
        let cfg = temp_dir();
        env.set("XDG_CONFIG_HOME", &cfg);
        let path = cfg.join("toren").join("theme.json");
        assert!(theme_apps_enabled(), "missing config defaults on");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, b"not json").unwrap();
        assert!(theme_apps_enabled(), "malformed config defaults on");
        fs::write(&path, b"{}").unwrap();
        assert!(theme_apps_enabled(), "missing key defaults on");
        fs::write(&path, b"{\"themeApps\":null}").unwrap();
        assert!(theme_apps_enabled(), "null key defaults on");
        fs::write(&path, b"{\"themeApps\":false}").unwrap();
        assert!(!theme_apps_enabled());
        fs::write(&path, b"{\"themeApps\":true}").unwrap();
        assert!(theme_apps_enabled());
    }

    #[test]
    fn blank_gtk_writes_both_stylesheets() {
        let base = temp_dir();
        blank_gtk(&base);
        let off = "@import url(\"toren-corners.css\");\n/* Toren: app theming is off; apps use their own colours. */\n";
        assert_eq!(
            fs::read_to_string(base.join("gtk-3.0/gtk.css")).unwrap(),
            off
        );
        assert_eq!(
            fs::read_to_string(base.join("gtk-4.0/gtk.css")).unwrap(),
            off
        );
    }

    #[test]
    fn find_hub_bin_uses_path_shim() {
        let _g = test_lock();
        let mut env = EnvGuard::new();
        let bin = temp_dir();
        let home = temp_dir();
        env.set("HOME", &home);
        let shim = bin.join("toren-hubd");
        fs::write(&shim, b"#!/bin/sh\n").unwrap();
        fs::set_permissions(&shim, fs::Permissions::from_mode(0o755)).unwrap();
        env.set("PATH", &bin);
        assert_eq!(find_hub_bin(), shim.to_string_lossy());
    }
}
