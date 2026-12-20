//! `toren refresh` — apply installed desktop changes to the running session.

use std::env;
use std::fs;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, SystemTime};

use toren_runner::{exec, reason, Runner};
use walkdir::WalkDir;

use crate::helpers::{home_dir, look_path, user_service_dir, EXIT_FAIL, EXIT_OK, EXIT_USAGE};
use crate::reload::RELOAD_SHELL_SERVICE;
use crate::sys::{euid, self_path};

pub const REFRESH_USAGE: &str = r#"Usage: toren refresh

Applies installed desktop changes to the running session: re-syncs the user
services, reloads Hyprland, restarts the desktop shell and ASURA's daemons.
Run as root (sudo toren update), it refreshes the session of the user who ran
sudo.
"#;

static SERVICES_SRC: Mutex<String> = Mutex::new(String::new());
static SHELL_LOOK: Mutex<String> = Mutex::new(String::new());

const REFRESH_DAEMONS: &[&str] = &[
    "torend",
    "toren-userd",
    "toren-hubd",
    "toren-wallpaper",
    "toren-idle",
];

pub fn set_refresh_paths(src: &str, look: &str) {
    *SERVICES_SRC.lock().unwrap_or_else(|e| e.into_inner()) = src.to_string();
    *SHELL_LOOK.lock().unwrap_or_else(|e| e.into_inner()) = look.to_string();
}

fn services_src() -> String {
    let v = SERVICES_SRC.lock().unwrap_or_else(|e| e.into_inner()).clone();
    if v.is_empty() {
        "/usr/share/toren/runit/services".into()
    } else {
        v
    }
}

fn shell_look() -> String {
    let v = SHELL_LOOK.lock().unwrap_or_else(|e| e.into_inner()).clone();
    if v.is_empty() {
        "/usr/share/toren/shell-desktop/toren/hyprland.conf".into()
    } else {
        v
    }
}

pub fn clear_shell_crash_count() {
    let mut dir = env::var("XDG_STATE_HOME").unwrap_or_default();
    if dir.is_empty() {
        dir = Path::new(&home_dir())
            .join(".local/state")
            .to_string_lossy()
            .into();
    }
    for f in ["desktop-quick-exits", "desktop-last-start"] {
        let _ = fs::remove_file(Path::new(&dir).join("toren").join(f));
    }
}

fn copy_file_atomic(from: &Path, to: &Path) -> Result<(), String> {
    let data = fs::read(from).map_err(|e| e.to_string())?;
    let info = fs::metadata(from).map_err(|e| e.to_string())?;
    let tmp = PathBuf::from(format!("{}.toren-new", to.display()));
    fs::write(&tmp, data).map_err(|e| e.to_string())?;
    fs::set_permissions(&tmp, fs::Permissions::from_mode(info.permissions().mode()))
        .map_err(|e| e.to_string())?;
    fs::rename(&tmp, to).map_err(|e| e.to_string())
}

pub fn sync_user_services(src: &str, dst: &str) -> Result<usize, String> {
    if !Path::new(dst).exists() {
        return Ok(0);
    }
    let entries = match fs::read_dir(src) {
        Ok(e) => e,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(0),
        Err(err) => return Err(err.to_string()),
    };
    let mut n = 0;
    for entry in entries.flatten() {
        if !entry.path().is_dir() {
            continue;
        }
        let from = entry.path();
        let to = Path::new(dst).join(entry.file_name());
        for item in WalkDir::new(&from)
            .into_iter()
            .filter_entry(|e| e.file_name() != "supervise")
        {
            let item = item.map_err(|e| e.to_string())?;
            let rel = item.path().strip_prefix(&from).unwrap_or(item.path());
            if item.file_type().is_dir() {
                fs::create_dir_all(to.join(rel)).map_err(|e| e.to_string())?;
                continue;
            }
            if item.file_name() == "down" || !item.file_type().is_file() {
                continue;
            }
            copy_file_atomic(item.path(), &to.join(rel))?;
        }
        n += 1;
    }
    Ok(n)
}

fn write_shell_look() -> Result<(), String> {
    let home = home_dir();
    let dir = Path::new(&home).join(".config/toren/hyprland");
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let mut text = String::from("# Written by toren-session at login; do not edit.\n");
    let look = shell_look();
    if Path::new(&look).exists() {
        text.push_str(&format!("source = {look}\n"));
    }
    fs::write(dir.join("shell.conf"), text).map_err(|e| e.to_string())
}

pub fn hyprland_env() -> String {
    if let Ok(sig) = env::var("HYPRLAND_INSTANCE_SIGNATURE") {
        if !sig.is_empty() {
            return format!("HYPRLAND_INSTANCE_SIGNATURE={sig}");
        }
    }
    let mut rt = env::var("XDG_RUNTIME_DIR").unwrap_or_default();
    if rt.is_empty() {
        rt = format!("/run/user/{}", unsafe { libc::getuid() });
    }
    let glob_pat = Path::new(&rt).join("hypr/*");
    let mut best = String::new();
    let mut best_time = SystemTime::UNIX_EPOCH;
    if let Ok(paths) = glob::glob(glob_pat.to_str().unwrap_or("")) {
        for path in paths.flatten() {
            let sock = path.join(".socket.sock");
            let Ok(info) = fs::metadata(&sock) else { continue };
            let Ok(mtime) = info.modified() else { continue };
            if best.is_empty() || mtime > best_time {
                best = path
                    .file_name()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_default();
                best_time = mtime;
            }
        }
    }
    if best.is_empty() {
        String::new()
    } else {
        format!("HYPRLAND_INSTANCE_SIGNATURE={best}")
    }
}

fn restart_shell<R: Runner>(run: &R, shell_path: &str) -> Result<(), String> {
    if run.run("sv", &["restart", shell_path]).is_ok() {
        return Ok(());
    }
    if run.run("pkill", &["-x", "quickshell"]).is_ok() {
        return Ok(());
    }
    if run.run("pgrep", &["-x", "quickshell"]).is_err() {
        return Err("the desktop shell is not running".into());
    }
    Err("timeout: run: quickshell".into())
}

pub fn refresh_main<W: Write, E: Write, R: Runner>(out: &mut W, err_out: &mut E, run: &R) -> i32 {
    let mut code = EXIT_OK;
    let svc_dir = user_service_dir();
    match sync_user_services(&services_src(), &svc_dir) {
        Err(err) => {
            let _ = writeln!(err_out, "services:   not synced: {err}");
            code = EXIT_FAIL;
        }
        Ok(n) => {
            let _ = writeln!(out, "services:   {n} synced");
        }
    }
    if let Err(err) = write_shell_look() {
        let _ = writeln!(err_out, "look:       not written: {err}");
    }
    let env = hyprland_env();
    let have_compositor = !env.is_empty();
    if !have_compositor {
        let _ = writeln!(out, "compositor: no desktop session; skipped");
    } else if let Err(err) = run.run("env", &[&env, "hyprctl", "reload"]) {
        let _ = writeln!(err_out, "compositor: not reloaded: {}", reason(&err));
        code = EXIT_FAIL;
    } else {
        let _ = writeln!(out, "compositor: reloaded");
    }
    clear_shell_crash_count();
    let shell_path = Path::new(&svc_dir).join(RELOAD_SHELL_SERVICE);
    if !have_compositor {
        let _ = writeln!(out, "shell:      no desktop session; skipped");
    } else {
        match restart_shell(run, shell_path.to_str().unwrap_or("")) {
            Ok(()) => {
                let _ = writeln!(out, "shell:      restarted");
            }
            Err(err) if err == "the desktop shell is not running" => {
                let _ = writeln!(out, "shell:      not running; nothing to restart");
            }
            Err(err) => {
                let _ = writeln!(err_out, "shell:      not restarted: {err}");
                code = EXIT_FAIL;
            }
        }
    }
    let mut restarted = Vec::new();
    for d in REFRESH_DAEMONS {
        let p = Path::new(&svc_dir).join(d);
        if run.run("sv", &["status", p.to_str().unwrap_or("")]).is_err() {
            continue;
        }
        if let Err(err) = run.run("sv", &["restart", p.to_str().unwrap_or("")]) {
            let _ = writeln!(err_out, "daemon:     {d} not restarted: {}", reason(&err));
            code = EXIT_FAIL;
            continue;
        }
        restarted.push(*d);
    }
    if !restarted.is_empty() {
        let _ = writeln!(out, "daemons:    restarted {}", restarted.join(", "));
    }
    let _ = run.run(
        "notify-send",
        &[
            "-a",
            "Toren",
            "-i",
            "/usr/share/toren/branding/toren-logo.svg",
            "Toren updated",
            "The desktop was refreshed with the latest changes.",
        ],
    );
    let _ = look_path;
    code
}

pub fn refresh_as_sudo_user() -> i32 {
    let name = env::var("SUDO_USER").unwrap_or_default();
    if name.is_empty() || name == "root" {
        println!("refresh: run as root with no SUDO_USER; no session to refresh");
        return EXIT_OK;
    }
    let home = format!("/home/{name}");
    let uid = std::fs::metadata(&home)
        .ok()
        .map(|m| {
            use std::os::unix::fs::MetadataExt;
            m.uid()
        })
        .unwrap_or(0);
    let mut cmd = Command::new("sudo");
    cmd.args([
        "-u",
        &name,
        "env",
        &format!("HOME={home}"),
        &format!("XDG_RUNTIME_DIR=/run/user/{uid}"),
        &format!("DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/{uid}/bus"),
        &self_path(),
        "refresh",
    ])
    .stdout(Stdio::inherit())
    .stderr(Stdio::inherit());
    match cmd.status() {
        Ok(s) if s.success() => EXIT_OK,
        _ => EXIT_FAIL,
    }
}

pub fn toren_refresh(args: &[String]) -> i32 {
    if !args.is_empty() {
        if args[0] == "-h" || args[0] == "--help" {
            print!("{REFRESH_USAGE}");
            return EXIT_OK;
        }
        eprint!("{REFRESH_USAGE}");
        return EXIT_USAGE;
    }
    if euid() == 0 {
        return refresh_as_sudo_user();
    }
    refresh_main(
        &mut std::io::stdout(),
        &mut std::io::stderr(),
        &exec(Duration::from_secs(20)),
    )
}
