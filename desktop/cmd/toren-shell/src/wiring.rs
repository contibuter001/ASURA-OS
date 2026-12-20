//! The daemon side of the Phase 2 subsystems: the settings topic, the theme
//! pipeline (paint worker, wallpaper mirror, knob and sun watches, lighting),
//! power profiles and the login1 sleep guard. The subsystems themselves live in
//! `toren-shell-p2b-core` and `toren-shell-p2b-dbus`; this module hooks them
//! onto the daemon's topics, calls and workers.

use crate::daemon::Daemon;
use crate::settings_store::SettingsStore;
use crate::wallpaper::{wallpaper_sock, WallpaperFrame};
use serde_json::Value;
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, ErrorKind, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Condvar, Mutex, Weak};
use std::thread;
use std::time::{Duration, Instant, SystemTime};
use toren_shell_p2b_core::{matugen, music, settings as core_settings, stage};
use toren_shell_p2b_dbus::login1::{self, Login1, Login1Inhibitor, Login1SleepDelay};
use toren_shell_p2b_dbus::network as net;
use toren_shell_p2b_dbus::polkit as pk;
use toren_shell_p2b_dbus::powerprofiles as pp;
use toren_shell_p2b_dbus::prompter as kp;
use toren_shell_p2b_dbus::sleepwake as sw;
use toren_shell_p2b_dbus::tray;
use toren_wm::{
    ACTION_BORDER_COLORS, ACTION_CONFIG_RELOAD, ACTION_CURSOR_REASSERT, ACTION_OUTPUT_POWER,
    CAP_CONFIG_RELOAD, CAP_OUTPUT_POWER, CAP_PALETTE_BORDER,
};

/// The live power-profile integration the daemon and the auto-saver share.
pub type PowerProfilesHook = pp::PowerProfilesState;
pub type MusicHook = music::MusicState;
pub type NetworkHook = net::NetworkState;
pub type PolkitHook = pk::PolkitAgent;
pub type TrayHook = tray::TrayState;
pub type PrompterHook = kp::Prompter;

/// A coalescing wake-up: any number of kicks before the worker runs collapse
/// into one pass, like the Go daemon's one-slot signal channels.
pub struct Kick {
    pending: Mutex<bool>,
    cv: Condvar,
}

impl Default for Kick {
    fn default() -> Self {
        Self::new()
    }
}

impl Kick {
    pub fn new() -> Self {
        Self {
            pending: Mutex::new(false),
            cv: Condvar::new(),
        }
    }

    pub fn kick(&self) {
        *self.pending.lock().unwrap() = true;
        self.cv.notify_one();
    }

    /// Take a pending kick without blocking.
    pub fn take(&self) -> bool {
        std::mem::take(&mut *self.pending.lock().unwrap())
    }

    /// Block until kicked; false once `quit` is set.
    pub fn wait(&self, quit: &AtomicBool) -> bool {
        let mut g = self.pending.lock().unwrap();
        loop {
            if quit.load(Ordering::SeqCst) {
                return false;
            }
            if *g {
                *g = false;
                return true;
            }
            g = self.cv.wait_timeout(g, Duration::from_millis(250)).unwrap().0;
        }
    }
}

// ---------------------------------------------------------------- settings

/// Settings topic and calls: the daemon is the sole writer of shell.json and
/// re-publishes on every patch, reset or external edit.
pub fn start_settings(d: &Arc<Daemon>) {
    let store = Arc::new(SettingsStore::new(
        &crate::paths::toren_config_dir().join("shell.json"),
    ));
    let frame = install_settings(d, store.clone());
    // Land the saved system font on login without waiting for a change.
    thread::spawn(move || matugen::apply_font(&frame));
    let quit = d.quit.clone();
    thread::spawn(move || store.watch(quit));
}

/// Register the store, its topic and its calls; returns the first frame.
pub fn install_settings(d: &Arc<Daemon>, store: Arc<SettingsStore>) -> Vec<u8> {
    d.set_settings_store(store.clone());
    let topic = d.register_topic("settings");
    // The Hub gates its settings surface off these; fixed for the daemon's life.
    store.set_gating(Some(caps_map(d)), Vec::new(), window_rule_actions(d));
    let frame = store.frame();
    let last_theme = Mutex::new(core_settings::matugen_theme_sig(&frame));
    let last_font = Mutex::new(core_settings::font_sig(&frame));
    let weak: Weak<Daemon> = Arc::downgrade(d);
    let t = topic.clone();
    store.set_on_change(Some(Arc::new(move |f: &[u8]| {
        t.publish(f.to_vec());
        let sig = core_settings::matugen_theme_sig(f);
        let theme_changed = {
            let mut last = last_theme.lock().unwrap();
            let changed = *last != sig;
            *last = sig;
            changed
        };
        if theme_changed {
            if let Some(d) = weak.upgrade() {
                d.paint.kick();
            }
        }
        let fs = core_settings::font_sig(f);
        let font_changed = {
            let mut last = last_font.lock().unwrap();
            let changed = *last != fs;
            *last = fs;
            changed
        };
        if font_changed {
            let f = f.to_vec();
            thread::spawn(move || matugen::apply_font(&f));
        }
    })));
    topic.publish(frame.clone());

    let s = store.clone();
    d.register_call(
        "settings.patch",
        Arc::new(move |raw: Value| {
            let path = raw.get("path").and_then(Value::as_str).unwrap_or("");
            let value = raw
                .get("value")
                .cloned()
                .ok_or_else(|| "missing value".to_string())?;
            s.patch_value(path, value)?;
            Ok(Value::Null)
        }),
    );
    let s = store;
    d.register_call(
        "settings.reset",
        Arc::new(move |raw: Value| {
            let path = raw.get("path").and_then(Value::as_str).unwrap_or("");
            s.reset(path)?;
            Ok(Value::Null)
        }),
    );
    frame
}

/// Every capability with an explicit boolean, so the Hub never reads a missing
/// key as supported. No provider reads as all-false.
fn caps_map(d: &Daemon) -> BTreeMap<String, bool> {
    let caps = d.wmc.as_ref().and_then(|c| c.caps().ok());
    toren_wm::all_capabilities()
        .into_iter()
        .map(|c| (c.0.to_string(), caps.as_ref().is_some_and(|k| k.has(c))))
        .collect()
}

fn window_rule_actions(d: &Daemon) -> Vec<String> {
    d.wmc
        .as_ref()
        .and_then(|c| c.caps().ok())
        .map(|c| c.window_rule_actions)
        .unwrap_or_default()
}

/// `barstyle <id>`.
pub fn barstyle_cli(d: &Daemon, args: &[String]) -> String {
    match d.settings_store() {
        Some(store) => core_settings::dispatch_barstyle(store.core(), args),
        None => "err barstyle: settings not ready".into(),
    }
}

// ---------------------------------------------------------------- theming

/// `theme <scheme>` and `theme remove <id>`: write theme.theme through the
/// settings store, which validates, persists, publishes and wakes the paint
/// worker. `theme catalog` is answered client-side and never gets here.
pub fn theme_cli(d: &Daemon, args: &[String]) -> String {
    if args.is_empty() {
        return "err theme: expected a scheme name (or `catalog`)".into();
    }
    if args[0] == "remove" && args.len() >= 2 {
        let id = args[1..].join(" ");
        if let Some(store) = d.settings_store() {
            if store.theme_name() == id {
                if let Err(e) = store.patch_value("theme.theme", Value::String("Default".into())) {
                    return format!("err theme: {e}");
                }
            }
        }
        return match crate::usertheme::remove_user_theme(&id) {
            Ok(()) => "ok".into(),
            Err(e) => format!("err theme: {e}"),
        };
    }
    let Some(store) = d.settings_store() else {
        return "err theme: settings not ready".into();
    };
    match store.patch_value("theme.theme", Value::String(args.join(" "))) {
        Ok(()) => "ok".into(),
        Err(e) => format!("err theme: {e}"),
    }
}

/// `gtk apply <light|dark>`: one writer for gtk-theme, color-scheme and accent.
pub fn gtk_cli(args: &[String]) -> String {
    if args.len() != 2 || args[0] != "apply" {
        return "err gtk: expected `apply <light|dark>`".into();
    }
    if args[1] != "light" && args[1] != "dark" {
        return "err gtk: mode must be light or dark".into();
    }
    matugen::matugen_reload(&args[1]);
    "ok".into()
}

/// `matugen-preview <image>`: print the palette an image would produce.
pub fn matugen_preview(img: &str) -> Result<(), String> {
    let out = matugen::matugen_preview(img)?;
    println!("{}", serde_json::to_string(&out).map_err(|e| e.to_string())?);
    Ok(())
}

/// Regenerate the palette for what is on screen: a fixed named theme owns the
/// palette outright; otherwise the wallpaper drives it while Match wallpaper is
/// on. Runs for the daemon's life.
pub fn paint_worker(d: Arc<Daemon>) {
    if let Some(wmc) = d.wmc.clone() {
        matugen::set_cursor_reassert_hook(Some(Arc::new(move || {
            let _ = wmc.act(ACTION_CURSOR_REASSERT, &[]);
        })));
    }
    while d.paint.wait(&d.quit) {
        let pic = d.wall.lock().unwrap().current_wall();
        crate::walltone::write_wallpaper_tone(&pic);
        if matugen::static_theme_active() {
            let name = matugen::static_theme_name();
            if name.is_empty() {
                continue;
            }
            if let Err(e) = matugen::matugen_apply_static(&name) {
                eprintln!("paintWorker matugen static: {e}");
                continue;
            }
            after_repaint(&d);
            continue;
        }
        if pic.is_empty() || !Path::new(&pic).is_file() || !matugen::matugen_follows() {
            continue;
        }
        if let Err(e) = matugen::matugen_apply(&pic) {
            // Keep the last good palette rather than reloading onto a fallback.
            eprintln!("paintWorker matugen: {e}");
            continue;
        }
        after_repaint(&d);
    }
}

fn after_repaint(d: &Daemon) {
    if let Some(wmc) = &d.wmc {
        if wmc.can(CAP_CONFIG_RELOAD) {
            let _ = wmc.act(ACTION_CONFIG_RELOAD, &["config-only"]);
        }
        // A config reload drops the live border to its config value.
        if wmc.can(CAP_PALETTE_BORDER) {
            if let Some((active, inactive)) = matugen::palette_border_colors() {
                let _ = wmc.act(ACTION_BORDER_COLORS, &[&active, &inactive]);
            }
        }
    }
    d.leds.kick();
}

/// Push the new accent at the lighting devices the user adopted.
pub fn leds_worker(d: Arc<Daemon>) {
    while d.leds.wait(&d.quit) {
        let _ = Command::new(crate::theming::find_hub_bin())
            .args(["lighting", "accent"])
            .status();
    }
}

pub fn watch_matugen_knobs(d: Arc<Daemon>) {
    let weak = Arc::downgrade(&d);
    matugen::watch_matugen_knobs(d.quit.clone(), move || {
        if let Some(d) = weak.upgrade() {
            d.paint.kick();
        }
    });
}

pub fn watch_sun_mode(d: Arc<Daemon>) {
    let weak = Arc::downgrade(&d);
    matugen::watch_sun_mode(d.quit.clone(), move || {
        if let Some(d) = weak.upgrade() {
            d.paint.kick();
        }
    });
}

/// Apply one toren-wallpaper frame; a changed picture wakes the paint worker.
pub fn apply_wallpaper_frame(d: &Daemon, frame: WallpaperFrame) {
    let update = d.wall.lock().unwrap().apply_frame(frame);
    if update.source_changed {
        d.paint.kick();
    }
}

/// Mirror toren-wallpaper's wallpaper topic for the daemon's life, reconnecting
/// with a small backoff; the retained frame reseeds the cache on each connect.
pub fn watch_wallpaper(d: Arc<Daemon>) {
    const MIN_BACKOFF: Duration = Duration::from_millis(150);
    const MAX_BACKOFF: Duration = Duration::from_secs(5);
    let mut backoff = MIN_BACKOFF;
    while !d.quit_flag() {
        let Ok(mut conn) = UnixStream::connect(wallpaper_sock()) else {
            sleep_unless_quit(&d.quit, backoff);
            backoff = (backoff * 2).min(MAX_BACKOFF);
            continue;
        };
        if conn.write_all(b"subscribe wallpaper\n").is_err() {
            continue;
        }
        backoff = MIN_BACKOFF;
        let _ = conn.set_read_timeout(Some(Duration::from_millis(500)));
        let mut reader = BufReader::new(conn);
        let mut buf = Vec::new();
        loop {
            if d.quit_flag() {
                return;
            }
            match reader.read_until(b'\n', &mut buf) {
                Ok(0) => break,
                Ok(_) => {
                    if let Ok(frame) = serde_json::from_slice::<WallpaperFrame>(&buf) {
                        apply_wallpaper_frame(&d, frame);
                    }
                    buf.clear();
                }
                // A timeout keeps the partial line in `buf` for the next read.
                Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
                Err(_) => break,
            }
        }
    }
}

fn sleep_unless_quit(quit: &AtomicBool, total: Duration) {
    let end = Instant::now() + total;
    while Instant::now() < end {
        if quit.load(Ordering::SeqCst) {
            return;
        }
        thread::sleep(Duration::from_millis(50).min(end - Instant::now()));
    }
}

// ---------------------------------------------------------------- power profiles

/// Power profiles: topic, setProfile call, PropertiesChanged watch and the
/// boot restore. A missing bus disables the feature without failing the daemon.
pub fn start_power_profiles(d: &Daemon) {
    let backend = match pp::DbusPowerProfiles::connect_system_bus() {
        Ok(b) => b,
        Err(e) => {
            eprintln!("toren-shell: power profiles disabled: {e}");
            return;
        }
    };
    let topic = d.register_topic("powerprofiles");
    let publish: toren_shell_p2b_dbus::PublishFn = Arc::new(move |f| topic.publish(f));
    let state = Arc::new(pp::PowerProfilesState::new(
        Arc::new(backend),
        Some(publish),
        Arc::new(pp::CommandProfileApplier),
        pp::PowerProfilesPaths::from_env(),
    ));
    *d.pp.lock().unwrap() = Some(state.clone());
    // Read the pick before signals are wired, so a boot PropertiesChanged
    // can't rewrite the store first.
    state.set_saved(&state.read_persisted_profile());
    let s = state.clone();
    if let Err(e) = login1::watch_properties_changed(pp::PP_PATH, d.quit.clone(), move || {
        s.publish();
        s.schedule_apply();
        s.maybe_handle_profile_change();
    }) {
        eprintln!("toren-shell: power profiles signal match failed: {e}");
    }
    let s = state.clone();
    d.register_call(
        "powerprofiles.setProfile",
        Arc::new(move |raw: Value| s.handle_set_profile_call(&raw)),
    );
    state.start();
}

pub fn read_persisted_profile() -> String {
    pp::read_persisted_profile()
}

pub fn game_mode_active() -> bool {
    pp::game_mode_active()
}

// ---------------------------------------------------------------- music

pub fn start_music(d: &Daemon) {
    let topic = d.register_topic("music");
    let publish: music::PublishFn = Arc::new(move |f: &[u8]| topic.publish(f.to_vec()));
    let state = Arc::new(music::MusicState::new(music::music_cache_dir()).with_publisher(publish));
    state.publish();
    *d.music.lock().unwrap() = Some(state);
}

// ---------------------------------------------------------------- stage

pub fn start_stage(d: &Daemon) {
    let topic = d.register_topic("stage");
    stage::migrate_stage();
    let payload = stage_status_json();
    topic.publish(payload.into_bytes());
}

fn stage_status_json() -> String {
    let walls = stage::load_stage_walls();
    serde_json::json!({
        "available": stage::stage_engine_available(),
        "phase": stage::read_last_stage_phase(),
        "walls": walls,
    })
    .to_string()
}

pub fn stage_cli(args: &[String]) -> String {
    match args.first().map(|s| s.as_str()) {
        Some("models") => stage::stage_models_json(),
        Some("available") => serde_json::json!({
            "available": stage::stage_engine_available(),
        })
        .to_string(),
        Some("status") => stage_status_json(),
        Some("cancel") => {
            stage::stage_cancel();
            "ok".into()
        }
        Some(other) => format!("err stage: unknown subcommand {other}"),
        None => "err stage: expected models, available, status, or cancel".into(),
    }
}

// ---------------------------------------------------------------- tray

pub fn start_tray(d: &Daemon) {
    let backend = match tray::DbusTrayBackend::connect_session_bus() {
        Ok(b) => b,
        Err(e) => {
            eprintln!("toren-shell: tray disabled: {e}");
            return;
        }
    };
    let topic = d.register_topic("tray");
    let publish: toren_shell_p2b_dbus::PublishFn = Arc::new(move |f| topic.publish(f));
    let state = tray::TrayState::new(
        Arc::new(backend),
        Some(publish),
        tray::TrayState::default_cache_dir(),
        Arc::new(|p| Path::new(p).exists()),
    );
    state.initialize(false);
    *d.tray.lock().unwrap() = Some(state);
}

// ---------------------------------------------------------------- network

pub fn start_network(d: &Daemon) {
    let backend = match net::DbusNetwork::connect_system_bus() {
        Ok(b) => b,
        Err(e) => {
            eprintln!("toren-shell: network disabled: {e}");
            return;
        }
    };
    let topic = d.register_topic("network");
    let publish: toren_shell_p2b_dbus::PublishFn = Arc::new(move |f| topic.publish(f));
    let state = Arc::new(net::NetworkState::new(Arc::new(backend), Some(publish)));
    *d.network.lock().unwrap() = Some(state.clone());
    register_network_calls(d, state.clone());
    state.publish();
}

fn str_field<'a>(raw: &'a Value, key: &str) -> &'a str {
    raw.get(key).and_then(|v| v.as_str()).unwrap_or("")
}

fn bool_field(raw: &Value, key: &str) -> bool {
    raw.get(key).and_then(|v| v.as_bool()).unwrap_or(false)
}

fn unit_ok(r: Result<(), String>) -> Result<Value, String> {
    r.map(|()| Value::Null)
}

fn register_network_calls(d: &Daemon, state: Arc<net::NetworkState>) {
    {
        let s = state.clone();
        d.register_call(
            "network.wifiSetEnabled",
            Arc::new(move |raw| unit_ok(s.set_wireless_enabled(bool_field(&raw, "enabled")))),
        );
    }
    {
        let s = state.clone();
        d.register_call("network.wifiScan", Arc::new(move |_| unit_ok(s.wifi_scan())));
    }
    {
        let s = state.clone();
        d.register_call(
            "network.wifiConnect",
            Arc::new(move |raw| {
                unit_ok(s.wifi_connect(
                    str_field(&raw, "ssid"),
                    str_field(&raw, "password"),
                    str_field(&raw, "bssid"),
                    bool_field(&raw, "hidden"),
                ))
            }),
        );
    }
    {
        let s = state.clone();
        d.register_call(
            "network.wifiDisconnect",
            Arc::new(move |_| unit_ok(s.wifi_disconnect())),
        );
    }
    {
        let s = state.clone();
        d.register_call(
            "network.wifiForget",
            Arc::new(move |raw| unit_ok(s.wifi_forget(str_field(&raw, "ssid")))),
        );
    }
    {
        let s = state.clone();
        d.register_call(
            "network.wifiSetAutoconnect",
            Arc::new(move |raw| {
                unit_ok(s.wifi_set_autoconnect(str_field(&raw, "ssid"), bool_field(&raw, "enabled")))
            }),
        );
    }
    {
        let s = state.clone();
        d.register_call(
            "network.dnsSet",
            Arc::new(move |raw| {
                let servers: Vec<String> = raw
                    .get("servers")
                    .and_then(|v| v.as_array())
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|x| x.as_str().map(str::to_owned))
                            .collect()
                    })
                    .unwrap_or_default();
                unit_ok(s.set_dns(str_field(&raw, "provider"), &servers))
            }),
        );
    }
    {
        let s = state.clone();
        d.register_call(
            "network.wgActivate",
            Arc::new(move |raw| unit_ok(s.wg_set_active(str_field(&raw, "uuid"), true))),
        );
    }
    {
        let s = state.clone();
        d.register_call(
            "network.wgDeactivate",
            Arc::new(move |raw| unit_ok(s.wg_set_active(str_field(&raw, "uuid"), false))),
        );
    }
    {
        let s = state.clone();
        d.register_call(
            "network.wgImport",
            Arc::new(move |raw| unit_ok(s.wg_import(str_field(&raw, "path")))),
        );
    }
    {
        let s = state;
        d.register_call(
            "network.wgDelete",
            Arc::new(move |raw| unit_ok(s.wg_delete(str_field(&raw, "uuid")))),
        );
    }
}

// ---------------------------------------------------------------- polkit

pub fn start_polkit(d: &Daemon) {
    let topic = d.register_topic("polkit");
    let publish: toren_shell_p2b_dbus::PublishFn = Arc::new(move |f| topic.publish(f));
    let agent = Arc::new(pk::PolkitAgent::new(Some(publish), Arc::new(pk::PasswdLookup)));
    let plan = pk::start_polkit(
        std::env::var("ASURA_POLKIT_AGENT").ok().as_deref(),
        Path::new(pk::DEFAULT_HELPER_PATH).exists(),
    );
    if plan.register_agent {
        eprintln!("toren-shell: polkit D-Bus agent registration requires system authority export");
    }
    *d.polkit.lock().unwrap() = Some(agent.clone());
    {
        let a = agent.clone();
        d.register_call(
            "polkit.submit",
            Arc::new(move |raw| {
                a.submit(str_field(&raw, "password"));
                Ok(Value::Null)
            }),
        );
    }
    {
        let a = agent.clone();
        d.register_call(
            "polkit.cancel",
            Arc::new(move |_| {
                a.cancel_current();
                Ok(Value::Null)
            }),
        );
    }
    agent.publish();
}

// ---------------------------------------------------------------- keyring prompter

pub fn start_keyring_prompter(d: &Arc<Daemon>) {
    let topic = d.register_topic("keyring");
    let show_topic = topic.clone();
    let hide_topic = topic;
    let weak_d = Arc::downgrade(d);
    let bus: Option<Arc<dyn kp::PrompterBus>> = kp::DbusPrompterBus::connect_session_bus()
        .ok()
        .map(|b| Arc::new(b) as Arc<dyn kp::PrompterBus>);
    let mon_weak = Arc::downgrade(d);
    let prompter = kp::Prompter::new(
        bus,
        Some(Arc::new(move |id, ptype, props| {
            let mon = weak_d
                .upgrade()
                .map(|d| d.active_monitor())
                .unwrap_or_default();
            let payload = kp::build_prompt_payload(id, ptype, props, &mon);
            if let Ok(bytes) = serde_json::to_vec(&payload) {
                show_topic.publish(bytes);
            }
        })),
        Some(Arc::new(move || hide_topic.publish(b"{}".to_vec()))),
        Some(Arc::new(move || {
            mon_weak
                .upgrade()
                .map(|d| d.active_monitor())
                .unwrap_or_default()
        })),
    );
    *d.prompter.lock().unwrap() = Some(prompter);
}

pub fn keyring_respond(d: &Daemon, cmd: &str, secret: &str) -> String {
    kp::handle_keyring_respond(d.prompter.lock().unwrap().as_deref(), cmd, secret)
}

// ---------------------------------------------------------------- sleep / wake

/// `sleep-ready`.
pub fn sleep_ready(d: &Daemon) -> String {
    let cycle = d.sleep.lock().unwrap().clone();
    sw::sleep_ready_reply(cycle.as_deref(), &[])
}

/// `suspend [transaction <token>]`.
pub fn suspend_cli(d: &Daemon, args: &[String]) -> String {
    let Some(cycle) = d.sleep.lock().unwrap().clone() else {
        return "err suspend: sleep guard is unavailable".into();
    };
    if args.is_empty() {
        return match cycle.request_suspend() {
            Ok(()) => "ok".into(),
            Err(e) => format!("err suspend: {e}"),
        };
    }
    if args.len() != 2 || args[0] != "transaction" {
        return "err suspend: expected no arguments or transaction <token>".into();
    }
    let request = match d.suspends.start(&args[1]) {
        Ok(r) => r,
        Err(e) => return format!("err suspend: {e}"),
    };
    let result = cycle.request_suspend_cancelled(&request);
    d.suspends.finish(&args[1], &request);
    match result {
        Ok(()) => "ok".into(),
        Err(e) => format!("err suspend: {e}"),
    }
}

/// `suspend-cancel transaction <token>`.
pub fn suspend_cancel_cli(d: &Daemon, args: &[String]) -> String {
    if args.len() != 2 || args[0] != "transaction" {
        return "err suspend-cancel: expected transaction <token>".into();
    }
    match d.suspends.cancel(&args[1]) {
        Ok(()) => "ok".into(),
        Err(e) => format!("err suspend-cancel: {e}"),
    }
}

struct SleepGuard {
    login1: Arc<Login1>,
    signals: mpsc::Receiver<sw::SleepSignal>,
    stop: Arc<AtomicBool>,
    cycle: Arc<sw::SleepCycle>,
}

impl SleepGuard {
    fn release(&self) {
        self.cycle.stop_wake();
        self.cycle.delay.release();
        self.cycle.block.release();
        self.stop.store(true, Ordering::SeqCst);
    }
}

struct WmOutputPower(Arc<toren_wm::Client>);

impl sw::OutputPower for WmOutputPower {
    fn has_output_power(&self) -> bool {
        self.0.can(CAP_OUTPUT_POWER)
    }
    fn set_output_on(&self, timeout: Duration) -> Result<(), String> {
        let (ctx, _token) = toren_wm::Context::with_timeout(timeout);
        self.0
            .act_context(&ctx, ACTION_OUTPUT_POWER, &["on"])
            .map_err(|e| e.to_string())
    }
}

fn runtime_dir() -> std::path::PathBuf {
    match std::env::var("XDG_RUNTIME_DIR") {
        Ok(d) if !d.is_empty() => d.into(),
        _ => std::env::temp_dir(),
    }
}

fn connect_sleep_guard(d: &Arc<Daemon>) -> Result<SleepGuard, String> {
    let login1 = Login1::connect(sw::LOGIN1_CALL_WAIT)?;
    let (id, path, active) = login1
        .own_graphical_session()
        .map_err(|e| format!("identify this graphical session: {e}"))?;
    if std::env::var("XDG_SESSION_ID").unwrap_or_default() != id {
        std::env::set_var("XDG_SESSION_ID", &id);
    }
    let stream = login1::spawn_sleep_signals(&path)?;
    // Toren's lid, power key and idle daemon call logind directly, so a hard
    // "block" inhibitor would stop the laptop sleeping at all: the second lock
    // is a delay too, released with the first once the session is locked.
    let block = Arc::new(Login1Inhibitor::new(
        login1.clone(),
        "delay",
        "toren-shell",
        "lock the session before suspend",
    ));
    let delay = Arc::new(Login1SleepDelay::new(
        login1.clone(),
        "toren-shell",
        "finish securing the session lock before suspend",
    ));
    let mut cycle = sw::SleepCycle::new(delay, block);
    cycle.lock = Arc::new(|deadline: SystemTime| {
        let left = deadline
            .duration_since(SystemTime::now())
            .unwrap_or_default();
        crate::actions::ensure_session_locked(Instant::now() + left)
    });
    if let Some(wmc) = d.wmc.clone() {
        let quit = d.quit.clone();
        cycle.wake = Some(Arc::new(move |cancel: Arc<AtomicBool>| {
            sw::hold_awake(
                &runtime_dir(),
                &WmOutputPower(wmc.clone()),
                &quit,
                &cancel,
                sw::WAKE_HOLD,
                sw::WAKE_STEP,
                sw::WAKE_ACTION_WAIT,
            )
        }));
    }
    cycle.lighting = Some(Arc::new(|cancel: Arc<AtomicBool>| {
        sw::apply_wake_lighting(&cancel)
    }));
    let l = login1.clone();
    cycle.suspend = Some(Arc::new(move || l.suspend()));
    let l = login1.clone();
    let p = path.clone();
    cycle.active_check = Some(Arc::new(move || l.session_active(&p)));
    cycle.suspend_offset = Some(Arc::new(sw::system_suspend_offset));
    cycle.logf = Arc::new(|m: &str| eprintln!("{m}"));
    cycle.disconnected = Some(Mutex::new(stream.disconnected));
    cycle.session_path = path;
    cycle.set_session_active(active);
    cycle.mark_wake_offset();
    Ok(SleepGuard {
        login1,
        signals: stream.signals,
        stop: stream.stop,
        cycle: Arc::new(cycle),
    })
}

/// Bring the guard up to a protected state, replaying a wake the previous
/// connection may have missed.
fn arm_sleep_guard(guard: &SleepGuard, stale: Option<&SleepGuard>) -> Result<(), String> {
    let active = guard
        .login1
        .session_active(&guard.cycle.session_path)
        .map_err(|e| format!("refresh graphical session activity: {e}"))?;
    guard.cycle.set_session_active(active);
    if !guard.cycle.protect() {
        return Err("acquire live login1 sleep protection".into());
    }
    let sleeping = guard
        .login1
        .preparing_for_sleep()
        .map_err(|e| format!("refresh login1 sleep phase: {e}"))?;
    if sleeping {
        if !guard.cycle.handle(true) {
            return Err("restore protection for in-progress sleep".into());
        }
    } else if let Some(stale) = stale {
        if (stale.cycle.sleep_in_progress() || stale.cycle.suspend_since_last_wake())
            && !guard.cycle.handle(false)
        {
            return Err("replay wake recovery after lost login1 signal".into());
        }
    }
    Ok(())
}

/// Keep one protected login1 connection published to IPC; a broken signal
/// stream reconnects in-process and the old inhibitors overlap the new ones.
pub fn start_sleep_wake(d: &Arc<Daemon>) {
    let d = d.clone();
    thread::spawn(move || supervise_sleep_wake(d));
}

fn supervise_sleep_wake(d: Arc<Daemon>) {
    let (quit_tx, quit_rx) = mpsc::channel::<()>();
    {
        let quit = d.quit.clone();
        thread::spawn(move || {
            while !quit.load(Ordering::SeqCst) {
                thread::sleep(Duration::from_millis(100));
            }
            let _ = quit_tx.send(());
        });
    }
    let mut stale: Option<SleepGuard> = None;
    let mut last_failure_log: Option<Instant> = None;
    while !d.quit_flag() {
        let attempt = connect_sleep_guard(&d).and_then(|g| match arm_sleep_guard(&g, stale.as_ref()) {
            Ok(()) => Ok(g),
            Err(e) => {
                g.release();
                Err(e)
            }
        });
        let guard = match attempt {
            Ok(g) => g,
            Err(e) => {
                if last_failure_log.map_or(true, |t| t.elapsed() >= Duration::from_secs(2)) {
                    eprintln!("toren-shell: sleep guard reconnect pending: {e}");
                    last_failure_log = Some(Instant::now());
                }
                // A box without logind keeps retrying quietly, but not hot.
                sleep_unless_quit(&d.quit, sw::SLEEP_RECONNECT_STEP.max(Duration::from_millis(500)));
                continue;
            }
        };
        *d.sleep.lock().unwrap() = Some(guard.cycle.clone());
        if let Some(old) = stale.take() {
            old.release();
        }
        let result = sw::run_sleep_signals(
            &guard.signals,
            &quit_rx,
            &guard.cycle,
            true,
            sw::SLEEP_GUARD_RETRY,
        );
        *d.sleep.lock().unwrap() = None;
        match result {
            Ok(()) => {
                guard.release();
                return;
            }
            Err(e) => {
                eprintln!("toren-shell: sleep guard reconnecting: {e}");
                if e == sw::ERR_LOGIN1_OWNER_RESTART {
                    // The FDs died with logind; the cycle still knows a missed resume.
                    guard.release();
                }
                // A lost signal stream keeps its inhibitors until the
                // replacement is protected.
                guard.stop.store(true, Ordering::SeqCst);
                stale = Some(guard);
            }
        }
    }
    if let Some(old) = stale {
        old.release();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wallpaper::WallpaperFrameEntry;

    fn temp() -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!(
            "toren-shell-wiring-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn kick_coalesces_and_quit_ends_wait() {
        let k = Kick::new();
        k.kick();
        k.kick();
        let quit = AtomicBool::new(false);
        assert!(k.wait(&quit));
        assert!(!k.take());
        quit.store(true, Ordering::SeqCst);
        assert!(!k.wait(&quit));
    }

    #[test]
    fn settings_calls_patch_reset_and_gate() {
        let dir = temp();
        let d = Arc::new(Daemon::new_for_test());
        let store = Arc::new(SettingsStore::new(&dir.join("shell.json")));
        let frame = install_settings(&d, store.clone());
        let v: Value = serde_json::from_slice(&frame).unwrap();
        // gating rides the frame, all-false without a provider
        assert!(v["caps"].as_object().unwrap().values().all(|b| b == false));
        assert!(v["deadKeys"].as_array().unwrap().is_empty());

        let reply = d.handle_call(r#"call settings.patch {"id":1,"path":"qsbar.barPosition","value":"left"}"#);
        assert!(reply.contains(r#""ok":true"#), "{reply}");
        assert_eq!(store.raw_snapshot()["qsbar"]["barPosition"], "left");

        let reply = d.handle_call(r#"call settings.patch {"id":2,"path":"qsbar.barPosition"}"#);
        assert!(reply.contains("missing value"), "{reply}");

        // a theme change wakes the paint worker; a passthrough patch does not
        d.paint.take();
        store.patch("dock", br#"{"edge":"left"}"#).unwrap();
        assert!(!d.paint.take());
        assert_eq!(theme_cli(&d, &["Default".into()]), "ok");
        let reply = d.handle_call(r#"call settings.reset {"id":3,"path":"qsbar"}"#);
        assert!(reply.contains(r#""ok":false"#), "{reply}");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn theme_cli_needs_a_name_and_settings() {
        let d = Daemon::new_for_test();
        assert!(theme_cli(&d, &[]).starts_with("err theme: expected"));
        assert_eq!(theme_cli(&d, &["Default".into()]), "err theme: settings not ready");
        assert_eq!(barstyle_cli(&d, &["x".into()]), "err barstyle: settings not ready");
    }

    #[test]
    fn gtk_cli_validates_mode() {
        assert!(gtk_cli(&[]).starts_with("err gtk: expected"));
        assert_eq!(gtk_cli(&["apply".into(), "blue".into()]), "err gtk: mode must be light or dark");
    }

    #[test]
    fn suspend_without_guard_is_refused() {
        let d = Daemon::new_for_test();
        assert_eq!(suspend_cli(&d, &[]), "err suspend: sleep guard is unavailable");
        assert_eq!(sleep_ready(&d), "err sleep-ready: guard is not ready");
        assert!(suspend_cancel_cli(&d, &[]).starts_with("err suspend-cancel: expected"));
        assert_eq!(
            suspend_cancel_cli(&d, &["transaction".into(), "abc-1".into()]),
            "ok"
        );
    }

    #[test]
    fn a_new_wallpaper_wakes_the_paint_worker() {
        let d = Daemon::new_for_test();
        let frame = |p: &str| WallpaperFrame {
            r#default: WallpaperFrameEntry {
                path: p.into(),
                ..Default::default()
            },
            outputs: Default::default(),
        };
        apply_wallpaper_frame(&d, frame("/a.png"));
        assert!(d.paint.take());
        apply_wallpaper_frame(&d, frame("/a.png"));
        assert!(!d.paint.take());
        apply_wallpaper_frame(&d, frame("/b.png"));
        assert!(d.paint.take());
        assert_eq!(d.wall.lock().unwrap().current_wall(), "/b.png");
    }

    #[test]
    fn stage_cli_reports_status_and_rejects_unknown() {
        let out = stage_cli(&["available".into()]);
        let v: Value = serde_json::from_str(&out).unwrap();
        assert!(v.get("available").and_then(|x| x.as_bool()).is_some());
        let models = stage_cli(&["models".into()]);
        assert!(
            models.starts_with("err stage models:") || serde_json::from_str::<Value>(&models).is_ok(),
            "unexpected stage models output: {models}"
        );
        assert!(stage_cli(&[]).starts_with("err stage:"));
        assert!(stage_cli(&["nope".into()]).starts_with("err stage:"));
    }

    #[test]
    fn polkit_and_keyring_wire_cleanly_without_bus() {
        let d = Daemon::new_for_test();
        start_polkit(&d);
        assert!(d.topic("polkit").is_some());
        assert!(d.handle_call(r#"call polkit.submit {"id":1,"password":"x"}"#).contains(r#""ok":true"#));
        assert!(d.handle_call(r#"call polkit.cancel {"id":2}"#).contains(r#""ok":true"#));
        assert_eq!(
            keyring_respond(&d, "keyring-respond 1 ok 0", "secret"),
            "err keyring prompter not running"
        );
    }
}
