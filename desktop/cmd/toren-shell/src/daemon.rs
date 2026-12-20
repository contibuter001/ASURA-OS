use crate::actions::{self, menu_id};
use crate::control::parse_bar_edge;
use crate::crashenv::scrub_quickshell_crash_env;
use crate::clipboard::ClipState;
use crate::wiring::{self, Kick, PowerProfilesHook};
use crate::wallpaper::WallView;
use toren_shell_p2b_dbus::sleepwake::{SleepCycle, SuspendRegistry};
use crate::keypress::KeypressManager;
use crate::hooks;
use crate::icons::run_icons;
use crate::paths::{shell_root, sock_path};
use crate::qsruntime::runtime_janitor;
use crate::settings_store::SettingsStore;
use crate::sounds::known_sound;
use crate::statestream::{call_reply, parse_call_line, CallFunc, CallTable, StateTopic};
use crate::sun::day_sun;
use crate::wmclient::{caps_instance, start_wm};
use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::io::AsRawFd;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};
use toren_wm::Client;

pub const SHELL_UNIT: &str = "toren-shell.service";

pub struct VoiceState {
    pub on: bool,
    pub stop: Option<Arc<AtomicBool>>,
}

pub struct WmCache {
    pub active_mon: String,
    pub outputs: Vec<toren_wm::Output>,
    pub workspaces: Vec<toren_wm::Workspace>,
    pub windows: Vec<toren_wm::Window>,
    pub kbd_layout: String,
    pub kbd_list: Vec<String>,
    pub overview: bool,
    pub ready: bool,
    pub versions: HashMap<String, i32>,
}

impl Default for WmCache {
    fn default() -> Self {
        Self {
            active_mon: String::new(),
            outputs: vec![],
            workspaces: vec![],
            windows: vec![],
            kbd_layout: String::new(),
            kbd_list: vec![],
            overview: false,
            ready: false,
            versions: HashMap::new(),
        }
    }
}

pub struct Daemon {
    pub quit: Arc<AtomicBool>,
    pub wmc: Option<Arc<Client>>,
    pub wm: Mutex<WmCache>,
    pub wm_topic: Mutex<Option<Arc<StateTopic>>>,
    topics: Mutex<HashMap<String, Arc<StateTopic>>>,
    calls: CallTable,
    pub voice: Mutex<VoiceState>,
    pub keypress: Mutex<Option<Arc<KeypressManager>>>,
    pub clip: Mutex<Option<Arc<ClipState>>>,
    pub pp: Mutex<Option<Arc<PowerProfilesHook>>>,
    pub music: Mutex<Option<Arc<wiring::MusicHook>>>,
    pub network: Mutex<Option<Arc<wiring::NetworkHook>>>,
    pub polkit: Mutex<Option<Arc<wiring::PolkitHook>>>,
    pub tray: Mutex<Option<Arc<wiring::TrayHook>>>,
    pub prompter: Mutex<Option<Arc<wiring::PrompterHook>>>,
    pub settings: Mutex<Option<Arc<SettingsStore>>>,
    pub paint: Kick,
    pub leds: Kick,
    pub wall: Mutex<WallView>,
    pub sleep: Mutex<Option<Arc<SleepCycle>>>,
    pub suspends: SuspendRegistry,
    listener: Mutex<Option<UnixListener>>,
    sock: Mutex<PathBuf>,
}

impl Daemon {
    pub fn new(wmc: Option<Arc<Client>>) -> Self {
        Self {
            quit: Arc::new(AtomicBool::new(false)),
            wmc,
            wm: Mutex::new(WmCache::default()),
            wm_topic: Mutex::new(None),
            topics: Mutex::new(HashMap::new()),
            calls: CallTable::new(),
            voice: Mutex::new(VoiceState {
                on: false,
                stop: None,
            }),
            keypress: Mutex::new(None),
            clip: Mutex::new(None),
            pp: Mutex::new(None),
            music: Mutex::new(None),
            network: Mutex::new(None),
            polkit: Mutex::new(None),
            tray: Mutex::new(None),
            prompter: Mutex::new(None),
            settings: Mutex::new(None),
            paint: Kick::new(),
            leds: Kick::new(),
            wall: Mutex::new(WallView::new()),
            sleep: Mutex::new(None),
            suspends: SuspendRegistry::new(),
            listener: Mutex::new(None),
            sock: Mutex::new(PathBuf::new()),
        }
    }

    pub fn new_for_test() -> Self {
        Self::new(None)
    }

    pub fn quit_flag(&self) -> bool {
        self.quit.load(Ordering::SeqCst)
    }

    pub fn signal_quit(&self) {
        self.quit.store(true, Ordering::SeqCst);
        if let Some(ln) = self.listener.lock().unwrap().as_ref() {
            let _ = UnixStream::connect(&*self.sock.lock().unwrap());
            let _ = ln;
        }
        let path = self.sock.lock().unwrap().clone();
        if !path.as_os_str().is_empty() {
            let _ = UnixStream::connect(&path);
        }
    }

    pub fn register_topic(&self, name: &str) -> Arc<StateTopic> {
        self.install_topic(name, StateTopic::new_state())
    }

    pub fn register_event_topic(&self, name: &str) -> Arc<StateTopic> {
        self.install_topic(name, StateTopic::new_event())
    }

    fn install_topic(&self, name: &str, topic: Arc<StateTopic>) -> Arc<StateTopic> {
        self.topics
            .lock()
            .unwrap()
            .insert(name.to_string(), topic.clone());
        topic
    }

    pub fn topic(&self, name: &str) -> Option<Arc<StateTopic>> {
        self.topics.lock().unwrap().get(name).cloned()
    }

    pub fn register_call(&self, method: &str, f: CallFunc) {
        self.calls.register(method, f);
    }

    pub fn call_handler(&self, method: &str) -> Option<CallFunc> {
        self.calls.get(method)
    }

    pub fn active_monitor(&self) -> String {
        self.wm.lock().unwrap().active_mon.clone()
    }

    pub fn power_profiles(&self) -> Option<Arc<PowerProfilesHook>> {
        self.pp.lock().unwrap().clone()
    }

    pub fn settings_store(&self) -> Option<Arc<SettingsStore>> {
        self.settings.lock().unwrap().clone()
    }

    pub fn set_settings_store(&self, store: Arc<SettingsStore>) {
        *self.settings.lock().unwrap() = Some(store);
    }

    pub fn bootstrap(self: &Arc<Self>) {
        wiring::start_settings(self);
        crate::keypress::start(self);
        crate::clipboard::start(self);
        wiring::start_tray(self);
        crate::weather::start(self);
        wiring::start_music(self);
        crate::calendar::start_calendar(self);
        wiring::start_power_profiles(self);
        wiring::start_network(self);
        let _ = crate::nightlight::start(self);
        {
            let d = self.clone();
            thread::spawn(move || wiring::watch_sun_mode(d));
        }
        crate::osd::start_osd(self);
        wiring::start_keyring_prompter(self);
        crate::session::start_session(self);
        wiring::start_polkit(self);
        crate::updates::start_updates(self);
        {
            let d = self.clone();
            thread::spawn(move || wiring::paint_worker(d));
        }
        wiring::start_stage(self);
        {
            let d = self.clone();
            thread::spawn(move || wiring::watch_wallpaper(d));
        }
        {
            let d = self.clone();
            thread::spawn(move || wiring::watch_matugen_knobs(d));
        }
        {
            let d = self.clone();
            thread::spawn(move || wiring::leds_worker(d));
        }
        start_wm(self);
        {
            let quit = self.quit.clone();
            thread::spawn(move || crate::powersounds::watch_power_sounds(quit));
        }
        {
            let d = self.clone();
            thread::spawn(move || crate::autoprofile::watch_auto_power_saver(d));
        }
        wiring::start_sleep_wake(self);
        let _ = day_sun();
    }

    pub fn handle(self: &Arc<Self>, conn: UnixStream) {
        let _ = conn.set_read_timeout(Some(Duration::from_secs(30)));
        let _ = conn.set_write_timeout(Some(Duration::from_secs(30)));
        let mut reader = BufReader::new(conn);
        let mut line = String::new();
        if reader.read_line(&mut line).is_err() && line.is_empty() {
            return;
        }
        let cmd = line.trim().to_string();
        if cmd.starts_with("keyring-respond") {
            let mut secret = String::new();
            let _ = reader.read_line(&mut secret);
            let reply = wiring::keyring_respond(self, &cmd, secret.trim_end_matches(['\r', '\n']));
            let mut conn = reader.into_inner();
            let _ = writeln!(conn, "{reply}");
            return;
        }
        if cmd.starts_with("subscribe ") {
            let conn = reader.into_inner();
            self.serve_subscription(conn, &cmd);
            return;
        }
        if cmd.starts_with("call ") {
            let conn = reader.into_inner();
            self.serve_calls(conn, &cmd);
            return;
        }
        if cmd.starts_with("clip-ingest ") {
            let reply = crate::clipboard::clip_ingest(self, &cmd, &mut reader);
            let mut conn = reader.into_inner();
            let _ = writeln!(conn, "{reply}");
            return;
        }
        if cmd.starts_with("clip-copy ") {
            let mut conn = reader.into_inner();
            let _ = writeln!(conn, "{}", crate::clipboard::clip_copy(self, &cmd));
            return;
        }
        let mut conn = reader.into_inner();
        let _ = writeln!(conn, "{}", self.dispatch(&cmd));
    }

    pub fn serve_subscription(self: &Arc<Self>, mut conn: UnixStream, cmd: &str) {
        let name = cmd.strip_prefix("subscribe").unwrap_or(cmd).trim().to_string();
        let Some(topic) = self.topic(&name) else {
            let _ = writeln!(conn, "err unknown topic: {name}");
            return;
        };
        let _ = conn.set_read_timeout(None);
        let _ = conn.set_write_timeout(None);
        let sub = topic.subscribe();
        let done = Arc::new(AtomicBool::new(false));
        {
            let done = done.clone();
            let mut c = conn.try_clone().ok();
            thread::spawn(move || {
                if let Some(ref mut c) = c {
                    let mut buf = [0u8; 64];
                    loop {
                        match c.read(&mut buf) {
                            Ok(0) | Err(_) => break,
                            Ok(_) => {}
                        }
                    }
                }
                done.store(true, Ordering::SeqCst);
            });
        }
        loop {
            if done.load(Ordering::SeqCst) || self.quit_flag() {
                break;
            }
            if let Some(frame) = sub.recv_timeout(Duration::from_millis(100)) {
                let mut out = frame;
                out.push(b'\n');
                if conn.write_all(&out).is_err() {
                    break;
                }
            }
        }
        topic.unsubscribe(&sub);
        if name == "keypress" {
            if let Some(kp) = self.keypress.lock().unwrap().clone() {
                if topic.empty() {
                    kp.configure(false, &kp.current_mode());
                }
            }
        }
    }

    pub fn serve_calls(&self, mut conn: UnixStream, first: &str) {
        let _ = conn.set_read_timeout(None);
        let mut line = first.to_string();
        let mut reader = BufReader::new(conn.try_clone().unwrap());
        loop {
            if line.starts_with("call ") {
                if writeln!(conn, "{}", self.handle_call(&line)).is_err() {
                    return;
                }
            }
            let mut next = String::new();
            if reader.read_line(&mut next).is_err() || next.is_empty() {
                return;
            }
            line = next.trim().to_string();
        }
    }

    pub fn handle_call(&self, line: &str) -> String {
        let (method, raw) = parse_call_line(line);
        let id = crate::statestream::call_id(&raw);
        let Some(h) = self.call_handler(&method) else {
            return call_reply(id, None, Some(format!("unknown method: {method}")));
        };
        match h(raw) {
            Ok(v) => call_reply(id, Some(v), None),
            Err(e) => call_reply(id, None, Some(e)),
        }
    }

    pub fn dispatch(&self, line: &str) -> String {
        let fields: Vec<&str> = line.split_whitespace().collect();
        if fields.is_empty() {
            return "err empty command".into();
        }
        let cmd = fields[0];
        let args: Vec<String> = fields[1..].iter().map(|s| s.to_string()).collect();
        match cmd {
            "unlock-prepare" => {
                return "err unlock-prepare: not available on Toren: hyprlock unlocks without a daemon handshake".into();
            }
            "lock-quiesce" => {
                return "err lock-quiesce: not available on Toren: apt upgrades do not cut the live session over".into();
            }
            "state" => {
                return "err state: not available on Toren: the shell no longer reports palette visibility".into();
            }
            _ => {}
        }
        let mut route_cmd = cmd.to_string();
        match cmd {
            "menu" => match args.as_slice() {
                [a] if a == "close" => return self.menu_close(),
                [a] if a == "app-launcher" || a == "screenshot" || a == "stash" => {
                    route_cmd = line.to_string();
                }
                _ => {
                    if menu_id(line).is_none() {
                        return "err menu: unknown or malformed id".into();
                    }
                    route_cmd = line.to_string();
                }
            },
            "bar" => {
                if args.first().map(|a| crate::bar::is_bar_cli_verb(a)).unwrap_or(false) {
                    return crate::bar::bar_cli(self, &args);
                }
                let Some((edge, action)) = parse_bar_edge(&args) else {
                    return "err bar: expected <top|bottom|left|right|all> <toggle|reveal|hide>, or a widget verb (list|catalog|move|show|hide|set|position|form|defaults|settings)".into();
                };
                return self.bar_toggle(&edge, &action);
            }
            "dock" => return crate::bar::dock_cli(self, &args),
            _ => {}
        }
        if route(&route_cmd).is_some() {
            let id = if let Some(id) = menu_id(&route_cmd) {
                id
            } else {
                surface_id(&route_cmd).unwrap_or_default()
            };
            return hooks::shell_ipc(
                "openSurface",
                &[self.active_monitor(), id],
            );
        }
        match cmd {
            "voice" => self.voice(),
            "barstyle" => wiring::barstyle_cli(self, &args),
            "lock" => {
                if args.len() == 1 && args[0] == "status" {
                    return if actions::is_locked() {
                        "locked".into()
                    } else {
                        "unlocked".into()
                    };
                }
                if !args.is_empty() {
                    return "err lock: expected no arguments or status".into();
                }
                actions::lock_session()
            }
            "sleep-ready" => {
                if !args.is_empty() {
                    return "err sleep-ready: takes no arguments".into();
                }
                wiring::sleep_ready(self)
            }
            "suspend" => wiring::suspend_cli(self, &args),
            "suspend-cancel" => wiring::suspend_cancel_cli(self, &args),
            "audio" => {
                if args.len() != 1 {
                    return "err audio: expected up, down, or mute".into();
                }
                self.audio(&args[0])
            }
            "brightness" => {
                if args.len() != 1 {
                    return "err brightness: expected up or down".into();
                }
                self.brightness(&args[0])
            }
            "hub" => match args.len() {
                1 => self.hub(&args[0], ""),
                2 => self.hub(&args[0], &args[1]),
                _ => "err hub: expected open [section] or close".into(),
            },
            "stage" => wiring::stage_cli(&args),
            "theme" => wiring::theme_cli(self, &args),
            "gtk" => wiring::gtk_cli(&args),
            "reload" => self.reload(),
            "status" => self.status(),
            "ping" => "ok".into(),
            "signature" => caps_instance(&self.wmc),
            "quit" => {
                self.signal_quit();
                "ok".into()
            }
            "plugin" => {
                if args.is_empty() {
                    return "err plugin: missing id".into();
                }
                hooks::shell_ipc(
                    "openSurface",
                    &[self.active_monitor(), format!("plugin:{}", args[0])],
                )
            }
            "plugins" => {
                if args.first().map(|s| s.as_str()) == Some("reload") {
                    "ok".into()
                } else {
                    "err plugins: unknown action".into()
                }
            }
            "sound" => {
                if args.len() != 1 || !known_sound(&args[0]) {
                    return "err sound: expected a known event".into();
                }
                crate::sounds::play_sound(&args[0]);
                "ok".into()
            }
            _ => format!("err unknown command: {cmd}"),
        }
    }

    fn voice(self: &Daemon) -> String {
        let mut g = self.voice.lock().unwrap();
        if !actions::dictation_ready() {
            g.on = false;
            drop(g);
            return hooks::shell_ipc("openSurface", &[self.active_monitor(), "voice-off".into()]);
        }
        g.on = !g.on;
        if g.on {
            let stop = Arc::new(AtomicBool::new(false));
            g.stop = Some(stop.clone());
            drop(g);
            // watcher needs Arc<Daemon>; tests never reach here without voxtype.
            actions::voxtype_record("start");
            hooks::shell_ipc("openSurface", &[self.active_monitor(), "voice".into()])
        } else {
            if let Some(stop) = g.stop.take() {
                stop.store(true, Ordering::SeqCst);
            }
            drop(g);
            actions::voxtype_record("stop");
            hooks::shell_ipc("closeSurface", &[self.active_monitor(), "voice".into()])
        }
    }

    pub fn reload(&self) -> String {
        let _ = hooks::reload_cover_begin();
        let old = shell_main_pid();
        match Command::new("systemctl")
            .args(["--user", "reload", SHELL_UNIT])
            .output()
        {
            Ok(out) if out.status.success() => {}
            Ok(out) => {
                let mut msg = String::from_utf8_lossy(&out.stdout).trim().to_string();
                if msg.is_empty() {
                    msg = String::from_utf8_lossy(&out.stderr).trim().to_string();
                }
                return format!("err reload: systemctl --user reload {SHELL_UNIT}: {msg}");
            }
            Err(e) => return format!("err reload: systemctl --user reload {SHELL_UNIT}: {e}"),
        }
        let deadline = Instant::now() + Duration::from_secs(12);
        while Instant::now() < deadline {
            thread::sleep(Duration::from_millis(300));
            let pid = shell_main_pid();
            if !pid.is_empty() && pid != "0" && pid != old && shell_ready() {
                return "ok".into();
            }
        }
        if shell_ready() {
            return "ok".into();
        }
        format!("err reload: the shell did not come back; see journalctl --user -u {SHELL_UNIT}")
    }

    pub fn status(&self) -> String {
        let mut state = "stopped";
        if let Ok(out) = Command::new("systemctl")
            .args(["--user", "is-active", SHELL_UNIT])
            .output()
        {
            match String::from_utf8_lossy(&out.stdout).trim() {
                "active" => state = "running",
                "activating" => state = "starting",
                _ => {}
            }
        }
        format!("shell: {state}")
    }
}

fn surface_commands() -> HashMap<&'static str, &'static str> {
    HashMap::from([
        ("bar-toggle", "barToggle"),
        ("launcher", "launcher"),
        ("overview", "overview"),
        ("visualizer", "visualizer"),
        ("visualizer-overlay", "visualizer-overlay"),
        ("visualizer-place", "visualizer-place"),
        ("quicksettings", "quick-settings"),
        ("notifications", "notifications"),
        ("wallpaper-menu", "wallpaper"),
        ("clipboard", "clipboard"),
        ("stash", "stash"),
        ("screenshot", "quick-settings#capture"),
        ("compress", "stash#compress"),
        ("install", "stash#install"),
        ("menu screenshot", "screenshot"),
        ("menu stash", "stash"),
        ("menu app-launcher", "launcher"),
    ])
}

pub fn surface_id(cmd: &str) -> Option<String> {
    surface_commands().get(cmd).map(|s| s.to_string())
}

pub fn route(cmd: &str) -> Option<(&'static str, &'static str, &'static str)> {
    if surface_commands().contains_key(cmd) {
        return Some(("shell", "shell", "openSurface"));
    }
    if menu_id(cmd).is_some() {
        return Some(("shell", "shell", "openSurface"));
    }
    None
}

pub fn should_take_over(my_sig: &str, inc_sig: &str, ok: bool) -> bool {
    ok && !my_sig.is_empty() && inc_sig != my_sig
}

pub fn daemon_signature(path: &Path) -> (String, bool) {
    let Ok(mut conn) = UnixStream::connect(path) else {
        return (String::new(), false);
    };
    let _ = conn.set_read_timeout(Some(Duration::from_secs(1)));
    if writeln!(conn, "signature").is_err() {
        return (String::new(), false);
    }
    let mut buf = vec![0u8; 4096];
    let n = conn.read(&mut buf).unwrap_or(0);
    let resp = String::from_utf8_lossy(&buf[..n]).trim().to_string();
    if resp.starts_with("err ") {
        return (String::new(), false);
    }
    (resp, true)
}

pub fn quit_stale_daemon(path: &Path) {
    if let Ok(mut conn) = UnixStream::connect(path) {
        let _ = conn.set_write_timeout(Some(Duration::from_secs(1)));
        let _ = writeln!(conn, "quit");
    }
    for _ in 0..30 {
        if UnixStream::connect(path).is_err() {
            return;
        }
        thread::sleep(Duration::from_millis(100));
    }
}

pub fn hold_daemon_lock(path: &Path) -> Result<File, String> {
    let f = OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .mode(0o600)
        .open(path)
        .map_err(|e| e.to_string())?;
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        let rc = unsafe { libc::flock(f.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
        if rc == 0 {
            return Ok(f);
        }
        if Instant::now() >= deadline {
            return Err(format!(
                "another toren-shell daemon holds {}",
                path.display()
            ));
        }
        thread::sleep(Duration::from_millis(100));
    }
}

pub fn reload_cover_path() -> PathBuf {
    let dir = std::env::var("ASURA_SHELL_DIR").unwrap_or_default();
    if !dir.is_empty() {
        return PathBuf::from(dir).join("scripts").join("toren-reload-cover");
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(parent) = exe.parent() {
            return parent.join("toren-reload-cover");
        }
    }
    PathBuf::from("toren-reload-cover")
}

pub fn reload_cover_begin_default() -> String {
    let path = reload_cover_path();
    let out = Command::new(&path).arg("begin").output();
    match out {
        Ok(o) if o.status.success() => String::from_utf8_lossy(&o.stdout).trim().to_string(),
        _ => String::new(),
    }
}

fn shell_main_pid() -> String {
    Command::new("systemctl")
        .args(["--user", "show", "-p", "MainPID", "--value", SHELL_UNIT])
        .output()
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_default()
}

fn shell_ready() -> bool {
    Command::new("quickshell")
        .args(["ipc", "-p", &shell_root(), "call", "lifecycle", "ready"])
        .output()
        .map(|o| o.status.success() && String::from_utf8_lossy(&o.stdout).trim() == "true")
        .unwrap_or(false)
}

pub fn run_daemon() -> Result<(), String> {
    let wmc = Arc::new(Client::open());
    let path = sock_path();
    if UnixStream::connect(&path).is_ok() {
        let my = wmc.caps().ok().map(|c| c.instance).unwrap_or_default();
        let (inc, ok) = daemon_signature(&path);
        if !should_take_over(&my, &inc, ok) {
            return Err(format!("a daemon is already running at {}", path.display()));
        }
        quit_stale_daemon(&path);
    }
    let lock_path = PathBuf::from(format!("{}.lock", path.display()));
    let _lock = hold_daemon_lock(&lock_path)?;
    let _ = fs::remove_file(&path);
    let old = unsafe { libc::umask(0o077) };
    let ln = UnixListener::bind(&path).map_err(|e| e.to_string());
    unsafe {
        libc::umask(old);
    }
    let ln = ln?;
    let d = Arc::new(Daemon::new(Some(wmc)));
    *d.listener.lock().unwrap() = Some(ln.try_clone().map_err(|e| e.to_string())?);
    *d.sock.lock().unwrap() = path.clone();

    {
        let d = d.clone();
        thread::spawn(move || {
            unsafe {
                libc::signal(libc::SIGINT, handle_sig as *const () as usize);
                libc::signal(libc::SIGTERM, handle_sig as *const () as usize);
            }
            while !QUIT_SIG.load(Ordering::SeqCst) {
                thread::sleep(Duration::from_millis(100));
            }
            d.signal_quit();
        });
    }
    {
        let quit = d.quit.clone();
        thread::spawn(move || runtime_janitor(quit));
    }
    d.bootstrap();
    loop {
        match ln.accept() {
            Ok((conn, _)) => {
                if d.quit_flag() {
                    let _ = fs::remove_file(&path);
                    return Ok(());
                }
                let d2 = d.clone();
                thread::spawn(move || d2.handle(conn));
            }
            Err(_) => {
                if d.quit_flag() {
                    if let Some(kp) = d.keypress.lock().unwrap().clone() {
                        kp.configure(false, "all");
                    }
                    let _ = fs::remove_file(&path);
                    return Ok(());
                }
            }
        }
    }
}

static QUIT_SIG: AtomicBool = AtomicBool::new(false);

extern "C" fn handle_sig(_: i32) {
    QUIT_SIG.store(true, Ordering::SeqCst);
}

pub fn send_command(line: &str) -> Result<(), String> {
    let path = sock_path();
    let mut conn = UnixStream::connect(&path).map_err(|_| {
        format!(
            "daemon not reachable at {} (is `toren-shell daemon` running?)",
            path.display()
        )
    })?;
    let _ = conn.set_read_timeout(Some(Duration::from_secs(45)));
    let _ = conn.set_write_timeout(Some(Duration::from_secs(45)));
    writeln!(conn, "{line}").map_err(|e| e.to_string())?;
    let mut data = Vec::new();
    conn.read_to_end(&mut data).map_err(|e| {
        if data.is_empty() {
            format!("no reply from the daemon: {e}")
        } else {
            e.to_string()
        }
    })?;
    if data.is_empty() {
        return Err("no reply from the daemon".into());
    }
    let resp = String::from_utf8_lossy(&data).trim().to_string();
    if let Some(rest) = resp.strip_prefix("err ") {
        return Err(rest.to_string());
    }
    if !resp.is_empty() && resp != "ok" {
        println!("{resp}");
    }
    Ok(())
}

fn usage(to_stderr: bool) {
    let text = "usage: toren-shell <verb> [args]\n\n  daemon                                   run the state daemon (systemd runs this)\n  launcher | overview | clipboard | stash | quicksettings | wallpaper-menu\n  screenshot | compress | install | bar-toggle | visualizer | visualizer-overlay\n  visualizer-place                         open that shell surface\n  menu <id>|close                          open a bar menu, or close them all\n  plugin <id> | plugins reload             toggle a plugin's popout\n  lock [status]                            lock the session with hyprlock\n  suspend [transaction <token>]            lock, then suspend\n  suspend-cancel transaction <token>       cancel a pending suspend transaction\n  sleep-ready                              is the sleep guard armed\n  theme [<scheme>|catalog|remove <id>]     apply a colour scheme, or list them\n  gtk apply <light|dark>                   land the GTK settings for a mode\n  matugen-preview <image>                  the palette an image would produce\n  icons [<name>...]                        the icon index, or resolve names\n  bar <list|catalog|move|show|hide|set|position|form|defaults|settings>\n  bar <top|bottom|left|right|all> <toggle|reveal|hide>\n  barstyle <id>                            pick a bar style\n  dock <show|hide|edge|autohide|pin|unpin|list>\n  hub open [page] | hub close              Toren Settings\n  stage <set-effect|set-layer|add-layer|cut-layer|remove-layer|refresh|cancel|clear|status|models>\n  audio <up|down|mute> | brightness <up|down>\n  sound <event>                            play a cue (shutter, volume-change, ...)\n  clip-copy <mime> <file>                  put a file on the clipboard\n  voice                                    dictation toggle (needs voxtype)\n  reload | status | ping | quit | signature\n\nnot available on Toren: browser-host, unlock-prepare, lock-quiesce, state\n";
    if to_stderr {
        eprint!("{text}");
    } else {
        print!("{text}");
    }
}

pub fn run_cli(args: &[String]) -> i32 {
    scrub_quickshell_crash_env();
    if args.is_empty() {
        usage(true);
        return 2;
    }
    match args[0].as_str() {
        "-h" | "--help" | "help" => {
            usage(false);
            return 0;
        }
        "daemon" => {
            if let Err(e) = run_daemon() {
                eprintln!("toren-shell: {e}");
                return 1;
            }
            return 0;
        }
        "__clip-ingest" => {
            crate::clipboard::run_clip_ingest();
            return 0;
        }
        "theme" if args.len() == 2 && args[1] == "catalog" => {
            println!("{}", crate::themecatalog::theme_catalog_json());
            return 0;
        }
        "matugen-preview" if args.len() == 2 => {
            if let Err(e) = wiring::matugen_preview(&args[1]) {
                eprintln!("toren-shell: {e}");
                return 1;
            }
            return 0;
        }
        "icons" => return run_icons(&args[1..]),
        "browser-host" => {
            eprintln!("toren-shell: browser-host: not available on Toren: no browser extension ships with it");
            return 1;
        }
        _ => {}
    }
    if let Err(e) = send_command(&args.join(" ")) {
        eprintln!("toren-shell: {e}");
        return 1;
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hooks;
    use crate::testutil::{temp_dir, test_lock};
    use std::sync::Arc;
    use toren_wm::Client;

    #[test]
    fn should_take_over_cases() {
        let cases = [
            ("stale incumbent from a dead instance", "live", "dead", true, true),
            ("stale incumbent reporting no signature", "live", "", true, true),
            ("same-session double start", "live", "live", true, false),
            ("incumbent too old to answer", "live", "", false, false),
            ("we have no session to claim", "", "dead", true, false),
        ];
        for (name, my, inc, ok, want) in cases {
            assert_eq!(should_take_over(my, inc, ok), want, "{name}");
        }
    }

    #[test]
    fn signature_command_no_provider() {
        let mut d = Daemon::new_for_test();
        d.wmc = Some(Arc::new(Client::open_named("does-not-exist")));
        assert_eq!(d.dispatch("signature"), "");
    }

    #[test]
    fn hold_daemon_lock_is_exclusive() {
        let path = temp_dir().join("toren-shell.sock.lock");
        let first = hold_daemon_lock(&path).expect("first lock");
        let start = Instant::now();
        assert!(hold_daemon_lock(&path).is_err());
        assert!(start.elapsed() >= Duration::from_secs(2));
        drop(first);
        let second = hold_daemon_lock(&path).expect("lock released");
        drop(second);
    }

    #[test]
    fn route_table() {
        let cases = [
            "launcher",
            "overview",
            "visualizer",
            "visualizer-overlay",
            "menu app-launcher",
            "menu quick-settings",
            "menu theme",
            "menu wallpaper",
            "menu screenshot",
            "menu stash",
            "install",
            "compress",
            "bar-toggle",
            "visualizer-place",
            "quicksettings",
            "notifications",
            "wallpaper-menu",
            "clipboard",
            "stash",
            "screenshot",
        ];
        for cmd in cases {
            let got = route(cmd).expect(cmd);
            assert_eq!(got, ("shell", "shell", "openSurface"), "{cmd}");
        }
        for cmd in [
            "link", "inbox", "mixer", "calendar", "battery", "toolkit", "utilities", "system",
            "workspaces", "sysinfo", "peek", "hide", "voice", "lock", "wallpaper",
            "wallpaper-switcher", "reload", "status", "ping", "quit", "bogus", "", "power",
            "menu system", "menu recording", "menu clipboard", "menu", "menu bogus",
            "menu clock extra", "bar", "bar left", "bar left toggle",
        ] {
            assert!(route(cmd).is_none(), "{cmd}");
        }
    }

    fn stub_shell_ipc(calls: Arc<Mutex<Vec<String>>>) -> hooks::ShellIpcFn {
        hooks::set_shell_ipc(Arc::new(move |fn_name, args| {
            let mut line = fn_name.to_string();
            for a in args {
                if !a.is_empty() {
                    line.push(' ');
                    line.push_str(a);
                }
            }
            calls.lock().unwrap().push(line);
            "ok".into()
        }))
    }

    #[test]
    fn dispatch_frame_surface() {
        let _g = test_lock();
        let calls = Arc::new(Mutex::new(Vec::new()));
        let prev = stub_shell_ipc(calls.clone());
        let d = Daemon::new_for_test();
        d.wm.lock().unwrap().active_mon = "DP-1".into();
        for id in crate::actions::FRAME_BAR_MENU_IDS {
            assert_eq!(d.dispatch(&format!("menu {id}")), "ok");
            assert_eq!(
                calls.lock().unwrap().pop().unwrap(),
                format!("openSurface DP-1 {id}")
            );
        }
        assert_eq!(d.dispatch("menu close"), "ok");
        assert_eq!(calls.lock().unwrap().pop().unwrap(), "closeAllMenus DP-1");
        assert_eq!(d.dispatch("bar left toggle"), "ok");
        assert_eq!(
            calls.lock().unwrap().pop().unwrap(),
            "setBar DP-1 left toggle"
        );
        for command in [
            "bar",
            "bar left",
            "bar sideways toggle",
            "bar left sideways",
            "menu",
            "menu bogus",
            "menu clock extra",
        ] {
            assert_ne!(d.dispatch(command), "ok", "{command}");
        }
        hooks::set_shell_ipc(prev);
    }

    #[test]
    fn dispatch_surface_routing() {
        let _g = test_lock();
        let old_path = std::env::var("PATH").unwrap_or_default();
        std::env::set_var("PATH", temp_dir());
        let calls = Arc::new(Mutex::new(Vec::new()));
        let prev = stub_shell_ipc(calls.clone());
        let d = Daemon::new_for_test();
        d.wm.lock().unwrap().active_mon = "DP-1".into();
        for command in ["bar", "bar left", "bar sideways toggle", "menu", "menu bogus"] {
            assert_ne!(d.dispatch(command), "ok");
        }
        assert!(calls.lock().unwrap().is_empty());
        assert_eq!(d.dispatch("menu screenshot"), "ok");
        assert_eq!(calls.lock().unwrap().pop().unwrap(), "openSurface DP-1 screenshot");
        assert_eq!(d.dispatch("menu stash"), "ok");
        assert_eq!(calls.lock().unwrap().pop().unwrap(), "openSurface DP-1 stash");
        assert_eq!(d.dispatch("voice"), "ok");
        assert_eq!(calls.lock().unwrap().pop().unwrap(), "openSurface DP-1 voice-off");
        hooks::set_shell_ipc(prev);
        std::env::set_var("PATH", old_path);
    }

    #[test]
    fn dispatch_file_picker_tools() {
        let _g = test_lock();
        let calls = Arc::new(Mutex::new(Vec::new()));
        let prev = stub_shell_ipc(calls.clone());
        let d = Daemon::new_for_test();
        d.wm.lock().unwrap().active_mon = "DP-1".into();
        assert_eq!(d.dispatch("install"), "ok");
        assert_eq!(
            calls.lock().unwrap().pop().unwrap(),
            "openSurface DP-1 stash#install"
        );
        assert_eq!(d.dispatch("compress"), "ok");
        assert_eq!(
            calls.lock().unwrap().pop().unwrap(),
            "openSurface DP-1 stash#compress"
        );
        hooks::set_shell_ipc(prev);
    }

    #[test]
    fn dispatch_surface_verbs() {
        let _g = test_lock();
        let calls = Arc::new(Mutex::new(Vec::new()));
        let prev = stub_shell_ipc(calls.clone());
        let d = Daemon::new_for_test();
        d.wm.lock().unwrap().active_mon = "DP-1".into();
        let want = [
            ("bar-toggle", "openSurface DP-1 barToggle"),
            ("launcher", "openSurface DP-1 launcher"),
            ("overview", "openSurface DP-1 overview"),
            ("visualizer", "openSurface DP-1 visualizer"),
            ("visualizer-overlay", "openSurface DP-1 visualizer-overlay"),
            ("visualizer-place", "openSurface DP-1 visualizer-place"),
            ("quicksettings", "openSurface DP-1 quick-settings"),
            ("notifications", "openSurface DP-1 notifications"),
            ("wallpaper-menu", "openSurface DP-1 wallpaper"),
            ("clipboard", "openSurface DP-1 clipboard"),
            ("stash", "openSurface DP-1 stash"),
            ("screenshot", "openSurface DP-1 quick-settings#capture"),
            ("compress", "openSurface DP-1 stash#compress"),
            ("install", "openSurface DP-1 stash#install"),
        ];
        for (verb, expect) in want {
            assert_eq!(d.dispatch(verb), "ok", "{verb}");
            assert_eq!(calls.lock().unwrap().pop().unwrap(), expect, "{verb}");
        }
        hooks::set_shell_ipc(prev);
    }

    #[test]
    fn keypress_backend_stops_when_last_subscriber_leaves() {
        let d = Arc::new(Daemon::new_for_test());
        let topic = d.register_event_topic("keypress");
        let kp = Arc::new(KeypressManager::new());
        kp.configure(true, "all");
        *d.keypress.lock().unwrap() = Some(kp.clone());
        let (server, client) = UnixStream::pair().unwrap();
        let d2 = d.clone();
        let served = thread::spawn(move || d2.serve_subscription(server, "subscribe keypress"));
        drop(client);
        served.join().unwrap();
        assert!(!*kp.enabled.lock().unwrap());
        let _ = topic;
    }

    #[test]
    fn wired_handlers_refuse_cleanly_when_unready() {
        let d = Daemon::new_for_test();
        assert!(d.dispatch("stage bogus").starts_with("err stage:"));
        assert!(wiring::keyring_respond(&d, "keyring-respond 1 ok 0", "").starts_with("err "));
        // wired, but with no settings store or sleep guard they must refuse
        for cmd in ["theme Default", "barstyle foo", "sleep-ready", "suspend"] {
            let got = d.dispatch(cmd);
            assert!(got.starts_with("err "), "dispatch({cmd:?}) = {got:?}");
        }
    }
}
