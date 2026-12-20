//! Shared filesystem, path, process and HTTP helpers for the Phase 2B core.

use serde::Serialize;
use std::fs;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub fn env_nonempty(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.is_empty())
}

pub fn home_dir() -> PathBuf {
    PathBuf::from(std::env::var("HOME").unwrap_or_default())
}

pub fn config_home() -> PathBuf {
    if let Some(d) = env_nonempty("XDG_CONFIG_HOME") {
        PathBuf::from(d)
    } else {
        home_dir().join(".config")
    }
}

pub fn cache_home() -> PathBuf {
    if let Some(d) = env_nonempty("XDG_CACHE_HOME") {
        PathBuf::from(d)
    } else {
        home_dir().join(".cache")
    }
}

pub fn data_home() -> PathBuf {
    if let Some(d) = env_nonempty("XDG_DATA_HOME") {
        PathBuf::from(d)
    } else {
        home_dir().join(".local").join("share")
    }
}

pub fn state_dir() -> PathBuf {
    if let Some(d) = env_nonempty("XDG_STATE_HOME") {
        PathBuf::from(d)
    } else {
        home_dir().join(".local").join("state")
    }
}

pub fn toren_config_dir() -> PathBuf {
    config_home().join("toren")
}

pub fn shell_root() -> String {
    env_nonempty("ASURA_SHELL_DIR").unwrap_or_else(|| "/usr/share/toren/shell".into())
}

pub fn is_file(path: &Path) -> bool {
    fs::metadata(path)
        .map(|m| m.is_file())
        .unwrap_or(false)
}

pub fn is_dir(path: &Path) -> bool {
    fs::metadata(path)
        .map(|m| m.is_dir())
        .unwrap_or(false)
}

pub fn write_json_file<T: Serialize>(path: &Path, v: &T) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
    }
    let mut b = serde_json::to_vec_pretty(v).map_err(|e| e.to_string())?;
    b.push(b'\n');
    let tmp = PathBuf::from(format!("{}.tmp", path.display()));
    fs::write(&tmp, &b).map_err(|e| e.to_string())?;
    fs::rename(&tmp, path).map_err(|e| e.to_string())
}

pub type RunFn = Arc<dyn Fn(&str, &[String]) -> Result<(), String> + Send + Sync>;
pub type RunOutFn = Arc<dyn Fn(&str, &[String]) -> Result<Vec<u8>, String> + Send + Sync>;

static RUN_CMD: Mutex<Option<RunFn>> = Mutex::new(None);
static RUN_CMD_OUT: Mutex<Option<RunOutFn>> = Mutex::new(None);

pub fn set_command_runner(run: Option<RunFn>, run_out: Option<RunOutFn>) {
    *RUN_CMD.lock().unwrap_or_else(|e| e.into_inner()) = run;
    *RUN_CMD_OUT.lock().unwrap_or_else(|e| e.into_inner()) = run_out;
}

pub fn run_command(name: &str, args: &[String]) -> Result<(), String> {
    let over = RUN_CMD.lock().unwrap_or_else(|e| e.into_inner()).clone();
    if let Some(f) = over {
        return f(name, args);
    }
    let status = Command::new(name)
        .args(args)
        .status()
        .map_err(|e| e.to_string())?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("{name}: exit {status}"))
    }
}

pub fn run_command_output(name: &str, args: &[String]) -> Result<Vec<u8>, String> {
    let over = RUN_CMD_OUT.lock().unwrap_or_else(|e| e.into_inner()).clone();
    if let Some(f) = over {
        return f(name, args);
    }
    let out = Command::new(name)
        .args(args)
        .output()
        .map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    Ok(out.stdout)
}

pub struct HttpResponse {
    pub status: u16,
    pub body: Vec<u8>,
}

pub fn http_get(url: &str, timeout: Duration, limit: usize) -> Result<HttpResponse, String> {
    if url.starts_with("https://") {
        return https_get(url, timeout, limit);
    }
    http_get_plain(url, timeout, limit)
}

fn parse_http_url(url: &str) -> Result<(String, u16, String), String> {
    let rest = url
        .strip_prefix("http://")
        .ok_or_else(|| format!("unsupported url {url}"))?;
    let (hostport, path) = match rest.split_once('/') {
        Some((h, p)) => (h, format!("/{p}")),
        None => (rest, "/".into()),
    };
    let (host, port) = if let Some((h, p)) = hostport.rsplit_once(':') {
        let port = p.parse::<u16>().map_err(|e| e.to_string())?;
        (h.to_string(), port)
    } else {
        (hostport.to_string(), 80)
    };
    Ok((host, port, path))
}

fn http_get_plain(url: &str, timeout: Duration, limit: usize) -> Result<HttpResponse, String> {
    let (host, port, path) = parse_http_url(url)?;
    let mut stream = TcpStream::connect((host.as_str(), port)).map_err(|e| e.to_string())?;
    stream
        .set_read_timeout(Some(timeout))
        .map_err(|e| e.to_string())?;
    stream
        .set_write_timeout(Some(timeout))
        .map_err(|e| e.to_string())?;
    let req = format!(
        "GET {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\nUser-Agent: toren-shell (https://github.com/mohitjoer/Toren-Linux)\r\nAccept: */*\r\n\r\n"
    );
    stream.write_all(req.as_bytes()).map_err(|e| e.to_string())?;
    let mut buf = Vec::new();
    stream
        .take((limit + 65536) as u64)
        .read_to_end(&mut buf)
        .map_err(|e| e.to_string())?;
    parse_http_response(&buf, limit)
}

fn parse_http_response(buf: &[u8], limit: usize) -> Result<HttpResponse, String> {
    let split = buf
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or_else(|| "malformed http response".to_string())?;
    let head = String::from_utf8_lossy(&buf[..split]);
    let status_line = head.lines().next().unwrap_or("");
    let mut parts = status_line.split_whitespace();
    let _version = parts.next();
    let status: u16 = parts
        .next()
        .and_then(|s| s.parse().ok())
        .ok_or_else(|| "malformed http status".to_string())?;
    let mut body = buf[split + 4..].to_vec();
    if body.len() > limit {
        body.truncate(limit);
    }
    Ok(HttpResponse { status, body })
}

fn https_get(url: &str, timeout: Duration, limit: usize) -> Result<HttpResponse, String> {
    let secs = timeout.as_secs().max(1);
    let out = Command::new("curl")
        .args([
            "-sS",
            "-L",
            "--max-time",
            &secs.to_string(),
            "-w",
            "\n%{http_code}",
            url,
        ])
        .output()
        .map_err(|e| e.to_string())?;
    if !out.status.success() && out.stdout.is_empty() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    let text = out.stdout;
    let split = text.iter().rposition(|b| *b == b'\n').unwrap_or(text.len());
    let (body, code_bytes) = if split < text.len() {
        (&text[..split], &text[split + 1..])
    } else {
        (text.as_slice(), &b"0"[..])
    };
    let status: u16 = String::from_utf8_lossy(code_bytes)
        .trim()
        .parse()
        .unwrap_or(0);
    let mut body = body.to_vec();
    if body.len() > limit {
        body.truncate(limit);
    }
    Ok(HttpResponse { status, body })
}

/// Minimal percent-encoding used by the music provider query strings.
pub fn url_encode_component(s: &str) -> String {
    let mut out = String::new();
    for &b in s.as_bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}
