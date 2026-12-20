use crate::error::{WmError, WmResult};
use crate::paths::getenv;
use std::fs;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::process::Command;
use std::sync::Mutex;
use std::time::SystemTime;

/// The one compositor Toren runs. It names the settings domain (wm.hyprland.*).
pub const PROVIDER_HYPRLAND: &str = "hyprland";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Detection {
    pub name: String,
    /// True when the compositor is running for this user.
    pub live: bool,
    /// Records what answered, for doctor output and bug reports.
    pub source: String,
}

type AliveFn = fn(&str) -> bool;
type CtlFn = fn(&[&str]) -> WmResult<Vec<u8>>;

static ALIVE_CHECK: Mutex<AliveFn> = Mutex::new(socket_alive);
static CTL: Mutex<CtlFn> = Mutex::new(run_ctl);

#[cfg(test)]
pub fn set_alive_check(f: AliveFn) {
    *ALIVE_CHECK.lock().unwrap_or_else(|e| e.into_inner()) = f;
}

#[cfg(test)]
pub fn reset_alive_check() {
    set_alive_check(socket_alive);
}

#[cfg(test)]
#[allow(dead_code)]
pub fn set_ctl(f: CtlFn) {
    *CTL.lock().unwrap_or_else(|e| e.into_inner()) = f;
}

#[cfg(test)]
#[allow(dead_code)]
pub fn reset_ctl() {
    set_ctl(run_ctl);
}

fn run_dir() -> PathBuf {
    match std::env::var("XDG_RUNTIME_DIR") {
        Ok(rt) if !rt.is_empty() => PathBuf::from(rt).join("hypr"),
        _ => PathBuf::from("/tmp").join("hypr"),
    }
}

fn alive_check(sig: &str) -> bool {
    let f = *ALIVE_CHECK.lock().unwrap_or_else(|e| e.into_inner());
    f(sig)
}

/// Dials the instance's command socket. The socket directory outlives the
/// instance that made it, so the path existing proves nothing; only a dial does.
fn socket_alive(sig: &str) -> bool {
    if sig.is_empty() {
        return false;
    }
    UnixStream::connect(run_dir().join(sig).join(".socket.sock")).is_ok()
}

/// Picks the newest instance by socket mtime, so the current login wins over
/// stale leftovers. Empty when none answer.
fn live_signature() -> String {
    let Ok(entries) = fs::read_dir(run_dir()) else {
        return String::new();
    };
    let mut best = String::new();
    let mut best_mod = SystemTime::UNIX_EPOCH;
    for e in entries.flatten() {
        let Ok(ft) = e.file_type() else { continue };
        if !ft.is_dir() {
            continue;
        }
        let sig = e.file_name().to_string_lossy().into_owned();
        let sock = run_dir().join(&sig).join(".socket.sock");
        let Ok(fi) = fs::metadata(&sock) else { continue };
        if !alive_check(&sig) {
            continue;
        }
        let modified = fi.modified().unwrap_or(SystemTime::UNIX_EPOCH);
        if best.is_empty() || modified > best_mod {
            best = sig;
            best_mod = modified;
        }
    }
    best
}

fn ensure_live_signature() {
    if alive_check(&getenv("HYPRLAND_INSTANCE_SIGNATURE")) {
        return;
    }
    let sig = live_signature();
    if !sig.is_empty() {
        // Tests mock alive_check so this never rewrites a live session signature
        // during unit tests.
        unsafe { std::env::set_var("HYPRLAND_INSTANCE_SIGNATURE", sig) };
    }
}

/// Lets verbs fail fast instead of hanging on a dead socket.
pub fn live() -> bool {
    ensure_live_signature();
    alive_check(&getenv("HYPRLAND_INSTANCE_SIGNATURE"))
}

/// Reports whether a Hyprland session answers for this user.
pub fn live_session() -> bool {
    live()
}

/// Single choke point for every compositor call.
pub fn ctl(args: &[&str]) -> WmResult<Vec<u8>> {
    let f = *CTL.lock().unwrap_or_else(|e| e.into_inner());
    f(args)
}

fn run_ctl(args: &[&str]) -> WmResult<Vec<u8>> {
    if which("hyprctl").is_none() {
        return Err(WmError::msg("hyprctl is not installed"));
    }
    if !live() {
        return Err(WmError::msg("no live Hyprland session"));
    }
    let output = Command::new("hyprctl")
        .args(args)
        .output()
        .map_err(|e| WmError::msg(e.to_string()))?;
    if !output.status.success() {
        let msg = String::from_utf8_lossy(&output.stderr).trim().to_string();
        let joined = args.join(" ");
        if !msg.is_empty() {
            return Err(WmError::msg(format!(
                "hyprctl {joined}: {}: {msg}",
                output.status
            )));
        }
        return Err(WmError::msg(format!("hyprctl {joined}: {}", output.status)));
    }
    Ok(output.stdout)
}

fn which(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path) {
        let p = dir.join(name);
        if p.is_file() {
            return Some(p);
        }
    }
    None
}

/// Queries hyprctl for config syntax errors after reload.
pub fn check_config_errors() -> WmResult<()> {
    if !live() {
        return Ok(());
    }
    let Ok(out) = ctl(&["configerrors"]) else {
        return Ok(());
    };
    let s = String::from_utf8_lossy(&out).trim().to_string();
    if !s.is_empty() && s != "ok" && !s.contains("no errors") {
        return Err(WmError::msg(format!("hyprland config error: {s}")));
    }
    Ok(())
}

/// Names the compositor this user runs. Toren has one, so detection is only
/// about whether it is live right now.
pub fn detect() -> Detection {
    if live() {
        Detection {
            name: PROVIDER_HYPRLAND.into(),
            live: true,
            source: "HYPRLAND_INSTANCE_SIGNATURE".into(),
        }
    } else {
        Detection {
            name: PROVIDER_HYPRLAND.into(),
            live: false,
            source: "configured".into(),
        }
    }
}

/// Lists the compositors the backend can author config for.
pub fn providers() -> Vec<String> {
    vec![PROVIDER_HYPRLAND.into()]
}

/// A provider's config directory name inside ~/.config/toren.
pub fn config_dir(name: &str) -> String {
    if name == PROVIDER_HYPRLAND {
        "hyprland".into()
    } else {
        String::new()
    }
}
