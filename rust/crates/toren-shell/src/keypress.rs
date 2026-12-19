//! Keypress visualiser: evdev reader, chord composer, and `keypress` event topic.

use crate::daemon::Daemon;
use crate::paths::toren_config_dir;
use crate::statestream::StateTopic;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::Read;
use std::os::unix::fs::FileTypeExt;
use std::os::unix::io::AsRawFd;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const LINUX_INPUT_EVENT_SIZE: usize = 24;
const EV_KEY: u16 = 1;
const EVIOCSCLOCKID: libc::c_ulong = 0x400445a0;
const KEY_EVENT_REORDER_DELAY: Duration = Duration::from_millis(8);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum KeyModifier {
    None,
    Ctrl,
    Alt,
    AltGr,
    Shift,
    Super,
}

const MODIFIER_DISPLAY_ORDER: [KeyModifier; 5] = [
    KeyModifier::Super,
    KeyModifier::Ctrl,
    KeyModifier::Alt,
    KeyModifier::AltGr,
    KeyModifier::Shift,
];

#[derive(Clone, Copy)]
struct KeyInfo {
    label: &'static str,
    shifted: &'static str,
    printable: bool,
    modifier: KeyModifier,
}

fn key(label: &'static str) -> KeyInfo {
    KeyInfo {
        label,
        shifted: "",
        printable: false,
        modifier: KeyModifier::None,
    }
}
fn printable(label: &'static str) -> KeyInfo {
    KeyInfo {
        label,
        shifted: "",
        printable: true,
        modifier: KeyModifier::None,
    }
}
fn shifted(label: &'static str, shifted: &'static str) -> KeyInfo {
    KeyInfo {
        label,
        shifted,
        printable: true,
        modifier: KeyModifier::None,
    }
}
fn modifier(label: &'static str, modifier: KeyModifier) -> KeyInfo {
    KeyInfo {
        label,
        shifted: "",
        printable: false,
        modifier,
    }
}

fn key_for_code(code: u16) -> Option<KeyInfo> {
    Some(match code {
        1 => key("Esc"),
        2 => shifted("1", "!"),
        3 => shifted("2", "@"),
        4 => shifted("3", "#"),
        5 => shifted("4", "$"),
        6 => shifted("5", "%"),
        7 => shifted("6", "^"),
        8 => shifted("7", "&"),
        9 => shifted("8", "*"),
        10 => shifted("9", "("),
        11 => shifted("0", ")"),
        12 => shifted("-", "_"),
        13 => shifted("=", "+"),
        14 => key("Backspace"),
        15 => key("Tab"),
        16 => printable("Q"),
        17 => printable("W"),
        18 => printable("E"),
        19 => printable("R"),
        20 => printable("T"),
        21 => printable("Y"),
        22 => printable("U"),
        23 => printable("I"),
        24 => printable("O"),
        25 => printable("P"),
        26 => shifted("[", "{"),
        27 => shifted("]", "}"),
        28 => key("Enter"),
        29 => modifier("Ctrl", KeyModifier::Ctrl),
        30 => printable("A"),
        31 => printable("S"),
        32 => printable("D"),
        33 => printable("F"),
        34 => printable("G"),
        35 => printable("H"),
        36 => printable("J"),
        37 => printable("K"),
        38 => printable("L"),
        39 => shifted(";", ":"),
        40 => shifted("'", "\""),
        41 => shifted("`", "~"),
        42 => modifier("Shift", KeyModifier::Shift),
        43 => shifted("\\", "|"),
        44 => printable("Z"),
        45 => printable("X"),
        46 => printable("C"),
        47 => printable("V"),
        48 => printable("B"),
        49 => printable("N"),
        50 => printable("M"),
        51 => shifted(",", "<"),
        52 => shifted(".", ">"),
        53 => shifted("/", "?"),
        54 => modifier("Shift", KeyModifier::Shift),
        55 => printable("Num ×"),
        56 => modifier("Alt", KeyModifier::Alt),
        57 => printable("Space"),
        58 => key("Caps Lock"),
        59 => key("F1"),
        60 => key("F2"),
        61 => key("F3"),
        62 => key("F4"),
        63 => key("F5"),
        64 => key("F6"),
        65 => key("F7"),
        66 => key("F8"),
        67 => key("F9"),
        68 => key("F10"),
        69 => key("Num Lock"),
        70 => key("Scroll Lock"),
        71 => printable("Num 7"),
        72 => printable("Num 8"),
        73 => printable("Num 9"),
        74 => printable("Num -"),
        75 => printable("Num 4"),
        76 => printable("Num 5"),
        77 => printable("Num 6"),
        78 => printable("Num +"),
        79 => printable("Num 1"),
        80 => printable("Num 2"),
        81 => printable("Num 3"),
        82 => printable("Num 0"),
        83 => printable("Num ."),
        87 => key("F11"),
        88 => key("F12"),
        96 => key("Num Enter"),
        97 => modifier("Ctrl", KeyModifier::Ctrl),
        98 => printable("Num /"),
        99 => key("Print Screen"),
        100 => modifier("AltGr", KeyModifier::AltGr),
        102 => key("Home"),
        103 => key("↑"),
        104 => key("PgUp"),
        105 => key("←"),
        106 => key("→"),
        107 => key("End"),
        108 => key("↓"),
        109 => key("PgDn"),
        110 => key("Insert"),
        111 => key("Delete"),
        113 => key("Mute"),
        114 => key("Volume −"),
        115 => key("Volume +"),
        116 => key("Power"),
        119 => key("Pause"),
        125 => modifier("Super", KeyModifier::Super),
        126 => modifier("Super", KeyModifier::Super),
        127 => key("Compose"),
        128 => key("Stop"),
        130 => key("Properties"),
        131 => key("Undo"),
        133 => key("Copy"),
        134 => key("Open"),
        135 => key("Paste"),
        136 => key("Find"),
        137 => key("Cut"),
        138 => key("Help"),
        139 => key("Menu"),
        140 => key("Calculator"),
        142 => key("Sleep"),
        143 => key("Wake"),
        155 => key("Mail"),
        156 => key("Bookmarks"),
        157 => key("Computer"),
        158 => key("Back"),
        159 => key("Forward"),
        163 => key("Next"),
        164 => key("Play / Pause"),
        165 => key("Previous"),
        166 => key("Media Stop"),
        172 => key("Home Page"),
        173 => key("Refresh"),
        207 => key("Play"),
        208 => key("Fast Forward"),
        212 => key("Camera"),
        215 => key("Email"),
        217 => key("Search"),
        224 => key("Brightness −"),
        225 => key("Brightness +"),
        226 => key("Media"),
        229 => key("Keyboard Light −"),
        230 => key("Keyboard Light +"),
        237 => key("Bluetooth"),
        238 => key("Wi-Fi"),
        248 => key("Mic Mute"),
        _ => return None,
    })
}

pub fn parse_key_capabilities(raw: &str) -> Option<Vec<u64>> {
    let fields: Vec<&str> = raw.split_whitespace().collect();
    if fields.is_empty() {
        return None;
    }
    let mut words = Vec::new();
    for field in fields {
        words.push(u64::from_str_radix(field, 16).ok()?);
    }
    Some(words)
}

fn capability_bit(words_msb_first: &[u64], code: u32) -> bool {
    // sysfs writes most-significant word first; bit 0 is in the last word.
    let mut bits = Vec::new();
    for word in words_msb_first.iter().rev() {
        bits.push(*word);
    }
    let limb = (code / 64) as usize;
    let off = code % 64;
    bits.get(limb).map(|w| (w >> off) & 1 == 1).unwrap_or(false)
}

pub fn is_keyboard_capabilities(raw: &str) -> bool {
    let Some(words) = parse_key_capabilities(raw) else {
        return false;
    };
    [28u32, 30, 44, 57].iter().all(|c| capability_bit(&words, *c))
}

pub fn normalize_keypress_mode(mode: &str) -> String {
    if mode == "shortcuts" {
        mode.to_string()
    } else {
        "all".into()
    }
}

#[derive(Clone, Default)]
struct HeldModifier {
    count: i32,
    used: bool,
}

#[derive(Clone, Default)]
struct ModifierState {
    ctrl: HeldModifier,
    alt: HeldModifier,
    alt_gr: HeldModifier,
    shift: HeldModifier,
    super_key: HeldModifier,
}

impl ModifierState {
    fn modifier_mut(&mut self, which: KeyModifier) -> Option<&mut HeldModifier> {
        match which {
            KeyModifier::Ctrl => Some(&mut self.ctrl),
            KeyModifier::Alt => Some(&mut self.alt),
            KeyModifier::AltGr => Some(&mut self.alt_gr),
            KeyModifier::Shift => Some(&mut self.shift),
            KeyModifier::Super => Some(&mut self.super_key),
            KeyModifier::None => None,
        }
    }
    fn modifier(&self, which: KeyModifier) -> Option<&HeldModifier> {
        match which {
            KeyModifier::Ctrl => Some(&self.ctrl),
            KeyModifier::Alt => Some(&self.alt),
            KeyModifier::AltGr => Some(&self.alt_gr),
            KeyModifier::Shift => Some(&self.shift),
            KeyModifier::Super => Some(&self.super_key),
            KeyModifier::None => None,
        }
    }
}

fn modifier_label(which: KeyModifier) -> &'static str {
    match which {
        KeyModifier::Ctrl => "Ctrl",
        KeyModifier::Alt => "Alt",
        KeyModifier::AltGr => "AltGr",
        KeyModifier::Shift => "Shift",
        KeyModifier::Super => "Super",
        KeyModifier::None => "",
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct HeldKeyId {
    source: u64,
    code: u16,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeypressEvent {
    pub keys: Vec<String>,
    pub repeat: bool,
    pub state: String,
}

#[derive(Default)]
pub struct KeyComposer {
    sources: HashMap<u64, ModifierState>,
    held: HashMap<HeldKeyId, Vec<String>>,
}

impl KeyComposer {
    fn source(&mut self, id: u64) -> &mut ModifierState {
        self.sources.entry(id).or_default()
    }

    pub fn remove_source(&mut self, id: u64) -> Vec<KeypressEvent> {
        self.sources.remove(&id);
        let mut removed = Vec::new();
        self.held.retain(|k, labels| {
            if k.source == id {
                removed.push(labels.clone());
                false
            } else {
                true
            }
        });
        let mut released = Vec::new();
        for labels in removed {
            if self.held.values().any(|active| active == &labels) {
                continue;
            }
            if released.iter().any(|e: &KeypressEvent| e.keys == labels) {
                continue;
            }
            released.push(KeypressEvent {
                keys: labels,
                repeat: false,
                state: "released".into(),
            });
        }
        released
    }

    fn modifier_held(&self, which: KeyModifier) -> bool {
        self.sources
            .values()
            .any(|s| s.modifier(which).map(|h| h.count > 0).unwrap_or(false))
    }

    fn append_modifiers(&mut self, mut keys: Vec<String>, mark_used: bool) -> Vec<String> {
        for which in MODIFIER_DISPLAY_ORDER {
            let mut down = false;
            for source in self.sources.values_mut() {
                if let Some(held) = source.modifier_mut(which) {
                    if held.count == 0 {
                        continue;
                    }
                    down = true;
                    if mark_used {
                        held.used = true;
                    }
                }
            }
            if down {
                keys.push(modifier_label(which).to_string());
            }
        }
        keys
    }

    fn shortcut_held(&self) -> bool {
        self.sources
            .values()
            .any(|s| s.ctrl.count > 0 || s.alt.count > 0 || s.super_key.count > 0)
    }

    pub fn handle_source(
        &mut self,
        source_id: u64,
        code: u16,
        value: i32,
        mode: &str,
    ) -> Option<KeypressEvent> {
        let key = key_for_code(code)?;
        if value < 0 || value > 2 {
            return None;
        }
        if key.modifier != KeyModifier::None {
            let source = self.source(source_id);
            let held = source.modifier_mut(key.modifier)?;
            match value {
                1 => {
                    if held.count == 0 {
                        held.used = false;
                    }
                    held.count += 1;
                }
                0 => {
                    if held.count == 0 {
                        return None;
                    }
                    let was_standalone = held.count == 1 && !held.used;
                    held.count -= 1;
                    if held.count == 0 {
                        held.used = false;
                    }
                    if was_standalone {
                        return Some(KeypressEvent {
                            keys: vec![key.label.to_string()],
                            repeat: false,
                            state: "tap".into(),
                        });
                    }
                }
                _ => {}
            }
            return None;
        }
        let id = HeldKeyId {
            source: source_id,
            code,
        };
        if value == 0 {
            let keys = self.held.remove(&id)?;
            if self.held.values().any(|active| active == &keys) {
                return None;
            }
            return Some(KeypressEvent {
                keys,
                repeat: false,
                state: "released".into(),
            });
        }
        if let Some(keys) = self.held.get(&id).cloned() {
            if value != 2 {
                return None;
            }
            return Some(KeypressEvent {
                keys,
                repeat: true,
                state: "pressed".into(),
            });
        }
        let mut label = key.label.to_string();
        if !key.shifted.is_empty() && self.modifier_held(KeyModifier::Shift) {
            label = key.shifted.to_string();
        }
        let shortcut = self.shortcut_held();
        let mut keys = self.append_modifiers(Vec::new(), true);
        if normalize_keypress_mode(mode) == "shortcuts" && key.printable && !shortcut {
            return None;
        }
        keys.push(label);
        self.held.insert(id, keys.clone());
        Some(KeypressEvent {
            keys,
            repeat: value == 2,
            state: "pressed".into(),
        })
    }

    pub fn handle(&mut self, code: u16, value: i32, mode: &str) -> Option<KeypressEvent> {
        self.handle_source(0, code, value, mode)
    }
}

#[derive(Clone, Debug, Default)]
pub struct LinuxKeyEvent {
    pub code: u16,
    pub value: i32,
    pub timestamp_us: i64,
}

pub fn decode_linux_input_event(raw: &[u8]) -> Option<LinuxKeyEvent> {
    if raw.len() != LINUX_INPUT_EVENT_SIZE {
        return None;
    }
    let typ = u16::from_ne_bytes(raw[16..18].try_into().ok()?);
    if typ != EV_KEY {
        return None;
    }
    let sec = u64::from_ne_bytes(raw[0..8].try_into().ok()?);
    let usec = u64::from_ne_bytes(raw[8..16].try_into().ok()?);
    Some(LinuxKeyEvent {
        code: u16::from_ne_bytes(raw[18..20].try_into().ok()?),
        value: i32::from_ne_bytes(raw[20..24].try_into().ok()?),
        timestamp_us: (sec as i64) * 1_000_000 + usec as i64,
    })
}

fn monotonic_timestamp_us() -> i64 {
    let mut ts = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    let rc = unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut ts) };
    if rc != 0 {
        return 0;
    }
    ts.tv_sec as i64 * 1_000_000 + ts.tv_nsec as i64 / 1_000
}

fn configure_key_event_clock(file: &File) -> Result<(), String> {
    let meta = file.metadata().map_err(|e| e.to_string())?;
    if !meta.file_type().is_char_device() {
        return Ok(());
    }
    let clock = libc::CLOCK_MONOTONIC;
    let rc = unsafe { libc::ioctl(file.as_raw_fd(), EVIOCSCLOCKID, &clock) };
    if rc != 0 {
        return Err(std::io::Error::last_os_error().to_string());
    }
    Ok(())
}

pub fn keyboard_event_paths(sys_root: &Path, dev_root: &Path) -> Result<Vec<PathBuf>, String> {
    let entries = fs::read_dir(sys_root).map_err(|e| e.to_string())?;
    let mut paths = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if !name.starts_with("event") {
            continue;
        }
        let cap = sys_root
            .join(name.as_ref())
            .join("device")
            .join("capabilities")
            .join("key");
        let Ok(raw) = fs::read_to_string(&cap) else {
            continue;
        };
        if !is_keyboard_capabilities(&raw) {
            continue;
        }
        let dev = dev_root.join(name.as_ref());
        if dev.exists() {
            paths.push(dev);
        }
    }
    Ok(paths)
}

pub fn decode_keypress_configure(raw: &Value) -> Result<(bool, String), String> {
    let enabled = raw
        .get("enabled")
        .and_then(|v| v.as_bool())
        .ok_or_else(|| "enabled must be a boolean".to_string())?;
    let mode = raw
        .get("mode")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    Ok((enabled, normalize_keypress_mode(&mode)))
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct KeypressFrame {
    pub status: String,
    pub keys: Vec<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub repeat: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub state: String,
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub serial: u64,
    #[serde(default, skip_serializing_if = "is_zero_i64")]
    pub time: i64,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub error: String,
}

fn is_zero_u64(v: &u64) -> bool {
    *v == 0
}
fn is_zero_i64(v: &i64) -> bool {
    *v == 0
}

pub fn marshal_keypress_event(event: &KeypressEvent, now_ms: i64, serial: u64) -> Vec<u8> {
    serde_json::to_vec(&KeypressFrame {
        status: "ready".into(),
        keys: event.keys.clone(),
        repeat: event.repeat,
        state: event.state.clone(),
        serial,
        time: now_ms,
        error: String::new(),
    })
    .unwrap_or_default()
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct KeypressSettings {
    pub theme: String,
    pub mode: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub px: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub py: Option<f64>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub monitor: String,
}

impl Default for KeypressSettings {
    fn default() -> Self {
        Self {
            theme: "dark".into(),
            mode: "all".into(),
            px: None,
            py: None,
            monitor: String::new(),
        }
    }
}

pub fn keypress_settings_path() -> PathBuf {
    let dir = toren_config_dir();
    if dir.as_os_str().is_empty() {
        PathBuf::new()
    } else {
        dir.join("keypresses.json")
    }
}

pub fn load_keypress_settings(path: &Path) -> KeypressSettings {
    let mut settings = KeypressSettings::default();
    let Ok(body) = fs::read(path) else {
        return settings;
    };
    let Ok(saved) = serde_json::from_slice::<KeypressSettings>(&body) else {
        return settings;
    };
    if saved.theme == "dark" || saved.theme == "light" {
        settings.theme = saved.theme;
    }
    if saved.mode == "all" || saved.mode == "shortcuts" {
        settings.mode = saved.mode;
    }
    if saved.px.is_some() && saved.py.is_some() {
        settings.px = saved.px;
        settings.py = saved.py;
        settings.monitor = saved.monitor;
    }
    settings
}

fn write_keypress_settings(path: &Path, settings: &KeypressSettings) -> Result<(), String> {
    if path.as_os_str().is_empty() {
        return Err("keypress settings path is unavailable".into());
    }
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let body = serde_json::to_vec(settings).map_err(|e| e.to_string())?;
    let tmp = PathBuf::from(format!("{}.tmp", path.display()));
    fs::write(&tmp, body).map_err(|e| e.to_string())?;
    fs::rename(&tmp, path).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        e.to_string()
    })
}

#[derive(Clone, Debug)]
pub struct KeyDeviceMessage {
    pub path: String,
    pub reader_id: u64,
    pub opened: bool,
    pub has_event: bool,
    pub event: LinuxKeyEvent,
    pub timestamp_us: i64,
    pub err: Option<String>,
}

pub fn key_device_removal_frame(read_err: Option<&str>, remaining: usize) -> KeypressFrame {
    if remaining > 0 {
        return KeypressFrame {
            status: "ready".into(),
            keys: Vec::new(),
            repeat: false,
            state: String::new(),
            serial: 0,
            time: 0,
            error: String::new(),
        };
    }
    let message = match read_err {
        Some(e) => format!("Cannot read keyboard input: {e}"),
        None => "No keyboard input device found".into(),
    };
    KeypressFrame {
        status: "error".into(),
        keys: Vec::new(),
        repeat: false,
        state: String::new(),
        serial: 0,
        time: 0,
        error: message,
    }
}

pub fn insert_ordered_key_message(
    mut pending: Vec<KeyDeviceMessage>,
    message: KeyDeviceMessage,
) -> Vec<KeyDeviceMessage> {
    pending.push(message);
    let mut i = pending.len() - 1;
    while i > 0 {
        let current = pending[i].timestamp_us;
        let previous = pending[i - 1].timestamp_us;
        if current == 0 || previous == 0 || current >= previous {
            break;
        }
        pending.swap(i, i - 1);
        i -= 1;
    }
    pending
}

pub fn append_key_device_batch(
    pending: Vec<KeyDeviceMessage>,
    message: KeyDeviceMessage,
) -> Vec<KeyDeviceMessage> {
    insert_ordered_key_message(pending, message)
}

#[derive(Clone)]
pub struct KeyDeviceReader {
    pub id: u64,
    pub cancel: Arc<AtomicBool>,
    pub opened: bool,
    pub removing: bool,
}

pub fn healthy_key_device_count(active: &HashMap<String, KeyDeviceReader>) -> usize {
    active
        .values()
        .filter(|r| r.opened && !r.removing)
        .count()
}

pub fn drain_key_device_batch(
    messages: &mpsc::Receiver<KeyDeviceMessage>,
    active: &HashMap<String, KeyDeviceReader>,
    mut pending: Vec<KeyDeviceMessage>,
) -> Vec<KeyDeviceMessage> {
    loop {
        match messages.try_recv() {
            Ok(message) => {
                let Some(reader) = active.get(&message.path) else {
                    continue;
                };
                if reader.id != message.reader_id {
                    continue;
                }
                pending = append_key_device_batch(pending, message);
            }
            Err(_) => return pending,
        }
    }
}

fn read_key_device(
    run_cancel: Arc<AtomicBool>,
    device_cancel: Arc<AtomicBool>,
    path: String,
    reader_id: u64,
    tx: mpsc::Sender<KeyDeviceMessage>,
) {
    let send = |msg: KeyDeviceMessage| {
        if !run_cancel.load(Ordering::SeqCst) {
            let _ = tx.send(msg);
        }
    };
    let mut file = match File::open(&path) {
        Ok(f) => f,
        Err(e) => {
            send(KeyDeviceMessage {
                path,
                reader_id,
                opened: false,
                has_event: false,
                event: LinuxKeyEvent::default(),
                timestamp_us: monotonic_timestamp_us(),
                err: Some(e.to_string()),
            });
            return;
        }
    };
    if let Err(e) = configure_key_event_clock(&file) {
        send(KeyDeviceMessage {
            path,
            reader_id,
            opened: false,
            has_event: false,
            event: LinuxKeyEvent::default(),
            timestamp_us: monotonic_timestamp_us(),
            err: Some(e),
        });
        return;
    }
    send(KeyDeviceMessage {
        path: path.clone(),
        reader_id,
        opened: true,
        has_event: false,
        event: LinuxKeyEvent::default(),
        timestamp_us: monotonic_timestamp_us(),
        err: None,
    });
    let mut raw = [0u8; LINUX_INPUT_EVENT_SIZE];
    loop {
        if device_cancel.load(Ordering::SeqCst) || run_cancel.load(Ordering::SeqCst) {
            send(KeyDeviceMessage {
                path,
                reader_id,
                opened: false,
                has_event: false,
                event: LinuxKeyEvent::default(),
                timestamp_us: monotonic_timestamp_us(),
                err: None,
            });
            return;
        }
        match file.read_exact(&mut raw) {
            Ok(()) => {
                if let Some(event) = decode_linux_input_event(&raw) {
                    send(KeyDeviceMessage {
                        path: path.clone(),
                        reader_id,
                        opened: false,
                        has_event: true,
                        timestamp_us: event.timestamp_us,
                        event,
                        err: None,
                    });
                }
            }
            Err(e) => {
                let err = if device_cancel.load(Ordering::SeqCst)
                    || e.kind() == std::io::ErrorKind::UnexpectedEof
                    || e.kind() == std::io::ErrorKind::UnexpectedEof
                {
                    None
                } else if e.kind() == std::io::ErrorKind::UnexpectedEof {
                    None
                } else {
                    Some(e.to_string())
                };
                // EOF on a finite test file is a graceful close.
                let err = if e.kind() == std::io::ErrorKind::UnexpectedEof {
                    None
                } else {
                    err
                };
                send(KeyDeviceMessage {
                    path,
                    reader_id,
                    opened: false,
                    has_event: false,
                    event: LinuxKeyEvent::default(),
                    timestamp_us: monotonic_timestamp_us(),
                    err,
                });
                return;
            }
        }
    }
}

pub struct KeypressManager {
    topic: Arc<StateTopic>,
    sys_root: PathBuf,
    dev_root: PathBuf,
    settings_path: PathBuf,
    inner: Mutex<KeypressInner>,
    live_mode: Arc<Mutex<String>>,
    event_serial: Arc<std::sync::atomic::AtomicU64>,
    pub enabled: Mutex<bool>,
}

struct KeypressInner {
    cancel: Option<Arc<AtomicBool>>,
    mode: String,
    settings: KeypressSettings,
    generation: u64,
}

impl KeypressManager {
    pub fn new() -> Self {
        Self::new_with(
            StateTopic::new_event(),
            PathBuf::new(),
            PathBuf::new(),
            PathBuf::new(),
        )
    }

    pub fn new_with(
        topic: Arc<StateTopic>,
        sys_root: PathBuf,
        dev_root: PathBuf,
        settings_path: PathBuf,
    ) -> Self {
        let settings = load_keypress_settings(&settings_path);
        let mode = settings.mode.clone();
        Self {
            topic,
            sys_root,
            dev_root,
            settings_path,
            inner: Mutex::new(KeypressInner {
                cancel: None,
                mode: mode.clone(),
                settings,
                generation: 0,
            }),
            live_mode: Arc::new(Mutex::new(mode)),
            event_serial: Arc::new(std::sync::atomic::AtomicU64::new(0)),
            enabled: Mutex::new(false),
        }
    }

    pub fn configure(&self, enabled: bool, mode: &str) {
        let mode = normalize_keypress_mode(mode);
        let mut g = self.inner.lock().unwrap();
        g.mode = mode.clone();
        *self.live_mode.lock().unwrap() = mode;
        *self.enabled.lock().unwrap() = enabled;
        let quiet = !enabled;
        let started = self.restart_locked(&mut g, enabled);
        drop(g);
        if let Some(generation) = started {
            self.publish(
                generation,
                KeypressFrame {
                    status: "starting".into(),
                    keys: Vec::new(),
                    repeat: false,
                    state: String::new(),
                    serial: 0,
                    time: 0,
                    error: String::new(),
                },
            );
        } else if quiet {
            self.publish_disabled();
        }
    }

    fn restart_locked(&self, g: &mut KeypressInner, want: bool) -> Option<u64> {
        if want == g.cancel.is_some() {
            return None;
        }
        if !want {
            if let Some(c) = g.cancel.take() {
                c.store(true, Ordering::SeqCst);
            }
            return None;
        }
        g.generation += 1;
        let generation = g.generation;
        let cancel = Arc::new(AtomicBool::new(false));
        g.cancel = Some(cancel.clone());
        let topic = self.topic.clone();
        let sys_root = self.sys_root.clone();
        let dev_root = self.dev_root.clone();
        let live_mode = self.live_mode.clone();
        let event_serial = self.event_serial.clone();
        thread::spawn(move || {
            run_reader(
                topic,
                sys_root,
                dev_root,
                cancel,
                generation,
                live_mode,
                event_serial,
            )
        });
        Some(generation)
    }

    pub fn current_mode(&self) -> String {
        self.inner.lock().unwrap().mode.clone()
    }

    pub fn patch_settings(&self, raw: &Value) -> Result<KeypressSettings, String> {
        let theme = raw.get("theme").and_then(|v| v.as_str()).map(|s| s.to_string());
        let mode = raw.get("mode").and_then(|v| v.as_str()).map(|s| s.to_string());
        let px = raw.get("px").and_then(|v| v.as_f64());
        let py = raw.get("py").and_then(|v| v.as_f64());
        let monitor = raw
            .get("monitor")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string());
        let reset = raw
            .get("resetPlacement")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        if let Some(t) = &theme {
            if t != "dark" && t != "light" {
                return Err("theme must be dark or light".into());
            }
        }
        if let Some(m) = &mode {
            if m != "all" && m != "shortcuts" {
                return Err("mode must be all or shortcuts".into());
            }
        }
        if px.is_some() != py.is_some() {
            return Err("px and py must be set together".into());
        }
        if reset && px.is_some() {
            return Err("placement cannot be set and reset together".into());
        }
        let mut g = self.inner.lock().unwrap();
        let mut next = g.settings.clone();
        if let Some(t) = theme {
            next.theme = t;
        }
        if let Some(m) = &mode {
            next.mode = m.clone();
        }
        if reset {
            next.px = None;
            next.py = None;
            next.monitor.clear();
        } else if px.is_some() {
            next.px = px;
            next.py = py;
            if let Some(mon) = monitor {
                next.monitor = mon;
            }
        }
        write_keypress_settings(&self.settings_path, &next)?;
        g.settings = next.clone();
        if mode.is_some() {
            g.mode = next.mode.clone();
            *self.live_mode.lock().unwrap() = next.mode.clone();
        }
        Ok(next)
    }

    fn publish(&self, generation: u64, frame: KeypressFrame) {
        let g = self.inner.lock().unwrap();
        let current = *self.enabled.lock().unwrap() && g.generation == generation;
        drop(g);
        if !current {
            return;
        }
        if let Ok(body) = serde_json::to_vec(&frame) {
            self.topic.publish(body);
        }
    }

    fn publish_disabled(&self) {
        let frame = KeypressFrame {
            status: "disabled".into(),
            keys: Vec::new(),
            repeat: false,
            state: String::new(),
            serial: 0,
            time: 0,
            error: String::new(),
        };
        if let Ok(body) = serde_json::to_vec(&frame) {
            self.topic.publish(body);
        }
    }
}

fn run_reader(
    topic: Arc<StateTopic>,
    sys_root: PathBuf,
    dev_root: PathBuf,
    cancel: Arc<AtomicBool>,
    _generation: u64,
    live_mode: Arc<Mutex<String>>,
    event_serial: Arc<std::sync::atomic::AtomicU64>,
) {
    let (tx, rx) = mpsc::channel::<KeyDeviceMessage>();
    let mut active: HashMap<String, KeyDeviceReader> = HashMap::new();
    let mut composer = KeyComposer::default();
    let mut next_reader_id = 0u64;
    let mut pending: Vec<KeyDeviceMessage> = Vec::new();
    let mut reorder_deadline: Option<Instant> = None;
    let mut batch_had_removal = false;
    let mut batch_removal_err: Option<String> = None;
    let mut last_refresh = Instant::now() - Duration::from_secs(3);

    let publish_frame = |frame: KeypressFrame| {
        if let Ok(body) = serde_json::to_vec(&frame) {
            topic.publish(body);
        }
    };

    loop {
        if cancel.load(Ordering::SeqCst) {
            for reader in active.values() {
                reader.cancel.store(true, Ordering::SeqCst);
            }
            return;
        }
        if last_refresh.elapsed() >= Duration::from_secs(2) {
            last_refresh = Instant::now();
            match keyboard_event_paths(&sys_root, &dev_root) {
                Err(_) => publish_frame(KeypressFrame {
                    status: "error".into(),
                    keys: Vec::new(),
                    repeat: false,
                    state: String::new(),
                    serial: 0,
                    time: 0,
                    error: "Keyboard devices are unavailable".into(),
                }),
                Ok(paths) => {
                    let present: std::collections::HashSet<String> = paths
                        .iter()
                        .map(|p| p.to_string_lossy().into_owned())
                        .collect();
                    for path in &paths {
                        let key = path.to_string_lossy().into_owned();
                        if active.contains_key(&key) {
                            continue;
                        }
                        next_reader_id += 1;
                        let device_cancel = Arc::new(AtomicBool::new(false));
                        active.insert(
                            key.clone(),
                            KeyDeviceReader {
                                id: next_reader_id,
                                cancel: device_cancel.clone(),
                                opened: false,
                                removing: false,
                            },
                        );
                        let tx2 = tx.clone();
                        let run_cancel = cancel.clone();
                        thread::spawn(move || {
                            read_key_device(run_cancel, device_cancel, key, next_reader_id, tx2)
                        });
                    }
                    for (path, reader) in active.iter_mut() {
                        if !present.contains(path) && !reader.removing {
                            reader.removing = true;
                            reader.cancel.store(true, Ordering::SeqCst);
                        }
                    }
                    if paths.is_empty() {
                        publish_frame(KeypressFrame {
                            status: "error".into(),
                            keys: Vec::new(),
                            repeat: false,
                            state: String::new(),
                            serial: 0,
                            time: 0,
                            error: "No keyboard input device found".into(),
                        });
                    }
                }
            }
        }

        let timeout = match reorder_deadline {
            Some(d) => d.saturating_duration_since(Instant::now()),
            None => Duration::from_millis(50),
        };
        match rx.recv_timeout(timeout) {
            Ok(message) => {
                if let Some(reader) = active.get(&message.path) {
                    if reader.id == message.reader_id {
                        let was_empty = pending.is_empty();
                        pending = append_key_device_batch(pending, message);
                        if was_empty {
                            reorder_deadline = Some(Instant::now() + KEY_EVENT_REORDER_DELAY);
                        }
                    }
                }
            }
            Err(RecvTimeoutError::Timeout) => {
                if reorder_deadline.map(|d| Instant::now() >= d).unwrap_or(false) {
                    pending = drain_key_device_batch(&rx, &active, pending);
                    for message in pending.drain(..) {
                        let Some(reader) = active.get(&message.path).cloned() else {
                            continue;
                        };
                        if reader.id != message.reader_id {
                            continue;
                        }
                        if message.has_event {
                            let mode = live_mode.lock().unwrap().clone();
                            if let Some(event) = composer.handle_source(
                                message.reader_id,
                                message.event.code,
                                message.event.value,
                                &mode,
                            ) {
                                let now = SystemTime::now()
                                    .duration_since(UNIX_EPOCH)
                                    .map(|d| d.as_millis() as i64)
                                    .unwrap_or(0);
                                let serial = event_serial.fetch_add(1, Ordering::SeqCst) + 1;
                                let body = marshal_keypress_event(&event, now, serial);
                                topic.publish(body);
                            }
                            continue;
                        }
                        if message.opened {
                            if let Some(r) = active.get_mut(&message.path) {
                                r.opened = true;
                                if !r.removing {
                                    publish_frame(KeypressFrame {
                                        status: "ready".into(),
                                        keys: Vec::new(),
                                        repeat: false,
                                        state: String::new(),
                                        serial: 0,
                                        time: 0,
                                        error: String::new(),
                                    });
                                }
                            }
                            composer.source(message.reader_id);
                            continue;
                        }
                        reader.cancel.store(true, Ordering::SeqCst);
                        active.remove(&message.path);
                        for event in composer.remove_source(message.reader_id) {
                            let now = SystemTime::now()
                                .duration_since(UNIX_EPOCH)
                                .map(|d| d.as_millis() as i64)
                                .unwrap_or(0);
                            let serial = event_serial.fetch_add(1, Ordering::SeqCst) + 1;
                            topic.publish(marshal_keypress_event(&event, now, serial));
                        }
                        batch_had_removal = true;
                        if message.err.is_some() {
                            batch_removal_err = message.err.clone();
                        }
                    }
                    if batch_had_removal {
                        publish_frame(key_device_removal_frame(
                            batch_removal_err.as_deref(),
                            healthy_key_device_count(&active),
                        ));
                        batch_had_removal = false;
                        batch_removal_err = None;
                    }
                    reorder_deadline = None;
                }
            }
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

pub fn start(d: &Arc<Daemon>) {
    let topic = d.register_event_topic("keypress");
    let manager = Arc::new(KeypressManager::new_with(
        topic,
        PathBuf::from("/sys/class/input"),
        PathBuf::from("/dev/input"),
        keypress_settings_path(),
    ));
    manager.configure(false, &manager.current_mode());
    *d.keypress.lock().unwrap() = Some(manager.clone());
    let m1 = manager.clone();
    d.register_call(
        "keypress.configure",
        Arc::new(move |raw| {
            let (enabled, mode) = decode_keypress_configure(&raw)?;
            m1.configure(enabled, &mode);
            Ok(json!({"enabled": enabled, "mode": mode}))
        }),
    );
    let m2 = manager;
    d.register_call(
        "keypress.settings",
        Arc::new(move |raw| {
            let saved = m2.patch_settings(&raw)?;
            serde_json::to_value(saved).map_err(|e| e.to_string())
        }),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{temp_dir, test_lock};
    use std::time::Duration as StdDuration;

    #[test]
    fn is_keyboard_capabilities_cases() {
        assert!(is_keyboard_capabilities("200100050000000"));
        assert!(!is_keyboard_capabilities("1"));
        assert!(!is_keyboard_capabilities("100050000000"));
        assert!(!is_keyboard_capabilities("not-hex"));
        assert!(!is_keyboard_capabilities(""));
    }

    #[test]
    fn key_for_code_cases() {
        let cases = [
            (30, "A", true, true),
            (2, "1", true, true),
            (12, "-", true, true),
            (57, "Space", true, true),
            (103, "↑", false, true),
            (125, "Super", false, true),
            (248, "Mic Mute", false, true),
            (600, "", false, false),
        ];
        for (code, label, printable, ok) in cases {
            match key_for_code(code) {
                Some(k) => {
                    assert!(ok);
                    assert_eq!(k.label, label);
                    assert_eq!(k.printable, printable);
                }
                None => assert!(!ok),
            }
        }
    }

    #[test]
    fn composer_builds_chord() {
        let mut c = KeyComposer::default();
        assert!(c.handle(42, 1, "all").is_none());
        assert!(c.handle(29, 1, "all").is_none());
        let got = c.handle(19, 1, "all").unwrap();
        assert_eq!(got.keys, vec!["Ctrl", "Shift", "R"]);
        assert!(!got.repeat);
    }

    #[test]
    fn composer_tracks_hold_until_release() {
        let mut c = KeyComposer::default();
        let pressed = c.handle(30, 1, "all").unwrap();
        assert_eq!(pressed.state, "pressed");
        let repeated = c.handle(30, 2, "all").unwrap();
        assert!(repeated.repeat);
        let released = c.handle(30, 0, "all").unwrap();
        assert_eq!(released.state, "released");
        assert!(c.handle(30, 0, "all").is_none());
    }

    #[test]
    fn composer_release_keeps_pressed_chord() {
        let mut c = KeyComposer::default();
        c.handle(42, 1, "all");
        let pressed = c.handle(2, 1, "all").unwrap();
        c.handle(42, 0, "all");
        let released = c.handle(2, 0, "all").unwrap();
        assert_eq!(pressed.keys, vec!["Shift", "!"]);
        assert_eq!(released.keys, vec!["Shift", "!"]);
    }

    #[test]
    fn composer_releases_held_keys_when_source_leaves() {
        let mut c = KeyComposer::default();
        c.handle_source(7, 30, 1, "all");
        let released = c.remove_source(7);
        assert_eq!(released.len(), 1);
        assert_eq!(released[0].keys, vec!["A"]);
    }

    #[test]
    fn composer_uses_toren_modifier_order() {
        let mut c = KeyComposer::default();
        c.handle(125, 1, "shortcuts");
        c.handle(42, 1, "shortcuts");
        let got = c.handle(19, 1, "shortcuts").unwrap();
        assert_eq!(got.keys, vec!["Super", "Shift", "R"]);
    }

    #[test]
    fn composer_uses_shifted_number_labels() {
        for (code, want) in [
            (2, "!"),
            (3, "@"),
            (4, "#"),
            (5, "$"),
            (6, "%"),
            (7, "^"),
            (8, "&"),
            (9, "*"),
            (10, "("),
            (11, ")"),
        ] {
            let mut c = KeyComposer::default();
            c.handle(42, 1, "all");
            let got = c.handle(code, 1, "all").unwrap();
            assert_eq!(got.keys, vec!["Shift".to_string(), want.to_string()]);
        }
    }

    #[test]
    fn composer_builds_cross_device_chord() {
        let mut c = KeyComposer::default();
        c.handle_source(1, 29, 1, "shortcuts");
        let got = c.handle_source(2, 46, 1, "shortcuts").unwrap();
        assert_eq!(got.keys, vec!["Ctrl", "C"]);
        c.remove_source(1);
        assert!(c.handle_source(2, 30, 1, "shortcuts").is_none());
    }

    #[test]
    fn composer_keeps_modifier_until_both_sides_release() {
        let mut c = KeyComposer::default();
        c.handle(29, 1, "shortcuts");
        c.handle(97, 1, "shortcuts");
        c.handle(29, 0, "shortcuts");
        let got = c.handle(30, 1, "shortcuts").unwrap();
        assert_eq!(got.keys, vec!["Ctrl", "A"]);
        c.handle(30, 0, "shortcuts");
        assert!(c.handle(97, 0, "shortcuts").is_none());
    }

    #[test]
    fn composer_shortcut_filtering() {
        let mut c = KeyComposer::default();
        c.handle(42, 1, "shortcuts");
        assert!(c.handle(30, 1, "shortcuts").is_none());
        c.handle(30, 0, "shortcuts");
        c.handle(42, 0, "shortcuts");
        c.handle(29, 1, "shortcuts");
        let got = c.handle(30, 1, "shortcuts").unwrap();
        assert_eq!(got.keys, vec!["Ctrl", "A"]);
        c.handle(30, 0, "shortcuts");
        c.handle(29, 0, "shortcuts");
        let got = c.handle(103, 1, "shortcuts").unwrap();
        assert_eq!(got.keys, vec!["↑"]);
    }

    #[test]
    fn composer_treats_altgr_as_text() {
        let mut c = KeyComposer::default();
        c.handle(100, 1, "shortcuts");
        assert!(c.handle(16, 1, "shortcuts").is_none());
        c.handle(16, 0, "shortcuts");
        assert!(c.handle(100, 0, "shortcuts").is_none());
        let mut left = KeyComposer::default();
        left.handle(56, 1, "shortcuts");
        let got = left.handle(16, 1, "shortcuts").unwrap();
        assert_eq!(got.keys, vec!["Alt", "Q"]);
    }

    #[test]
    fn composer_standalone_modifier() {
        let mut c = KeyComposer::default();
        assert!(c.handle(29, 1, "all").is_none());
        let got = c.handle(29, 0, "all").unwrap();
        assert_eq!(got.keys, vec!["Ctrl"]);
    }

    #[test]
    fn composer_marks_repeats() {
        let mut c = KeyComposer::default();
        let first = c.handle(30, 1, "all").unwrap();
        assert!(!first.repeat);
        let repeat = c.handle(30, 2, "all").unwrap();
        assert!(repeat.repeat);
        let release = c.handle(30, 0, "all").unwrap();
        assert_eq!(release.state, "released");
    }

    #[test]
    fn normalize_mode() {
        assert_eq!(normalize_keypress_mode("shortcuts"), "shortcuts");
        for raw in ["", "all", "unexpected"] {
            assert_eq!(normalize_keypress_mode(raw), "all");
        }
    }

    #[test]
    fn keyboard_event_paths_filters() {
        let sys_root = temp_dir().join("sys/class/input");
        let dev_root = temp_dir().join("dev/input");
        for (name, cap) in [
            ("event0", "200100050000000"),
            ("event1", "1"),
            ("event2", "200100050000000"),
        ] {
            let dir = sys_root.join(name).join("device/capabilities");
            fs::create_dir_all(&dir).unwrap();
            fs::write(dir.join("key"), cap).unwrap();
        }
        fs::create_dir_all(&dev_root).unwrap();
        fs::write(dev_root.join("event0"), b"").unwrap();
        fs::write(dev_root.join("event1"), b"").unwrap();
        let got = keyboard_event_paths(&sys_root, &dev_root).unwrap();
        assert_eq!(got, vec![dev_root.join("event0")]);
    }

    #[test]
    fn decode_linux_input_event_cases() {
        let mut raw = [0u8; 24];
        raw[0..8].copy_from_slice(&123u64.to_ne_bytes());
        raw[8..16].copy_from_slice(&456u64.to_ne_bytes());
        raw[16..18].copy_from_slice(&1u16.to_ne_bytes());
        raw[18..20].copy_from_slice(&103u16.to_ne_bytes());
        raw[20..24].copy_from_slice(&2i32.to_ne_bytes());
        let got = decode_linux_input_event(&raw).unwrap();
        assert_eq!(got.code, 103);
        assert_eq!(got.value, 2);
        assert_eq!(got.timestamp_us, 123000456);
        raw[16..18].copy_from_slice(&0u16.to_ne_bytes());
        assert!(decode_linux_input_event(&raw).is_none());
        assert!(decode_linux_input_event(&raw[..23]).is_none());
    }

    fn msg(reader: u64, ts: i64, code: u16, value: i32, path: &str, has_event: bool) -> KeyDeviceMessage {
        KeyDeviceMessage {
            path: path.into(),
            reader_id: reader,
            opened: false,
            has_event,
            event: LinuxKeyEvent {
                code,
                value,
                timestamp_us: ts,
            },
            timestamp_us: ts,
            err: None,
        }
    }

    #[test]
    fn ordered_key_events_compose_cross_device() {
        let mut pending = Vec::new();
        pending = insert_ordered_key_message(pending, msg(2, 200, 46, 1, "k", true));
        pending = insert_ordered_key_message(pending, msg(1, 100, 29, 1, "m", true));
        let mut composer = KeyComposer::default();
        let mut got = None;
        for message in pending {
            if let Some(event) = composer.handle_source(
                message.reader_id,
                message.event.code,
                message.event.value,
                "shortcuts",
            ) {
                got = Some(event);
            }
        }
        assert_eq!(got.unwrap().keys, vec!["Ctrl", "C"]);
    }

    #[test]
    fn key_event_batch_drains_queued_earlier_event() {
        let mut active = HashMap::new();
        for (path, id) in [("modifier", 1u64), ("key", 2), ("other", 3)] {
            active.insert(
                path.into(),
                KeyDeviceReader {
                    id,
                    cancel: Arc::new(AtomicBool::new(false)),
                    opened: false,
                    removing: false,
                },
            );
        }
        let mut pending = Vec::new();
        pending = append_key_device_batch(pending, msg(2, 200, 46, 1, "key", true));
        pending = append_key_device_batch(pending, msg(3, 250, 0, 0, "other", false));
        let (tx, rx) = mpsc::channel();
        tx.send(msg(1, 100, 29, 1, "modifier", true)).unwrap();
        pending = drain_key_device_batch(&rx, &active, pending);
        assert_eq!(pending.len(), 3);
        assert_eq!(pending[0].timestamp_us, 100);
        assert_eq!(pending[1].timestamp_us, 200);
        assert_eq!(pending[2].timestamp_us, 250);
    }

    #[test]
    fn key_event_batch_applies_disappearance_before_later_event() {
        let pending = vec![
            msg(2, 100, 32, 1, "key", true),
            msg(1, 150, 0, 0, "modifier", false),
            msg(2, 200, 46, 1, "key", true),
        ];
        let mut composer = KeyComposer::default();
        composer.handle_source(1, 29, 1, "shortcuts");
        let mut chords = Vec::new();
        for message in pending {
            if message.has_event {
                if let Some(event) = composer.handle_source(
                    message.reader_id,
                    message.event.code,
                    message.event.value,
                    "shortcuts",
                ) {
                    chords.push(event.keys);
                }
            } else {
                composer.remove_source(message.reader_id);
            }
        }
        assert_eq!(chords, vec![vec!["Ctrl".to_string(), "D".to_string()]]);
    }

    #[test]
    fn read_key_device_orders_lifecycle_and_events() {
        let mut raw = [0u8; LINUX_INPUT_EVENT_SIZE];
        raw[16..18].copy_from_slice(&EV_KEY.to_ne_bytes());
        raw[18..20].copy_from_slice(&30u16.to_ne_bytes());
        raw[20..24].copy_from_slice(&1i32.to_ne_bytes());
        let path = temp_dir().join("event0");
        fs::write(&path, raw).unwrap();
        let (tx, rx) = mpsc::channel();
        let run = Arc::new(AtomicBool::new(false));
        let dev = Arc::new(AtomicBool::new(false));
        let p = path.to_string_lossy().into_owned();
        thread::spawn(move || read_key_device(run, dev, p, 7, tx));
        let first = rx.recv_timeout(StdDuration::from_secs(1)).unwrap();
        assert!(first.opened);
        let second = rx.recv_timeout(StdDuration::from_secs(1)).unwrap();
        assert!(second.has_event);
        assert_eq!(second.event.code, 30);
        let third = rx.recv_timeout(StdDuration::from_secs(1)).unwrap();
        assert!(!third.opened && !third.has_event);
    }

    #[test]
    fn key_device_removal_status() {
        let frame = key_device_removal_frame(Some("missing"), 1);
        assert_eq!(frame.status, "ready");
        let frame = key_device_removal_frame(Some("missing"), 0);
        assert_eq!(frame.status, "error");
        let frame = key_device_removal_frame(None, 0);
        assert_eq!(frame.status, "error");
        let mut readers = HashMap::new();
        readers.insert(
            "removing".into(),
            KeyDeviceReader {
                id: 1,
                cancel: Arc::new(AtomicBool::new(false)),
                opened: true,
                removing: true,
            },
        );
        readers.insert(
            "opening".into(),
            KeyDeviceReader {
                id: 2,
                cancel: Arc::new(AtomicBool::new(false)),
                opened: false,
                removing: false,
            },
        );
        assert_eq!(healthy_key_device_count(&readers), 0);
    }

    #[test]
    fn decode_configure() {
        let (enabled, mode) =
            decode_keypress_configure(&json!({"enabled":true,"mode":"shortcuts"})).unwrap();
        assert!(enabled);
        assert_eq!(mode, "shortcuts");
        let (enabled, mode) = decode_keypress_configure(&json!({"enabled":false})).unwrap();
        assert!(!enabled);
        assert_eq!(mode, "all");
        assert!(decode_keypress_configure(&json!({"enabled":"yes"})).is_err());
    }

    #[test]
    fn marshal_event_frame() {
        let got = marshal_keypress_event(
            &KeypressEvent {
                keys: vec!["Super".into(), "Shift".into(), "R".into()],
                repeat: true,
                state: "pressed".into(),
            },
            1234,
            42,
        );
        let frame: Value = serde_json::from_slice(&got).unwrap();
        assert_eq!(frame["status"], "ready");
        assert_eq!(frame["repeat"], true);
        assert_eq!(frame["serial"], 42);
        assert!(frame.get("code").is_none());
    }

    #[test]
    fn manager_enable_read_disable() {
        let sys_root = temp_dir().join("sys/class/input");
        let dev_root = temp_dir().join("dev/input");
        let cap = sys_root.join("event0/device/capabilities");
        fs::create_dir_all(&cap).unwrap();
        fs::create_dir_all(&dev_root).unwrap();
        fs::write(cap.join("key"), b"200100050000000").unwrap();
        let mut raw = [0u8; LINUX_INPUT_EVENT_SIZE];
        raw[16..18].copy_from_slice(&EV_KEY.to_ne_bytes());
        raw[18..20].copy_from_slice(&30u16.to_ne_bytes());
        raw[20..24].copy_from_slice(&1i32.to_ne_bytes());
        fs::write(dev_root.join("event0"), raw).unwrap();
        let topic = StateTopic::new_event();
        let sub = topic.subscribe();
        let manager = KeypressManager::new_with(
            topic.clone(),
            sys_root,
            dev_root,
            temp_dir().join("keypresses.json"),
        );
        manager.configure(true, "all");
        let deadline = Instant::now() + StdDuration::from_secs(2);
        let mut saw_a = false;
        while Instant::now() < deadline {
            if let Some(raw) = sub.recv_timeout(StdDuration::from_millis(100)) {
                let frame: KeypressFrame = serde_json::from_slice(&raw).unwrap();
                if frame.keys == vec!["A".to_string()] && frame.state == "pressed" {
                    saw_a = true;
                    break;
                }
            }
        }
        manager.configure(false, "all");
        assert!(saw_a, "manager did not publish the keyboard event");
        let deadline = Instant::now() + StdDuration::from_secs(1);
        let mut disabled = false;
        while Instant::now() < deadline {
            if let Some(raw) = sub.recv_timeout(StdDuration::from_millis(100)) {
                let frame: KeypressFrame = serde_json::from_slice(&raw).unwrap();
                if frame.status == "disabled" {
                    disabled = true;
                    break;
                }
            }
        }
        assert!(disabled);
        topic.unsubscribe(&sub);
    }

    #[test]
    fn start_keypress_registers_ipc() {
        let _g = test_lock();
        let dir = temp_dir();
        let old = std::env::var_os("XDG_CONFIG_HOME");
        std::env::set_var("XDG_CONFIG_HOME", &dir);
        let d = Arc::new(Daemon::new_for_test());
        start(&d);
        assert!(d.keypress.lock().unwrap().is_some());
        assert!(d.topic("keypress").is_some());
        let handler = d.call_handler("keypress.configure").unwrap();
        let result = handler(json!({"enabled":false,"mode":"shortcuts","id":7})).unwrap();
        assert_eq!(result["mode"], "shortcuts");
        let settings = d.call_handler("keypress.settings").unwrap();
        let saved = settings(json!({"theme":"light"})).unwrap();
        assert_eq!(saved["theme"], "light");
        if let Some(kp) = d.keypress.lock().unwrap().clone() {
            kp.configure(false, "all");
        }
        match old {
            Some(v) => std::env::set_var("XDG_CONFIG_HOME", v),
            None => std::env::remove_var("XDG_CONFIG_HOME"),
        }
    }

    #[test]
    fn settings_patch_preserves_placement() {
        let path = temp_dir().join("toren/keypresses.json");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(
            &path,
            r#"{"theme":"dark","mode":"all","px":-320,"py":42,"monitor":"DP-1"}"#,
        )
        .unwrap();
        let manager = KeypressManager::new_with(
            StateTopic::new_state(),
            PathBuf::new(),
            PathBuf::new(),
            path.clone(),
        );
        manager.patch_settings(&json!({"theme":"light"})).unwrap();
        let got: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(got["theme"], "light");
        assert_eq!(got["px"], -320.0);
        assert_eq!(got["monitor"], "DP-1");
        let before = fs::read(&path).unwrap();
        assert!(manager.patch_settings(&json!({"theme":"neon"})).is_err());
        assert_eq!(fs::read(&path).unwrap(), before);
    }

    #[test]
    fn settings_patch_updates_live_mode() {
        let manager = KeypressManager::new_with(
            StateTopic::new_state(),
            PathBuf::new(),
            PathBuf::new(),
            temp_dir().join("keypresses.json"),
        );
        assert_eq!(manager.current_mode(), "all");
        manager
            .patch_settings(&json!({"mode":"shortcuts"}))
            .unwrap();
        assert_eq!(manager.current_mode(), "shortcuts");
    }

    #[test]
    fn placement_patch_preserves_preview_mode() {
        let manager = KeypressManager::new_with(
            StateTopic::new_state(),
            PathBuf::new(),
            PathBuf::new(),
            temp_dir().join("keypresses.json"),
        );
        manager.inner.lock().unwrap().mode = "shortcuts".into();
        let saved = manager
            .patch_settings(&json!({"px":320,"py":240,"monitor":"eDP-1"}))
            .unwrap();
        assert_eq!(saved.mode, "all");
        assert_eq!(manager.current_mode(), "shortcuts");
    }
}
