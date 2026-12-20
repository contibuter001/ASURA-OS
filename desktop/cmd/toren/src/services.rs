//! `toren enable` / `toren disable` — optional system services.

use std::env;
use std::path::Path;
use std::sync::Mutex;

use crate::helpers::{EXIT_FAIL, EXIT_OK, EXIT_USAGE};
use crate::sys::{run_privileged, sv_installed};

pub const ENABLE_USAGE: &str = r#"Usage: toren enable NAME | toren disable NAME | toren enable --list

Switches an optional system service on or off. Enabling installs its package
if it is missing, starts it (and at every boot), and adds you to its group;
disabling stops it and keeps the package.

"#;

#[derive(Clone)]
struct OptionalService {
    about: &'static str,
    package: &'static str,
    services: &'static [&'static str],
    group: &'static str,
}

fn switchable_services() -> Vec<(&'static str, OptionalService)> {
    vec![
        (
            "docker",
            OptionalService {
                about: "Docker containers",
                package: "docker",
                services: &["docker"],
                group: "docker",
            },
        ),
        (
            "bluetooth",
            OptionalService {
                about: "Bluetooth devices",
                package: "bluez",
                services: &["bluetoothd"],
                group: "bluetooth",
            },
        ),
        (
            "printing",
            OptionalService {
                about: "printers (CUPS)",
                package: "cups",
                services: &["cupsd"],
                group: "lpadmin",
            },
        ),
        (
            "ssh",
            OptionalService {
                about: "logging in to this machine over SSH",
                package: "openssh",
                services: &["sshd"],
                group: "",
            },
        ),
        (
            "libvirt",
            OptionalService {
                about: "virtual machines (libvirt)",
                package: "libvirt",
                services: &["libvirtd", "virtlockd", "virtlogd"],
                group: "libvirt",
            },
        ),
        (
            "tailscale",
            OptionalService {
                about: "a Tailscale VPN",
                package: "tailscale",
                services: &["tailscaled"],
                group: "",
            },
        ),
        (
            "fingerprint",
            OptionalService {
                about: "fingerprint authentication (fprintd)",
                package: "fprintd",
                services: &["fprintd"],
                group: "",
            },
        ),
    ]
}

static SV_DEF: Mutex<String> = Mutex::new(String::new());
static SV_EN: Mutex<String> = Mutex::new(String::new());
static PRIV: Mutex<Option<fn(&[&str]) -> Result<(), String>>> = Mutex::new(None);
static INSTALLED: Mutex<Option<fn(&str) -> bool>> = Mutex::new(None);

pub fn set_service_paths(definitions: &str, enabled: &str) {
    *SV_DEF.lock().unwrap_or_else(|e| e.into_inner()) = definitions.to_string();
    *SV_EN.lock().unwrap_or_else(|e| e.into_inner()) = enabled.to_string();
}

pub fn set_service_privileged(f: Option<fn(&[&str]) -> Result<(), String>>) {
    *PRIV.lock().unwrap_or_else(|e| e.into_inner()) = f;
}

pub fn set_service_installed(f: Option<fn(&str) -> bool>) {
    *INSTALLED.lock().unwrap_or_else(|e| e.into_inner()) = f;
}

fn sv_definitions() -> String {
    let v = SV_DEF.lock().unwrap_or_else(|e| e.into_inner()).clone();
    if v.is_empty() {
        "/etc/sv".into()
    } else {
        v
    }
}

fn sv_enabled() -> String {
    let v = SV_EN.lock().unwrap_or_else(|e| e.into_inner()).clone();
    if v.is_empty() {
        "/var/service".into()
    } else {
        v
    }
}

fn privileged(args: &[&str]) -> Result<(), String> {
    if let Some(f) = *PRIV.lock().unwrap_or_else(|e| e.into_inner()) {
        return f(args);
    }
    run_privileged(args)
}

fn installed(pkg: &str) -> bool {
    if let Some(f) = *INSTALLED.lock().unwrap_or_else(|e| e.into_inner()) {
        return f(pkg);
    }
    sv_installed(pkg)
}

fn service_names() -> Vec<&'static str> {
    let mut names: Vec<_> = switchable_services().into_iter().map(|(n, _)| n).collect();
    names.sort();
    names
}

fn lookup(name: &str) -> Option<OptionalService> {
    switchable_services()
        .into_iter()
        .find(|(n, _)| *n == name)
        .map(|(_, s)| s)
}

fn print_service_table() {
    print!("{ENABLE_USAGE}");
    for name in service_names() {
        if let Some(s) = lookup(name) {
            println!("  {name:<10} {:<4} {}", service_state(&s), s.about);
        }
    }
}

fn service_state(s: &OptionalService) -> &'static str {
    for svc in s.services {
        if Path::new(&sv_enabled()).join(svc).symlink_metadata().is_err() {
            return "off";
        }
    }
    "on"
}

fn lookup_service(cmd: &str, args: &[String]) -> Result<(String, OptionalService), i32> {
    if args.is_empty() || args[0] == "--list" || args[0] == "list" || args[0] == "-h" || args[0] == "--help"
    {
        print_service_table();
        return Err(EXIT_OK);
    }
    let Some(s) = lookup(&args[0]) else {
        eprintln!(
            "toren {cmd}: unknown service {:?}; one of: {}",
            args.join(" "),
            service_names().join(", ")
        );
        return Err(EXIT_USAGE);
    };
    if args.len() > 1 {
        eprintln!(
            "toren {cmd}: unknown service {:?}; one of: {}",
            args.join(" "),
            service_names().join(", ")
        );
        return Err(EXIT_USAGE);
    }
    Ok((args[0].clone(), s))
}

pub fn toren_enable(args: &[String]) -> i32 {
    let (name, s) = match lookup_service("enable", args) {
        Ok(v) => v,
        Err(code) => return code,
    };
    if name == "fingerprint" {
        return crate::fingerprint::run_fingerprint_enable();
    }
    if !installed(s.package) {
        println!("installing {}...", s.package);
        if let Err(err) = privileged(&["xbps-install", "-Sy", s.package]) {
            eprintln!("toren enable: installing {}: {err}", s.package);
            return EXIT_FAIL;
        }
    }
    for svc in s.services {
        let def = Path::new(&sv_definitions()).join(svc);
        if !def.exists() {
            eprintln!(
                "toren enable: {} has no runit service ({})",
                s.package,
                def.display()
            );
            return EXIT_FAIL;
        }
        let link = Path::new(&sv_enabled()).join(svc);
        if link.symlink_metadata().is_ok() {
            continue;
        }
        if let Err(err) = privileged(&[
            "ln",
            "-s",
            def.to_str().unwrap_or(""),
            link.to_str().unwrap_or(""),
        ]) {
            eprintln!("toren enable: {err}");
            return EXIT_FAIL;
        }
    }
    if !s.group.is_empty() {
        let who = invoking_user();
        if !who.is_empty() && !in_group(&who, s.group) {
            if let Err(err) = privileged(&["usermod", "-aG", s.group, &who]) {
                eprintln!("toren enable: adding {who} to {}: {err}", s.group);
                return EXIT_FAIL;
            }
            println!(
                "added {who} to the {} group; log out and back in for it to apply",
                s.group
            );
        }
    }
    println!(
        "{name} is on ({}); runit starts it within a few seconds and at every boot",
        s.about
    );
    EXIT_OK
}

pub fn toren_disable(args: &[String]) -> i32 {
    let (name, s) = match lookup_service("disable", args) {
        Ok(v) => v,
        Err(code) => return code,
    };
    if name == "fingerprint" {
        return crate::fingerprint::run_fingerprint_disable();
    }
    for svc in s.services {
        let link = Path::new(&sv_enabled()).join(svc);
        if link.symlink_metadata().is_err() {
            continue;
        }
        if let Err(err) = privileged(&["rm", "-f", link.to_str().unwrap_or("")]) {
            eprintln!("toren disable: {err}");
            return EXIT_FAIL;
        }
    }
    println!(
        "{name} is off; the {} package stays installed (sudo xbps-remove {} removes it)",
        s.package, s.package
    );
    EXIT_OK
}

fn invoking_user() -> String {
    if let Ok(u) = env::var("SUDO_USER") {
        if !u.is_empty() && u != "root" {
            return u;
        }
    }
    let user = env::var("USER").unwrap_or_default();
    if user != "root" {
        user
    } else {
        String::new()
    }
}

fn in_group(name: &str, group: &str) -> bool {
    let Ok(out) = std::process::Command::new("id").args(["-nG", name]).output() else {
        return false;
    };
    String::from_utf8_lossy(&out.stdout)
        .split_whitespace()
        .any(|g| g == group)
}
