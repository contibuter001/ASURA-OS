//! Firmware, cleanup, reboot notices, and update notifications.

use std::env;
use std::fs;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::Mutex;

use crate::helpers::{home_dir, look_path, EXIT_FAIL, EXIT_NO_MATCH, EXIT_OK, EXIT_USAGE};
use crate::sys::{run_privileged, self_path};

pub const FIRMWARE_USAGE: &str = r#"Usage: toren firmware [check | update]

Device firmware (laptop, SSD, dock, keyboard...) from the vendors' service, through fwupd.

  check    refresh the list and show available updates (the default)
  update   install them; some apply at the next reboot
"#;

pub const CLEAN_USAGE: &str = r#"Usage: toren clean

Removes packages nothing needs any more (installed only as dependencies of
something since removed) and the downloaded package files in the cache. XBPS
lists what it will remove and asks before it does. Kernels are left alone.
"#;

static MODULES_DIR: Mutex<String> = Mutex::new(String::new());
static BOOTED: Mutex<Option<fn() -> String>> = Mutex::new(None);
static NOTIFY: Mutex<Option<fn(&str, &str) -> Result<(), String>>> = Mutex::new(None);
static CHECK: Mutex<Option<fn() -> (String, i32)>> = Mutex::new(None);
static FWUPD: Mutex<Option<fn(&[&str]) -> Result<i32, String>>> = Mutex::new(None);
static CLEAN_PRIV: Mutex<Option<fn(&[&str]) -> Result<(), String>>> = Mutex::new(None);

pub fn set_modules_dir(dir: &str) {
    *MODULES_DIR.lock().unwrap_or_else(|e| e.into_inner()) = dir.to_string();
}

pub fn set_booted_kernel(f: Option<fn() -> String>) {
    *BOOTED.lock().unwrap_or_else(|e| e.into_inner()) = f;
}

pub fn set_notify_send(f: Option<fn(&str, &str) -> Result<(), String>>) {
    *NOTIFY.lock().unwrap_or_else(|e| e.into_inner()) = f;
}

pub fn set_update_check_output(f: Option<fn() -> (String, i32)>) {
    *CHECK.lock().unwrap_or_else(|e| e.into_inner()) = f;
}

pub fn set_fwupd_run(f: Option<fn(&[&str]) -> Result<i32, String>>) {
    *FWUPD.lock().unwrap_or_else(|e| e.into_inner()) = f;
}

pub fn set_clean_privileged(f: Option<fn(&[&str]) -> Result<(), String>>) {
    *CLEAN_PRIV.lock().unwrap_or_else(|e| e.into_inner()) = f;
}

fn modules_dir() -> String {
    let v = MODULES_DIR.lock().unwrap_or_else(|e| e.into_inner()).clone();
    if v.is_empty() {
        "/usr/lib/modules".into()
    } else {
        v
    }
}

fn booted_kernel() -> String {
    if let Some(f) = *BOOTED.lock().unwrap_or_else(|e| e.into_inner()) {
        return f();
    }
    Command::new("uname")
        .arg("-r")
        .output()
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_default()
}

fn compare_versions(v1: &str, v2: &str) -> i32 {
    let parse = |v: &str| -> Vec<i64> {
        v.split(|c: char| !c.is_ascii_digit())
            .filter(|s| !s.is_empty())
            .filter_map(|s| s.parse().ok())
            .collect()
    };
    let p1 = parse(v1);
    let p2 = parse(v2);
    let max_len = p1.len().max(p2.len());
    for i in 0..max_len {
        let n1 = p1.get(i).copied().unwrap_or(0);
        let n2 = p2.get(i).copied().unwrap_or(0);
        if n1 < n2 {
            return -1;
        }
        if n1 > n2 {
            return 1;
        }
    }
    0
}

pub fn newest_kernel(dir: &str) -> String {
    let Ok(entries) = fs::read_dir(dir) else {
        return String::new();
    };
    let mut kernels = Vec::new();
    for e in entries.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if e.path().is_dir() && name.chars().next().map(|c| c.is_ascii_digit()).unwrap_or(false) {
            kernels.push(name);
        }
    }
    kernels.sort_by(|a, b| {
        compare_versions(&a.replace('_', "."), &b.replace('_', ".")).cmp(&0)
    });
    kernels.last().cloned().unwrap_or_default()
}

pub fn reboot_needed() -> (String, bool) {
    let running = booted_kernel();
    let newest = newest_kernel(&modules_dir());
    if running.is_empty() || newest.is_empty() || running == newest {
        return (String::new(), false);
    }
    if compare_versions(&newest.replace('_', "."), &running.replace('_', ".")) <= 0 {
        return (String::new(), false);
    }
    (newest, true)
}

pub fn report_reboot_needed() {
    if let (newest, true) = reboot_needed() {
        println!(
            "\nReboot to use the new kernel ({newest}; running {}).",
            booted_kernel()
        );
    }
}

fn fwupd_run(args: &[&str]) -> Result<i32, String> {
    if let Some(f) = *FWUPD.lock().unwrap_or_else(|e| e.into_inner()) {
        return f(args);
    }
    let mut cmd = Command::new("fwupdmgr");
    cmd.args(args)
        .stdin(Stdio::inherit())
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit());
    match cmd.status() {
        Ok(s) => Ok(s.code().unwrap_or(1)),
        Err(err) => Err(err.to_string()),
    }
}

pub fn toren_firmware(args: &[String]) -> i32 {
    let mode = args.first().map(String::as_str).unwrap_or("check");
    if mode == "-h" || mode == "--help" {
        print!("{FIRMWARE_USAGE}");
        return EXIT_OK;
    }
    if look_path("fwupdmgr").is_none()
        && FWUPD.lock().unwrap_or_else(|e| e.into_inner()).is_none()
    {
        eprintln!("toren firmware: fwupd is not installed (sudo xbps-install -S fwupd)");
        return EXIT_FAIL;
    }
    match mode {
        "check" => {
            let _ = fwupd_run(&["refresh", "--force"]);
            match fwupd_run(&["get-updates"]) {
                Ok(2) => {
                    println!("firmware: everything is up to date");
                    EXIT_OK
                }
                Ok(0) => EXIT_OK,
                Ok(_) | Err(_) => EXIT_FAIL,
            }
        }
        "update" => match fwupd_run(&["update"]) {
            Ok(2) => {
                println!("firmware: nothing to update");
                EXIT_OK
            }
            Ok(0) => EXIT_OK,
            Ok(_) | Err(_) => EXIT_FAIL,
        },
        _ => {
            eprint!("{FIRMWARE_USAGE}");
            EXIT_USAGE
        }
    }
}

fn clean_privileged(args: &[&str]) -> Result<(), String> {
    if let Some(f) = *CLEAN_PRIV.lock().unwrap_or_else(|e| e.into_inner()) {
        return f(args);
    }
    run_privileged(args)
}

pub fn toren_clean(args: &[String]) -> i32 {
    if !args.is_empty() {
        print!("{CLEAN_USAGE}");
        if args[0] == "-h" || args[0] == "--help" {
            return EXIT_OK;
        }
        return EXIT_USAGE;
    }
    if look_path("xbps-remove").is_none()
        && CLEAN_PRIV.lock().unwrap_or_else(|e| e.into_inner()).is_none()
    {
        eprintln!("toren clean: xbps-remove is not installed");
        return EXIT_FAIL;
    }
    println!("==> Packages nothing needs any more");
    if let Err(err) = clean_privileged(&["xbps-remove", "-o"]) {
        eprintln!("toren clean: removing orphans: {err}");
        return EXIT_FAIL;
    }
    println!("==> The downloaded package cache");
    if let Err(err) = clean_privileged(&["xbps-remove", "-O"]) {
        eprintln!("toren clean: cleaning the cache: {err}");
        return EXIT_FAIL;
    }
    EXIT_OK
}

fn notify_send(title: &str, body: &str) -> Result<(), String> {
    if let Some(f) = *NOTIFY.lock().unwrap_or_else(|e| e.into_inner()) {
        return f(title, body);
    }
    Command::new("notify-send")
        .args(["-a", "Toren", "-i", "system-software-update", title, body])
        .status()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

fn update_check_output() -> (String, i32) {
    if let Some(f) = *CHECK.lock().unwrap_or_else(|e| e.into_inner()) {
        return f();
    }
    let out = Command::new(self_path()).args(["update", "--check"]).output();
    match out {
        Ok(o) => {
            let code = o.status.code().unwrap_or(EXIT_FAIL);
            let mut text = String::from_utf8_lossy(&o.stdout).into_owned();
            text.push_str(&String::from_utf8_lossy(&o.stderr));
            (text, code)
        }
        Err(_) => (String::new(), EXIT_FAIL),
    }
}

fn notify_state_dir() -> String {
    let mut base = env::var("XDG_STATE_HOME").unwrap_or_default();
    if base.is_empty() {
        base = Path::new(&home_dir())
            .join(".local/state")
            .to_string_lossy()
            .into();
    }
    Path::new(&base)
        .join("toren/notified")
        .to_string_lossy()
        .into()
}

fn notify_once(kind: &str, key: &str, title: &str, body: &str) {
    let dir = notify_state_dir();
    let path = Path::new(&dir).join(kind);
    if let Ok(b) = fs::read_to_string(&path) {
        if b.trim() == key {
            return;
        }
    }
    if notify_send(title, body).is_err() {
        return;
    }
    let _ = fs::create_dir_all(&dir);
    let _ = fs::write(path, format!("{key}\n"));
}

pub fn toren_notify_updates(_args: &[String]) -> i32 {
    let (out, code) = update_check_output();
    if code == EXIT_NO_MATCH {
        let mut line = String::new();
        for l in out.lines() {
            if l.contains("update available") {
                line = l.trim().to_string();
            }
        }
        if line.is_empty() {
            line = "update available".into();
        }
        notify_once(
            "update",
            &line,
            "A Toren update is available",
            &format!("Run toren update in a terminal. ({line})"),
        );
    }
    if let (newest, true) = reboot_needed() {
        notify_once(
            "reboot",
            &newest,
            "Reboot to finish updating",
            &format!("A new kernel ({newest}) is installed; it is used after a reboot."),
        );
    }
    EXIT_OK
}

pub fn toren_upkeep(args: &[String]) -> i32 {
    if args.is_empty() || matches!(args[0].as_str(), "-h" | "--help" | "help") {
        println!("Usage: toren upkeep [firmware | clean | notify-updates]");
        println!();
        println!("  firmware         check or install device firmware updates");
        println!("  clean            remove orphaned packages and the package cache");
        println!("  notify-updates   check once for an update or a needed reboot");
        return EXIT_OK;
    }
    match args[0].as_str() {
        "firmware" => toren_firmware(&args[1..]),
        "clean" => toren_clean(&args[1..]),
        "notify-updates" => toren_notify_updates(&args[1..]),
        other => {
            eprintln!("toren upkeep: unknown command {other:?}");
            EXIT_USAGE
        }
    }
}
