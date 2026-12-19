//! Power-profiles-daemon integration.
//!
//! The list is service order with no client sort; `Unknown` is handled by the
//! QML side. All state is published as JSON on the `powerprofiles` topic:
//! `{"active_profile": "...", "profiles": [...]}`.

use crate::{publish_frame, PublishFn};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub const PP_BUS_NAME: &str = "org.freedesktop.UPower.PowerProfiles";
pub const PP_PATH: &str = "/org/freedesktop/UPower/PowerProfiles";
pub const PP_IFACE: &str = "org.freedesktop.UPower.PowerProfiles";

pub const PROFILE_SAVER: &str = "power-saver";
pub const PROFILE_BALANCED: &str = "balanced";
pub const PROFILE_PERFORMANCE: &str = "performance";

/// What a box that has never been told which profile to run is seeded with.
pub const SEED_PROFILE: &str = PROFILE_BALANCED;

pub const AUTO_SWITCH_WINDOW: Duration = Duration::from_secs(6);
/// Wider than `AUTO_SWITCH_WINDOW`: ppd can settle platform_profile a few
/// seconds into the session.
pub const RESTORE_REASSERT_WINDOW: Duration = Duration::from_secs(12);

pub const POWER_SUPPLY_ROOT: &str = "/sys/class/power_supply";

/// Seam over the power-profiles-daemon properties and methods.
pub trait PowerProfilesBackend: Send + Sync {
    fn active_profile(&self) -> Option<String>;
    fn profiles(&self) -> Vec<String>;
    fn set_active_profile(&self, name: &str) -> Result<(), String>;
}

/// Seam over the `toren-power apply-profile <name>` action.
pub trait ProfileApplier: Send + Sync {
    fn apply_profile(&self, profile: &str) -> Result<(), String>;
}

#[derive(Debug, Default, Clone)]
pub struct CommandProfileApplier;

impl ProfileApplier for CommandProfileApplier {
    fn apply_profile(&self, profile: &str) -> Result<(), String> {
        Command::new("toren-power")
            .args(["apply-profile", profile])
            .status()
            .map_err(|e| e.to_string())
            .and_then(|s| {
                if s.success() {
                    Ok(())
                } else {
                    Err(format!("toren-power exited with {s}"))
                }
            })
    }
}

/// Blocking runtime adapter for the system bus.
pub struct DbusPowerProfiles {
    conn: Mutex<dbus::blocking::SyncConnection>,
}

impl DbusPowerProfiles {
    pub fn connect_system_bus() -> Result<Self, String> {
        let conn = dbus::blocking::SyncConnection::new_system().map_err(|e| e.to_string())?;
        Ok(Self {
            conn: Mutex::new(conn),
        })
    }

    fn get_property(
        &self,
        property: &str,
    ) -> Result<dbus::arg::Variant<Box<dyn dbus::arg::RefArg>>, String> {
        let conn = self.conn.lock().map_err(|_| "connection lock poisoned")?;
        let proxy = conn.with_proxy(PP_BUS_NAME, PP_PATH, Duration::from_secs(5));
        let (v,): (dbus::arg::Variant<Box<dyn dbus::arg::RefArg>>,) = proxy
            .method_call(
                "org.freedesktop.DBus.Properties",
                "Get",
                (PP_IFACE, property),
            )
            .map_err(|e| e.to_string())?;
        Ok(v)
    }
}

impl PowerProfilesBackend for DbusPowerProfiles {
    fn active_profile(&self) -> Option<String> {
        let v = self.get_property("ActiveProfile").ok()?;
        v.0.as_str().map(str::to_owned)
    }

    fn profiles(&self) -> Vec<String> {
        let conn = match self.conn.lock() {
            Ok(c) => c,
            Err(_) => return Vec::new(),
        };
        let proxy = conn.with_proxy(PP_BUS_NAME, PP_PATH, Duration::from_secs(5));
        let result: Result<
            (dbus::arg::Variant<Vec<dbus::arg::PropMap>>,),
            dbus::Error,
        > = proxy.method_call(
            "org.freedesktop.DBus.Properties",
            "Get",
            (PP_IFACE, "Profiles"),
        );
        let Ok((rows,)) = result else {
            return Vec::new();
        };
        profile_names_from_propmaps(&rows.0)
    }

    fn set_active_profile(&self, name: &str) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|_| "connection lock poisoned")?;
        let proxy = conn.with_proxy(PP_BUS_NAME, PP_PATH, Duration::from_secs(5));
        let args = (
            PP_IFACE,
            "ActiveProfile",
            dbus::arg::Variant(name.to_owned()),
        );
        proxy
            .method_call::<(), _, _, _>("org.freedesktop.DBus.Properties", "Set", args)
            .map_err(|e| e.to_string())
    }
}

/// Extract profile names from the raw `aa{sv}` Profiles property, preserving
/// service order and skipping malformed rows.
pub fn profile_names_from_propmaps(
    rows: &[dbus::arg::PropMap],
) -> Vec<String> {
    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        if let Some(v) = row.get("Profile") {
            if let Some(name) = v.0.as_str() {
                if !name.is_empty() {
                    out.push(name.to_owned());
                }
            }
        }
    }
    out
}

/// Offline equivalent of `profileNames`: order is preserved, missing/empty or
/// non-string rows are skipped. `None` models a wrong-typed property value.
pub fn profile_names(rows: Option<&[HashMap<String, Option<String>>]>) -> Option<Vec<String>> {
    let rows = rows?;
    Some(
        rows.iter()
            .filter_map(|row| row.get("Profile").and_then(|v| v.as_deref()))
            .filter(|name| !name.is_empty())
            .map(str::to_owned)
            .collect(),
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProfileAction {
    /// Toren-caused change; leave it, do not record it.
    None,
    /// A genuine user pick (either write path); save it.
    Persist,
    /// ppd's boot default landed after restore; put the pick back.
    Reassert,
}

/// Classify an active profile seen on a PropertiesChanged signal. Pure, so the
/// persist/restore precedence is tested without a bus or clock.
#[allow(clippy::too_many_arguments)]
pub fn decide_profile_change(
    active: &str,
    saved: &str,
    restore_done: bool,
    on_battery: bool,
    saver_feature: bool,
    game_mode: bool,
    since_ac_flip: Duration,
    since_restore: Duration,
) -> ProfileAction {
    if active.is_empty() || !restore_done {
        ProfileAction::None
    } else if game_mode {
        ProfileAction::None
    } else if active == PROFILE_SAVER && on_battery && saver_feature {
        ProfileAction::None
    } else if since_ac_flip < AUTO_SWITCH_WINDOW {
        ProfileAction::None
    } else if !saved.is_empty() && active != saved && since_restore < RESTORE_REASSERT_WINDOW {
        ProfileAction::Reassert
    } else {
        ProfileAction::Persist
    }
}

/// Nothing saved means this box has never been told which profile to run.
/// Only a firmware default of `performance` is corrected.
pub fn should_seed_balanced(saved: &str, active: &str, gaming: bool) -> bool {
    saved.is_empty() && active == PROFILE_PERFORMANCE && !gaming
}

/// Needed config/store locations, injectable so tests avoid the host config.
#[derive(Clone, Debug)]
pub struct PowerProfilesPaths {
    /// `~/.config/toren` (or `$XDG_CONFIG_HOME/toren`); `None` when unknowable.
    pub config_dir: Option<PathBuf>,
    pub state_dir: PathBuf,
    pub game_mode_file: Option<PathBuf>,
    pub power_supply_root: PathBuf,
}

impl PowerProfilesPaths {
    pub fn from_env() -> Self {
        let game_mode_file = std::env::var("ASURA_GAMEMODE_PROFILE_FILE")
            .ok()
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .or_else(|| {
                std::env::var("ASURA_STATE_PATH")
                    .ok()
                    .filter(|v| !v.is_empty())
                    .map(|d| PathBuf::from(d).join("game-mode.profile"))
            });
        Self {
            config_dir: toren_config_dir(),
            state_dir: state_dir(),
            game_mode_file,
            power_supply_root: PathBuf::from(POWER_SUPPLY_ROOT),
        }
    }

    pub fn persisted_profile_path(&self) -> Option<PathBuf> {
        self.config_dir
            .as_ref()
            .map(|d| d.join("power-profile.json"))
    }

    pub fn power_config_path(&self) -> Option<PathBuf> {
        self.config_dir.as_ref().map(|d| d.join("power.json"))
    }

    pub fn perf_path(&self) -> Option<PathBuf> {
        self.config_dir.as_ref().map(|d| d.join("performance.json"))
    }

    pub fn game_mode_profile_path(&self) -> PathBuf {
        if let Some(file) = &self.game_mode_file {
            return file.clone();
        }
        self.state_dir.join("toren").join("game-mode.profile")
    }
}

/// `$XDG_CONFIG_HOME/toren`, falling back to `$HOME/.config/toren`. Returns
/// `None` when the home directory is unknowable.
pub fn toren_config_dir() -> Option<PathBuf> {
    match std::env::var("XDG_CONFIG_HOME") {
        Ok(d) if !d.is_empty() => Some(PathBuf::from(d).join("toren")),
        _ => match std::env::var("HOME") {
            Ok(h) if !h.is_empty() => Some(PathBuf::from(h).join(".config").join("toren")),
            _ => None,
        },
    }
}

pub fn state_dir() -> PathBuf {
    match std::env::var("XDG_STATE_HOME") {
        Ok(d) if !d.is_empty() => PathBuf::from(d),
        _ => {
            let home = std::env::var("HOME").unwrap_or_default();
            PathBuf::from(home).join(".local").join("state")
        }
    }
}

/// The daemon-owned store for the user's last explicit power-profile choice.
pub fn persisted_profile_path() -> Option<PathBuf> {
    toren_config_dir().map(|d| d.join("power-profile.json"))
}

pub fn power_config_path() -> Option<PathBuf> {
    toren_config_dir().map(|d| d.join("power.json"))
}

pub fn game_mode_profile_path() -> PathBuf {
    if let Ok(f) = std::env::var("ASURA_GAMEMODE_PROFILE_FILE") {
        if !f.is_empty() {
            return PathBuf::from(f);
        }
    }
    match std::env::var("ASURA_STATE_PATH") {
        Ok(dir) if !dir.is_empty() => PathBuf::from(dir).join("game-mode.profile"),
        _ => state_dir().join("toren").join("game-mode.profile"),
    }
}

pub fn game_mode_active() -> bool {
    game_mode_profile_path().exists()
}

pub fn read_persisted_profile() -> String {
    let Some(path) = persisted_profile_path() else {
        return String::new();
    };
    read_persisted_profile_at(&path).unwrap_or_default()
}

pub fn read_persisted_profile_at(path: &Path) -> Option<String> {
    let bytes = fs::read(path).ok()?;
    let v: Value = serde_json::from_slice(&bytes).ok()?;
    v.get("profile")
        .and_then(Value::as_str)
        .map(str::to_owned)
}

/// Atomic JSON write matching the daemon helper: create the directory, pretty
/// print with two spaces, append a newline, and rename into place.
pub fn write_json_file(path: &Path, value: &Value) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut bytes = serde_json::to_vec_pretty(value).map_err(io::Error::other)?;
    bytes.push(b'\n');
    let tmp = path.with_extension(format!(
        "{}tmp",
        path.extension()
            .and_then(|e| e.to_str())
            .map(|e| format!("{e}."))
            .unwrap_or_default()
    ));
    fs::write(&tmp, bytes)?;
    fs::rename(&tmp, path)
}

/// `applyDelayMs` from power.json (400ms when missing, absent, or non-positive).
pub fn apply_delay() -> Duration {
    let Some(path) = power_config_path() else {
        return Duration::from_millis(400);
    };
    apply_delay_at(&path)
}

pub fn apply_delay_at(path: &Path) -> Duration {
    const DEFAULT: Duration = Duration::from_millis(400);
    let Ok(bytes) = fs::read(path) else {
        return DEFAULT;
    };
    let Ok(v) = serde_json::from_slice::<Value>(&bytes) else {
        return DEFAULT;
    };
    match v.get("applyDelayMs").and_then(Value::as_i64) {
        Some(ms) if ms > 0 => Duration::from_millis(ms as u64),
        _ => DEFAULT,
    }
}

/// Return the profile to re-apply, or `""` to leave the hardware alone. An
/// empty active profile, malformed power.json, or missing profile entry yields
/// `""` so the hook never executes an unconfigured user's helper.
pub fn should_apply_profile(cfg: &[u8], active: &str) -> String {
    if active.is_empty() {
        return String::new();
    }
    let Ok(v) = serde_json::from_slice::<Value>(cfg) else {
        return String::new();
    };
    let Some(profiles) = v.get("profiles").and_then(Value::as_object) else {
        return String::new();
    };
    if profiles.contains_key(active) {
        active.to_owned()
    } else {
        String::new()
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PowerState {
    pub have_ac: bool,
    pub online: bool,
    pub present: bool,
    pub discharging: bool,
    pub percent: i32,
}

fn read_trim(path: &Path) -> String {
    fs::read_to_string(path)
        .map(|s| s.trim().to_owned())
        .unwrap_or_default()
}

pub fn read_power_state() -> PowerState {
    read_power_state_from(Path::new(POWER_SUPPLY_ROOT))
}

pub fn read_power_state_from(root: &Path) -> PowerState {
    let mut st = PowerState::default();
    let Ok(entries) = fs::read_dir(root) else {
        return st;
    };
    let mut names: Vec<_> = entries.flatten().map(|e| e.path()).collect();
    names.sort();
    for base in names {
        match read_trim(&base.join("type")).as_str() {
            "Mains" | "USB" | "USB_C" | "USB_PD" | "USB_PD_DRP" => {
                st.have_ac = true;
                if read_trim(&base.join("online")) == "1" {
                    st.online = true;
                }
            }
            "Battery" => {
                if read_trim(&base.join("scope")).eq_ignore_ascii_case("Device") {
                    continue;
                }
                if read_trim(&base.join("present")) == "1" {
                    st.present = true;
                }
                if read_trim(&base.join("status")).eq_ignore_ascii_case("Discharging") {
                    st.discharging = true;
                }
                if let Ok(n) = read_trim(&base.join("capacity")).parse::<i32>() {
                    st.percent = n;
                }
            }
            _ => {}
        }
    }
    st
}

fn perf_flag_default_at(path: Option<&Path>, key: &str, default: bool) -> bool {
    let Some(path) = path else {
        return default;
    };
    let Ok(bytes) = fs::read(path) else {
        return default;
    };
    let Ok(v) = serde_json::from_slice::<Value>(&bytes) else {
        return default;
    };
    v.get(key).and_then(Value::as_bool).unwrap_or(default)
}

fn now_unix_ns() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos().min(i64::MAX as u128) as i64)
        .unwrap_or(0)
}

/// A never-set stamp reads as effectively infinite.
pub fn since_stamp(stamp_ns: i64, now_ns: i64) -> Duration {
    if stamp_ns == 0 {
        return Duration::from_nanos(1u64 << 62);
    }
    let delta = now_ns.saturating_sub(stamp_ns);
    if delta <= 0 {
        Duration::ZERO
    } else {
        Duration::from_nanos(delta as u64)
    }
}

/// The live power-profile integration state.
pub struct PowerProfilesState {
    backend: Arc<dyn PowerProfilesBackend>,
    publisher: Option<PublishFn>,
    applier: Arc<dyn ProfileApplier>,
    paths: PowerProfilesPaths,
    /// Injectable clock used by `note_ac_flip` / restore bookkeeping.
    clock: Arc<dyn Fn() -> i64 + Send + Sync>,
    apply_lock: Mutex<()>,
    last_apply_err: Mutex<String>,
    apply_generation: AtomicU64,
    restore_done: AtomicBool,
    restore_ns: AtomicI64,
    ac_flip_ns: AtomicI64,
    saved: Mutex<String>,
}

impl PowerProfilesState {
    pub fn new(
        backend: Arc<dyn PowerProfilesBackend>,
        publisher: Option<PublishFn>,
        applier: Arc<dyn ProfileApplier>,
        paths: PowerProfilesPaths,
    ) -> Self {
        Self {
            backend,
            publisher,
            applier,
            paths,
            clock: Arc::new(now_unix_ns),
            apply_lock: Mutex::new(()),
            last_apply_err: Mutex::new(String::new()),
            apply_generation: AtomicU64::new(0),
            restore_done: AtomicBool::new(false),
            restore_ns: AtomicI64::new(0),
            ac_flip_ns: AtomicI64::new(0),
            saved: Mutex::new(String::new()),
        }
    }

    pub fn with_clock(
        mut self,
        clock: Arc<dyn Fn() -> i64 + Send + Sync>,
    ) -> Self {
        self.clock = clock;
        self
    }

    pub fn paths(&self) -> &PowerProfilesPaths {
        &self.paths
    }

    pub fn saved(&self) -> String {
        self.saved.lock().map(|s| s.clone()).unwrap_or_default()
    }

    pub fn set_saved(&self, profile: &str) {
        if let Ok(mut g) = self.saved.lock() {
            *g = profile.to_owned();
        }
    }

    pub fn restore_done(&self) -> bool {
        self.restore_done.load(Ordering::SeqCst)
    }

    pub fn mark_restore_done(&self) {
        self.restore_ns.store((self.clock)(), Ordering::SeqCst);
        self.restore_done.store(true, Ordering::SeqCst);
    }

    pub fn note_ac_flip(&self) {
        self.ac_flip_ns.store((self.clock)(), Ordering::SeqCst);
    }

    pub fn since_ac_flip(&self) -> Duration {
        since_stamp(self.ac_flip_ns.load(Ordering::SeqCst), (self.clock)())
    }

    pub fn since_restore(&self) -> Duration {
        since_stamp(self.restore_ns.load(Ordering::SeqCst), (self.clock)())
    }

    pub fn active_profile(&self) -> String {
        self.backend.active_profile().unwrap_or_default()
    }

    pub fn profiles(&self) -> Vec<String> {
        self.backend.profiles()
    }

    pub fn set_profile(&self, name: &str) -> Result<(), String> {
        if name.is_empty() {
            return Err("empty profile".into());
        }
        if !self.profiles().iter().any(|n| n == name) {
            return Err(format!("unknown profile: {name}"));
        }
        self.backend.set_active_profile(name)
    }

    /// Handle the `powerprofiles.setProfile` control call. A pick through this
    /// call is banked here, not inferred from the signal.
    pub fn handle_set_profile_call(&self, raw: &Value) -> Result<Value, String> {
        let profile = raw
            .get("profile")
            .and_then(Value::as_str)
            .ok_or_else(|| "missing profile".to_owned())?;
        self.set_profile(profile)?;
        if !self.game_mode_active() {
            self.set_saved(profile);
            self.persist_profile(profile);
        }
        Ok(Value::Null)
    }

    pub fn game_mode_active(&self) -> bool {
        self.paths.game_mode_profile_path().exists()
    }

    pub fn persist_profile(&self, name: &str) {
        if name.is_empty() {
            return;
        }
        let Some(path) = self.paths.persisted_profile_path() else {
            return;
        };
        let _ = write_json_file(&path, &json!({ "profile": name }));
    }

    pub fn read_persisted_profile(&self) -> String {
        let Some(path) = self.paths.persisted_profile_path() else {
            return String::new();
        };
        read_persisted_profile_at(&path).unwrap_or_default()
    }

    pub fn apply_delay(&self) -> Duration {
        match self.paths.power_config_path() {
            Some(path) => apply_delay_at(&path),
            None => Duration::from_millis(400),
        }
    }

    pub fn should_seed_balanced(&self) -> bool {
        should_seed_balanced(
            &self.saved(),
            &self.active_profile(),
            self.game_mode_active(),
        )
    }

    /// Re-apply the user's definition for `active` via the helper. No-ops when
    /// the profile is not configured, and logs a failure at most once per
    /// profile change.
    pub fn apply_active_profile(&self, active: &str) {
        let cfg = self
            .paths
            .power_config_path()
            .and_then(|p| fs::read(p).ok())
            .unwrap_or_default();
        if should_apply_profile(&cfg, active).is_empty() {
            return;
        }
        let _guard = self.apply_lock.lock();
        match self.applier.apply_profile(active) {
            Ok(()) => {
                if let Ok(mut g) = self.last_apply_err.lock() {
                    g.clear();
                }
            }
            Err(err) => {
                if let Ok(mut g) = self.last_apply_err.lock() {
                    if *g != active {
                        *g = active.to_owned();
                        eprintln!("toren-shell: apply-profile {active:?} failed: {err}");
                    }
                }
            }
        }
    }

    /// Debounce re-applying the active profile. A burst of PropertiesChanged
    /// coalesces by superseding the generation; the profile is resolved when
    /// the timer fires, not when scheduled.
    pub fn schedule_apply(self: &Arc<Self>) {
        let generation = self.apply_generation.fetch_add(1, Ordering::SeqCst) + 1;
        let delay = self.apply_delay();
        let state = Arc::clone(self);
        std::thread::spawn(move || {
            std::thread::sleep(delay);
            if state.apply_generation.load(Ordering::SeqCst) == generation {
                state.apply_active_profile(&state.active_profile());
            }
        });
    }

    /// Runs on every PropertiesChanged: persist a genuine pick or re-assert the
    /// saved pick over a late ppd default.
    pub fn maybe_handle_profile_change(&self) {
        let active = self.active_profile();
        let saved = self.saved();
        let st = read_power_state_from(&self.paths.power_supply_root);
        let on_battery = st.present && st.discharging;
        let saver_feature = perf_flag_default_at(
            self.paths.perf_path().as_deref(),
            "autoPowerSaverOnBattery",
            true,
        );
        match decide_profile_change(
            &active,
            &saved,
            self.restore_done(),
            on_battery,
            saver_feature,
            self.game_mode_active(),
            self.since_ac_flip(),
            self.since_restore(),
        ) {
            ProfileAction::Persist => {
                self.persist_profile(&active);
                self.set_saved(&active);
            }
            ProfileAction::Reassert => {
                if let Err(err) = self.set_profile(&saved) {
                    eprintln!(
                        "toren-shell: re-assert power profile {saved:?} over ppd default {active:?}: {err}"
                    );
                }
            }
            ProfileAction::None => {}
        }
    }

    pub fn publish(&self) {
        let frame = json!({
            "active_profile": self.active_profile(),
            "profiles": self.profiles(),
        });
        if let Ok(bytes) = serde_json::to_vec(&frame) {
            publish_frame(&self.publisher, bytes);
        }
    }

    /// Boot-time sequence used by the daemon: read the saved pick before any
    /// signal can rewrite it, restore or seed balanced, mark restore done, and
    /// publish the first frame.
    pub fn start(&self) {
        let saved = self.read_persisted_profile();
        self.set_saved(&saved);
        if !saved.is_empty() && saved != self.active_profile() {
            if let Err(err) = self.set_profile(&saved) {
                eprintln!("toren-shell: restore power profile {saved:?}: {err}");
            }
        }
        if should_seed_balanced(&saved, &self.active_profile(), self.game_mode_active()) {
            match self.set_profile(SEED_PROFILE) {
                Ok(()) => {
                    self.set_saved(SEED_PROFILE);
                    self.persist_profile(SEED_PROFILE);
                }
                Err(err) => {
                    eprintln!("toren-shell: seed power profile {SEED_PROFILE:?}: {err}");
                }
            }
        }
        self.mark_restore_done();
        self.publish();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicI64, AtomicUsize};

    struct FakeBackend {
        active: Mutex<String>,
        profiles: Mutex<Vec<String>>,
        set_calls: Mutex<Vec<String>>,
    }

    impl FakeBackend {
        fn new(active: &str, profiles: &[&str]) -> Self {
            Self {
                active: Mutex::new(active.to_owned()),
                profiles: Mutex::new(profiles.iter().map(|s| (*s).to_owned()).collect()),
                set_calls: Mutex::new(Vec::new()),
            }
        }
    }

    impl PowerProfilesBackend for FakeBackend {
        fn active_profile(&self) -> Option<String> {
            Some(self.active.lock().unwrap().clone())
        }
        fn profiles(&self) -> Vec<String> {
            self.profiles.lock().unwrap().clone()
        }
        fn set_active_profile(&self, name: &str) -> Result<(), String> {
            self.set_calls.lock().unwrap().push(name.to_owned());
            *self.active.lock().unwrap() = name.to_owned();
            Ok(())
        }
    }

    struct RecordingApplier {
        calls: Mutex<Vec<String>>,
        fail: bool,
    }

    impl ProfileApplier for RecordingApplier {
        fn apply_profile(&self, profile: &str) -> Result<(), String> {
            self.calls.lock().unwrap().push(profile.to_owned());
            if self.fail {
                Err("boom".into())
            } else {
                Ok(())
            }
        }
    }

    fn temp_paths(dir: &Path) -> PowerProfilesPaths {
        PowerProfilesPaths {
            config_dir: Some(dir.join("toren")),
            state_dir: dir.join("state"),
            game_mode_file: None,
            power_supply_root: dir.join("power_supply"),
        }
    }

    #[test]
    fn profile_names_preserves_order_and_filters_bad_rows() {
        let rows = vec![
            HashMap::from([("Profile".to_owned(), Some("power-saver".to_owned()))]),
            HashMap::from([("Profile".to_owned(), Some("balanced".to_owned()))]),
            HashMap::from([("Driver".to_owned(), Some("only".to_owned()))]),
            HashMap::from([("Profile".to_owned(), Some(String::new()))]),
            HashMap::from([("Profile".to_owned(), None)]),
            HashMap::from([("Profile".to_owned(), Some("performance".to_owned()))]),
        ];
        assert_eq!(
            profile_names(Some(&rows)),
            Some(vec![
                "power-saver".to_owned(),
                "balanced".to_owned(),
                "performance".to_owned()
            ])
        );
        assert_eq!(profile_names(None), None);
    }

    #[test]
    fn profile_names_extracts_dbus_prop_maps() {
        let row = |name: &str| -> dbus::arg::PropMap {
            let mut m = dbus::arg::PropMap::new();
            m.insert(
                "Profile".into(),
                dbus::arg::Variant(Box::new(name.to_owned()) as Box<dyn dbus::arg::RefArg>),
            );
            m
        };
        let mut missing = dbus::arg::PropMap::new();
        missing.insert(
            "Driver".into(),
            dbus::arg::Variant(Box::new("only".to_owned()) as Box<dyn dbus::arg::RefArg>),
        );
        let rows = vec![row("power-saver"), row("balanced"), missing, row("performance")];
        assert_eq!(
            profile_names_from_propmaps(&rows),
            vec!["power-saver", "balanced", "performance"]
        );
    }

    #[test]
    fn should_apply_profile_guard_table() {
        let cases = [
            ("{\"chargeLimit\":80}", "balanced", ""),
            (
                "{\"profiles\":{\"performance\":{\"epp\":\"performance\"}}}",
                "balanced",
                "",
            ),
            ("{\"profiles\":{\"balanced\":{}}}", "", ""),
            ("not json", "balanced", ""),
            ("{\"profiles\":{\"balanced\":{\"governor\":\"powersave\"}}}", "balanced", "balanced"),
        ];
        for (cfg, active, want) in cases {
            assert_eq!(should_apply_profile(cfg.as_bytes(), active), want);
        }
    }

    #[test]
    fn apply_active_profile_no_config_never_invokes_helper() {
        let dir = std::env::temp_dir().join(format!(
            "toren-pp-test-{}-{}",
            std::process::id(),
            SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()
        ));
        let _ = fs::remove_dir_all(&dir);
        let paths = temp_paths(&dir);
        let cfg_dir = paths.config_dir.clone().unwrap();
        fs::create_dir_all(&cfg_dir).unwrap();
        let cfg_path = cfg_dir.join("power.json");
        fs::write(&cfg_path, "{\"chargeLimit\":80}").unwrap();

        let applier = Arc::new(RecordingApplier {
            calls: Mutex::new(Vec::new()),
            fail: false,
        });
        let state = PowerProfilesState::new(
            Arc::new(FakeBackend::new("balanced", &["balanced"])),
            None,
            applier.clone(),
            paths,
        );
        state.apply_active_profile("balanced");
        assert!(applier.calls.lock().unwrap().is_empty());

        fs::write(
            &cfg_path,
            "{\"profiles\":{\"balanced\":{\"governor\":\"powersave\"}}}",
        )
        .unwrap();
        state.apply_active_profile("balanced");
        assert_eq!(*applier.calls.lock().unwrap(), vec!["balanced".to_owned()]);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn apply_delay_defaults_and_reads_config() {
        let dir = std::env::temp_dir().join(format!(
            "toren-pp-delay-{}-{}",
            std::process::id(),
            SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()
        ));
        let _ = fs::remove_dir_all(&dir);
        let paths = temp_paths(&dir);
        let cfg_dir = paths.config_dir.clone().unwrap();
        fs::create_dir_all(&cfg_dir).unwrap();
        let path = cfg_dir.join("power.json");
        assert_eq!(apply_delay_at(&path), Duration::from_millis(400));
        fs::write(&path, "{\"applyDelayMs\":1000}").unwrap();
        assert_eq!(apply_delay_at(&path), Duration::from_secs(1));
        fs::write(&path, "{\"applyDelayMs\":0}").unwrap();
        assert_eq!(apply_delay_at(&path), Duration::from_millis(400));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn decide_profile_change_full_table() {
        let long = Duration::from_secs(3600);
        let near = Duration::from_secs(2);
        let cases = [
            ("empty profile", "", "balanced", true, false, false, false, long, long, ProfileAction::None),
            ("before restore", "performance", "balanced", false, false, false, false, long, long, ProfileAction::None),
            ("game mode owns", "performance", "balanced", true, false, false, true, long, long, ProfileAction::None),
            ("game mode wins near restore", "performance", "balanced", true, false, false, true, long, near, ProfileAction::None),
            ("battery saver", "power-saver", "balanced", true, true, true, false, long, long, ProfileAction::None),
            ("AC flip automatic", "performance", "balanced", true, false, false, false, near, long, ProfileAction::None),
            ("ppd drift near restore", "performance", "balanced", true, false, false, false, long, near, ProfileAction::Reassert),
            ("no saved pick", "performance", "", true, false, false, false, long, near, ProfileAction::Persist),
            ("equal saved", "balanced", "balanced", true, false, false, false, long, near, ProfileAction::Persist),
            ("saver on AC", "power-saver", "balanced", true, false, true, false, long, long, ProfileAction::Persist),
            ("performance settled", "performance", "balanced", true, false, false, false, long, long, ProfileAction::Persist),
            ("settled balanced", "balanced", "balanced", true, false, false, false, long, long, ProfileAction::Persist),
        ];
        for (name, active, saved, restore_done, on_bat, saver, game, since_flip, since_restore, want) in cases {
            assert_eq!(
                decide_profile_change(active, saved, restore_done, on_bat, saver, game, since_flip, since_restore),
                want,
                "{name}"
            );
        }
    }

    #[test]
    fn should_seed_balanced_table() {
        let cases = [
            ("", "performance", false, true),
            ("performance", "performance", false, false),
            ("balanced", "performance", false, false),
            ("", "power-saver", false, false),
            ("", "balanced", false, false),
            ("", "performance", true, false),
        ];
        for (saved, active, gaming, want) in cases {
            assert_eq!(should_seed_balanced(saved, active, gaming), want);
        }
    }

    #[test]
    fn start_restores_or_seeds_and_publishes() {
        let dir = std::env::temp_dir().join(format!(
            "toren-pp-start-{}-{}",
            std::process::id(),
            SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()
        ));
        let _ = fs::remove_dir_all(&dir);
        let paths = temp_paths(&dir);
        fs::create_dir_all(paths.config_dir.as_ref().unwrap()).unwrap();
        fs::write(
            paths.persisted_profile_path().unwrap(),
            "{\"profile\":\"power-saver\"}",
        )
        .unwrap();
        let backend = Arc::new(FakeBackend::new("balanced", &["balanced", "power-saver"]));
        let applier = Arc::new(RecordingApplier {
            calls: Mutex::new(Vec::new()),
            fail: false,
        });
        let frames = Arc::new(Mutex::new(Vec::new()));
        let frames2 = frames.clone();
        let sink: PublishFn = Arc::new(move |f| frames2.lock().unwrap().push(f));
        let state = PowerProfilesState::new(backend.clone(), Some(sink), applier, paths);
        state.start();
        assert_eq!(state.saved(), "power-saver");
        assert_eq!(state.active_profile(), "power-saver");
        assert!(state.restore_done());
        let frames = frames.lock().unwrap();
        assert_eq!(frames.len(), 1);
        let v: Value = serde_json::from_slice(&frames[0]).unwrap();
        assert_eq!(v["active_profile"], "power-saver");
        assert_eq!(v["profiles"], json!(["balanced", "power-saver"]));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn set_profile_rejects_empty_and_unknown_before_bus() {
        let backend = Arc::new(FakeBackend::new("balanced", &["balanced"]));
        let dir = std::env::temp_dir().join(format!(
            "toren-pp-set-{}-{}",
            std::process::id(),
            SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()
        ));
        let state = PowerProfilesState::new(
            backend.clone(),
            None,
            Arc::new(RecordingApplier {
                calls: Mutex::new(Vec::new()),
                fail: false,
            }),
            temp_paths(&dir),
        );
        assert_eq!(state.set_profile("").unwrap_err(), "empty profile");
        assert_eq!(state.set_profile("performance").unwrap_err(), "unknown profile: performance");
        assert!(backend.set_calls.lock().unwrap().is_empty());
        state.set_profile("balanced").unwrap();
        assert_eq!(*backend.set_calls.lock().unwrap(), vec!["balanced".to_owned()]);
    }

    #[test]
    fn maybe_handle_profile_change_reasserts_and_persists() {
        let dir = std::env::temp_dir().join(format!(
            "toren-pp-change-{}-{}",
            std::process::id(),
            SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()
        ));
        let _ = fs::remove_dir_all(&dir);
        let paths = temp_paths(&dir);
        fs::create_dir_all(paths.config_dir.as_ref().unwrap()).unwrap();
        let clock = Arc::new(AtomicI64::new(1_000_000_000_000i64));
        let clock2 = clock.clone();
        let backend = Arc::new(FakeBackend::new("performance", &["balanced", "performance"]));
        let state = PowerProfilesState::new(
            backend.clone(),
            None,
            Arc::new(RecordingApplier {
                calls: Mutex::new(Vec::new()),
                fail: false,
            }),
            paths,
        )
        .with_clock(Arc::new(move || clock2.load(Ordering::SeqCst)));
        state.set_saved("balanced");
        state.mark_restore_done();
        clock.store(clock.load(Ordering::SeqCst) + 1_000_000_000, Ordering::SeqCst); // 1s later
        state.maybe_handle_profile_change();
        assert_eq!(state.active_profile(), "balanced");
        assert_eq!(state.saved(), "balanced");
        // After the restore window, a genuine pick persists.
        clock.store(clock.load(Ordering::SeqCst) + 20_000_000_000, Ordering::SeqCst);
        backend.set_active_profile("performance").unwrap();
        state.maybe_handle_profile_change();
        assert_eq!(state.saved(), "performance");
        assert_eq!(state.read_persisted_profile(), "performance");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn since_stamp_never_set_is_long_and_clamps_future() {
        assert!(since_stamp(0, 1) > Duration::from_secs(100 * 365 * 24 * 3600));
        assert_eq!(since_stamp(100, 50), Duration::ZERO);
        assert_eq!(since_stamp(100, 150), Duration::from_nanos(50));
    }

    #[test]
    fn read_power_state_from_selects_system_battery() {
        let dir = std::env::temp_dir().join(format!(
            "toren-pp-power-{}-{}",
            std::process::id(),
            SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("AC")).unwrap();
        fs::write(dir.join("AC/type"), "Mains").unwrap();
        fs::write(dir.join("AC/online"), "1").unwrap();
        fs::create_dir_all(dir.join("BAT0")).unwrap();
        fs::write(dir.join("BAT0/type"), "Battery").unwrap();
        fs::write(dir.join("BAT0/present"), "1").unwrap();
        fs::write(dir.join("BAT0/status"), "Discharging").unwrap();
        fs::write(dir.join("BAT0/capacity"), "42").unwrap();
        fs::create_dir_all(dir.join("hidpp_battery")).unwrap();
        fs::write(dir.join("hidpp_battery/type"), "Battery").unwrap();
        fs::write(dir.join("hidpp_battery/scope"), "Device").unwrap();
        fs::write(dir.join("hidpp_battery/present"), "1").unwrap();
        fs::write(dir.join("hidpp_battery/status"), "Discharging").unwrap();
        fs::write(dir.join("hidpp_battery/capacity"), "1").unwrap();
        let st = read_power_state_from(&dir);
        assert!(st.have_ac);
        assert!(st.online);
        assert!(st.present);
        assert!(st.discharging);
        assert_eq!(st.percent, 42);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn apply_failure_is_logged_once_per_profile_change() {
        let dir = std::env::temp_dir().join(format!(
            "toren-pp-fail-{}-{}",
            std::process::id(),
            SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()
        ));
        let _ = fs::remove_dir_all(&dir);
        let paths = temp_paths(&dir);
        fs::create_dir_all(paths.config_dir.as_ref().unwrap()).unwrap();
        fs::write(
            paths.config_dir.as_ref().unwrap().join("power.json"),
            "{\"profiles\":{\"balanced\":{}}}",
        )
        .unwrap();
        let counter = Arc::new(AtomicUsize::new(0));
        let applier = Arc::new({
            struct FailApplier(Arc<AtomicUsize>);
            impl ProfileApplier for FailApplier {
                fn apply_profile(&self, _: &str) -> Result<(), String> {
                    self.0.fetch_add(1, Ordering::SeqCst);
                    Err("nope".into())
                }
            }
            FailApplier(counter.clone())
        });
        let state = PowerProfilesState::new(
            Arc::new(FakeBackend::new("balanced", &["balanced"])),
            None,
            applier,
            paths,
        );
        state.apply_active_profile("balanced");
        state.apply_active_profile("balanced");
        assert_eq!(counter.load(Ordering::SeqCst), 2);
        let _ = fs::remove_dir_all(&dir);
    }
}
