use serde::de::{IgnoredAny, MapAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize};
use std::env;
use std::ffi::CString;
use std::fs;
use std::io::{self, BufRead, BufReader, Write};
use std::os::raw::{c_char, c_int};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

const SOCKET_PATH: &str = "/run/toren/sysd.sock";
const VERSION: &str = "0.1-beta";

#[derive(Debug, Default, Serialize)]
struct Request {
    action: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    profile: String,
}

// Match encoding/json's field-name handling: tagged names are case-insensitive,
// null leaves a string field unchanged, and unknown fields are ignored.
impl<'de> Deserialize<'de> for Request {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        struct RequestVisitor;

        impl<'de> Visitor<'de> for RequestVisitor {
            type Value = Request;

            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("a request object")
            }

            fn visit_map<M>(self, mut map: M) -> Result<Self::Value, M::Error>
            where
                M: MapAccess<'de>,
            {
                let mut request = Request::default();
                while let Some(key) = map.next_key::<String>()? {
                    if key.eq_ignore_ascii_case("action") {
                        if let Some(value) = map.next_value::<Option<String>>()? {
                            request.action = value;
                        }
                    } else if key.eq_ignore_ascii_case("profile") {
                        if let Some(value) = map.next_value::<Option<String>>()? {
                            request.profile = value;
                        }
                    } else {
                        let _: IgnoredAny = map.next_value()?;
                    }
                }
                Ok(request)
            }
        }

        deserializer.deserialize_map(RequestVisitor)
    }
}

#[derive(Debug, Default, Serialize)]
struct HardwareInfo {
    cpu: String,
    // Go encodes a nil []string as JSON null, so keep the distinction between
    // no GPUs and a populated (possibly empty) slice.
    gpus: Option<Vec<String>>,
    #[serde(skip_serializing_if = "String::is_empty")]
    battery: String,
}

#[derive(Debug, Serialize)]
struct Response {
    status: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    message: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    data: Option<HardwareInfo>,
}

impl Response {
    fn message(status: &str, message: impl Into<String>) -> Self {
        Self {
            status: status.to_owned(),
            message: Some(message.into()),
            data: None,
        }
    }

    fn hardware(info: HardwareInfo) -> Self {
        Self {
            status: "ok".to_owned(),
            message: None,
            data: Some(info),
        }
    }
}

#[derive(Clone, Debug)]
struct SystemPaths {
    cpuinfo: PathBuf,
    pci_dir: PathBuf,
    battery_capacity: PathBuf,
    cpu_sys_dir: PathBuf,
    platform_profile_choices: PathBuf,
    platform_profile: PathBuf,
    asus_thermal_policy: PathBuf,
}

impl SystemPaths {
    fn host() -> Self {
        Self {
            cpuinfo: PathBuf::from("/proc/cpuinfo"),
            pci_dir: PathBuf::from("/sys/bus/pci/devices"),
            battery_capacity: PathBuf::from("/sys/class/power_supply/BAT0/capacity"),
            cpu_sys_dir: PathBuf::from("/sys/devices/system/cpu"),
            platform_profile_choices: PathBuf::from(
                "/sys/firmware/acpi/platform_profile_choices",
            ),
            platform_profile: PathBuf::from("/sys/firmware/acpi/platform_profile"),
            asus_thermal_policy: PathBuf::from(
                "/sys/devices/platform/asus-nb-wmi/throttle_thermal_policy",
            ),
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
enum CliCommand {
    Run,
    Scan,
    PowerMissing,
    Power(String),
    Help,
    Version,
    Invalid,
}

fn parse_cli(args: &[String]) -> CliCommand {
    match args.first().map(String::as_str) {
        Some("run" | "serve") => CliCommand::Run,
        Some("scan") => CliCommand::Scan,
        Some("power") => match args.get(1) {
            Some(profile) => CliCommand::Power(profile.clone()),
            None => CliCommand::PowerMissing,
        },
        Some("-h" | "--help" | "help") => CliCommand::Help,
        Some("version" | "-v" | "--version") => CliCommand::Version,
        Some(_) => CliCommand::Invalid,
        None => CliCommand::Invalid,
    }
}

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    match parse_cli(&args) {
        CliCommand::Run => match run_daemon() {
            Ok(()) => {}
            Err(DaemonError::Create(err)) => {
                eprintln!("toren-sysd: failed to create /run/toren: {err}");
                std::process::exit(1);
            }
            Err(DaemonError::Listen(err)) => {
                eprintln!("toren-sysd: failed to listen on {SOCKET_PATH}: {err}");
                std::process::exit(1);
            }
        },
        CliCommand::Scan => {
            let info = scan_hardware(&SystemPaths::host());
            println!("{}", serde_json::to_string_pretty(&info).expect("hardware JSON"));
        }
        CliCommand::PowerMissing => {
            eprintln!("usage: toren-sysd power <performance|balanced|power>");
            std::process::exit(2);
        }
        CliCommand::Power(profile) => {
            if let Err(err) = apply_power_profile(&profile) {
                eprintln!("error applying power profile: {err}");
                std::process::exit(1);
            }
            println!("power profile set to {profile}");
        }
        CliCommand::Help => print_usage(),
        CliCommand::Version => println!("toren-sysd {VERSION}"),
        CliCommand::Invalid => {
            print_usage();
            std::process::exit(2);
        }
    }
}

fn print_usage() {
    eprintln!(
        "toren-sysd — Toren Linux Privileged System Daemon\n\nUsage:\n  toren-sysd run           run the daemon listening on {SOCKET_PATH}\n  toren-sysd scan          scan and display PCI hardware info\n  toren-sysd power <mode>  set CPU governor and power state (performance, balanced, power)\n  toren-sysd version       show daemon version"
    );
}

fn scan_hardware(paths: &SystemPaths) -> HardwareInfo {
    let mut info = HardwareInfo::default();

    if let Ok(data) = read_text_lossy(&paths.cpuinfo) {
        for line in data.lines() {
            if let Some(rest) = line.strip_prefix("model name") {
                if let Some((_, value)) = rest.split_once(':') {
                    info.cpu = value.trim().to_owned();
                    break;
                }
            }
        }
    }

    if let Ok(entries) = fs::read_dir(&paths.pci_dir) {
        let mut entries: Vec<_> = entries.filter_map(Result::ok).collect();
        entries.sort_by_key(|entry| entry.file_name());
        for entry in entries {
            let device = entry.path();
            let class = match read_text_lossy(&device.join("class")) {
                Ok(value) => value.trim().to_owned(),
                Err(_) => continue,
            };
            if class.starts_with("0x0300") || class.starts_with("0x0302") {
                let name = entry.file_name().to_string_lossy().into_owned();
                let vendor = read_text_lossy(&device.join("vendor"))
                    .unwrap_or_default()
                    .trim()
                    .to_owned();
                let gpu = match vendor.as_str() {
                    "0x8086" => format!("Intel Integrated Graphics ({name})"),
                    "0x10de" => format!("NVIDIA Discrete Graphics ({name})"),
                    "0x1002" => format!("AMD Radeon Graphics ({name})"),
                    _ => name,
                };
                info.gpus.get_or_insert_with(Vec::new).push(gpu);
            }
        }
    }

    if let Ok(capacity) = read_text_lossy(&paths.battery_capacity) {
        info.battery = format!("{}%", capacity.trim());
    }

    info
}

fn read_text_lossy(path: &Path) -> io::Result<String> {
    fs::read(path).map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
}

fn select_platform_profile(choices_path: &Path, preferred: &[&str]) -> String {
    if let Ok(contents) = fs::read_to_string(choices_path) {
        let available: Vec<&str> = contents.split_whitespace().collect();
        for candidate in preferred {
            if available.contains(candidate) {
                return (*candidate).to_owned();
            }
        }
    }
    preferred.first().copied().unwrap_or_default().to_owned()
}

fn cpu_frequency_files(cpu_sys_dir: &Path, filename: &str) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(cpu_sys_dir) else {
        return Vec::new();
    };
    let mut entries: Vec<_> = entries.filter_map(Result::ok).collect();
    entries.sort_by_key(|entry| entry.file_name());
    entries
        .into_iter()
        .filter_map(|entry| {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            let suffix = name.strip_prefix("cpu")?;
            if suffix.is_empty() || !suffix.chars().all(|c| c.is_ascii_digit()) {
                return None;
            }
            let path = entry.path().join("cpufreq").join(filename);
            path.is_file().then_some(path)
        })
        .collect()
}

fn apply_power_profile(profile: &str) -> Result<(), String> {
    apply_power_profile_at(profile, &SystemPaths::host(), |mode| {
        let _ = Command::new("tlp")
            .arg(mode)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    })
}

fn apply_power_profile_at<F>(profile: &str, paths: &SystemPaths, mut run_tlp: F) -> Result<(), String>
where
    F: FnMut(&str),
{
    let (canonical, governor, epp, asus_policy, platform_candidates):
        (&str, &str, &str, &str, &[&str]) = match profile.trim().to_ascii_lowercase().as_str() {
        "performance" => ("performance", "performance", "performance", "1", &["performance"]),
        "power" | "powersave" | "power-saver" | "battery" | "bat" => {
            ("power", "powersave", "power", "2", &["quiet", "low-power", "power-saver"])
        }
        "balanced" | "balance" | "auto" | "ac" => {
            ("balanced", "powersave", "balance_performance", "0", &["balanced", "balanced-performance"])
        }
        _ => return Err(format!("unknown profile: {profile}")),
    };

    match canonical {
        "performance" | "balanced" => run_tlp("ac"),
        "power" => run_tlp("bat"),
        _ => unreachable!(),
    }

    for path in cpu_frequency_files(&paths.cpu_sys_dir, "scaling_governor") {
        let _ = fs::write(path, governor);
    }
    for path in cpu_frequency_files(&paths.cpu_sys_dir, "energy_performance_preference") {
        let _ = fs::write(path, epp);
    }
    let _ = fs::write(&paths.asus_thermal_policy, asus_policy);
    let platform = select_platform_profile(&paths.platform_profile_choices, platform_candidates);
    if !platform.is_empty() {
        let _ = fs::write(&paths.platform_profile, platform);
    }
    Ok(())
}

fn run_xbps_update() -> Result<(), String> {
    let executable = find_executable("xbps-install")
        .ok_or_else(|| "xbps-install not available on host".to_owned())?;
    let status = Command::new(executable)
        .args(["-Syu"])
        .status()
        .map_err(|err| err.to_string())?;
    if status.success() {
        Ok(())
    } else {
        Err(status
            .code()
            .map(|code| format!("exit status {code}"))
            .unwrap_or_else(|| format!("process terminated: {status}")))
    }
}

fn find_executable(name: &str) -> Option<PathBuf> {
    let path = env::var_os("PATH")?;
    for directory in env::split_paths(&path) {
        let candidate = directory.join(name);
        if candidate.is_file()
            && fs::metadata(&candidate)
                .map(|metadata| metadata.permissions().mode() & 0o111 != 0)
                .unwrap_or(false)
        {
            return Some(candidate);
        }
    }
    None
}

fn dispatch(request: Request, paths: &SystemPaths) -> Response {
    match request.action.as_str() {
        "ping" => Response::message("ok", "pong"),
        "hardware_scan" => Response::hardware(scan_hardware(paths)),
        "set_power_profile" => match apply_power_profile(&request.profile) {
            Ok(()) => Response::message("ok", format!("applied {}", request.profile)),
            Err(err) => Response::message("error", err),
        },
        "pkg_update" => match run_xbps_update() {
            Ok(()) => Response::message("ok", "system updated"),
            Err(err) => Response::message("error", err),
        },
        _ => Response::message("error", format!("unknown action: {}", request.action)),
    }
}

fn parse_request(line: &[u8]) -> Result<Request, serde_json::Error> {
    let normalized = String::from_utf8_lossy(line);
    let mut deserializer = serde_json::Deserializer::from_str(&normalized);
    let request = Option::<Request>::deserialize(&mut deserializer)?.unwrap_or_default();
    deserializer.end()?;
    Ok(request)
}

fn send_response(stream: &mut UnixStream, response: &Response) {
    if let Ok(mut bytes) = serde_json::to_vec(response) {
        bytes.push(b'\n');
        let _ = stream.write_all(&bytes);
    }
}

fn handle_connection(mut stream: UnixStream, paths: Arc<SystemPaths>) {
    let mut reader = BufReader::new(&mut stream);
    let mut line = Vec::new();
    loop {
        line.clear();
        match reader.read_until(b'\n', &mut line) {
            Ok(0) => return,
            Ok(_) if line.last() != Some(&b'\n') => return,
            Ok(_) => {
                let response = match parse_request(&line) {
                    Ok(request) => dispatch(request, &paths),
                    Err(_) => Response::message("error", "malformed JSON request"),
                };
                send_response(reader.get_mut(), &response);
            }
            Err(err) => {
                if !is_benign_disconnect(&err) {
                    eprintln!("toren-sysd: read error: {err}");
                }
                return;
            }
        }
    }
}

fn is_benign_disconnect(err: &io::Error) -> bool {
    matches!(
        err.kind(),
        io::ErrorKind::UnexpectedEof
            | io::ErrorKind::ConnectionReset
            | io::ErrorKind::BrokenPipe
            | io::ErrorKind::ConnectionAborted
            | io::ErrorKind::NotConnected
    ) || err.to_string().contains("closed")
}

#[derive(Debug)]
enum DaemonError {
    Create(io::Error),
    Listen(io::Error),
}

static SHUTDOWN_REQUESTED: AtomicBool = AtomicBool::new(false);

extern "C" fn signal_handler(_: c_int) {
    SHUTDOWN_REQUESTED.store(true, Ordering::Relaxed);
}

unsafe extern "C" {
    fn signal(signal: c_int, handler: Option<extern "C" fn(c_int)>) -> Option<extern "C" fn(c_int)>;
    fn chown(path: *const c_char, owner: u32, group: u32) -> c_int;
}

fn install_signal_handlers() {
    // These are the POSIX/Linux signal numbers for SIGINT and SIGTERM.
    unsafe {
        let _ = signal(2, Some(signal_handler));
        let _ = signal(15, Some(signal_handler));
    }
}

fn set_wheel_group(path: &Path) {
    let Ok(data) = fs::read_to_string("/etc/group") else {
        return;
    };
    for line in data.lines() {
        let mut parts = line.split(':');
        if parts.next() != Some("wheel") {
            continue;
        }
        let _password = parts.next();
        let Some(gid) = parts.next().and_then(|value| value.parse::<u32>().ok()) else {
            continue;
        };
        let Ok(path) = CString::new(path.as_os_str().as_encoded_bytes()) else {
            return;
        };
        unsafe {
            let _ = chown(path.as_ptr(), 0, gid);
        }
        return;
    }
}

fn run_daemon() -> Result<(), DaemonError> {
    let socket = Path::new(SOCKET_PATH);
    let parent = socket.parent().unwrap_or_else(|| Path::new("/run/toren"));
    fs::create_dir_all(parent).map_err(DaemonError::Create)?;
    SHUTDOWN_REQUESTED.store(false, Ordering::Relaxed);
    install_signal_handlers();
    run_server_at(
        socket,
        Arc::new(SystemPaths::host()),
        true,
        &SHUTDOWN_REQUESTED,
    )
}

fn run_server_at(
    path: &Path,
    paths: Arc<SystemPaths>,
    configure_permissions: bool,
    shutdown_requested: &AtomicBool,
) -> Result<(), DaemonError> {
    let _ = fs::remove_file(path);
    let listener = UnixListener::bind(path).map_err(DaemonError::Listen)?;
    if configure_permissions {
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o660));
        set_wheel_group(path);
    }
    listener
        .set_nonblocking(true)
        .map_err(DaemonError::Listen)?;

    println!("toren-sysd: listening on {}", path.display());
    while !shutdown_requested.load(Ordering::Relaxed) {
        match listener.accept() {
            Ok((stream, _)) => {
                let connection_paths = Arc::clone(&paths);
                thread::spawn(move || handle_connection(stream, connection_paths));
            }
            Err(err) if err.kind() == io::ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(25));
            }
            Err(_) => break,
        }
    }
    drop(listener);
    let _ = fs::remove_file(path);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::io::Write;
    use std::os::unix::net::UnixStream;
    use std::sync::atomic::AtomicBool;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_dir(label: &str) -> PathBuf {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = env::temp_dir().join(format!("toren-sysd-{label}-{}-{nonce}", std::process::id()));
        fs::create_dir_all(&path).unwrap();
        path
    }

    fn mock_paths(root: &Path) -> SystemPaths {
        SystemPaths {
            cpuinfo: root.join("proc/cpuinfo"),
            pci_dir: root.join("sys/bus/pci/devices"),
            battery_capacity: root.join("sys/class/power_supply/BAT0/capacity"),
            cpu_sys_dir: root.join("sys/devices/system/cpu"),
            platform_profile_choices: root.join("sys/firmware/acpi/platform_profile_choices"),
            platform_profile: root.join("sys/firmware/acpi/platform_profile"),
            asus_thermal_policy: root.join("sys/devices/platform/asus-nb-wmi/throttle_thermal_policy"),
        }
    }

    #[test]
    fn test_dispatch_security_and_basics() {
        let paths = SystemPaths::host();
        let ping = dispatch(Request { action: "ping".into(), profile: String::new() }, &paths);
        assert_eq!(ping.status, "ok");
        assert_eq!(ping.message.as_deref(), Some("pong"));

        // Package installation is deliberately not a supported daemon action.
        assert_eq!(dispatch(Request { action: "pkg_install".into(), profile: String::new() }, &paths).status, "error");
        assert_eq!(dispatch(Request { action: "set_power_profile".into(), profile: "invalid-mode".into() }, &paths).status, "error");
        assert_eq!(dispatch(Request { action: "unknown_action".into(), profile: String::new() }, &paths).status, "error");
    }

    #[test]
    fn test_select_platform_profile() {
        let dir = temp_dir("choices");
        let choices = dir.join("platform_profile_choices");
        fs::write(&choices, "quiet balanced performance\n").unwrap();
        assert_eq!(select_platform_profile(&choices, &["quiet", "low-power"]), "quiet");
        fs::write(&choices, "low-power balanced performance\n").unwrap();
        assert_eq!(select_platform_profile(&choices, &["quiet", "low-power"]), "low-power");
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn cli_aliases_and_exit_categories_parse_as_expected() {
        let args = |values: &[&str]| values.iter().map(|v| (*v).to_owned()).collect::<Vec<_>>();
        for run in ["run", "serve"] {
            assert_eq!(parse_cli(&args(&[run])), CliCommand::Run);
        }
        assert_eq!(parse_cli(&args(&["scan"])), CliCommand::Scan);
        assert_eq!(parse_cli(&args(&["power"])), CliCommand::PowerMissing);
        assert_eq!(parse_cli(&args(&["power", "balanced", "ignored"])), CliCommand::Power("balanced".into()));
        for help in ["-h", "--help", "help"] {
            assert_eq!(parse_cli(&args(&[help])), CliCommand::Help);
        }
        for version in ["version", "-v", "--version"] {
            assert_eq!(parse_cli(&args(&[version])), CliCommand::Version);
        }
        assert_eq!(parse_cli(&args(&[])), CliCommand::Invalid);
        assert_eq!(parse_cli(&args(&["unknown"])), CliCommand::Invalid);
    }

    #[test]
    fn request_and_response_json_round_trip_preserves_wire_fields() {
        let request = Request { action: "set_power_profile".into(), profile: "balanced".into() };
        let request_json = serde_json::to_vec(&request).unwrap();
        assert_eq!(parse_request(&request_json).unwrap().action, request.action);
        assert_eq!(parse_request(&request_json).unwrap().profile, request.profile);
        assert_eq!(parse_request(b"{\"action\":\"pi\xffng\"}\n").unwrap().action, "pi\u{fffd}ng");

        let response = Response::hardware(HardwareInfo {
            cpu: "Example CPU".into(),
            gpus: Some(vec!["Intel Integrated Graphics (0000:00:02.0)".into()]),
            battery: "77%".into(),
        });
        let encoded = serde_json::to_string(&response).unwrap();
        let decoded: serde_json::Value = serde_json::from_str(&encoded).unwrap();
        assert_eq!(decoded["status"], "ok");
        assert_eq!(decoded["data"]["cpu"], "Example CPU");
        assert_eq!(decoded["data"]["gpus"][0], "Intel Integrated Graphics (0000:00:02.0)");
        assert_eq!(decoded["data"]["battery"], "77%");

        assert_eq!(serde_json::to_string(&Request::default()).unwrap(), r#"{"action":""}"#);
        assert_eq!(serde_json::to_string(&HardwareInfo::default()).unwrap(), r#"{"cpu":"","gpus":null}"#);
    }

    #[test]
    fn hardware_scan_reads_only_the_supplied_mock_paths() {
        let root = temp_dir("hardware");
        let paths = mock_paths(&root);
        fs::create_dir_all(paths.cpuinfo.parent().unwrap()).unwrap();
        fs::write(&paths.cpuinfo, "vendor_id : GenuineIntel\nmodel name : Test CPU\n").unwrap();
        fs::create_dir_all(paths.pci_dir.join("0000:00:02.0")).unwrap();
        fs::write(paths.pci_dir.join("0000:00:02.0/class"), "0x030000\n").unwrap();
        fs::write(paths.pci_dir.join("0000:00:02.0/vendor"), "0x8086\n").unwrap();
        fs::create_dir_all(paths.battery_capacity.parent().unwrap()).unwrap();
        fs::write(&paths.battery_capacity, "77\n").unwrap();
        let info = scan_hardware(&paths);
        assert_eq!(info.cpu, "Test CPU");
        assert_eq!(info.gpus.unwrap(), ["Intel Integrated Graphics (0000:00:02.0)"]);
        assert_eq!(info.battery, "77%");
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn socket_protocol_handles_ping_and_malformed_json_and_cleans_up() {
        let root = temp_dir("socket");
        let socket = root.join("sysd.sock");
        let shutdown = Arc::new(AtomicBool::new(false));
        let server_shutdown = Arc::clone(&shutdown);
        let paths = Arc::new(mock_paths(&root));
        let server_socket = socket.clone();
        let server = thread::spawn(move || {
            let _ = run_server_at(&server_socket, paths, false, &server_shutdown);
            server_shutdown.store(true, Ordering::Relaxed);
        });
        for _ in 0..100 {
            if socket.exists() {
                break;
            }
            thread::sleep(Duration::from_millis(5));
        }

        let mut client = UnixStream::connect(&socket).unwrap();
        client.write_all(b"{\"action\":\"ping\"}\nnot-json\n").unwrap();
        let mut reader = BufReader::new(client);
        let mut first = String::new();
        let mut second = String::new();
        reader.read_line(&mut first).unwrap();
        reader.read_line(&mut second).unwrap();
        assert_eq!(serde_json::from_str::<serde_json::Value>(&first).unwrap()["message"], "pong");
        assert_eq!(serde_json::from_str::<serde_json::Value>(&second).unwrap()["message"], "malformed JSON request");
        drop(reader);
        shutdown.store(true, Ordering::Relaxed);
        // The server loop observes the same shutdown flag used by signal handling.
        shutdown.store(true, Ordering::Relaxed);
        server.join().unwrap();
        assert!(!socket.exists());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn power_profile_validation_and_application_use_mock_files() {
        let root = temp_dir("power");
        let paths = mock_paths(&root);
        let governor = paths.cpu_sys_dir.join("cpu0/cpufreq/scaling_governor");
        let epp = paths.cpu_sys_dir.join("cpu0/cpufreq/energy_performance_preference");
        fs::create_dir_all(governor.parent().unwrap()).unwrap();
        fs::write(&governor, "powersave").unwrap();
        fs::write(&epp, "balance_performance").unwrap();
        fs::create_dir_all(paths.asus_thermal_policy.parent().unwrap()).unwrap();
        fs::write(&paths.asus_thermal_policy, "0").unwrap();
        fs::create_dir_all(paths.platform_profile.parent().unwrap()).unwrap();
        fs::write(&paths.platform_profile_choices, "quiet balanced performance\n").unwrap();
        fs::write(&paths.platform_profile, "balanced").unwrap();

        assert_eq!(apply_power_profile_at("invalid", &paths, |_| panic!("must not run TLP")), Err("unknown profile: invalid".into()));
        let mut tlp_calls = Vec::new();
        apply_power_profile_at("performance", &paths, |mode| tlp_calls.push(mode.to_owned())).unwrap();
        assert_eq!(tlp_calls, ["ac"]);
        assert_eq!(fs::read_to_string(governor).unwrap(), "performance");
        assert_eq!(fs::read_to_string(epp).unwrap(), "performance");
        assert_eq!(fs::read_to_string(paths.asus_thermal_policy).unwrap(), "1");
        assert_eq!(fs::read_to_string(paths.platform_profile).unwrap(), "performance");
        let _ = fs::remove_dir_all(root);
    }
}
