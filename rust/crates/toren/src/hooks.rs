//! User extension hooks. CLI name `hooks` is Phase 2A; `hook` stays deferred.

use std::env;
use std::fs;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::helpers::{home_dir, EXIT_FAIL, EXIT_OK, EXIT_USAGE};

pub const HOOK_USAGE: &str = r#"Usage: toren hook run EVENT [KEY=VAL ...] | toren hook list [EVENT]

Runs user hook scripts from ~/.config/toren/hooks/<event>/ in name order.

Supported Events:
  pre-update      runs before toren update begins updating packages
  post-update     runs after toren update completes successfully
  post-theme      runs after toren theme applies a new wallpaper or colours
  post-login      runs upon graphical desktop session login

Environment Variables passed to hooks:
  ASURA_EVENT     the event name being fired
  ASURA_HOOK_DIR  the directory holding the executed hooks
  ASURA_USER      the desktop user name

Hooks are executed with a 30s timeout and logged to ~/.local/state/toren/hooks.log.
A failing hook is reported and never aborts Toren's internal workflows.
"#;

const VALID: &[&str] = &["pre-update", "post-update", "post-theme", "post-login"];

pub fn hooks_base_dir() -> String {
    let base = env::var("XDG_CONFIG_HOME").unwrap_or_else(|_| {
        Path::new(&home_dir()).join(".config").to_string_lossy().into()
    });
    Path::new(&base).join("toren/hooks").to_string_lossy().into()
}

pub fn hooks_log_path() -> String {
    let base = env::var("XDG_STATE_HOME").unwrap_or_else(|_| {
        Path::new(&home_dir())
            .join(".local/state")
            .to_string_lossy()
            .into()
    });
    Path::new(&base)
        .join("toren/hooks.log")
        .to_string_lossy()
        .into()
}

pub fn toren_hooks(args: &[String]) -> i32 {
    if args.is_empty() {
        eprint!("{HOOK_USAGE}");
        return EXIT_USAGE;
    }
    match args[0].as_str() {
        "list" => {
            let event = args.get(1).map(String::as_str).unwrap_or("");
            hook_list(event)
        }
        "run" => {
            if args.len() < 2 {
                eprintln!("toren hook run: missing event name");
                eprint!("{HOOK_USAGE}");
                return EXIT_USAGE;
            }
            let mut extra = Vec::new();
            for kv in &args[2..] {
                if let Some((k, v)) = kv.split_once('=') {
                    extra.push((k.to_string(), v.to_string()));
                }
            }
            let refs: Vec<(&str, &str)> = extra.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
            run_user_hooks(&args[1], &refs);
            EXIT_OK
        }
        other => {
            eprintln!("toren hook: unknown subcommand {other:?}\n");
            eprint!("{HOOK_USAGE}");
            EXIT_USAGE
        }
    }
}

fn hook_list(filter_event: &str) -> i32 {
    let base = hooks_base_dir();
    let mut events: Vec<&str> = VALID.to_vec();
    if !filter_event.is_empty() {
        if !VALID.contains(&filter_event) {
            eprintln!("toren hook list: unknown event {filter_event:?}");
            return EXIT_FAIL;
        }
        events = vec![filter_event];
    }
    let mut found_any = false;
    for ev in events {
        let dir = Path::new(&base).join(ev);
        let Ok(entries) = fs::read_dir(&dir) else { continue };
        let list: Vec<_> = entries.flatten().collect();
        if list.is_empty() {
            continue;
        }
        found_any = true;
        println!("Event {ev:?} ({}):", dir.display());
        for e in list {
            let exec_mark = e
                .metadata()
                .ok()
                .filter(|m| m.permissions().mode() & 0o111 != 0)
                .map(|_| " [executable]")
                .unwrap_or("");
            println!("  - {}{exec_mark}", e.file_name().to_string_lossy());
        }
    }
    if !found_any {
        println!("No user hooks installed in {base}");
    }
    EXIT_OK
}

pub fn run_user_hooks(event: &str, extra_env: &[(&str, &str)]) {
    if !VALID.contains(&event) {
        eprintln!("toren hook: unsupported event {event:?}");
        return;
    }
    let dir = Path::new(&hooks_base_dir()).join(event);
    let Ok(entries) = fs::read_dir(&dir) else { return };
    let mut scripts = Vec::new();
    for entry in entries.flatten() {
        if entry.path().is_dir() {
            continue;
        }
        if let Ok(meta) = entry.metadata() {
            if meta.permissions().mode() & 0o111 != 0 {
                scripts.push(entry.path());
            }
        }
    }
    scripts.sort();
    if scripts.is_empty() {
        return;
    }
    let mut user = env::var("USER").unwrap_or_default();
    if let Ok(sudo) = env::var("SUDO_USER") {
        if !sudo.is_empty() {
            user = sudo;
        }
    }
    let log_file = hooks_log_path();
    let _ = fs::create_dir_all(Path::new(&log_file).parent().unwrap_or(Path::new(".")));
    for script in scripts {
        let name = script
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        let mut cmd = if crate::sys::euid() == 0 {
            if let Ok(sudo) = env::var("SUDO_USER") {
                if !sudo.is_empty() {
                    let mut c = Command::new("su");
                    c.args(["-c", script.to_str().unwrap_or(""), &sudo]);
                    c
                } else {
                    Command::new(&script)
                }
            } else {
                Command::new(&script)
            }
        } else {
            Command::new(&script)
        };
        cmd.env("ASURA_EVENT", event)
            .env("ASURA_HOOK_DIR", &dir)
            .env("ASURA_USER", &user)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        for (k, v) in extra_env {
            cmd.env(k, v);
        }
        let child = cmd.spawn();
        let (out, err) = match child {
            Ok(mut child) => {
                let start = std::time::Instant::now();
                loop {
                    match child.try_wait() {
                        Ok(Some(status)) => {
                            let mut stdout = Vec::new();
                            let mut stderr = Vec::new();
                            if let Some(mut s) = child.stdout.take() {
                                let _ = std::io::Read::read_to_end(&mut s, &mut stdout);
                            }
                            if let Some(mut s) = child.stderr.take() {
                                let _ = std::io::Read::read_to_end(&mut s, &mut stderr);
                            }
                            stdout.extend(stderr);
                            let err = if status.success() {
                                None
                            } else {
                                Some(format!("exit status {}", status.code().unwrap_or(1)))
                            };
                            break (stdout, err);
                        }
                        Ok(None) if start.elapsed() > Duration::from_secs(30) => {
                            let _ = child.kill();
                            let _ = child.wait();
                            break (Vec::new(), Some("timeout".into()));
                        }
                        Ok(None) => std::thread::sleep(Duration::from_millis(20)),
                        Err(e) => break (Vec::new(), Some(e.to_string())),
                    }
                }
            }
            Err(e) => (Vec::new(), Some(e.to_string())),
        };
        let ts = now_stamp();
        let status_str = match &err {
            None => "SUCCESS".to_string(),
            Some(e) => {
                eprintln!("toren hook [{event}]: {name} failed: {e}");
                format!("FAILED ({e})")
            }
        };
        let mut log_line = format!("[{ts}] [{event}] {name} -> {status_str}\n");
        if !out.is_empty() {
            log_line.push_str(&format!(
                "  Output: {}\n",
                String::from_utf8_lossy(&out).trim()
            ));
        }
        if let Ok(mut f) = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .write(true)
            .open(&log_file)
        {
            let _ = f.write_all(log_line.as_bytes());
        }
    }
}

fn now_stamp() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let t = secs as libc::time_t;
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    unsafe { libc::localtime_r(&t, &mut tm) };
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
        tm.tm_year + 1900,
        tm.tm_mon + 1,
        tm.tm_mday,
        tm.tm_hour,
        tm.tm_min,
        tm.tm_sec
    )
}
