//! Shared helpers used by Phase 1 commands.

use std::env;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use std::time::Duration;

use walkdir::WalkDir;

pub const EXIT_OK: i32 = 0;
pub const EXIT_FAIL: i32 = 1;
pub const EXIT_USAGE: i32 = 2;
pub const EXIT_NO_MATCH: i32 = 3;

pub const VERSION: &str = "0.2.5-beta.1";
pub const APPLIED_COMMIT_FILE: &str = "/usr/share/toren/applied-commit";
pub const XBPS_REPO_CONF: &str = "/etc/xbps.d/toren.conf";

pub static TEST_LOCK: Mutex<()> = Mutex::new(());

pub fn home_dir() -> String {
    env::var("HOME").unwrap_or_default()
}

pub fn plugin_home() -> String {
    let home = home_dir();
    if !home.is_empty() {
        return home;
    }
    env::var("HOME").unwrap_or_default()
}

pub fn plugin_xdg(env_name: &str, fallback: &str) -> String {
    if let Ok(value) = env::var(env_name) {
        if !value.is_empty() {
            return value;
        }
    }
    Path::new(&plugin_home()).join(fallback).to_string_lossy().into()
}

pub fn xdg_data_home() -> String {
    if let Ok(dir) = env::var("XDG_DATA_HOME") {
        if !dir.is_empty() {
            return dir;
        }
    }
    let home = home_dir();
    if home.is_empty() {
        return String::new();
    }
    Path::new(&home).join(".local/share").to_string_lossy().into()
}

pub fn xdg_data_dirs() -> Vec<String> {
    let mut dirs = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut add = |dir: String| {
        if dir.is_empty() {
            return;
        }
        let clean = PathBuf::from(&dir);
        let key = clean.to_string_lossy().into_owned();
        if seen.insert(key.clone()) {
            dirs.push(key);
        }
    };

    let home = xdg_data_home();
    add(home.clone());
    if !home.is_empty() {
        add(Path::new(&home)
            .join("flatpak/exports/share")
            .to_string_lossy()
            .into());
    }
    add("/var/lib/flatpak/exports/share".into());

    let system = env::var("XDG_DATA_DIRS").unwrap_or_else(|_| "/usr/local/share:/usr/share".into());
    for dir in system.split(':') {
        add(dir.to_string());
    }
    dirs
}

#[derive(Clone, Debug)]
pub struct DesktopFile {
    pub id: String,
    pub path: String,
    pub source: String,
    pub body: String,
}

pub fn scan_desktop_files(dirs: &[String]) -> Vec<DesktopFile> {
    let mut files = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let home = xdg_data_home();

    for dir in dirs {
        let root = Path::new(dir).join("applications");
        let source = if !home.is_empty() && Path::new(dir) == Path::new(&home) {
            "user"
        } else if dir.replace('\\', "/").contains("/flatpak/exports/") {
            "flatpak"
        } else {
            "system"
        };

        if !root.exists() {
            continue;
        }
        for entry in WalkDir::new(&root).into_iter().flatten() {
            if entry.file_type().is_dir() {
                continue;
            }
            let name = entry.file_name().to_string_lossy();
            if !name.ends_with(".desktop") {
                continue;
            }
            let rel = match entry.path().strip_prefix(&root) {
                Ok(rel) => rel,
                Err(_) => continue,
            };
            let id = rel
                .to_string_lossy()
                .replace('\\', "/")
                .replace('/', "-")
                .trim_end_matches(".desktop")
                .to_string();
            if !seen.insert(id.clone()) {
                continue;
            }
            let body = match fs::read_to_string(entry.path()) {
                Ok(body) => body,
                Err(_) => continue,
            };
            files.push(DesktopFile {
                id,
                path: entry.path().to_string_lossy().into(),
                source: source.to_string(),
                body,
            });
        }
    }
    files
}

pub fn applied_commit(root: &str) -> String {
    let path = Path::new(root).join(APPLIED_COMMIT_FILE.trim_start_matches('/'));
    let path = if root.is_empty() {
        PathBuf::from(APPLIED_COMMIT_FILE)
    } else {
        path
    };
    fs::read_to_string(path)
        .map(|s| s.trim().to_string())
        .unwrap_or_default()
}

pub fn or_unknown(s: &str) -> String {
    if s.is_empty() {
        "unknown".into()
    } else {
        s.to_string()
    }
}

pub fn or_none(value: &str) -> String {
    if value.is_empty() {
        "(none)".into()
    } else {
        value.to_string()
    }
}

pub fn user_service_dir() -> String {
    if let Ok(dir) = env::var("XDG_CONFIG_HOME") {
        if !dir.is_empty() {
            return Path::new(&dir).join("service").to_string_lossy().into();
        }
    }
    let mut home = env::var("HOME").unwrap_or_default();
    if home.is_empty() {
        home = "/root".into();
    }
    Path::new(&home).join(".config/service").to_string_lossy().into()
}

pub fn xbps_channel(root: &str) -> Result<String, String> {
    let path = Path::new(root).join(XBPS_REPO_CONF.trim_start_matches('/'));
    let path = if root.is_empty() {
        PathBuf::from(XBPS_REPO_CONF)
    } else {
        path
    };
    let data = match fs::read_to_string(&path) {
        Ok(data) => data,
        Err(err) if err.kind() == io::ErrorKind::NotFound => {
            let alt = Path::new(root).join("usr/share/xbps.d/toren.conf");
            let alt = if root.is_empty() {
                PathBuf::from("/usr/share/xbps.d/toren.conf")
            } else {
                alt
            };
            fs::read_to_string(&alt).map_err(|_| {
                format!(
                    "no Toren repository is configured: {} does not exist",
                    path.display()
                )
            })?
        }
        Err(err) => return Err(err.to_string()),
    };
    for line in data.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if let Some((field, value)) = trimmed.split_once('=') {
            let f = field.trim().to_ascii_lowercase();
            if f == "channel" {
                return Ok(value.trim().to_string());
            }
            if f == "repository" {
                let repo = value.trim();
                if !repo.is_empty() {
                    return Ok(repo.to_string());
                }
            }
        }
    }
    Err(format!("{} names no channel or repository", path.display()))
}

pub fn hooks_base_dir() -> String {
    let base = env::var("XDG_CONFIG_HOME").unwrap_or_else(|_| {
        Path::new(&home_dir()).join(".config").to_string_lossy().into()
    });
    Path::new(&base).join("toren/hooks").to_string_lossy().into()
}

fn hooks_log_path() -> String {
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

pub fn run_user_hooks(event: &str, extra_env: &[(&str, &str)]) {
    const VALID: &[&str] = &["pre-update", "post-update", "post-theme", "post-login"];
    if !VALID.contains(&event) {
        eprintln!("toren hook: unsupported event {event:?}");
        return;
    }
    let dir = Path::new(&hooks_base_dir()).join(event);
    let entries = match fs::read_dir(&dir) {
        Ok(entries) => entries,
        Err(_) => return,
    };
    let mut scripts = Vec::new();
    for entry in entries.flatten() {
        if entry.path().is_dir() {
            continue;
        }
        if let Ok(meta) = entry.metadata() {
            use std::os::unix::fs::PermissionsExt;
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
        let mut cmd = Command::new(&script);
        cmd.env("ASURA_EVENT", event)
            .env("ASURA_HOOK_DIR", &dir)
            .env("ASURA_USER", &user);
        for (k, v) in extra_env {
            cmd.env(k, v);
        }
        let _ = cmd.status();
        let _ = Duration::from_secs(30);
    }
}

pub fn look_path(name: &str) -> Option<PathBuf> {
    let path = env::var_os("PATH")?;
    for dir in env::split_paths(&path) {
        let candidate = dir.join(name);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

pub fn checkout_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../..")
}

pub fn write_file(path: &Path, body: &[u8], mode: u32) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(path, body)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(mode))?;
    }
    let _ = mode;
    Ok(())
}
