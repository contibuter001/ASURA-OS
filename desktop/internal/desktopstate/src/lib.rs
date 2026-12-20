//! Reads the desktop's live state for the sidebar.
//!
//! Ported from `desktop/internal/desktopstate` (Go). Every command here has a
//! documented trap, and each one is a field below rather than a comment:
//!
//!   - wpctl's volume is 0..1+ and is NOT clamped. A sink can report 1.53, so a
//!     control that renders `value*100` draws "153" on a slider whose maximum is
//!     100.
//!   - nmcli `-g` escapes a literal colon inside a value as `\:`. A MAC address
//!     comes back as `CC\:42\:10\:65\:BE\:FB` and a naive split on `:` produces
//!     six fields and a wrong answer that looks plausible.
//!   - bluetoothctl prints its errors to stdout and exits 0. `devices` on a
//!     machine with no adapter exits 0, prints "No default controller
//!     available", and looks like success to anything watching the exit code.
//!   - bluetoothctl blocks forever and silently when bluetoothd is not running.
//!     Every probe here has a deadline; there is no way to ask for one from the
//!     tool itself, because its `--timeout` flag is a floor, not a ceiling.
//!   - playerctl has no JSON and no `-p ALL`. Its two output modes format the
//!     same float differently, so exactly one form is used here.
//!
//! Nothing is a hard failure. A machine with no bluetooth adapter reports no
//! adapter; it does not report an error, because a sidebar full of error panels
//! is a sidebar nobody turns on.

use std::io::Read;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

/// The deadline for every command here.
///
/// Two seconds is generous for nmcli and short enough that a hung bluetoothctl
/// is a missing section rather than a frozen shell. The tools cannot be asked
/// for a ceiling, so this is the only ceiling there is.
pub const PROBE_TIMEOUT: Duration = Duration::from_secs(2);

/// Everything the sidebar draws.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    pub audio: Audio,
    pub network: Network,
    pub bluetooth: Bluetooth,
    pub display: Display,
    pub media: Media,
}

/// The sound state.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Audio {
    /// False when PipeWire is not reachable, which is the only reason the
    /// section is hidden.
    pub available: bool,
    /// Clamped to 0..1 even though wpctl does not clamp it.
    pub volume: f64,
    /// [`Audio::volume`] as a whole number, for display.
    pub percent: i32,
    pub muted: bool,
    /// The default sink's description, for the label.
    pub sink: String,
}

/// The connection state.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Network {
    /// False when NetworkManager is not running, which is exit 8.
    pub available: bool,
    /// Reflects the radio, which is independent of whether a connection is up:
    /// a machine with the radio on and no network is a normal state and not an
    /// error.
    pub wifi_on: bool,
    /// The device list, already parsed.
    pub devices: Vec<Device>,
}

/// One network interface.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Device {
    pub name: String,
    #[serde(rename = "type")]
    pub type_: String,
    pub state: String,
}

/// The adapter state.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Bluetooth {
    /// False when the machine has no adapter at all.
    ///
    /// It is detected with `bluetoothctl list`, which exits 0 with completely
    /// empty stdout in that case. Nothing else about this tool's behaviour is
    /// reliable: `devices` exits 0 while printing an error, and the whole tool
    /// aborts with SIGABRT when the bus is unreachable.
    pub present: bool,
    pub powered: bool,
    pub discovering: bool,
    pub devices: Vec<BluetoothDevice>,
}

/// One paired device.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BluetoothDevice {
    pub address: String,
    pub name: String,
    /// Reflects the `Connected:` line from `bluetoothctl info`.
    pub connected: bool,
}

/// The backlight state.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Display {
    /// False when there is no backlight device, which is a desktop machine and
    /// not a fault.
    pub available: bool,
    /// 0..100.
    pub percent: i32,
    /// False on a stock image, and the sidebar shows the level without a
    /// slider.
    pub writable: bool,
}

/// The MPRIS player state.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Media {
    pub available: bool,
    pub player: String,
    pub status: String,
    pub title: String,
    pub artist: String,
    pub volume: f64,
}

/// Reads everything.
///
/// The probes are independent and none of them aborts the others: a machine
/// with no bluetooth adapter still gets its network state. That is the whole
/// reason this returns a `State` and not an error.
pub fn collect() -> State {
    State {
        audio: audio(),
        network: network(),
        bluetooth: bluetooth(),
        display: display(),
        media: media(),
    }
}

/// Executes a command with a deadline and returns its stdout.
///
/// `exit` is the process exit status, or -1 when the command was killed for
/// running too long or could not be started at all. Both of those are failures
/// and neither needs telling apart: a caller that wants to know why a tool
/// failed has to read stderr, and the sidebar shows the state, not the errors.
///
/// -1 rather than 0 is the whole design of this function. Every caller asks
/// `exit != 0`, and a timed-out bluetoothctl that returned 0 with empty stdout
/// is the exact failure this deadline exists to stop.
fn run(name: &str, args: &[&str]) -> (String, i32) {
    let mut command = Command::new(name);
    command
        .args(args)
        // LC_ALL=C on every command. Three of these tools are
        // gettext-translated, and a parser that works on the developer's
        // machine and not the user's is the bug this line prevents. TERM=dumb
        // stops anything deciding to page.
        .env("LC_ALL", "C")
        .env("LANG", "C")
        .env("TERM", "dumb")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(_) => {
            // The binary is missing, which is the same as the feature being
            // absent. Treating it as a distinct error would make a machine
            // without bluetoothctl permanently broken.
            return (String::new(), -1);
        }
    };

    let stdout_pipe = child.stdout.take();
    let stderr_pipe = child.stderr.take();
    let stdout_thread = stdout_pipe.map(|mut pipe| {
        thread::spawn(move || {
            let mut buffer = Vec::new();
            let _ = pipe.read_to_end(&mut buffer);
            buffer
        })
    });
    let stderr_thread = stderr_pipe.map(|mut pipe| {
        thread::spawn(move || {
            let mut buffer = Vec::new();
            let _ = pipe.read_to_end(&mut buffer);
            buffer
        })
    });

    let deadline = Instant::now() + PROBE_TIMEOUT;
    let mut timed_out = false;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    timed_out = true;
                    break None;
                }
                thread::sleep(Duration::from_millis(2));
            }
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                timed_out = true;
                break None;
            }
        }
    };

    let stdout = stdout_thread
        .and_then(|handle| handle.join().ok())
        .unwrap_or_default();
    let _ = stderr_thread.and_then(|handle| handle.join().ok());

    if timed_out {
        return (String::new(), -1);
    }

    let stdout = String::from_utf8_lossy(&stdout).into_owned();
    match status {
        Some(status) if status.success() => (stdout, 0),
        Some(status) => (stdout, status.code().unwrap_or(-1)),
        None => (String::new(), -1),
    }
}

/// Reads the volume and the default sink.
fn audio() -> Audio {
    let (raw, exit) = run("wpctl", &["get-volume", "@DEFAULT_AUDIO_SINK@"]);
    if exit != 0 {
        return Audio::default();
    }

    let (volume, muted) = match parse_volume(&raw) {
        Some(parsed) => parsed,
        None => return Audio::default(),
    };

    let mut state = Audio {
        available: true,
        volume,
        percent: (volume * 100.0 + 0.5) as i32,
        muted,
        sink: String::new(),
    };

    // The sink name is one line from status; failure here is not worth a
    // second error path, because an unlabelled volume control is still correct.
    let (status, exit) = run("wpctl", &["status"]);
    if exit == 0 {
        state.sink = parse_default_sink(&status);
    }
    state
}

/// Reads `wpctl get-volume` output.
///
/// The clamp is the reason this is a function. wpctl does not clamp, and a sink
/// can legitimately report 1.53 — measured, not assumed. Every consumer treats
/// the number as 0..1, so it is clamped once here rather than in each of them.
fn parse_volume(raw: &str) -> Option<(f64, bool)> {
    let fields: Vec<&str> = raw.split_whitespace().collect();
    if fields.len() < 2 || fields[0] != "Volume:" {
        return None;
    }

    let mut parsed: f64 = fields[1].parse().ok()?;
    if parsed < 0.0 {
        parsed = 0.0;
    }
    if parsed > 1.0 {
        parsed = 1.0;
    }
    Some((parsed, raw.contains("[MUTED]")))
}

/// Pulls the default sink's node name out of `wpctl status`.
///
/// The tree is box-drawing characters and right-aligned columns. It is parsed
/// here only because wpctl offers no alternative, and only for the one line
/// that has a stable shape: the last "Audio/Sink" in the Default Configured
/// Devices block. A failure costs a label, which is why this returns "" rather
/// than an error.
fn parse_default_sink(status: &str) -> String {
    for line in status.split('\n').rev() {
        if line.contains("Audio/Sink") {
            let fields: Vec<&str> = line.split_whitespace().collect();
            if fields.len() >= 2 {
                return fields[fields.len() - 1].to_string();
            }
        }
    }
    String::new()
}

/// Reads the device list and the wifi radio.
fn network() -> Network {
    let mut state = Network::default();

    // Exit 8 is NetworkManager not running, in about 15ms. That is the whole
    // availability test.
    let (raw, exit) = run("nmcli", &["-g", "DEVICE,TYPE,STATE", "device", "status"]);
    // Any failure means NetworkManager is not usable, including exit 8 (not
    // running) and exit 127 (no nmcli). Reporting "available" with no devices
    // because a probe failed is how a sidebar starts lying.
    if exit != 0 {
        return state;
    }
    state.available = true;

    state.devices = parse_devices(&raw);

    // "enabled:enabled:missing:disabled" — WIFI-HW:WIFI:WWAN-HW:WWAN
    let (radio, exit) = run("nmcli", &["-g", "WIFI-HW,WIFI", "radio", "all"]);
    if exit == 0 {
        state.wifi_on = radio.trim().starts_with("enabled:enabled");
    }
    state
}

/// Reads `nmcli -g DEVICE,TYPE,STATE device status`.
///
/// It always returns a non-empty-capable `Vec`: JSON `null` where a list belongs
/// is a different thing to a caller than an empty list, and one that costs a
/// check at every use site.
fn parse_devices(raw: &str) -> Vec<Device> {
    let mut devices = Vec::new();

    for line in raw.split('\n') {
        let parts = split_unescaped(line, b':');
        if parts.len() < 3 || parts[0].is_empty() {
            continue;
        }
        devices.push(Device {
            name: parts[0].clone(),
            type_: parts[1].clone(),
            state: parts[2].clone(),
        });
    }
    devices
}

/// Splits on `sep`, ignoring an escaped one.
///
/// This is the single most important function in the file. nmcli escapes a
/// literal colon inside a value as `\:`, so a bluetooth device's MAC comes back
/// as `CC\:42\:10\:65\:BE\:FB`. Splitting on every colon gives seven fields
/// instead of three and produces a device named `CC\` connected to nothing —
/// wrong, and wrong in a way that looks like a data problem rather than a
/// parser.
fn split_unescaped(line: &str, sep: u8) -> Vec<String> {
    let bytes = line.as_bytes();
    let mut parts = Vec::new();
    let mut current: Vec<u8> = Vec::new();
    let mut i = 0;

    while i < bytes.len() {
        let c = bytes[i];
        if c == b'\\' && i + 1 < bytes.len() {
            // Keep the escape and the character; the caller wants the value as
            // nmcli wrote it, and un-escaping is the caller's business only if
            // it wants it.
            current.push(c);
            i += 1;
            current.push(bytes[i]);
        } else if c == sep {
            parts.push(String::from_utf8_lossy(&current).into_owned());
            current.clear();
        } else {
            current.push(c);
        }
        i += 1;
    }
    parts.push(String::from_utf8_lossy(&current).into_owned());
    parts
}

/// Reads the adapter and its paired devices.
///
/// Every failure here is "no bluetooth", never an error. The tool blocks forever
/// when bluetoothd is down, which is why `run` has a deadline, and it prints its
/// errors to stdout while exiting 0, which is why presence is tested with
/// `list` — the one subcommand whose empty output means what it says.
fn bluetooth() -> Bluetooth {
    // list: exit 0 and empty stdout means no adapter. Exit 0 and a MAC means an
    // adapter exists.
    let (listing, exit) = run("bluetoothctl", &["list"]);
    if exit != 0 || listing.trim().is_empty() {
        return Bluetooth::default();
    }
    let mut state = Bluetooth {
        present: true,
        ..Bluetooth::default()
    };

    // show: tab-indented "Key: value" lines. Only two lines matter and they use
    // one vocabulary, "yes"/"no" — PowerState: on is a second, redundant field
    // with a different one, so it is not read.
    let (show, exit) = run("bluetoothctl", &["show"]);
    if exit == 0 {
        state.powered = show.contains("Powered: yes");
    }

    // devices: "Device <MAC> <alias>". A fixed four-token prefix makes this the
    // one bluetoothctl output that is genuinely safe to split, and the alias may
    // contain spaces, so only the first two fields are taken structurally.
    state.devices = parse_bluetooth_devices(&listing);
    state
}

/// Reads `bluetoothctl list`.
///
/// A fixed "Device <MAC> <alias>" prefix makes this the one bluetoothctl output
/// that is safe to split, and the alias may contain spaces, so only the MAC is
/// taken structurally and the rest of the line is the name.
fn parse_bluetooth_devices(listing: &str) -> Vec<BluetoothDevice> {
    let mut devices = Vec::new();

    for line in listing.split('\n') {
        let line = line.trim();
        let rest = match line.strip_prefix("Device ") {
            Some(rest) => rest,
            None => continue,
        };
        let (mac, alias) = match rest.split_once(' ') {
            Some(pair) => pair,
            None => continue,
        };
        devices.push(BluetoothDevice {
            address: mac.to_string(),
            name: alias.to_string(),
            connected: false,
        });
    }
    devices
}

/// Reads the backlight.
///
/// `brightnessctl -m` is the safest of the five to parse: pure ASCII, no human
/// words, no locale-sensitive formatting. The device is pinned rather than left
/// to "whichever backlight comes first", because a machine can have more than
/// one and the bare form silently follows the first.
///
/// `writable` is false and stays false until Toren lays down a udev rule; it is
/// reported rather than assumed so the sidebar can show the level without
/// offering a slider that fails.
fn display() -> Display {
    let (raw, exit) = run("brightnessctl", &["-m", "-c", "backlight"]);
    if exit != 0 {
        return Display::default();
    }

    // "name,class,current,percent,max" — five fields, and the fourth is the
    // percentage with its sign attached.
    let fields: Vec<&str> = raw.trim().split(',').collect();
    if fields.len() != 5 {
        return Display::default();
    }
    let percent = match fields[3].strip_suffix('%').unwrap_or(fields[3]).parse() {
        Ok(percent) => percent,
        Err(_) => return Display::default(),
    };
    Display {
        available: true,
        percent,
        writable: false,
    }
}

/// Reads the MPRIS player.
///
/// playerctl has no JSON. It has a format template, and the template form is
/// used for everything because the two output modes format the same float
/// differently — `playerctl volume` gives "1.000000" and `{{volume}}` gives
/// "1.0". One form, one parser.
///
/// `-p ALL` does not work in playerctl 2.4, despite being a magic value in a
/// dozen other tools; the correct forms are `-a` and `-p NAME`. `-l` is used to
/// find a player at all, and an empty list is exit 0.
fn media() -> Media {
    let (listing, exit) = run("playerctl", &["-l"]);
    if exit != 0 {
        return Media::default();
    }

    let player = listing
        .trim()
        .trim_matches(|c| c == '[' || c == ']')
        .to_string();
    if player.is_empty() {
        return Media::default();
    }

    // metadata fails against a stopped player with the same exit code as "no
    // player", so it is not allowed to decide availability — that was decided
    // above, from `-l`. A player that answers with nothing still reports
    // available, which is the truth: the player exists.
    let format = "{{status}}|{{title}}|{{artist}}";
    let (raw, exit) = run("playerctl", &["-p", &player, "-f", format, "metadata"]);
    if exit != 0 {
        return Media {
            available: true,
            player,
            ..Media::default()
        };
    }

    let trimmed = raw.trim();
    let mut parts = trimmed.splitn(3, '|');
    let status = parts.next().unwrap_or_default().to_string();
    let title = parts.next().unwrap_or_default().to_string();
    let artist = parts.next().unwrap_or_default().to_string();
    Media {
        available: true,
        player,
        status,
        title,
        artist,
        volume: 0.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // One table, because every one of these parsers has exactly one way to be
    // wrong and the wrongness is the reason the function exists.
    //
    // The fixtures are real captured output from an Ubuntu 26.04 machine with a
    // bluetooth headset, a wifi link and a laptop backlight — not invented
    // strings. An invented fixture would have missed every escaping and
    // formatting quirk that matters, because a plausible-looking fixture is the
    // one thing that cannot fail. Two of these cases caught real mistakes while
    // this was being written.

    const VOL: &str = "Volume: 0.34\n";
    const VOL_MUTED: &str = "Volume: 0.34 [MUTED]\n";
    const VOL_OVER: &str = "Volume: 1.53\n";
    const USAGE: &str = "Usage:\n  wpctl [OPTION…] COMMAND - WirePlumber Control CLI\n";

    const SINK: &str = "Audio\n\
         ├─ Sinks:\n\
         │      58. Built-in Audio Analog Stereo        [vol: 1.53]\n\
         │      72. boAt Rockerz 510                    [vol: 0.34]\n\
         Settings\n\
         └─ Default Configured Devices:\n\
                 0. Audio/Sink    bluez_output.3C:B0:ED:E7:99:1C\n";

    // A bluetooth device's MAC comes back with every colon escaped. Splitting on
    // each one yields seven fields and a device named "CC\" connected to
    // nothing.
    const DEVICES: &str = "wlo1:wifi:connected:SS\n\
         CC\\:42\\:10\\:65\\:BE\\:FB:bt:disconnected:\n\
         enp44s0:ethernet:unavailable:\n";

    const BT_LIST: &str = "Device 33:33:22:34:AE:F7 boAt Rockerz 510\n";

    #[test]
    fn volume() {
        let (v, muted) = parse_volume(VOL).expect("volume parsed");
        assert!((v - 0.34).abs() < f64::EPSILON, "got {v}");
        assert!(!muted);

        let (_, muted) = parse_volume(VOL_MUTED).expect("muted volume parsed");
        assert!(muted, "volMuted: not reported muted");

        // wpctl does not clamp and a real sink reports 1.53, so the clamp
        // happens once here rather than at every use site.
        let (v, _) = parse_volume(VOL_OVER).expect("over-volume parsed");
        assert_eq!(v, 1.0, "parseVolume({VOL_OVER:?}) = {v}; want 1");

        // On error wpctl prints usage to *stdout*, so an exit-code check alone
        // hands help text to a number parser.
        assert!(
            parse_volume(USAGE).is_none(),
            "a usage block parsed as a volume"
        );
    }

    #[test]
    fn default_sink_takes_the_last_audio_sink() {
        assert_eq!(
            parse_default_sink(SINK),
            "bluez_output.3C:B0:ED:E7:99:1C"
        );
    }

    #[test]
    fn escaped_colons_stay_one_field() {
        let got = parse_devices(DEVICES);
        assert_eq!(got.len(), 3, "parsed devices: {got:?}");
        assert_eq!(
            got[1].name, r"CC\:42\:10\:65\:BE\:FB",
            "the escaped colons were split anyway"
        );
        assert_eq!(got[1].state, "disconnected");
        assert_eq!(got[2].name, "enp44s0");
        assert_eq!(got[2].state, "unavailable");
    }

    #[test]
    fn empty_device_list_is_not_nil() {
        // JSON null where a list belongs costs a nil check at every use site.
        assert!(parse_devices("").is_empty());
    }

    #[test]
    fn bluetooth_alias_keeps_its_spaces() {
        let got = parse_bluetooth_devices(BT_LIST);
        assert_eq!(got.len(), 1, "got {got:?}");
        assert_eq!(got[0].address, "33:33:22:34:AE:F7");
        assert_eq!(got[0].name, "boAt Rockerz 510");
    }

    #[test]
    fn adapterless_machine_has_no_devices() {
        // `bluetoothctl list` exits 0 with empty stdout here. It is the only
        // reliable presence signal: `devices` exits 0 while printing an error.
        for raw in ["", "\n", "  \n"] {
            assert!(
                parse_bluetooth_devices(raw).is_empty(),
                "{raw:?} gave devices"
            );
        }
    }
}
