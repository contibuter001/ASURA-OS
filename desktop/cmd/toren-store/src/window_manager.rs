use crate::helpers::{run_command, Context};
use std::sync::{Mutex, OnceLock};

/// Which window manager is running, and whether a catalogue product is written
/// for it.
///
/// A catalogue item may name the window manager it was authored against
/// (registry `windowManager`, the provider name `toren wm use <name>` takes).
/// Nothing here decides that by name: the running provider reports itself
/// through the seam, and the answer is compared with what the item declared,
/// so a third provider needs no change in this file and the store never
/// guesses.
///
/// An item whose manager is not the running one stays listed, keeps any
/// installed copy removable, and is refused for install and update exactly
/// like a paused product, so a control that cannot work is never offered as if
/// it could.
static RUNNING_WM_CACHE: OnceLock<String> = OnceLock::new();
static RUNNING_WM_OVERRIDE: Mutex<Option<String>> = Mutex::new(None);

/// runningWindowManager is the detected provider's name, cached for the
/// process: the store builds one catalogue per launch and every provider asks
/// the same question. Empty when nothing can be detected, which gates nothing.
pub fn running_window_manager() -> String {
    {
        let guard = RUNNING_WM_OVERRIDE
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        if let Some(value) = guard.as_ref() {
            return value.clone();
        }
    }
    RUNNING_WM_CACHE
        .get_or_init(|| {
            let ctx = Context::new();
            match run_command(&ctx, "toren", &["wm", "status"], true) {
                Ok(output) => parse_window_manager(&String::from_utf8_lossy(&output.stdout)),
                Err(_) => String::new(),
            }
        })
        .clone()
}

/// Test seam mirroring the Go package variable. Setting an override bypasses
/// both the command and the process cache.
pub fn set_running_window_manager_override(name: &str) {
    let mut guard = RUNNING_WM_OVERRIDE
        .lock()
        .unwrap_or_else(|poison| poison.into_inner());
    *guard = Some(name.to_string());
}

pub fn clear_running_window_manager_override() {
    let mut guard = RUNNING_WM_OVERRIDE
        .lock()
        .unwrap_or_else(|poison| poison.into_inner());
    *guard = None;
}

/// parseWindowManager reads the provider name out of `toren wm status`, whose
/// first line is "Provider: <name>". A line without a name reads as none.
pub fn parse_window_manager(out: &str) -> String {
    for line in out.split('\n') {
        let line = line.trim();
        let Some(rest) = line.strip_prefix("Provider:") else {
            continue;
        };
        let name = rest.trim();
        if name == "(none)" {
            return String::new();
        }
        return name.to_string();
    }
    String::new()
}

/// productWindowManagerGate reports whether a product authored for `required`
/// runs here. ok is false when the item names a window manager other than the
/// running one; running carries that manager's name for the reason line. An
/// item that declares nothing runs anywhere.
pub fn product_window_manager_gate(required: &str) -> (bool, String) {
    if required.trim().is_empty() {
        // Nothing to check: don't ask the session at all.
        return (true, String::new());
    }
    window_manager_gate(required, &running_window_manager())
}

/// windowManagerGate is the comparison itself, apart from asking the session,
/// so it can be tested. A machine whose provider cannot be read gates nothing:
/// leave the item installable rather than hide content on a guess.
pub fn window_manager_gate(required: &str, running: &str) -> (bool, String) {
    let required = required.trim();
    if required.is_empty() || running.is_empty() {
        return (true, String::new());
    }
    if required.eq_ignore_ascii_case(running) {
        return (true, running.to_string());
    }
    (false, running.to_string())
}
