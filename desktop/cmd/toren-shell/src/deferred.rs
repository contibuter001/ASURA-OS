//! Phase 2 subsystems. Hooks exist so the daemon boots and dispatch stays
//! end-to-end; invoked handlers return a clear "not implemented yet" error.

use crate::daemon::Daemon;

pub const PHASE2: &str = "not implemented yet";

pub fn not_implemented(verb: &str) -> String {
    format!("err {verb}: {PHASE2}")
}

/// Phase 2A: daemon bootstrap calls `crate::keypress::start`.
pub fn start_keypress(_d: &Daemon) {}
/// Phase 2A: daemon bootstrap calls `crate::clipboard::start`.
pub fn start_clipboard(_d: &Daemon) {}
/// deferred to Phase 2
pub fn start_tray(_d: &Daemon) {}
/// Phase 2A: daemon bootstrap calls `crate::weather::start`.
pub fn start_weather(_d: &Daemon) {}
/// deferred to Phase 2
pub fn start_music(_d: &Daemon) {}
/// deferred to Phase 2
pub fn start_network(_d: &Daemon) {}
/// Phase 2A: daemon bootstrap calls `crate::nightlight::start`.
pub fn start_nightlight(_d: &Daemon) {}
/// deferred to Phase 2
pub fn start_keyring_prompter(_d: &Daemon) {}
/// deferred to Phase 2
pub fn start_polkit(_d: &Daemon) {}
/// deferred to Phase 2
pub fn start_stage(_d: &Daemon) {}

/// Phase 2A: daemon dispatch calls `crate::bar::bar_cli`.
pub fn bar_cli(_args: &[String]) -> String {
    not_implemented("bar")
}
/// Phase 2A: daemon dispatch calls `crate::bar::dock_cli`.
pub fn dock_cli(_args: &[String]) -> String {
    not_implemented("dock")
}
/// deferred to Phase 2
pub fn stage_cli(_args: &[String]) -> String {
    not_implemented("stage")
}
/// deferred to Phase 2
pub fn keyring_respond(_cmd: &str, _secret: &str) -> String {
    not_implemented("keyring-respond")
}
/// Phase 2A: daemon handle calls `crate::clipboard::clip_ingest`.
pub fn clip_ingest(_cmd: &str) -> String {
    not_implemented("clip-ingest")
}
/// Phase 2A: daemon handle calls `crate::clipboard::clip_copy`.
pub fn clip_copy(_cmd: &str) -> String {
    not_implemented("clip-copy")
}
/// Phase 2A: CLI calls `crate::clipboard::run_clip_ingest`.
pub fn run_clip_ingest() {}
/// Phase 2A: CLI prints `crate::themecatalog::theme_catalog_json`.
pub fn theme_catalog_json() -> String {
    crate::themecatalog::theme_catalog_json()
}

/// Minimal keypress hook so the last `keypress` subscriber can switch the
/// backend off. The evdev reader itself is deferred to Phase 2.
pub struct KeypressManager {
    pub enabled: std::sync::Mutex<bool>,
    mode: std::sync::Mutex<String>,
}

impl KeypressManager {
    pub fn new() -> Self {
        Self {
            enabled: std::sync::Mutex::new(false),
            mode: std::sync::Mutex::new("all".into()),
        }
    }
    pub fn configure(&self, enabled: bool, mode: &str) {
        *self.enabled.lock().unwrap() = enabled;
        *self.mode.lock().unwrap() = mode.to_string();
    }
    pub fn current_mode(&self) -> String {
        self.mode.lock().unwrap().clone()
    }
}

pub const BAR_CLI_VERBS: &[&str] = &[
    "list", "catalog", "move", "show", "hide", "set", "position", "form", "defaults", "settings",
];

pub fn is_bar_cli_verb(v: &str) -> bool {
    BAR_CLI_VERBS.contains(&v)
}
