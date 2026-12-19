use crate::hooks;
use crate::paths::{desktop_shell_root, shell_root};
use crate::sounds::look_path;
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::Command;
use std::sync::Mutex;
use std::thread;
use std::time::{Duration, Instant};

pub const FRAME_BAR_MENU_IDS: &[&str] = &[
    "quick-settings",
    "theme",
    "wallpaper",
    "weather",
    "notifications",
];

pub fn menu_id(cmd: &str) -> Option<String> {
    let fields: Vec<&str> = cmd.split_whitespace().collect();
    if fields.len() != 2 || fields[0] != "menu" {
        return None;
    }
    let id = fields[1];
    let base = id.split('#').next().unwrap_or(id);
    if FRAME_BAR_MENU_IDS.contains(&base) {
        Some(id.to_string())
    } else {
        None
    }
}

pub fn valid_session_id(id: &str) -> bool {
    if id.is_empty() {
        return false;
    }
    id.chars()
        .all(|r| r.is_ascii_alphanumeric() || r == '_' || r == '.' || r == '-')
}

pub fn voxtype_record(verb: &str) {
    if look_path("voxtype").is_none() {
        return;
    }
    if let Ok(mut child) = Command::new("voxtype").args(["record", verb]).spawn() {
        thread::spawn(move || {
            let _ = child.wait();
        });
    }
}

pub fn dictation_ready() -> bool {
    if look_path("voxtype").is_none() {
        return false;
    }
    Command::new("systemctl")
        .args(["--user", "is-active", "--quiet", "voxtype.service"])
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

pub fn with_wayland_display(mut env: Vec<(String, String)>) -> Vec<(String, String)> {
    if env.iter().any(|(k, _)| k == "WAYLAND_DISPLAY") {
        return env;
    }
    let rt = std::env::var("XDG_RUNTIME_DIR").unwrap_or_default();
    if let Ok(entries) = fs::read_dir(&rt) {
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if name.starts_with("wayland-") && !name.ends_with(".lock") {
                env.push(("WAYLAND_DISPLAY".into(), name));
                break;
            }
        }
    }
    env
}

fn current_env() -> Vec<(String, String)> {
    std::env::vars().collect()
}

pub fn ipc_call_n(path: &str, target: &str, fn_name: &str, args: &[String]) -> String {
    let mut argv = vec![
        "ipc".into(),
        "-p".into(),
        path.into(),
        "call".into(),
        target.into(),
        fn_name.into(),
    ];
    argv.extend(args.iter().cloned());
    let mut last_out = String::new();
    let mut last_err = String::new();
    for _ in 0..10 {
        let mut cmd = Command::new("quickshell");
        cmd.args(&argv);
        cmd.env_clear();
        for (k, v) in with_wayland_display(current_env()) {
            cmd.env(k, v);
        }
        match cmd.output() {
            Ok(out) if out.status.success() => return "ok".into(),
            Ok(out) => {
                last_out = String::from_utf8_lossy(&out.stdout).trim().to_string();
                if last_out.is_empty() {
                    last_out = String::from_utf8_lossy(&out.stderr).trim().to_string();
                }
                last_err = format!("{}", out.status);
            }
            Err(e) => last_err = e.to_string(),
        }
        thread::sleep(Duration::from_millis(150));
    }
    let msg = if last_out.is_empty() { last_err } else { last_out };
    format!("err quickshell ipc {target}.{fn_name}: {msg}")
}

pub fn shell_ipc_default(fn_name: &str, args: &[String]) -> String {
    ipc_call_n(&shell_root(), "shell", fn_name, args)
}

pub fn lock_shell_call_default(verb: &str) -> Result<String, String> {
    let mut cmd = Command::new("quickshell");
    cmd.args([
        "ipc",
        "-p",
        &desktop_shell_root(),
        "call",
        "lock",
        verb,
    ]);
    cmd.env_clear();
    for (k, v) in with_wayland_display(current_env()) {
        cmd.env(k, v);
    }
    let out = cmd.output().map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

pub fn lock_shell_ask(verb: &str, timeout: Duration) -> (String, bool) {
    let verb = verb.to_string();
    let (tx, rx) = std::sync::mpsc::channel();
    thread::spawn(move || {
        let _ = tx.send(hooks::lock_shell_call(&verb));
    });
    match rx.recv_timeout(timeout) {
        Ok(Ok(out)) => (out, true),
        _ => (String::new(), false),
    }
}

fn proc_comm_is(pid: &str, name: &str) -> bool {
    fs::read_to_string(format!("/proc/{pid}/comm"))
        .map(|s| s.trim() == name)
        .unwrap_or(false)
}

fn owned_by(path: &str, uid: u32) -> bool {
    fs::metadata(path).map(|m| m.uid() == uid).unwrap_or(false)
}

pub fn hyprlock_running() -> bool {
    let Ok(ents) = fs::read_dir("/proc") else {
        return false;
    };
    let uid = unsafe { libc::getuid() };
    for e in ents.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if name.parse::<u32>().is_err() {
            continue;
        }
        if proc_comm_is(&name, "hyprlock") && owned_by(&format!("/proc/{name}"), uid) {
            return true;
        }
    }
    false
}

pub fn toren_lock_process_running() -> bool {
    let Ok(ents) = fs::read_dir("/proc") else {
        return false;
    };
    let uid = unsafe { libc::getuid() };
    for e in ents.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if name.parse::<u32>().is_err() {
            continue;
        }
        let Ok(b) = fs::read(format!("/proc/{name}/cmdline")) else {
            continue;
        };
        if !String::from_utf8_lossy(&b).contains("toren-lock/shell.qml") {
            continue;
        }
        if owned_by(&format!("/proc/{name}"), uid) {
            return true;
        }
    }
    false
}

pub fn spawn_toren_lock() -> Result<(), String> {
    let bin = std::env::var("TOREN_LOCK_BIN").ok().filter(|s| !s.is_empty());
    let bin = match bin {
        Some(b) => b,
        None => look_path("toren-lock").ok_or_else(|| "toren-lock is not installed".to_string())?,
    };
    let mut cmd = Command::new(bin);
    cmd.env_clear();
    for (k, v) in with_wayland_display(current_env()) {
        cmd.env(k, v);
    }
    unsafe {
        cmd.pre_exec(|| {
            libc::setsid();
            Ok(())
        });
    }
    let mut child = cmd.spawn().map_err(|e| e.to_string())?;
    thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

pub fn spawn_locker() -> Result<(), String> {
    let bin = look_path("hyprlock").ok_or_else(|| "hyprlock is not installed".to_string())?;
    let home = std::env::var("HOME").unwrap_or_default();
    let mut argv = Vec::new();
    for conf in [
        format!("{home}/.config/toren/hyprland/hyprlock.conf"),
        "/usr/share/toren/hyprland/hyprlock.conf".into(),
    ] {
        if Path::new(&conf).exists() {
            argv = vec!["-c".into(), conf];
            break;
        }
    }
    let mut cmd = Command::new(bin);
    cmd.args(&argv);
    unsafe {
        cmd.pre_exec(|| {
            libc::setsid();
            Ok(())
        });
    }
    let mut child = cmd.spawn().map_err(|e| e.to_string())?;
    thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

fn wait_locked(running: &dyn Fn() -> bool, name: &str) -> Result<(), String> {
    let timing = hooks::lock_timing();
    let deadline = Instant::now() + Duration::from_millis(timing.wait_ms);
    loop {
        if running() {
            thread::sleep(Duration::from_millis(timing.settle_ms));
            if running() {
                return Ok(());
            }
            return Err(format!("{name} exited right after starting"));
        }
        if Instant::now() >= deadline {
            return Err(format!("{name} did not start before the deadline"));
        }
        thread::sleep(Duration::from_millis(timing.poll_ms));
    }
}

pub fn shell_lock(deadline: Instant) -> bool {
    let timeout = Duration::from_millis(hooks::lock_timing().shell_timeout_ms);
    if !lock_shell_ask("activate", timeout).1 {
        return false;
    }
    loop {
        if hooks::lock_process_running() || hooks::toren_lock_running() {
            return true;
        }
        let (out, ok) = lock_shell_ask("locked", timeout);
        if ok && out == "true" {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        thread::sleep(Duration::from_millis(hooks::lock_timing().poll_ms));
    }
}

static LOCK_REQUEST: Mutex<()> = Mutex::new(());

pub fn ensure_session_locked(deadline: Instant) -> Result<(), String> {
    let _g = LOCK_REQUEST.lock().unwrap();
    if hooks::lock_process_running() || hooks::toren_lock_running() {
        return Ok(());
    }
    if Instant::now() >= deadline {
        return Err("lock deadline already expired".into());
    }
    if hooks::toren_lock_starter().is_ok() {
        if wait_locked(&|| hooks::toren_lock_running(), "toren-lock").is_ok() {
            return Ok(());
        }
    }
    let wait = Duration::from_millis(hooks::lock_timing().wait_ms);
    if shell_lock(Instant::now() + wait) {
        return Ok(());
    }
    hooks::lock_starter()?;
    wait_locked(&|| hooks::lock_process_running(), "hyprlock")
}

pub fn lock_session() -> String {
    let wait = Duration::from_millis(hooks::lock_timing().wait_ms);
    match ensure_session_locked(Instant::now() + wait) {
        Ok(()) => "ok".into(),
        Err(e) => format!("err lock: {e}"),
    }
}

pub fn is_locked() -> bool {
    if hooks::lock_process_running() || hooks::toren_lock_running() {
        return true;
    }
    let timeout = Duration::from_millis(hooks::lock_timing().shell_timeout_ms);
    let (out, ok) = lock_shell_ask("locked", timeout);
    ok && out == "true"
}
