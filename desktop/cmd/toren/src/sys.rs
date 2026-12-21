//! Shared privileged, git, HTTP, and stdout-capture helpers for Phase 2A.

use std::env;
use std::fmt;
use std::fs;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::Duration;

use crate::helpers::look_path;

pub fn euid() -> u32 {
    unsafe { libc::geteuid() as u32 }
}

pub fn uid() -> u32 {
    unsafe { libc::getuid() as u32 }
}

pub fn run_privileged(args: &[&str]) -> Result<(), String> {
    if args.is_empty() {
        return Err("no command".into());
    }
    let mut cmd = if euid() != 0 {
        let mut c = Command::new("sudo");
        c.args(args);
        c
    } else {
        let mut c = Command::new(args[0]);
        c.args(&args[1..]);
        c
    };
    cmd.stdin(Stdio::inherit())
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit());
    match cmd.status() {
        Ok(status) if status.success() => Ok(()),
        Ok(status) => Err(format!("{} exited {}", args[0], status.code().unwrap_or(1))),
        Err(err) => Err(err.to_string()),
    }
}

pub fn self_path() -> String {
    match env::current_exe() {
        Ok(p) => {
            let s = p.to_string_lossy();
            if let Some(stripped) = s.strip_suffix(" (deleted)") {
                if Path::new(stripped).exists() {
                    return stripped.to_string();
                }
                return "toren".into();
            }
            s.into_owned()
        }
        Err(_) => "toren".into(),
    }
}

static PKG_SUDO_OVERRIDE: Mutex<Option<Vec<String>>> = Mutex::new(None);

pub fn pkg_sudo_pick() -> Vec<String> {
    if let Ok(guard) = PKG_SUDO_OVERRIDE.lock() {
        if let Some(v) = guard.as_ref() {
            return v.clone();
        }
    }
    if euid() == 0 {
        return Vec::new();
    }
    if look_path("sudo").is_none() {
        return Vec::new();
    }
    vec!["sudo".into()]
}

pub fn set_pkg_sudo_pick(value: Option<Vec<String>>) {
    if let Ok(mut guard) = PKG_SUDO_OVERRIDE.lock() {
        *guard = value;
    }
}

pub fn sv_installed(pkg: &str) -> bool {
    Command::new("xbps-query")
        .arg(pkg)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

pub const SV_DEFINITIONS: &str = "/etc/sv";
pub const SV_ENABLED: &str = "/var/service";

pub fn git_out(repo_dir: &str, args: &[&str]) -> String {
    let output = repo_git(repo_dir, args).output();
    match output {
        Ok(out) if out.status.success() => String::from_utf8_lossy(&out.stdout).trim().to_string(),
        _ => String::new(),
    }
}

pub fn is_update_cache(repo_dir: &str) -> bool {
    repo_dir.ends_with(".cache/toren/source") || repo_dir == "/var/cache/toren/source"
}

pub fn short(sha: &str) -> String {
    if sha.len() > 8 {
        sha[..8].to_string()
    } else {
        sha.to_string()
    }
}

pub fn repo_git(repo_dir: &str, args: &[&str]) -> Command {
    let mut full = vec!["-c", "safe.directory=*", "-C", repo_dir];
    full.extend_from_slice(args);
    if euid() == 0 {
        if let Ok(meta) = fs::metadata(repo_dir) {
            use std::os::unix::fs::MetadataExt;
            if meta.uid() != 0 {
                let mut cmd = Command::new("sudo");
                cmd.arg("-u").arg(format!("#{}", meta.uid())).arg("git");
                cmd.args(&full);
                return cmd;
            }
        }
    }
    let mut cmd = Command::new("git");
    cmd.args(&full);
    cmd
}

pub fn check_applyable(repo_dir: &str, head: &str, target: &str) -> Result<(), String> {
    let want = git_out(repo_dir, &["rev-parse", target]);
    if want.is_empty() || head != want {
        return Err(format!(
            "{repo_dir} is at {}, not the checked commit {}; `toren update --force` applies it anyway",
            short(head),
            short(target)
        ));
    }
    let dirty = git_out(repo_dir, &["status", "--porcelain", "--untracked-files=no"]);
    if !dirty.is_empty() {
        return Err(format!(
            "{repo_dir} has local changes, which would run as root; commit or discard them, or `toren update --force`"
        ));
    }
    Ok(())
}

pub fn http_get(url: &str, headers: &[(&str, String)]) -> Result<(u16, Vec<u8>), String> {
    if url.starts_with("https://") {
        return http_get_curl(url, headers);
    }
    http_get_plain(url, headers)
}

fn http_get_curl(url: &str, headers: &[(&str, String)]) -> Result<(u16, Vec<u8>), String> {
    let mut cmd = Command::new("curl");
    cmd.args(["-sS", "-L", "--max-time", "10", "-w", "\n%{http_code}"]);
    for (k, v) in headers {
        cmd.arg("-H").arg(format!("{k}: {v}"));
    }
    cmd.arg(url);
    let out = cmd.output().map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).into_owned());
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let (body, code) = text.rsplit_once('\n').unwrap_or((text.as_ref(), "0"));
    let status: u16 = code.trim().parse().unwrap_or(0);
    Ok((status, body.as_bytes().to_vec()))
}

fn http_get_plain(url: &str, headers: &[(&str, String)]) -> Result<(u16, Vec<u8>), String> {
    let rest = url.strip_prefix("http://").ok_or_else(|| format!("unsupported URL {url}"))?;
    let (hostport, path) = match rest.split_once('/') {
        Some((h, p)) => (h, format!("/{p}")),
        None => (rest, "/".into()),
    };
    let (host, port) = match hostport.rsplit_once(':') {
        Some((h, p)) => (h, p.parse::<u16>().unwrap_or(80)),
        None => (hostport, 80),
    };
    let mut stream = TcpStream::connect((host, port)).map_err(|e| e.to_string())?;
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .map_err(|e| e.to_string())?;
    stream
        .set_write_timeout(Some(Duration::from_secs(10)))
        .map_err(|e| e.to_string())?;
    let mut req = format!("GET {path} HTTP/1.1\r\nHost: {hostport}\r\nConnection: close\r\n");
    for (k, v) in headers {
        req.push_str(&format!("{k}: {v}\r\n"));
    }
    req.push_str("\r\n");
    stream.write_all(req.as_bytes()).map_err(|e| e.to_string())?;
    let mut buf = Vec::new();
    stream.read_to_end(&mut buf).map_err(|e| e.to_string())?;
    let text = String::from_utf8_lossy(&buf);
    let (head, body) = text.split_once("\r\n\r\n").unwrap_or((text.as_ref(), ""));
    let status = head
        .lines()
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .and_then(|c| c.parse().ok())
        .unwrap_or(0);
    Ok((status, body.as_bytes().to_vec()))
}

static STDOUT_CAPTURE: Mutex<Option<String>> = Mutex::new(None);

/// Write to the captured buffer when `capture_stdout` is running, otherwise stdout.
pub fn stdout_print(args: fmt::Arguments<'_>) {
    let mut guard = STDOUT_CAPTURE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(buf) = guard.as_mut() {
        let _ = fmt::Write::write_fmt(buf, args);
        return;
    }
    drop(guard);
    let _ = Write::write_fmt(&mut std::io::stdout(), args);
}

pub fn stdout_println(args: fmt::Arguments<'_>) {
    stdout_print(args);
    stdout_print(format_args!("\n"));
}

#[macro_export]
macro_rules! toren_print {
    ($($arg:tt)*) => {
        $crate::sys::stdout_print(format_args!($($arg)*))
    };
}

#[macro_export]
macro_rules! toren_println {
    () => {
        $crate::sys::stdout_print(format_args!("\n"))
    };
    ($($arg:tt)*) => {
        $crate::sys::stdout_println(format_args!($($arg)*))
    };
}

pub fn capture_stdout<F: FnOnce() -> i32>(f: F) -> (String, i32) {
    static LOCK: Mutex<()> = Mutex::new(());
    let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    {
        let mut cap = STDOUT_CAPTURE.lock().unwrap_or_else(|e| e.into_inner());
        *cap = Some(String::new());
    }
    let code = f();
    let text = {
        let mut cap = STDOUT_CAPTURE.lock().unwrap_or_else(|e| e.into_inner());
        cap.take().unwrap_or_default()
    };
    (text, code)
}

pub fn join_root(root: &str, path: &str) -> PathBuf {
    if root.is_empty() {
        PathBuf::from(path)
    } else {
        Path::new(root).join(path.trim_start_matches('/'))
    }
}

pub fn command_output(name: &str, args: &[&str]) -> Result<String, String> {
    let out = Command::new(name).args(args).output().map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).into_owned())
    }
}

pub fn command_combined(name: &str, args: &[&str]) -> Result<Vec<u8>, String> {
    Command::new(name)
        .args(args)
        .output()
        .map(|o| o.stdout.into_iter().chain(o.stderr).collect())
        .map_err(|e| e.to_string())
}
