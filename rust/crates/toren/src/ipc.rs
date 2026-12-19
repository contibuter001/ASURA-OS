//! `toren ipc` — call the running shell.

use std::env;
use std::fs;
use std::path::Path;
use std::process::Command;
use std::sync::Mutex;

use crate::helpers::{look_path, EXIT_FAIL, EXIT_OK, EXIT_USAGE};
use crate::usage::IPC_USAGE;

type IpcExec = fn(&[String]) -> Result<(), String>;

fn default_ipc_exec(cmdline: &[String]) -> Result<(), String> {
    if cmdline.is_empty() {
        return Err("empty command".into());
    }
    let status = Command::new(&cmdline[0])
        .args(&cmdline[1..])
        .status()
        .map_err(|e| e.to_string())?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("exit {}", status.code().unwrap_or(1)))
    }
}

static IPC_EXEC: Mutex<IpcExec> = Mutex::new(default_ipc_exec);

pub fn set_ipc_exec(exec: IpcExec) {
    *IPC_EXEC.lock().unwrap_or_else(|e| e.into_inner()) = exec;
}

pub fn reset_ipc_exec() {
    set_ipc_exec(default_ipc_exec);
}

pub fn toren_ipc(args: &[String]) -> i32 {
    if args.is_empty() || args[0] != "call" {
        eprint!("{IPC_USAGE}");
        return EXIT_USAGE;
    }
    let rest = &args[1..];
    if rest.len() < 2 {
        eprintln!("toren ipc call: needs TARGET and FUNCTION");
        return EXIT_USAGE;
    }
    let path = match find_shell_config() {
        Ok(path) => path,
        Err(err) => {
            eprintln!("toren ipc: {err}");
            return EXIT_FAIL;
        }
    };
    ensure_ipc_env();
    let mut cmdline = vec![
        "quickshell".into(),
        "ipc".into(),
        "--path".into(),
        path,
        "--any-display".into(),
        "call".into(),
        rest[0].clone(),
        rest[1].clone(),
    ];
    cmdline.extend(rest[2..].iter().cloned());
    let exec = *IPC_EXEC.lock().unwrap_or_else(|e| e.into_inner());
    if let Err(err) = exec(&cmdline) {
        eprintln!("toren ipc: the call did not reach the shell: {err}");
        return EXIT_FAIL;
    }
    EXIT_OK
}

pub fn ensure_ipc_env() {
    let runtime_dir = env::var("XDG_RUNTIME_DIR").unwrap_or_else(|_| {
        format!("/run/user/{}", unsafe { libc::getuid() })
    });
    if env::var("WAYLAND_DISPLAY").unwrap_or_default().is_empty() {
        if let Ok(entries) = fs::read_dir(&runtime_dir) {
            let mut matches: Vec<_> = entries
                .flatten()
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .filter(|name| name.starts_with("wayland-") && name[8..].chars().all(|c| c.is_ascii_digit()) && name.len() > 8)
                .collect();
            matches.sort();
            if let Some(first) = matches.first() {
                env::set_var("WAYLAND_DISPLAY", first);
            }
        }
    }
    if env::var("HYPRLAND_INSTANCE_SIGNATURE")
        .unwrap_or_default()
        .is_empty()
    {
        let hypr_dir = Path::new(&runtime_dir).join("hypr");
        if let Ok(entries) = fs::read_dir(hypr_dir) {
            let mut dirs: Vec<_> = entries.flatten().collect();
            for entry in dirs.drain(..).rev() {
                if entry.path().is_dir() && entry.file_name().to_string_lossy().contains('_') {
                    env::set_var(
                        "HYPRLAND_INSTANCE_SIGNATURE",
                        entry.file_name().to_string_lossy().as_ref(),
                    );
                    break;
                }
            }
        }
    }
}

pub fn find_shell_config() -> Result<String, String> {
    pick_shell_instance(&scan_shell_instances("/proc"))
}

pub fn scan_shell_instances(root: &str) -> Vec<String> {
    let entries = match fs::read_dir(root) {
        Ok(entries) => entries,
        Err(_) => return Vec::new(),
    };
    let mut paths = Vec::new();
    for entry in entries.flatten() {
        if !entry.path().is_dir() {
            continue;
        }
        let pid = entry.file_name().to_string_lossy().into_owned();
        if pid.is_empty() || !pid.chars().all(|c| c.is_ascii_digit()) {
            continue;
        }
        let data = match fs::read(Path::new(root).join(&pid).join("cmdline")) {
            Ok(data) => data,
            Err(_) => continue,
        };
        let text = String::from_utf8_lossy(&data);
        let trimmed = text.trim_end_matches('\0');
        let fields: Vec<&str> = if trimmed.is_empty() {
            Vec::new()
        } else {
            trimmed.split('\0').collect()
        };
        if fields.is_empty() || !fields[0].ends_with("quickshell") {
            continue;
        }
        let owned: Vec<String> = fields.iter().map(|s| s.to_string()).collect();
        if let Some(path) = quickshell_path_arg(&owned) {
            paths.push(path);
        }
    }
    paths
}

pub fn quickshell_path_arg(fields: &[String]) -> Option<String> {
    for (i, field) in fields.iter().enumerate() {
        if field == "-p" || field == "--path" {
            if i + 1 < fields.len() && !fields[i + 1].is_empty() {
                return Some(fields[i + 1].clone());
            }
        } else if let Some(value) = field.strip_prefix("--path=") {
            if !value.is_empty() {
                return Some(value.to_string());
            }
        }
    }
    None
}

pub fn pick_shell_instance(paths: &[String]) -> Result<String, String> {
    let mut shells = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for path in paths {
        if path.to_ascii_lowercase().ends_with(".qml") {
            continue;
        }
        if !seen.insert(path.clone()) {
            continue;
        }
        shells.push(path.clone());
    }
    match shells.len() {
        0 => Err("no instance of the shell is running; the call would reach nothing, so it is not made".into()),
        1 => Ok(shells[0].clone()),
        _ => {
            let preferred: Vec<_> = shells
                .iter()
                .filter(|p| p.to_ascii_lowercase().contains("/toren"))
                .cloned()
                .collect();
            match preferred.len() {
                1 => Ok(preferred[0].clone()),
                0 => Err(format!(
                    "several shells are running, and none of them is under a Toren tree; refusing to guess: {}",
                    shells.join(", ")
                )),
                _ => Err(format!(
                    "several Toren trees are running, and refusing to guess: {}",
                    preferred.join(", ")
                )),
            }
        }
    }
}

pub fn notify_shell() {
    if look_path("quickshell").is_none() {
        return;
    }
    let path = match find_shell_config() {
        Ok(path) => path,
        Err(_) => return,
    };
    let _ = Command::new("quickshell")
        .args(["ipc", "--path", &path, "call", "toren", "reloadSettings"])
        .status();
}
