//! `toren greeter` — login screen enable/disable/test, accounts, sessions, wallpaper, IPC.

use std::env;
use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use serde::Serialize;

use crate::helpers::{EXIT_FAIL, EXIT_OK, EXIT_USAGE};
use crate::sys::{euid, self_path};

pub const GREETER_USAGE: &str = r#"Usage: toren greeter enable|disable|test|users|sessions|wallpaper

Toren's login screen is greetd plus Quickshell: greetd owns the VT and
authenticates through PAM, and session/toren-greeter starts a kiosk Weston with
the Quickshell surface in /usr/share/toren/greeter on it. Nothing installs the
greetd configuration for you: a login screen that does not come up leaves
nobody able to log in, so the one file that turns it on is copied by you, with
sudo, after this command has checked that everything the screen needs is
installed.

  enable    check what is installed and print the command that turns it on
  disable   print the command that turns it off
  test      show the screen on this desktop for a minute (Esc leaves sooner);
            logging in is switched off
  users     print the accounts the login screen may offer, as JSON
  sessions  print installed Wayland sessions, Toren first, as JSON
  ipc       internal: bridge line JSON on stdin to greetd's length-prefixed
            socket in GREETD_SOCK
  wallpaper the still picture behind the login form:
              show        print the current choice
              default     pin the picture Toren ships instead of following
                          the desktop wallpaper
              set PATH    copy PATH into place and use it
              sync        copy the desktop wallpaper of the user running
                          sudo, so the login screen matches the desktop
              follow      internal: copy the last used account's desktop
                          wallpaper at login when nothing is pinned
            set, sync, default and follow need sudo: greetd reads the
            picture as _greeter, not as you.
"#;

pub const GREETER_CONFIG: &str = "/usr/share/toren/session/greetd/config.toml";
pub const GREETER_INSTALLED_CONFIG: &str = "/etc/greetd/config.toml";
pub const GREETER_SUDOERS: &str = "/usr/share/toren/session/greetd/sudoers";
pub const GREETER_INSTALLED_SUDOERS: &str = "/etc/sudoers.d/zz-toren-greeter";
pub const GREETER_FALLBACK: &str = "/usr/share/toren/session/greetd/agreety.toml";
pub const GREETER_ENTRY: &str = "/usr/share/toren/greeter/shell.qml";
pub const GREETER_WRAPPER: &str = "/usr/share/toren/session/toren-greeter";
pub const GREETER_QUICKSHELL: &str = "/usr/bin/quickshell";
pub const GREETER_WESTON: &str = "/usr/bin/weston";
pub const GREETER_DAEMON: &str = "/usr/bin/greetd";
pub const GREETER_SERVICE: &str = "/etc/sv/greetd";
pub const GREETER_SERVICE_LINK: &str = "/etc/runit/runsvdir/default/greetd";
pub const GREETER_OLD_SERVICE_LINK: &str = "/etc/runit/runsvdir/default/sddm";
pub const GREETER_DEFAULT_WALLPAPER: &str = "/usr/share/toren/backgrounds/forest.png";
pub const GREETER_WALLPAPER_STATE: &str = "/etc/toren/greeter-wallpaper";
pub const GREETER_WALLPAPER_MODE: &str = "/etc/toren/greeter-wallpaper.mode";
pub const GREETER_WALLPAPER_SOURCE: &str = "/etc/toren/greeter-wallpaper.source";
pub const GREETER_WALLPAPER_DIR: &str = "/var/lib/toren/greeter";
pub const GREETER_WALLPAPER_FILE: &str = "/var/lib/toren/greeter/wallpaper";

static ROOT: Mutex<String> = Mutex::new(String::new());
static TEST_TIME: Mutex<u64> = Mutex::new(60);
static OUT: Mutex<Option<Arc<Mutex<String>>>> = Mutex::new(None);
static ERR: Mutex<Option<Arc<Mutex<String>>>> = Mutex::new(None);

pub fn set_greeter_root(root: &str) {
    *ROOT.lock().unwrap_or_else(|e| e.into_inner()) = root.to_string();
}

pub fn set_greeter_test_time(secs: u64) {
    *TEST_TIME.lock().unwrap_or_else(|e| e.into_inner()) = secs;
}

pub fn set_greeter_capture() -> (Arc<Mutex<String>>, Arc<Mutex<String>>) {
    let out = Arc::new(Mutex::new(String::new()));
    let err = Arc::new(Mutex::new(String::new()));
    *OUT.lock().unwrap_or_else(|e| e.into_inner()) = Some(out.clone());
    *ERR.lock().unwrap_or_else(|e| e.into_inner()) = Some(err.clone());
    (out, err)
}

pub fn reset_greeter() {
    *ROOT.lock().unwrap_or_else(|e| e.into_inner()) = String::new();
    *TEST_TIME.lock().unwrap_or_else(|e| e.into_inner()) = 60;
    *OUT.lock().unwrap_or_else(|e| e.into_inner()) = None;
    *ERR.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

fn greeter_root() -> String {
    ROOT.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

fn greeter_path(path: &str) -> String {
    format!("{}{path}", greeter_root())
}

fn gout(s: &str) {
    if let Some(buf) = OUT.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
        buf.lock().unwrap_or_else(|e| e.into_inner()).push_str(s);
    } else {
        print!("{s}");
    }
}

fn gerr(s: &str) {
    if let Some(buf) = ERR.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
        buf.lock().unwrap_or_else(|e| e.into_inner()).push_str(s);
    } else {
        eprint!("{s}");
    }
}

pub fn toren_greeter(args: &[String]) -> i32 {
    if args.len() == 1 {
        match args[0].as_str() {
            "enable" => return greeter_enable(),
            "disable" => return greeter_disable(),
            "test" => return greeter_test(),
            "users" => return greeter_print_users(),
            "sessions" => return greeter_print_sessions(),
            "ipc" => return greeter_ipc(),
            "wallpaper" => return greeter_wallpaper(&[]),
            "remember" => {
                gerr("Usage: toren greeter remember USER\n");
                return EXIT_USAGE;
            }
            "-h" | "--help" => {
                gout(GREETER_USAGE);
                return EXIT_OK;
            }
            _ => {}
        }
    }
    if args.len() == 2 && args[0] == "remember" {
        return greeter_remember(&args[1]);
    }
    if args.len() >= 2 && args[0] == "wallpaper" {
        return greeter_wallpaper(&args[1..]);
    }
    gerr(GREETER_USAGE);
    EXIT_USAGE
}

pub fn greeter_missing() -> Vec<String> {
    greeter_missing_in(&greeter_root())
}

pub fn greeter_missing_in(root: &str) -> Vec<String> {
    let mut missing = Vec::new();
    let mut need = |path: &str, fix: &str, executable: bool| {
        let full = format!("{root}{path}");
        match fs::metadata(&full) {
            Ok(info) if !info.is_dir() && (!executable || info.permissions().mode() & 0o111 != 0) => {}
            _ => missing.push(format!("{path} ({fix})")),
        }
    };
    need(GREETER_DAEMON, "sudo xbps-install -S greetd", true);
    need(&format!("{GREETER_SERVICE}/run"), "sudo xbps-install -S greetd", false);
    need(GREETER_QUICKSHELL, "sudo xbps-install -S quickshell", true);
    need(GREETER_WESTON, "sudo xbps-install -S weston", true);
    need(GREETER_ENTRY, "reinstall the toren package", false);
    need(GREETER_WRAPPER, "reinstall the toren package", true);
    need(GREETER_CONFIG, "reinstall the toren package", false);
    need(GREETER_SUDOERS, "reinstall the toren package", false);
    need(GREETER_FALLBACK, "reinstall the toren package", false);
    missing
}

fn greeter_enable() -> i32 {
    let missing = greeter_missing();
    if !missing.is_empty() {
        gerr("toren greeter: not ready, so there is nothing to enable yet. Missing:\n");
        for m in missing {
            gerr(&format!("  {m}\n"));
        }
        return EXIT_FAIL;
    }

    if fs::metadata(greeter_path(GREETER_OLD_SERVICE_LINK)).is_ok() {
        gout("Note: the old sddm service is still linked. Remove its link after greetd works:\n");
        gout(&format!("  sudo rm -f {GREETER_OLD_SERVICE_LINK}\n\n"));
    }

    gout("Ready. To turn the Toren login screen on, run:\n\n");
    gout(&format!(
        "  sudo install -D -m 0644 {GREETER_CONFIG} {GREETER_INSTALLED_CONFIG}\n"
    ));
    gout(&format!(
        "  sudo install -D -m 0440 {GREETER_SUDOERS} {GREETER_INSTALLED_SUDOERS}\n"
    ));
    gout(&format!(
        "  sudo ln -sf {GREETER_SERVICE} {GREETER_SERVICE_LINK}\n"
    ));
    gout("  sudo sv restart greetd\n\n");
    gout("If the login screen ever fails, switch to a text console with Ctrl+Alt+F3,\nlog in, and run:\n\n");
    gout(&format!(
        "  sudo install -D -m 0644 {GREETER_FALLBACK} {GREETER_INSTALLED_CONFIG}\n  sudo sv restart greetd\n"
    ));
    EXIT_OK
}

fn greeter_disable() -> i32 {
    if fs::metadata(greeter_path(GREETER_INSTALLED_CONFIG)).is_err() {
        gout("The Toren login screen is not enabled; there is nothing to change.\n");
        return EXIT_OK;
    }
    gout("To turn the Toren login screen off, run:\n\n");
    gout(&format!(
        "  sudo install -D -m 0644 {GREETER_FALLBACK} {GREETER_INSTALLED_CONFIG}\n"
    ));
    gout("  sudo sv restart greetd\n");
    EXIT_OK
}

fn greeter_test() -> i32 {
    if fs::metadata(greeter_path(GREETER_QUICKSHELL)).is_err() {
        gerr("toren greeter: not available: quickshell is not installed (sudo xbps-install -S quickshell)\n");
        return EXIT_FAIL;
    }
    if fs::metadata(greeter_path(GREETER_ENTRY)).is_err() {
        gerr(&format!(
            "toren greeter: not available: {GREETER_ENTRY} is missing (reinstall the toren package)\n"
        ));
        return EXIT_FAIL;
    }
    if env::var("WAYLAND_DISPLAY").unwrap_or_default().is_empty()
        && env::var("DISPLAY").unwrap_or_default().is_empty()
    {
        gerr("toren greeter: test needs a graphical session to draw in\n");
        return EXIT_FAIL;
    }

    let secs = *TEST_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let self_bin = self_path();
    gout(&format!(
        "Showing the login screen for {secs}s. Esc leaves sooner; logging in is switched off.\n"
    ));
    let mut cmd = Command::new(greeter_path(GREETER_QUICKSHELL));
    cmd.args(["-p", &greeter_path(GREETER_ENTRY)])
        .env("TOREN_GREETER_TEST", "1")
        .env("TOREN_BIN", &self_bin)
        .env("TOREN_GREETER_WALLPAPER", greeter_wallpaper_path())
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit());
    match cmd.spawn() {
        Ok(mut child) => {
            let start = std::time::Instant::now();
            loop {
                match child.try_wait() {
                    Ok(Some(status)) => {
                        if status.success() {
                            return EXIT_OK;
                        }
                        gerr(&format!("toren greeter: {status}\n"));
                        return EXIT_FAIL;
                    }
                    Ok(None) => {
                        if start.elapsed() >= Duration::from_secs(secs) {
                            let _ = child.kill();
                            let _ = child.wait();
                            return EXIT_OK;
                        }
                        thread::sleep(Duration::from_millis(50));
                    }
                    Err(err) => {
                        gerr(&format!("toren greeter: {err}\n"));
                        return EXIT_FAIL;
                    }
                }
            }
        }
        Err(err) => {
            gerr(&format!("toren greeter: {err}\n"));
            EXIT_FAIL
        }
    }
}

fn greeter_wallpaper(args: &[String]) -> i32 {
    if args.is_empty() {
        return greeter_wallpaper_show();
    }
    match args[0].as_str() {
        "show" => greeter_wallpaper_show(),
        "default" => greeter_wallpaper_default(),
        "set" => {
            if args.len() != 2 {
                gerr("Usage: toren greeter wallpaper set PATH\n");
                return EXIT_USAGE;
            }
            greeter_wallpaper_set(&args[1])
        }
        "sync" => greeter_wallpaper_sync(),
        "follow" => greeter_wallpaper_follow(),
        "-h" | "--help" => {
            gout(GREETER_USAGE);
            EXIT_OK
        }
        _ => {
            gerr("Usage: toren greeter wallpaper [show|default|set PATH|sync|follow]\n");
            EXIT_USAGE
        }
    }
}

fn greeter_wallpaper_state_exists() -> bool {
    fs::metadata(greeter_path(GREETER_WALLPAPER_STATE)).is_ok()
}

fn greeter_wallpaper_show() -> i32 {
    let mode = greeter_wallpaper_mode_value();
    let image = greeter_wallpaper_path();
    let state_exists = greeter_wallpaper_state_exists();
    gout(&format!("Login wallpaper: {mode}\n  image: {image}\n"));
    if mode == "default" && !state_exists {
        gout("  note: follows the desktop wallpaper; the shipped picture is used until one is available\n");
    }
    if state_exists && mode != "default" && image == GREETER_DEFAULT_WALLPAPER {
        gout("  note: the chosen copy is missing or unreadable, so the shipped picture is used\n");
    }
    if state_exists && mode != "default" {
        if let Ok(b) = fs::read_to_string(greeter_path(GREETER_WALLPAPER_SOURCE)) {
            let src = b.trim();
            if !src.is_empty() {
                gout(&format!("  source: {src}\n"));
            }
        }
    }
    EXIT_OK
}

fn greeter_wallpaper_default() -> i32 {
    if !greeter_wallpaper_writable() {
        return EXIT_FAIL;
    }
    if let Err(err) = greeter_write_file(GREETER_WALLPAPER_STATE, &format!("{GREETER_DEFAULT_WALLPAPER}\n"))
    {
        gerr(&format!("toren greeter wallpaper: {err}\n"));
        return EXIT_FAIL;
    }
    if let Err(err) = greeter_write_file(GREETER_WALLPAPER_MODE, "default\n") {
        gerr(&format!("toren greeter wallpaper: {err}\n"));
        return EXIT_FAIL;
    }
    gout(&format!(
        "Login wallpaper: default\n  image: {GREETER_DEFAULT_WALLPAPER}\n"
    ));
    EXIT_OK
}

fn greeter_wallpaper_set(path: &str) -> i32 {
    if !greeter_wallpaper_writable() {
        return EXIT_FAIL;
    }
    let abs = match fs::canonicalize(path).or_else(|_| {
        let p = PathBuf::from(path);
        if p.is_absolute() {
            Ok(p)
        } else {
            env::current_dir().map(|d| d.join(p))
        }
    }) {
        Ok(p) => p,
        Err(err) => {
            gerr(&format!("toren greeter wallpaper: {err}\n"));
            return EXIT_FAIL;
        }
    };
    let abs_s = abs.to_string_lossy().into_owned();
    match fs::metadata(&abs) {
        Err(err) => {
            gerr(&format!("toren greeter wallpaper: {err}\n"));
            return EXIT_FAIL;
        }
        Ok(info) if !info.is_file() => {
            gerr(&format!("toren greeter wallpaper: {abs_s} is not a regular file\n"));
            return EXIT_FAIL;
        }
        Ok(_) => {}
    }
    if !greeter_image_file(&abs_s) {
        gerr(&format!(
            "toren greeter wallpaper: {abs_s} is not a PNG, JPEG, WebP, GIF or BMP image\n"
        ));
        return EXIT_FAIL;
    }
    if let Err(err) = greeter_install_wallpaper(&abs_s, "custom") {
        gerr(&format!("toren greeter wallpaper: {err}\n"));
        return EXIT_FAIL;
    }
    gout(&format!(
        "Login wallpaper: custom\n  image: {GREETER_WALLPAPER_FILE}\n  source: {abs_s}\n"
    ));
    EXIT_OK
}

fn greeter_wallpaper_sync() -> i32 {
    if !greeter_wallpaper_writable() {
        return EXIT_FAIL;
    }
    let home = match greeter_sync_home() {
        Ok(h) => h,
        Err(err) => {
            gerr(&format!("toren greeter wallpaper: {err}\n"));
            return EXIT_FAIL;
        }
    };
    let src = match greeter_desktop_wallpaper(&home) {
        Ok(s) => s,
        Err(err) => {
            gerr(&format!("toren greeter wallpaper: {err}\n"));
            return EXIT_FAIL;
        }
    };
    if let Err(err) = greeter_install_wallpaper(&src, "sync") {
        gerr(&format!("toren greeter wallpaper: {err}\n"));
        return EXIT_FAIL;
    }
    gout(&format!(
        "Login wallpaper: sync\n  image: {GREETER_WALLPAPER_FILE}\n  source: {src}\n"
    ));
    EXIT_OK
}

fn greeter_wallpaper_follow() -> i32 {
    if !greeter_wallpaper_writable() {
        return EXIT_FAIL;
    }
    if greeter_wallpaper_state_exists() {
        match greeter_wallpaper_mode_value().as_str() {
            "custom" | "default" => return EXIT_OK,
            _ => {}
        }
    }
    let src = match greeter_follow_wallpaper() {
        Ok(s) => s,
        Err(_) => return EXIT_OK,
    };
    if let Err(err) = greeter_install_wallpaper(&src, "sync") {
        gerr(&format!("toren greeter wallpaper: {err}\n"));
        return EXIT_FAIL;
    }
    gout(&format!(
        "Login wallpaper: sync\n  image: {GREETER_WALLPAPER_FILE}\n  source: {src}\n"
    ));
    EXIT_OK
}

fn greeter_follow_wallpaper() -> Result<String, String> {
    let accounts = greeter_accounts()?;
    let mut by_name = std::collections::HashMap::new();
    for account in &accounts {
        by_name.insert(account.name.clone(), account.clone());
    }
    let mut candidates = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut add = |account: &GreeterAccount| {
        if let Some(first) = by_name.get(&account.name) {
            if seen.insert(first.name.clone()) {
                candidates.push(first.clone());
            }
        }
    };
    if let Ok(data) = fs::read_to_string(greeter_last_user_path()) {
        let name = data.trim();
        if !name.is_empty() {
            if let Some(account) = by_name.get(name) {
                add(account);
            }
        }
    }
    for account in &accounts {
        add(account);
    }
    for account in candidates {
        if account.home.is_empty() {
            continue;
        }
        let Ok(src) = greeter_desktop_wallpaper(&account.home) else {
            continue;
        };
        if greeter_safe_wallpaper_source(&src, &account) {
            return Ok(src);
        }
    }
    Err("no desktop wallpaper found for an account".into())
}

fn greeter_safe_wallpaper_source(path: &str, account: &GreeterAccount) -> bool {
    let Ok(info) = fs::metadata(path) else {
        return false;
    };
    if !info.is_file() {
        return false;
    }
    let perm = info.permissions().mode();
    if perm & 0o004 != 0 {
        return true;
    }
    if info.uid() as i32 == account.uid && perm & 0o400 != 0 {
        return true;
    }
    if info.gid() as i32 == account.gid && perm & 0o040 != 0 {
        return true;
    }
    false
}

fn greeter_wallpaper_path() -> String {
    if let Ok(b) = fs::read_to_string(greeter_path(GREETER_WALLPAPER_STATE)) {
        let p = b.trim();
        if !p.is_empty() && greeter_image_file(&greeter_path(p)) {
            return p.to_string();
        }
    }
    GREETER_DEFAULT_WALLPAPER.to_string()
}

fn greeter_wallpaper_mode_value() -> String {
    if fs::metadata(greeter_path(GREETER_WALLPAPER_STATE)).is_err() {
        return "default".into();
    }
    if let Ok(b) = fs::read_to_string(greeter_path(GREETER_WALLPAPER_MODE)) {
        let mode = b.trim();
        if !mode.is_empty() {
            return mode.to_string();
        }
    }
    "custom".into()
}

fn greeter_wallpaper_writable() -> bool {
    if !greeter_root().is_empty() || euid() == 0 {
        return true;
    }
    gerr("toren greeter wallpaper: run this with sudo; it writes /etc and /var/lib\n");
    false
}

pub fn greeter_sync_home() -> Result<String, String> {
    if let Ok(home) = env::var("TOREN_GREETER_SYNC_HOME") {
        if !home.is_empty() {
            return Ok(home);
        }
    }
    if let Ok(name) = env::var("SUDO_USER") {
        if !name.is_empty() {
            return passwd_home_by_name(&name)
                .ok_or_else(|| format!("finding {name}'s home: no such user"));
        }
    }
    if let Ok(uid) = env::var("PKEXEC_UID") {
        if !uid.is_empty() {
            return passwd_home_by_uid(&uid)
                .ok_or_else(|| format!("finding pkexec caller {uid}'s home: no such user"));
        }
    }
    env::var("HOME").map_err(|_| "finding the account to copy from: HOME is not set".into())
}

fn passwd_home_by_name(name: &str) -> Option<String> {
    let data = fs::read_to_string("/etc/passwd").ok()?;
    for line in data.lines() {
        let fields: Vec<&str> = line.split(':').collect();
        if fields.len() >= 6 && fields[0] == name {
            return Some(fields[5].to_string());
        }
    }
    None
}

fn passwd_home_by_uid(uid: &str) -> Option<String> {
    let data = fs::read_to_string("/etc/passwd").ok()?;
    for line in data.lines() {
        let fields: Vec<&str> = line.split(':').collect();
        if fields.len() >= 6 && fields[2] == uid {
            return Some(fields[5].to_string());
        }
    }
    None
}

#[derive(Default)]
struct DesktopSettings {
    wallpaper_path: String,
    thumbnail_path: String,
}

fn greeter_desktop_wallpaper(home: &str) -> Result<String, String> {
    let mut settings = DesktopSettings::default();
    if let Ok(b) = fs::read_to_string(Path::new(home).join(".config/toren/desktop/config.json")) {
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&b) {
            settings.wallpaper_path = v
                .pointer("/background/wallpaperPath")
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .to_string();
            settings.thumbnail_path = v
                .pointer("/background/thumbnailPath")
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .to_string();
        }
    }
    let accept = |path: &str| -> Option<String> {
        if path.is_empty() {
            return None;
        }
        let mut path = path.strip_prefix("file://").unwrap_or(path).to_string();
        if path == "~" {
            path = home.to_string();
        } else if let Some(rest) = path.strip_prefix("~/") {
            path = Path::new(home).join(rest).to_string_lossy().into();
        }
        if !Path::new(&path).is_absolute() {
            path = Path::new(home).join(&path).to_string_lossy().into();
        }
        if greeter_image_file(&path) {
            Some(path)
        } else {
            None
        }
    };
    let still = |path: &str| -> Result<String, String> {
        if path.is_empty() {
            return Err("the desktop wallpaper is not set".into());
        }
        if greeter_video_file(path) {
            if settings.thumbnail_path.is_empty() {
                return Err("the desktop wallpaper is a video and no still frame was recorded; pick a still, or use `toren greeter wallpaper set PATH`".into());
            }
            return Ok(settings.thumbnail_path.clone());
        }
        Ok(path.to_string())
    };

    let link = Path::new(home).join(".config/toren/current/background");
    if let Ok(target) = fs::canonicalize(&link) {
        if let Ok(path) = still(&target.to_string_lossy()) {
            if let Some(path) = accept(&path) {
                return Ok(path);
            }
        }
    }
    if let Ok(b) = fs::read_to_string(Path::new(home).join(".local/state/toren-wallpaper")) {
        let line = b.lines().next().unwrap_or("").trim();
        if let Ok(path) = still(line) {
            if let Some(path) = accept(&path) {
                return Ok(path);
            }
        }
    }
    if let Ok(path) = still(&settings.wallpaper_path) {
        if let Some(path) = accept(&path) {
            return Ok(path);
        }
    }
    Err(format!(
        "no still desktop wallpaper found for {home}; set one in the wallpaper picker, or use `toren greeter wallpaper set PATH`"
    ))
}

fn greeter_install_wallpaper(src: &str, mode: &str) -> Result<(), String> {
    let dir = greeter_path(GREETER_WALLPAPER_DIR);
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let tmp = Path::new(&dir).join(format!(
        ".wallpaper-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    let result = (|| {
        let mut input = File::open(src).map_err(|e| e.to_string())?;
        let mut output = File::create(&tmp).map_err(|e| e.to_string())?;
        io::copy(&mut input, &mut output).map_err(|e| e.to_string())?;
        fs::set_permissions(&tmp, fs::Permissions::from_mode(0o644)).map_err(|e| e.to_string())?;
        fs::rename(&tmp, greeter_path(GREETER_WALLPAPER_FILE)).map_err(|e| e.to_string())?;
        greeter_write_file(GREETER_WALLPAPER_STATE, &format!("{GREETER_WALLPAPER_FILE}\n"))?;
        greeter_write_file(GREETER_WALLPAPER_MODE, &format!("{mode}\n"))?;
        greeter_write_file(GREETER_WALLPAPER_SOURCE, &format!("{src}\n"))?;
        Ok(())
    })();
    let _ = fs::remove_file(&tmp);
    result
}

fn greeter_write_file(path: &str, body: &str) -> Result<(), String> {
    let full = greeter_path(path);
    if let Some(parent) = Path::new(&full).parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    fs::write(&full, body).map_err(|e| e.to_string())?;
    fs::set_permissions(&full, fs::Permissions::from_mode(0o644)).map_err(|e| e.to_string())?;
    Ok(())
}

pub fn greeter_image_file(path: &str) -> bool {
    let Ok(mut f) = File::open(path) else {
        return false;
    };
    let mut head = [0u8; 12];
    let n = f.read(&mut head).unwrap_or(0);
    if n >= 3 && head[0] == 0xff && head[1] == 0xd8 && head[2] == 0xff {
        return true;
    }
    if n >= 8 && &head[..8] == b"\x89PNG\r\n\x1a\n" {
        return true;
    }
    if n >= 6 && (&head[..6] == b"GIF87a" || &head[..6] == b"GIF89a") {
        return true;
    }
    if n >= 2 && &head[..2] == b"BM" {
        return true;
    }
    if n >= 12 && &head[..4] == b"RIFF" && &head[8..12] == b"WEBP" {
        return true;
    }
    false
}

fn greeter_video_file(path: &str) -> bool {
    matches!(
        Path::new(path)
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase()
            .as_str(),
        "mp4" | "webm" | "mkv" | "avi" | "mov" | "m4v"
    )
}

fn greeter_ipc() -> i32 {
    let sock = env::var("GREETD_SOCK").unwrap_or_default();
    if sock.is_empty() {
        greeter_emit_error("GREETD_SOCK is not set; this process is not running under greetd");
        return EXIT_FAIL;
    }
    let conn = match UnixStream::connect(&sock) {
        Ok(c) => c,
        Err(err) => {
            greeter_emit_error(&format!("connecting to {sock}: {err}"));
            return EXIT_FAIL;
        }
    };
    gout("{\"type\":\"ready\"}\n");
    match greeter_proxy(conn, io::stdin(), GreeterOut) {
        Ok(()) => EXIT_OK,
        Err(err) => {
            greeter_emit_error(&err);
            EXIT_FAIL
        }
    }
}

struct GreeterOut;

impl Write for GreeterOut {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        gout(&String::from_utf8_lossy(buf));
        Ok(buf.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn greeter_emit_error(description: &str) {
    let body = serde_json::json!({
        "type": "error",
        "error_type": "error",
        "description": description,
    });
    gout(&format!("{body}\n"));
}

pub fn greeter_proxy<R, W>(conn: UnixStream, input: R, out: W) -> Result<(), String>
where
    R: Read + Send + 'static,
    W: Write + Send + 'static,
{
    let out = Arc::new(Mutex::new(out));
    let frames = Arc::new(Mutex::new(conn.try_clone().map_err(|e| e.to_string())?));
    let (tx, rx) = std::sync::mpsc::channel::<Result<(), String>>();
    let tx2 = tx.clone();
    let out2 = out.clone();
    let frames2 = frames.clone();

    thread::spawn(move || {
        let mut reader = BufReader::new(input);
        let mut line = String::new();
        loop {
            line.clear();
            match reader.read_line(&mut line) {
                Ok(0) => {
                    let _ = tx.send(Ok(()));
                    return;
                }
                Ok(_) => {
                    let trimmed = line.trim();
                    if trimmed.is_empty() {
                        continue;
                    }
                    if serde_json::from_str::<serde_json::Value>(trimmed).is_err() {
                        if let Ok(mut w) = out2.lock() {
                            let body = serde_json::json!({
                                "type": "error",
                                "error_type": "error",
                                "description": "the greeter sent invalid JSON",
                            });
                            let _ = writeln!(w, "{body}");
                        }
                        continue;
                    }
                    if let Ok(mut conn) = frames2.lock() {
                        if let Err(err) = write_frame(&mut *conn, trimmed.as_bytes()) {
                            let _ = tx.send(Err(err));
                            return;
                        }
                    }
                }
                Err(err) => {
                    let _ = tx.send(Err(err.to_string()));
                    return;
                }
            }
        }
    });

    thread::spawn(move || {
        let mut reader = BufReader::new(conn);
        loop {
            let mut header = [0u8; 4];
            if let Err(err) = reader.read_exact(&mut header) {
                let _ = tx2.send(if err.kind() == io::ErrorKind::UnexpectedEof {
                    Ok(())
                } else {
                    Err(err.to_string())
                });
                return;
            }
            let size = u32::from_ne_bytes(header);
            if size > 1 << 20 {
                let _ = tx2.send(Err(format!("greetd sent a {size}-byte message")));
                return;
            }
            let mut payload = vec![0u8; size as usize];
            if let Err(err) = reader.read_exact(&mut payload) {
                let _ = tx2.send(Err(err.to_string()));
                return;
            }
            payload.push(b'\n');
            if let Ok(mut w) = out.lock() {
                if let Err(err) = w.write_all(&payload) {
                    let _ = tx2.send(Err(err.to_string()));
                    return;
                }
            }
        }
    });

    rx.recv().unwrap_or(Ok(()))
}

fn write_frame(conn: &mut UnixStream, payload: &[u8]) -> Result<(), String> {
    if payload.len() as u64 > u32::MAX as u64 {
        return Err("greeter message is larger than 4 GiB".into());
    }
    let header = (payload.len() as u32).to_ne_bytes();
    conn.write_all(&header).map_err(|e| e.to_string())?;
    conn.write_all(payload).map_err(|e| e.to_string())?;
    Ok(())
}

#[derive(Clone, Debug, Serialize)]
pub struct GreeterUser {
    pub name: String,
    pub label: String,
    pub face: String,
}

fn greeter_print_users() -> i32 {
    let mut last = String::new();
    if let Ok(data) = fs::read_to_string(greeter_last_user_path()) {
        last = data.trim().to_string();
    }
    let users = match greeter_users() {
        Ok(u) => u,
        Err(err) => {
            greeter_emit_error(&format!("reading accounts: {err}"));
            return EXIT_FAIL;
        }
    };
    if !users.iter().any(|u| u.name == last) {
        last.clear();
    }
    let body = serde_json::json!({ "last": last, "users": users });
    gout(&format!("{body}\n"));
    EXIT_OK
}

#[derive(Clone, Debug)]
pub struct GreeterAccount {
    pub name: String,
    pub label: String,
    pub home: String,
    pub uid: i32,
    pub gid: i32,
}

fn greeter_accounts() -> Result<Vec<GreeterAccount>, String> {
    let data = fs::read_to_string(greeter_path("/etc/passwd")).map_err(|e| e.to_string())?;
    let mut accounts = Vec::new();
    for line in data.lines() {
        let fields: Vec<&str> = line.split(':').collect();
        if fields.len() < 7 || fields[0].is_empty() {
            continue;
        }
        let Ok(uid) = fields[2].parse::<i32>() else {
            continue;
        };
        if uid < 1000 || uid >= 65534 {
            continue;
        }
        let gid = fields[3].parse::<i32>().unwrap_or(0);
        let shell = Path::new(fields[6])
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("");
        if matches!(shell, "nologin" | "false" | "sync" | "halt" | "shutdown") {
            continue;
        }
        let mut label = fields[4].to_string();
        if let Some(i) = label.find(',') {
            label.truncate(i);
        }
        label = label.trim().to_string();
        if label.is_empty() {
            label = fields[0].to_string();
        }
        let mut home = fields[5].to_string();
        if !Path::new(&home).is_absolute() {
            home.clear();
        }
        accounts.push(GreeterAccount {
            name: fields[0].to_string(),
            label,
            home,
            uid,
            gid,
        });
    }
    accounts.sort_by(|a, b| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()));
    Ok(accounts)
}

fn greeter_users() -> Result<Vec<GreeterUser>, String> {
    let accounts = greeter_accounts()?;
    Ok(accounts
        .into_iter()
        .map(|account| GreeterUser {
            face: greeter_face(&account.name),
            name: account.name,
            label: account.label,
        })
        .collect())
}

fn greeter_face(name: &str) -> String {
    for path in [
        format!("/var/lib/AccountsService/icons/{name}"),
        format!("/home/{name}/.face"),
        format!("/home/{name}/.face.icon"),
    ] {
        if let Ok(info) = fs::metadata(greeter_path(&path)) {
            if !info.is_dir() {
                return format!("file://{path}");
            }
        }
    }
    String::new()
}

fn greeter_last_user_path() -> String {
    if let Ok(path) = env::var("TOREN_GREETER_LAST_USER_FILE") {
        if !path.is_empty() {
            return path;
        }
    }
    let root = greeter_root();
    if !root.is_empty() {
        return Path::new(&root)
            .join("var/lib/_greeter/.toren-greeter-last-user")
            .to_string_lossy()
            .into();
    }
    if euid() == 0 {
        if let Ok(sudo) = env::var("SUDO_USER") {
            if !sudo.is_empty() {
                if let Some(home) = passwd_home_by_name("_greeter") {
                    if !home.is_empty() {
                        return Path::new(&home)
                            .join(".toren-greeter-last-user")
                            .to_string_lossy()
                            .into();
                    }
                }
            }
        }
    }
    let mut home = env::var("HOME").unwrap_or_default();
    if home.is_empty() {
        home = "/var/lib/_greeter".into();
    }
    if home.is_empty() {
        return env::temp_dir()
            .join("toren-greeter-last-user")
            .to_string_lossy()
            .into();
    }
    Path::new(&home)
        .join(".toren-greeter-last-user")
        .to_string_lossy()
        .into()
}

fn greeter_remember(name: &str) -> i32 {
    let name = name.trim();
    if name.is_empty() || name.contains('\r') || name.contains('\n') {
        gerr("toren greeter: remember needs a user name\n");
        return EXIT_USAGE;
    }
    let users = match greeter_users() {
        Ok(u) => u,
        Err(err) => {
            gerr(&format!("toren greeter: reading accounts: {err}\n"));
            return EXIT_FAIL;
        }
    };
    if !users.iter().any(|u| u.name == name) {
        gerr(&format!(
            "toren greeter: {name:?} is not an account the greeter offers\n"
        ));
        return EXIT_FAIL;
    }
    let path = greeter_last_user_path();
    if let Some(parent) = Path::new(&path).parent() {
        if let Err(err) = fs::create_dir_all(parent) {
            gerr(&format!("toren greeter: remembering the account: {err}\n"));
            return EXIT_FAIL;
        }
    }
    if let Err(err) = fs::write(&path, format!("{name}\n")) {
        gerr(&format!("toren greeter: remembering the account: {err}\n"));
        return EXIT_FAIL;
    }
    let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o600));
    EXIT_OK
}

#[derive(Clone, Debug, Serialize)]
pub struct GreeterSession {
    pub name: String,
    pub file: String,
    pub exec: String,
    pub argv: Vec<String>,
}

fn greeter_print_sessions() -> i32 {
    match greeter_sessions() {
        Ok(sessions) => {
            gout(&format!("{}\n", serde_json::to_string(&sessions).unwrap_or_else(|_| "[]".into())));
            EXIT_OK
        }
        Err(err) => {
            greeter_emit_error(&format!("reading sessions: {err}"));
            EXIT_FAIL
        }
    }
}

fn greeter_sessions() -> Result<Vec<GreeterSession>, String> {
    let root = greeter_root();
    let dirs = [
        format!("{root}/usr/share/wayland-sessions"),
        format!("{root}/usr/local/share/wayland-sessions"),
    ];
    let mut sessions = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for dir in dirs {
        let entries = match fs::read_dir(&dir) {
            Ok(e) => e,
            Err(err) if err.kind() == io::ErrorKind::NotFound => continue,
            Err(err) => return Err(err.to_string()),
        };
        for entry in entries.flatten() {
            if entry.path().is_dir() {
                continue;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            if !name.ends_with(".desktop") {
                continue;
            }
            let path = entry.path();
            let path_s = path.to_string_lossy().into_owned();
            if !seen.insert(path_s.clone()) {
                continue;
            }
            let Ok(data) = fs::read_to_string(&path) else {
                continue;
            };
            let values = greeter_desktop_entry(&data);
            let name = values.get("Name").map(|s| s.trim()).unwrap_or("").to_string();
            let exec_line = values.get("Exec").map(|s| s.trim()).unwrap_or("").to_string();
            if name.is_empty() || exec_line.is_empty() {
                continue;
            }
            let argv = greeter_desktop_argv(&exec_line);
            if argv.is_empty() {
                continue;
            }
            let file = if root.is_empty() {
                path_s
            } else {
                path_s.strip_prefix(&root).unwrap_or(&path_s).to_string()
            };
            sessions.push(GreeterSession {
                name,
                file,
                exec: exec_line,
                argv,
            });
        }
    }
    sessions.sort_by(|a, b| {
        let a_toren = a.file.ends_with("/toren.desktop");
        let b_toren = b.file.ends_with("/toren.desktop");
        match (a_toren, b_toren) {
            (true, false) => std::cmp::Ordering::Less,
            (false, true) => std::cmp::Ordering::Greater,
            _ => a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()),
        }
    });
    Ok(sessions)
}

fn greeter_desktop_entry(text: &str) -> std::collections::HashMap<String, String> {
    let mut values = std::collections::HashMap::new();
    let mut section = String::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            section = line[1..line.len() - 1].to_string();
            continue;
        }
        if section != "Desktop Entry" {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim();
        if key.contains('[') {
            continue;
        }
        values
            .entry(key.to_string())
            .or_insert_with(|| value.trim().to_string());
    }
    values
}

fn greeter_desktop_argv(line: &str) -> Vec<String> {
    let mut args = Vec::new();
    let mut current = String::new();
    let mut in_single = false;
    let mut in_double = false;
    let mut escaped = false;
    let mut started = false;
    let flush = |args: &mut Vec<String>, current: &mut String, started: &mut bool| {
        if *started {
            let token = greeter_strip_field_codes(current);
            if !token.is_empty() {
                args.push(token);
            }
            current.clear();
            *started = false;
        }
    };
    for r in line.chars() {
        if escaped {
            current.push(r);
            started = true;
            escaped = false;
            continue;
        }
        if r == '\\' && !in_single {
            escaped = true;
        } else if r == '\'' && !in_double {
            in_single = !in_single;
            started = true;
        } else if r == '"' && !in_single {
            in_double = !in_double;
            started = true;
        } else if r.is_whitespace() && !in_single && !in_double {
            flush(&mut args, &mut current, &mut started);
        } else {
            current.push(r);
            started = true;
        }
    }
    flush(&mut args, &mut current, &mut started);
    args
}

fn greeter_strip_field_codes(token: &str) -> String {
    let bytes = token.as_bytes();
    let mut out = String::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 1 < bytes.len() {
            if bytes[i + 1] == b'%' {
                out.push('%');
                i += 2;
                continue;
            }
            i += 2;
            continue;
        }
        out.push(bytes[i] as char);
        i += 1;
    }
    out
}
