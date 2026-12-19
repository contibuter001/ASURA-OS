use crate::error::{err, Result};
use serde::Serialize;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;

static STDOUT_HOOK: Mutex<Option<fn(&[u8])>> = Mutex::new(None);

pub fn set_stdout_hook(hook: Option<fn(&[u8])>) {
    *STDOUT_HOOK.lock().unwrap_or_else(|e| e.into_inner()) = hook;
}

pub fn write_stdout(bytes: &[u8]) {
    let hook = *STDOUT_HOOK.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(h) = hook {
        h(bytes);
        return;
    }
    let _ = io::stdout().write_all(bytes);
}

pub fn config_home() -> PathBuf {
    match std::env::var("XDG_CONFIG_HOME") {
        Ok(b) if !b.is_empty() => PathBuf::from(b),
        _ => PathBuf::from(std::env::var("HOME").unwrap_or_default()).join(".config"),
    }
}

pub fn data_home() -> PathBuf {
    match std::env::var("XDG_DATA_HOME") {
        Ok(b) if !b.is_empty() => PathBuf::from(b),
        _ => PathBuf::from(std::env::var("HOME").unwrap_or_default()).join(".local/share"),
    }
}

pub fn cache_home() -> PathBuf {
    match std::env::var("XDG_CACHE_HOME") {
        Ok(b) if !b.is_empty() => PathBuf::from(b),
        _ => PathBuf::from(std::env::var("HOME").unwrap_or_default()).join(".cache"),
    }
}

pub fn state_home() -> PathBuf {
    match std::env::var("XDG_STATE_HOME") {
        Ok(b) if !b.is_empty() => PathBuf::from(b),
        _ => PathBuf::from(std::env::var("HOME").unwrap_or_default()).join(".local/state"),
    }
}

pub fn toren_config_dir() -> PathBuf {
    config_home().join("toren")
}

pub fn shell_store_path() -> PathBuf {
    toren_config_dir().join("shell.json")
}

pub fn file_exists(p: impl AsRef<Path>) -> bool {
    fs::metadata(p).is_ok()
}

#[allow(dead_code)]
pub fn first_non_empty(vals: &[&str]) -> String {
    for v in vals {
        if !v.is_empty() {
            return (*v).to_string();
        }
    }
    String::new()
}

#[allow(dead_code)]
pub fn tty_run(name: &str, args: &[&str]) -> Result<()> {
    let status = Command::new(name)
        .args(args)
        .stdin(Stdio::inherit())
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit())
        .status()?;
    if status.success() {
        Ok(())
    } else {
        Err(err(format!("{name} exited {status}")))
    }
}

pub fn self_exe() -> String {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.into_os_string().into_string().ok())
        .unwrap_or_else(|| "toren-hubd".into())
}

pub fn escalate_self(args: &[&str]) -> Result<()> {
    let uid = unsafe { libc::getuid() }.to_string();
    let home = std::env::var("HOME").unwrap_or_default();
    let exe = self_exe();
    let mut full = vec![
        "env".to_string(),
        format!("HOME={home}"),
        format!("PKEXEC_UID={uid}"),
        exe,
    ];
    full.extend(args.iter().map(|s| (*s).to_string()));
    let status = Command::new("pkexec")
        .args(&full)
        .stdin(Stdio::inherit())
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit())
        .status()?;
    if status.success() {
        Ok(())
    } else {
        Err(err(format!("pkexec exited {status}")))
    }
}

#[allow(dead_code)]
pub fn run_best_effort(name: &str, args: &[&str]) {
    let _ = Command::new(name)
        .args(args)
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit())
        .status();
}

pub fn unavailable(verb: &str, reason: &str, args: &[String]) -> Result<()> {
    let n = args.len().min(2);
    for a in &args[..n] {
        if a == "get" || a == "caps" || a == "list" || a == "status" {
            return print_json(&serde_json::json!({"available": false, "reason": reason}));
        }
    }
    if args.is_empty() {
        return print_json(&serde_json::json!({"available": false, "reason": reason}));
    }
    Err(err(format!("{verb}: not available: {reason}")))
}

pub fn print_json<T: Serialize>(v: &T) -> Result<()> {
    let b = serde_json::to_vec(v)?;
    write_stdout(&b);
    write_stdout(b"\n");
    Ok(())
}

pub fn write_json_bytes(b: &[u8]) {
    write_stdout(b);
    if b.is_empty() || b[b.len() - 1] != b'\n' {
        write_stdout(b"\n");
    }
}

pub fn must_json<T: Serialize>(v: &T) -> Vec<u8> {
    serde_json::to_vec_pretty(v).unwrap_or_else(|_| b"{}".to_vec())
}

pub fn atomic_write(path: impl AsRef<Path>, b: &[u8], mode: u32) -> Result<()> {
    use std::fs::{self, OpenOptions};
    use std::io::Write;
    use std::os::unix::fs::PermissionsExt;
    use std::sync::atomic::{AtomicU64, Ordering};

    static TMP_SEQ: AtomicU64 = AtomicU64::new(0);
    let path = path.as_ref();
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let dir = path.parent().unwrap_or_else(|| Path::new("."));
    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = dir.join(format!(".tmp-{}-{}", std::process::id(), seq));
    let write = (|| -> Result<()> {
        let mut f = OpenOptions::new().write(true).create_new(true).open(&tmp)?;
        f.write_all(b)?;
        f.set_permissions(fs::Permissions::from_mode(mode))?;
        f.sync_all()?;
        drop(f);
        fs::rename(&tmp, path)?;
        Ok(())
    })();
    if write.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    write
}

pub fn read_json_map(path: impl AsRef<Path>) -> serde_json::Map<String, serde_json::Value> {
    let mut m = serde_json::Map::new();
    if let Ok(b) = fs::read(path) {
        match serde_json::from_slice::<serde_json::Value>(&b) {
            Ok(serde_json::Value::Object(obj)) => m = obj,
            _ => {}
        }
    }
    m
}

pub fn child_map<'a>(
    m: &'a mut serde_json::Map<String, serde_json::Value>,
    key: &str,
) -> &'a mut serde_json::Map<String, serde_json::Value> {
    let needs_new = !matches!(m.get(key), Some(serde_json::Value::Object(_)));
    if needs_new {
        m.insert(key.to_string(), serde_json::Value::Object(serde_json::Map::new()));
    }
    m.get_mut(key).unwrap().as_object_mut().unwrap()
}

pub fn json_merge(
    base: &serde_json::Map<String, serde_json::Value>,
    over: &serde_json::Map<String, serde_json::Value>,
) -> serde_json::Map<String, serde_json::Value> {
    let mut out = base.clone();
    for (k, v) in over {
        if let (Some(serde_json::Value::Object(bv)), serde_json::Value::Object(ov)) = (out.get(k), v)
        {
            let merged = json_merge(bv, ov);
            out.insert(k.clone(), serde_json::Value::Object(merged));
        } else {
            out.insert(k.clone(), v.clone());
        }
    }
    out
}

pub fn is_video(p: &str) -> bool {
    match Path::new(p)
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .as_deref()
    {
        Some("mp4" | "webm" | "mkv" | "mov") => true,
        _ => false,
    }
}

pub fn read_palette(path: impl AsRef<Path>) -> Option<std::collections::BTreeMap<String, String>> {
    let b = fs::read(path).ok()?;
    serde_json::from_slice(&b).ok()
}

pub fn rices_dir() -> PathBuf {
    toren_config_dir().join("rices")
}

pub fn set_active_rice(slug: &str) {
    let _ = atomic_write(rices_dir().join(".active"), slug.as_bytes(), 0o644);
}

pub fn look_path(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path) {
        let p = dir.join(name);
        if p.is_file() {
            return Some(p);
        }
    }
    None
}

pub fn run_cmd(name: &str, args: &[&str]) -> std::io::Result<std::process::Output> {
    Command::new(name).args(args).output()
}

pub fn run_cmd_ok(name: &str, args: &[&str]) {
    let _ = Command::new(name).args(args).status();
}
