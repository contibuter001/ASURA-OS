//! `toren power` — CPU governors, energy preference, battery thresholds, and sleep modes.

use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::sync::Mutex;
use std::time::Duration;

use glob::glob;
use serde_json::json;

use crate::helpers::{EXIT_FAIL, EXIT_OK, EXIT_USAGE};
use crate::sys::run_privileged;

pub const POWER_USAGE: &str = r#"Usage: toren power <verb> [arguments...]

Verbs:
  status                print current power supply state, governor, and profile
  profile [name]        get or set profile (balanced, performance, battery)
  threshold [pct|reset] get or set the battery charge limit (kept across reboots)
  sleep [mode]          get or set system suspend sleep mode (s2idle | deep)
  ac                    switch power settings to AC (balanced/performance)
  bat                   switch power settings to Battery (power-saving, D3cold)
"#;

const CHARGE_LIMIT_FILE: &str = "/etc/toren/charge-limit";

static PRIV: Mutex<Option<fn(&[&str]) -> Result<(), String>>> = Mutex::new(None);
static SYSD_SOCK: Mutex<String> = Mutex::new(String::new());

pub fn set_power_privileged(f: Option<fn(&[&str]) -> Result<(), String>>) {
    *PRIV.lock().unwrap_or_else(|e| e.into_inner()) = f;
}

pub fn set_sysd_socket_path(path: &str) {
    *SYSD_SOCK.lock().unwrap_or_else(|e| e.into_inner()) = path.to_string();
}

fn privileged(args: &[&str]) -> Result<(), String> {
    if let Some(f) = *PRIV.lock().unwrap_or_else(|e| e.into_inner()) {
        return f(args);
    }
    run_privileged(args)
}

fn sysd_socket_path() -> String {
    let v = SYSD_SOCK.lock().unwrap_or_else(|e| e.into_inner()).clone();
    if v.is_empty() {
        "/run/toren/sysd.sock".into()
    } else {
        v
    }
}

fn read_trim(path: &str) -> String {
    fs::read_to_string(path)
        .map(|s| s.trim().to_string())
        .unwrap_or_default()
}

pub fn toren_power(args: &[String]) -> i32 {
    if args.is_empty() {
        return run_power_status();
    }
    match args[0].as_str() {
        "status" => run_power_status(),
        "profile" => {
            if args.len() > 1 {
                set_power_profile(&args[1])
            } else {
                get_power_profile()
            }
        }
        "threshold" => {
            if args.len() > 1 && args[1] == "reset" {
                reset_battery_threshold()
            } else if args.len() > 1 {
                set_battery_threshold(&args[1])
            } else {
                get_battery_threshold()
            }
        }
        "sleep" => {
            if args.len() > 1 {
                set_sleep_mode(&args[1])
            } else {
                get_sleep_mode()
            }
        }
        "ac" => set_power_profile("balanced"),
        "bat" | "battery" => set_power_profile("battery"),
        "-h" | "--help" | "help" => {
            print!("{POWER_USAGE}");
            EXIT_OK
        }
        other => {
            eprintln!("toren power: unknown verb {other:?}\n\n{POWER_USAGE}");
            EXIT_USAGE
        }
    }
}

fn run_power_status() -> i32 {
    let mut ac_online = false;
    if let Ok(paths) = glob("/sys/class/power_supply/*/online") {
        for p in paths.flatten() {
            if read_trim(p.to_str().unwrap_or("")) == "1" {
                ac_online = true;
                break;
            }
        }
    }
    let mut state = serde_json::Map::new();
    state.insert("ac_online".into(), json!(ac_online));
    state.insert(
        "governor".into(),
        json!(read_trim("/sys/devices/system/cpu/cpu0/cpufreq/scaling_governor")),
    );
    let epp = read_trim("/sys/devices/system/cpu/cpu0/cpufreq/energy_performance_preference");
    if !epp.is_empty() {
        state.insert("epp".into(), json!(epp));
    }
    let nv = read_trim("/sys/bus/pci/devices/0000:01:00.0/power/runtime_status");
    if !nv.is_empty() {
        state.insert("gpu_runtime_status".into(), json!(nv));
    }
    if Path::new("/sys/power/mem_sleep").exists() {
        state.insert("mem_sleep".into(), json!(read_trim("/sys/power/mem_sleep")));
    }
    println!(
        "{}",
        serde_json::to_string_pretty(&state).unwrap_or_else(|_| "{}".into())
    );
    EXIT_OK
}

fn get_power_profile() -> i32 {
    if Path::new("/sys/firmware/acpi/platform_profile").exists() {
        match read_trim("/sys/firmware/acpi/platform_profile").as_str() {
            "performance" => {
                println!("performance");
                return EXIT_OK;
            }
            "quiet" | "low-power" => {
                println!("battery");
                return EXIT_OK;
            }
            "balanced" => {
                println!("balanced");
                return EXIT_OK;
            }
            _ => {}
        }
    }
    match read_trim("/sys/devices/system/cpu/cpu0/cpufreq/energy_performance_preference").as_str() {
        "performance" => println!("performance"),
        "power" => println!("battery"),
        _ => println!("balanced"),
    }
    EXIT_OK
}

fn set_power_profile(profile: &str) -> i32 {
    let profile = profile.trim().to_ascii_lowercase();
    let (governor, epp, platform) = match profile.as_str() {
        "performance" => ("performance", "performance", "performance"),
        "battery" | "bat" | "powersave" | "power-saver" | "eco" => ("powersave", "power", "quiet"),
        "balanced" | "balance" => ("powersave", "balance_performance", "balanced"),
        _ => {
            eprintln!(
                "toren power profile: unknown profile {profile:?} (choose: balanced, performance, battery)"
            );
            return EXIT_USAGE;
        }
    };
    if apply_via_sysd(governor, epp, &profile) {
        println!("Power profile set to {profile} (via toren-sysd)");
        return EXIT_OK;
    }
    let mut applied = false;
    if let Ok(paths) = glob("/sys/devices/system/cpu/cpu*/cpufreq/scaling_governor") {
        for p in paths.flatten() {
            if fs::write(&p, governor).is_ok() {
                applied = true;
            }
        }
    }
    if let Ok(paths) = glob("/sys/devices/system/cpu/cpu*/cpufreq/energy_performance_preference") {
        for p in paths.flatten() {
            let _ = fs::write(&p, epp);
        }
    }
    if !platform.is_empty() && fs::write("/sys/firmware/acpi/platform_profile", platform).is_ok() {
        applied = true;
    }
    if let Ok(paths) = glob("/sys/bus/pci/devices/*/power/control") {
        for p in paths.flatten() {
            let _ = fs::write(&p, "auto");
        }
    }
    if applied {
        println!("Power profile set to {profile}");
        return EXIT_OK;
    }
    eprintln!(
        "toren power profile: could not apply {profile}: toren-sysd is not running and this needs root"
    );
    EXIT_FAIL
}

fn get_battery_threshold() -> i32 {
    let nodes = [
        "/sys/class/power_supply/BAT0/charge_control_end_threshold",
        "/sys/class/power_supply/BAT1/charge_control_end_threshold",
        "/sys/class/power_supply/BAT0/charge_stop_threshold",
        "/sys/class/power_supply/BAT1/charge_stop_threshold",
        "/sys/devices/platform/lg-laptop/battery_care_limit",
        "/sys/bus/platform/drivers/ideapad_acpi/*/conservation_mode",
    ];
    for n in nodes {
        let matches: Vec<_> = if n.contains('*') {
            glob(n).ok().into_iter().flatten().flatten().collect()
        } else if Path::new(n).exists() {
            vec![Path::new(n).to_path_buf()]
        } else {
            Vec::new()
        };
        for m in matches {
            if let Ok(data) = fs::read_to_string(&m) {
                let val = data.trim();
                if m.to_string_lossy().contains("conservation_mode") {
                    if val == "1" {
                        println!("Battery charge threshold: 60-80% (Lenovo conservation mode enabled)");
                    } else {
                        println!("Battery charge threshold: 100% (Lenovo conservation mode disabled)");
                    }
                    return EXIT_OK;
                }
                println!("Battery charge threshold: {val}%");
                return EXIT_OK;
            }
        }
    }
    println!("Battery charge threshold: not exposed or standard profile active");
    EXIT_OK
}

fn set_battery_threshold(arg: &str) -> i32 {
    let pct: i32 = match arg.trim().trim_end_matches('%').parse() {
        Ok(n) if (20..=100).contains(&n) => n,
        _ => {
            eprintln!("toren power threshold: invalid percentage {arg:?} (must be 20-100)");
            return EXIT_USAGE;
        }
    };
    let mut applied = false;
    let val = pct.to_string();
    let nodes = [
        "/sys/class/power_supply/BAT0/charge_control_end_threshold",
        "/sys/class/power_supply/BAT1/charge_control_end_threshold",
        "/sys/class/power_supply/BAT0/charge_stop_threshold",
        "/sys/class/power_supply/BAT1/charge_stop_threshold",
        "/sys/devices/platform/lg-laptop/battery_care_limit",
    ];
    for n in nodes {
        if Path::new(n).exists() {
            let _ = privileged(&["sh", "-c", &format!("echo {val} > {n}")]);
            applied = true;
        }
    }
    if let Ok(paths) = glob("/sys/bus/platform/drivers/ideapad_acpi/*/conservation_mode") {
        for p in paths.flatten() {
            let mode = if pct > 90 { "0" } else { "1" };
            let n = p.to_string_lossy();
            let _ = privileged(&["sh", "-c", &format!("echo {mode} > {n}")]);
            applied = true;
        }
    }
    let _ = privileged(&[
        "sh",
        "-c",
        &format!("mkdir -p /etc/toren && echo {val} > {CHARGE_LIMIT_FILE}"),
    ]);
    if applied {
        println!("Battery charge limit set to {pct}%");
    } else {
        println!(
            "Battery charge limit requested ({pct}%), no compatible sysfs node found on this machine."
        );
    }
    EXIT_OK
}

fn reset_battery_threshold() -> i32 {
    if let Err(err) = privileged(&["rm", "-f", CHARGE_LIMIT_FILE]) {
        eprintln!("toren power threshold reset: {err}");
        return EXIT_FAIL;
    }
    println!("Battery charge limit: back to the default from the next boot");
    EXIT_OK
}

fn get_sleep_mode() -> i32 {
    match fs::read_to_string("/sys/power/mem_sleep") {
        Ok(data) => {
            println!("Suspend sleep modes: {}", data.trim());
            EXIT_OK
        }
        Err(_) => {
            println!("Sleep modes: not available or ACPI sleep not supported");
            EXIT_OK
        }
    }
}

fn set_sleep_mode(mode: &str) -> i32 {
    let mode = mode.trim().to_ascii_lowercase();
    if mode != "s2idle" && mode != "deep" {
        eprintln!("toren power sleep: invalid mode {mode:?} (must be 's2idle' or 'deep')");
        return EXIT_USAGE;
    }
    let _ = privileged(&["sh", "-c", &format!("echo {mode} > /sys/power/mem_sleep")]);
    println!("Sleep mode set to {mode}");
    EXIT_OK
}

pub fn apply_via_sysd(_gov: &str, _epp: &str, profile: &str) -> bool {
    let path = sysd_socket_path();
    let Ok(mut conn) = UnixStream::connect(&path) else {
        return false;
    };
    let _ = conn.set_read_timeout(Some(Duration::from_secs(2)));
    let _ = conn.set_write_timeout(Some(Duration::from_secs(2)));
    let req = json!({"action": "set_power_profile", "profile": profile});
    let mut line = req.to_string();
    line.push('\n');
    if conn.write_all(line.as_bytes()).is_err() {
        return false;
    }
    let mut reader = BufReader::new(conn);
    let mut resp = String::new();
    if reader.read_line(&mut resp).is_err() {
        return false;
    }
    serde_json::from_str::<serde_json::Value>(&resp)
        .ok()
        .and_then(|v| v.get("status").and_then(|s| s.as_str()).map(|s| s == "ok"))
        .unwrap_or(false)
}
