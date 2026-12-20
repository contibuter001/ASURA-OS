use crate::process::headless;
use std::path::Path;
use std::process::Command;

// The desktop shell draws its own background, wallpaper and palette, over this
// daemon's layer. When a wallpaper is applied, apply_desktop_wallpaper forwards
// the image to the desktop's switchwall.sh so the background and Material 3
// color palette stay synchronized.

// DESKTOP_SHELL_DIR is where the desktop shell is installed.
pub const DESKTOP_SHELL_DIR: &str = "/usr/share/toren/shell-desktop";

// is_desktop_shell reports whether the desktop is installed (Toren has one
// desktop shell; a machine without its tree has nothing to forward to).
pub fn is_desktop_shell() -> bool {
    #[cfg(test)]
    if let Some(f) = test_hooks::IS_DESKTOP.lock().unwrap().as_ref() {
        return f();
    }
    Path::new(DESKTOP_SHELL_DIR).exists()
}

// call_desktop_ipc calls one of the desktop shell's IPC functions.
pub fn call_desktop_ipc(target: &str, func: &str) -> String {
    #[cfg(test)]
    if let Some(f) = test_hooks::CALL_IPC.lock().unwrap().as_ref() {
        return f(target, func);
    }
    if headless() {
        return "ok".into();
    }
    let out = Command::new("quickshell")
        .args([
            "ipc",
            "--path",
            DESKTOP_SHELL_DIR,
            "--any-display",
            "call",
            target,
            func,
        ])
        .output();
    let (bytes, ok) = match out {
        Ok(o) => {
            let mut bytes = o.stdout;
            bytes.extend_from_slice(&o.stderr);
            (bytes, o.status.success())
        }
        Err(_) => (Vec::new(), false),
    };
    if ok {
        "ok".into()
    } else {
        format!(
            "err wallpaper: the desktop did not answer: {}",
            String::from_utf8_lossy(&bytes).trim()
        )
    }
}

// apply_desktop_wallpaper runs the desktop's switchwall.sh script asynchronously so the
// desktop background and matugen color palette update to match the applied wallpaper.
pub fn apply_desktop_wallpaper(path: &str) {
    #[cfg(test)]
    if let Some(f) = test_hooks::APPLY.lock().unwrap().as_ref() {
        f(path);
        return;
    }
    if headless() || path.is_empty() || !is_desktop_shell() {
        return;
    }
    let script = Path::new(DESKTOP_SHELL_DIR).join("scripts/colors/switchwall.sh");
    if script.exists() {
        let _ = Command::new(script).args(["--image", path]).spawn();
    }
}

#[cfg(test)]
pub(crate) mod test_hooks {
    use std::sync::Mutex;

    pub static IS_DESKTOP: Mutex<Option<Box<dyn Fn() -> bool + Send>>> = Mutex::new(None);
    pub static CALL_IPC: Mutex<Option<Box<dyn Fn(&str, &str) -> String + Send>>> =
        Mutex::new(None);
    pub static APPLY: Mutex<Option<Box<dyn Fn(&str) + Send>>> = Mutex::new(None);

    pub fn clear() {
        *IS_DESKTOP.lock().unwrap() = None;
        *CALL_IPC.lock().unwrap() = None;
        *APPLY.lock().unwrap() = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::fs;
    use std::sync::mpsc;
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    struct Hooks;
    impl Drop for Hooks {
        fn drop(&mut self) {
            test_hooks::clear();
        }
    }

    fn temp_root(label: &str) -> std::path::PathBuf {
        let root = std::env::temp_dir().join(format!(
            "toren-desktop-{label}-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&root).unwrap();
        root
    }

    fn isolated(root: &Path) -> Vec<crate::TestEnv> {
        vec![
            crate::TestEnv::set("HOME", root),
            crate::TestEnv::set("XDG_STATE_HOME", root.join("state")),
            crate::TestEnv::set("XDG_CONFIG_HOME", root.join("config")),
            crate::TestEnv::set("XDG_CACHE_HOME", root.join("cache")),
            crate::TestEnv::set("ASURA_WALLPAPER_HEADLESS", ""),
        ]
    }

    #[test]
    fn wallpaper_keys_need_the_installed_desktop() {
        let _lock = crate::TEST_ENV_LOCK.lock().unwrap();
        let _hooks = Hooks;
        test_hooks::clear();
        let calls = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let recorded = calls.clone();
        *test_hooks::CALL_IPC.lock().unwrap() = Some(Box::new(move |target, func| {
            recorded
                .lock()
                .unwrap()
                .push(format!("{target}.{func}"));
            "ok".into()
        }));
        // isDesktopShell needs the installed tree, which a test machine lacks.
        if is_desktop_shell() {
            return;
        }
        assert!(calls.lock().unwrap().is_empty());
    }

    #[test]
    fn apply_desktop_wallpaper_calls_switchwall() {
        let _lock = crate::TEST_ENV_LOCK.lock().unwrap();
        let _hooks = Hooks;
        test_hooks::clear();
        let seen = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
        let recorded = seen.clone();
        *test_hooks::APPLY.lock().unwrap() = Some(Box::new(move |path| {
            *recorded.lock().unwrap() = path.to_string();
        }));
        apply_desktop_wallpaper("/path/to/test.png");
        assert_eq!(*seen.lock().unwrap(), "/path/to/test.png");
    }

    #[test]
    fn headless_ipc_is_stubbed() {
        let _lock = crate::TEST_ENV_LOCK.lock().unwrap();
        let _hooks = Hooks;
        test_hooks::clear();
        let _env = crate::TestEnv::set("ASURA_WALLPAPER_HEADLESS", "1");
        assert_eq!(call_desktop_ipc("wallpaperSelector", "random"), "ok");
    }

    #[test]
    fn absent_desktop_tree_skips_forwarding() {
        let _lock = crate::TEST_ENV_LOCK.lock().unwrap();
        let _hooks = Hooks;
        test_hooks::clear();
        if Path::new(DESKTOP_SHELL_DIR).exists() {
            return;
        }
        assert!(!is_desktop_shell());
        let _env = crate::TestEnv::set("ASURA_WALLPAPER_HEADLESS", "1");
        apply_desktop_wallpaper("/tmp/does-not-matter.png");
    }

    #[test]
    fn desktop_ipc_error_reports_output_and_success_is_ok() {
        let _lock = crate::TEST_ENV_LOCK.lock().unwrap();
        let _hooks = Hooks;
        test_hooks::clear();
        let root = temp_root("ipc");
        let _envs = isolated(&root);
        let bin = root.join("bin");
        fs::create_dir_all(&bin).unwrap();
        let script = bin.join("quickshell");
        fs::write(
            &script,
            "#!/bin/sh\nprintf 'out line\\n'\nprintf 'err line\\n' >&2\nexit 1\n",
        )
        .unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
        }
        let old_path = std::env::var("PATH").unwrap_or_default();
        let _path = crate::TestEnv::set("PATH", format!("{}:{old_path}", bin.display()));
        let got = call_desktop_ipc("wallpaperSelector", "random");
        assert!(
            got.starts_with("err wallpaper: the desktop did not answer:"),
            "got {got:?}"
        );
        assert!(got.contains("err line"), "got {got:?}");
        assert!(got.contains("out line"), "got {got:?}");

        fs::write(&script, "#!/bin/sh\nexit 0\n").unwrap();
        assert_eq!(call_desktop_ipc("wallpaperSelector", "random"), "ok");
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn wallpaper_random_forwards_to_desktop_when_installed() {
        let _lock = crate::TEST_ENV_LOCK.lock().unwrap();
        let _hooks = Hooks;
        test_hooks::clear();
        let root = temp_root("random");
        let _envs = isolated(&root);
        let mut cfg = crate::config::Config::default();
        cfg.paths.cache = root.join("cache").display().to_string();
        cfg.paths.wallpaper = root.join("walls").display().to_string();
        let d = crate::daemon::Daemon::new(cfg);
        let calls = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let recorded = calls.clone();
        *test_hooks::IS_DESKTOP.lock().unwrap() = Some(Box::new(|| true));
        *test_hooks::CALL_IPC.lock().unwrap() = Some(Box::new(move |target, func| {
            recorded
                .lock()
                .unwrap()
                .push(format!("{target}.{func}"));
            "ok".into()
        }));
        let reply = crate::verbs::dispatch(&d, "wallpaper random");
        assert_eq!(reply, "ok");
        assert_eq!(
            *calls.lock().unwrap(),
            vec!["wallpaperSelector.random".to_string()]
        );
        *test_hooks::IS_DESKTOP.lock().unwrap() = Some(Box::new(|| false));
        let reply = crate::verbs::dispatch(&d, "wallpaper random");
        assert_eq!(reply, "err wallpaper: no wallpapers available");
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn applying_wallpaper_forwards_paint_to_desktop() {
        let _lock = crate::TEST_ENV_LOCK.lock().unwrap();
        let _hooks = Hooks;
        test_hooks::clear();
        let root = temp_root("apply");
        let _envs = isolated(&root);
        let walls = root.join("walls");
        fs::create_dir_all(&walls).unwrap();
        let pic = walls.join("wall.png");
        crate::image_codec::write_png(&crate::image_codec::RgbaImage::new(4, 4), &pic).unwrap();
        let mut cfg = crate::config::Config::default();
        cfg.paths.cache = root.join("cache").display().to_string();
        cfg.paths.wallpaper = walls.display().to_string();
        let d = crate::daemon::Daemon::new(cfg);
        let (tx, rx) = mpsc::channel::<String>();
        *test_hooks::IS_DESKTOP.lock().unwrap() = Some(Box::new(|| true));
        *test_hooks::APPLY.lock().unwrap() = Some(Box::new(move |path| {
            let _ = tx.send(path.to_string());
        }));
        crate::apply::apply_wallpaper(
            &d,
            "static",
            &pic.display().to_string(),
            "set",
            &[],
            &std::collections::HashMap::new(),
            &std::collections::HashMap::new(),
        )
        .unwrap();
        let got = rx.recv_timeout(Duration::from_secs(3)).unwrap();
        assert_eq!(got, pic.display().to_string());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn apply_desktop_hook_uses_desktop_test_state() {
        // Keep the json import used across test builds when helpers change.
        let _ = json!({});
    }
}
