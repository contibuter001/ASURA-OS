use std::path::PathBuf;

pub const SOCK_NAME: &str = "toren-shell.sock";

pub fn sock_path() -> PathBuf {
    let dir = std::env::var("XDG_RUNTIME_DIR").unwrap_or_else(|_| "/tmp".into());
    PathBuf::from(dir).join(SOCK_NAME)
}

pub fn state_dir() -> PathBuf {
    if let Ok(d) = std::env::var("XDG_STATE_HOME") {
        if !d.is_empty() {
            return PathBuf::from(d);
        }
    }
    PathBuf::from(std::env::var("HOME").unwrap_or_default()).join(".local/state")
}

pub fn toren_config_dir() -> PathBuf {
    let dir = std::env::var("XDG_CONFIG_HOME").ok().filter(|d| !d.is_empty());
    let base = match dir {
        Some(d) => PathBuf::from(d),
        None => match std::env::var("HOME") {
            Ok(home) if !home.is_empty() => PathBuf::from(home).join(".config"),
            _ => return PathBuf::new(),
        },
    };
    base.join("toren")
}

pub fn cache_home() -> PathBuf {
    if let Ok(d) = std::env::var("XDG_CACHE_HOME") {
        if !d.is_empty() {
            return PathBuf::from(d);
        }
    }
    PathBuf::from(std::env::var("HOME").unwrap_or_default()).join(".cache")
}

pub fn shell_root() -> String {
    if let Ok(d) = std::env::var("ASURA_SHELL_DIR") {
        if !d.is_empty() {
            return d;
        }
    }
    "/usr/share/toren/shell".into()
}

pub fn desktop_shell_root() -> String {
    if let Ok(d) = std::env::var("ASURA_DESKTOP_SHELL_DIR") {
        if !d.is_empty() {
            return d;
        }
    }
    "/usr/share/toren/shell-desktop".into()
}
