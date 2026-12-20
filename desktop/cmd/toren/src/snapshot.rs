//! System snapshots: read-only Btrfs snapshots of / in /.snapshots.

use std::fs;
use std::path::Path;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::helpers::{applied_commit, EXIT_FAIL, EXIT_OK, EXIT_USAGE};
use crate::sys::{euid, run_privileged};

pub const SNAPSHOT_USAGE: &str = r#"Usage: toren snapshot [list | create [--reason update|install|manual]]

System snapshots: read-only Btrfs snapshots of / in /.snapshots.

  list                  every snapshot, newest first, with its date, why it
                        was taken, and the ASURA commit it holds (the default)
  create                take one now (as root, through sudo); --reason names
                        it (default manual). The automatic kinds keep their
                        newest five; manual ones are never removed.

Restore one with: sudo toren rollback --system NAME
"#;

pub const SNAPSHOT_PRE_UPDATE: &str = "pre-update-";
pub const SNAPSHOT_PRE_INSTALL: &str = "pre-install-";
pub const SNAPSHOT_MANUAL: &str = "manual-";
const SNAPSHOT_STAMP: &str = "%Y%m%d-%H%M%S";
pub const KEEP_UPDATE_SNAPSHOTS: usize = 5;

static SNAP_DIR: Mutex<String> = Mutex::new(String::new());
static CREATE: Mutex<Option<fn(&str) -> Result<String, String>>> = Mutex::new(None);

pub fn set_snapshot_dir(dir: &str) {
    *SNAP_DIR.lock().unwrap_or_else(|e| e.into_inner()) = dir.to_string();
}

pub fn set_snapshot_create(f: Option<fn(&str) -> Result<String, String>>) {
    *CREATE.lock().unwrap_or_else(|e| e.into_inner()) = f;
}

pub fn snapshot_dir() -> String {
    let v = SNAP_DIR.lock().unwrap_or_else(|e| e.into_inner()).clone();
    if v.is_empty() {
        "/.snapshots".into()
    } else {
        v
    }
}

pub fn toren_snapshot(args: &[String]) -> i32 {
    if args.is_empty() || args[0] == "list" {
        return print_snapshots(&snapshot_dir());
    }
    match args[0].as_str() {
        "-h" | "--help" | "help" => {
            print!("{SNAPSHOT_USAGE}");
            EXIT_OK
        }
        "create" => {
            let mut reason = "manual".to_string();
            let mut rest = args[1..].to_vec();
            while !rest.is_empty() {
                if rest[0] == "--reason" && rest.len() > 1 {
                    reason = rest[1].clone();
                    rest = rest[2..].to_vec();
                } else if let Some(v) = rest[0].strip_prefix("--reason=") {
                    reason = v.to_string();
                    rest = rest[1..].to_vec();
                } else {
                    eprint!("{SNAPSHOT_USAGE}");
                    return EXIT_USAGE;
                }
            }
            let prefix = match reason.as_str() {
                "update" => SNAPSHOT_PRE_UPDATE,
                "install" => SNAPSHOT_PRE_INSTALL,
                "manual" => SNAPSHOT_MANUAL,
                other => {
                    eprintln!("toren snapshot: unknown reason {other:?} (update, install or manual)");
                    return EXIT_USAGE;
                }
            };
            match create_btrfs_snapshot_as(prefix) {
                Err(err) => {
                    eprintln!("toren snapshot: {err}");
                    EXIT_FAIL
                }
                Ok(path) if path.is_empty() => {
                    println!("no snapshot: / is not Btrfs, or btrfs-progs is not installed");
                    EXIT_OK
                }
                Ok(path) => {
                    println!("system snapshot: {path}");
                    if prefix != SNAPSHOT_MANUAL {
                        prune_btrfs_snapshots(
                            Path::new(&path)
                                .parent()
                                .and_then(|p| p.to_str())
                                .unwrap_or(&snapshot_dir()),
                            KEEP_UPDATE_SNAPSHOTS,
                        );
                    }
                    EXIT_OK
                }
            }
        }
        _ => {
            eprint!("{SNAPSHOT_USAGE}");
            EXIT_USAGE
        }
    }
}

pub fn print_snapshots(dir: &str) -> i32 {
    match list_snapshots_in(dir) {
        Err(err) => {
            eprintln!("toren snapshot: {err}");
            EXIT_FAIL
        }
        Ok(snaps) if snaps.is_empty() => {
            println!("no system snapshots in {dir}");
            EXIT_OK
        }
        Ok(snaps) => {
            for name in snaps {
                println!("  {}", describe_snapshot(dir, &name));
            }
            EXIT_OK
        }
    }
}

pub fn describe_snapshot(dir: &str, name: &str) -> String {
    let mut when = String::new();
    let mut why = "taken by hand or by another tool".to_string();
    for (prefix, reason) in [
        (SNAPSHOT_PRE_UPDATE, "before a system update"),
        (SNAPSHOT_PRE_INSTALL, "before installing or removing packages"),
        (SNAPSHOT_MANUAL, "taken by hand"),
    ] {
        if let Some(stamp) = name.strip_prefix(prefix) {
            why = reason.to_string();
            if let Some(formatted) = parse_stamp(stamp) {
                when = formatted;
            }
        }
    }
    if when.is_empty() {
        if let Ok(info) = fs::metadata(Path::new(dir).join(name)) {
            if let Ok(mtime) = info.modified() {
                when = format_local(mtime);
            }
        }
    }
    let mut line = format!("{name:<32} {when:<16} {why}");
    let commit = applied_commit(&Path::new(dir).join(name).to_string_lossy());
    if !commit.is_empty() {
        let short = if commit.len() > 8 { &commit[..8] } else { &commit };
        line.push_str(&format!(" (ASURA {short})"));
    }
    line
}

fn parse_stamp(stamp: &str) -> Option<String> {
    if stamp.len() != 15 || stamp.as_bytes().get(8) != Some(&b'-') {
        return None;
    }
    let y = stamp.get(0..4)?;
    let mo = stamp.get(4..6)?;
    let d = stamp.get(6..8)?;
    let h = stamp.get(9..11)?;
    let mi = stamp.get(11..13)?;
    Some(format!("{y}-{mo}-{d} {h}:{mi}"))
}

fn format_local(t: SystemTime) -> String {
    let secs = t.duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0) as libc::time_t;
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    unsafe { libc::localtime_r(&secs, &mut tm) };
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}",
        tm.tm_year + 1900,
        tm.tm_mon + 1,
        tm.tm_mday,
        tm.tm_hour,
        tm.tm_min
    )
}

pub fn snapshot_sort_key(name: &str) -> String {
    for prefix in [SNAPSHOT_PRE_UPDATE, SNAPSHOT_PRE_INSTALL, SNAPSHOT_MANUAL] {
        if let Some(stamp) = name.strip_prefix(prefix) {
            return format!("1{stamp}");
        }
    }
    format!("0{name}")
}

pub fn list_snapshots_in(dir: &str) -> Result<Vec<String>, String> {
    let entries = match fs::read_dir(dir) {
        Ok(e) => e,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => return Err(err.to_string()),
    };
    let mut snaps = Vec::new();
    for entry in entries.flatten() {
        if entry.path().is_dir() {
            snaps.push(entry.file_name().to_string_lossy().into_owned());
        }
    }
    snaps.sort_by(|a, b| snapshot_sort_key(b).cmp(&snapshot_sort_key(a)));
    Ok(snaps)
}

pub fn list_btrfs_snapshots() -> Result<Vec<String>, String> {
    list_snapshots_in(&snapshot_dir())
}

pub fn old_snapshots(names: &[String], prefix: &str, keep: usize) -> Vec<String> {
    let mut matching: Vec<String> = names
        .iter()
        .filter(|n| n.starts_with(prefix))
        .cloned()
        .collect();
    matching.sort();
    if matching.len() <= keep {
        return Vec::new();
    }
    matching[..matching.len() - keep].to_vec()
}

pub fn old_update_snapshots(names: &[String], keep: usize) -> Vec<String> {
    old_snapshots(names, SNAPSHOT_PRE_UPDATE, keep)
}

pub fn prune_btrfs_snapshots(dir: &str, keep: usize) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut names = Vec::new();
    for entry in entries.flatten() {
        if entry.path().is_dir() {
            names.push(entry.file_name().to_string_lossy().into_owned());
        }
    }
    for prefix in [SNAPSHOT_PRE_UPDATE, SNAPSHOT_PRE_INSTALL] {
        for name in old_snapshots(&names, prefix, keep) {
            let path = Path::new(dir).join(&name);
            let mut args = vec!["btrfs", "subvolume", "delete", path.to_str().unwrap_or("")];
            let result = if euid() != 0 {
                run_privileged(&args)
            } else {
                run_privileged(&args)
            };
            let _ = &mut args;
            if let Err(err) = result {
                eprintln!("toren: removing old snapshot {name}: {err}");
                continue;
            }
            println!("removed old system snapshot: {name}");
        }
    }
}

pub fn is_btrfs_root() -> bool {
    if let Ok(data) = fs::read_to_string("/proc/mounts") {
        for line in data.lines() {
            let fields: Vec<&str> = line.split_whitespace().collect();
            if fields.len() >= 3 && fields[1] == "/" && fields[2] == "btrfs" {
                return true;
            }
        }
        return false;
    }
    std::process::Command::new("stat")
        .args(["-f", "-c", "%T", "/"])
        .output()
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim() == "btrfs")
        .unwrap_or(false)
}

pub fn create_btrfs_snapshot() -> Result<String, String> {
    create_btrfs_snapshot_as(SNAPSHOT_PRE_UPDATE)
}

pub fn create_btrfs_snapshot_as(prefix: &str) -> Result<String, String> {
    if let Some(f) = *CREATE.lock().unwrap_or_else(|e| e.into_inner()) {
        return f(prefix);
    }
    if !is_btrfs_root() {
        return Ok(String::new());
    }
    if crate::helpers::look_path("btrfs").is_none() {
        return Ok(String::new());
    }
    let snap_dir = snapshot_dir();
    let stamp = local_stamp();
    let snap_name = format!("{prefix}{stamp}");
    let snap_path = Path::new(&snap_dir).join(&snap_name);
    let _ = run_privileged(&["mkdir", "-p", &snap_dir]);
    let path = snap_path.to_string_lossy().into_owned();
    run_privileged(&["btrfs", "subvolume", "snapshot", "-r", "/", &path])?;
    Ok(path)
}

fn local_stamp() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0) as libc::time_t;
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    unsafe { libc::localtime_r(&secs, &mut tm) };
    let _ = SNAPSHOT_STAMP;
    format!(
        "{:04}{:02}{:02}-{:02}{:02}{:02}",
        tm.tm_year + 1900,
        tm.tm_mon + 1,
        tm.tm_mday,
        tm.tm_hour,
        tm.tm_min,
        tm.tm_sec
    )
}
