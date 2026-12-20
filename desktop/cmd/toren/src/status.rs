//! `toren status` — revision, paths, drift, and the live update report.

use std::io::Write;
use std::path::Path;
use std::time::Duration;

use regex::Regex;
use serde::Serialize;
use toren_overlay::{default_paths, status_of, Paths};
use toren_runner::{exec, Runner};

use crate::flags::{new_flags, parse_flags};
use crate::helpers::{
    home_dir, or_none, user_service_dir, xbps_channel, EXIT_FAIL, EXIT_OK, EXIT_USAGE, VERSION,
};
use crate::usage::STATUS_USAGE;

#[derive(Clone, Debug, Serialize)]
pub struct UpdateItem {
    pub name: String,
    pub old: String,
    pub new: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct StatusReport {
    #[serde(rename = "installedVersion")]
    pub installed: String,
    #[serde(rename = "latestVersion")]
    pub latest: String,
    pub available: bool,
    #[serde(rename = "pendingUpdates")]
    pub behind: i32,
    pub updates: Vec<UpdateItem>,
    pub recent: Vec<UpdateItem>,
    pub channel: String,
    pub packages: Vec<UpdateItem>,
    #[serde(rename = "systemUpdates")]
    pub system_pending: i32,
}

pub fn overlay_paths(root_override: &str) -> Result<Paths, String> {
    let mut home = home_dir();
    if home.is_empty() {
        return Err("cannot determine the home directory".into());
    }
    if let Ok(sudo_user) = std::env::var("SUDO_USER") {
        if !sudo_user.is_empty() && sudo_user != "root" && unsafe { libc::geteuid() } == 0 {
            let user_home = format!("/home/{sudo_user}");
            if Path::new(&user_home).is_dir() {
                home = user_home;
            }
        }
    }
    let mut paths = default_paths(&home);
    if !root_override.is_empty() {
        paths.home = Path::new(root_override).join("home").to_string_lossy().into();
        paths.base = Path::new(root_override)
            .join("usr/share/toren")
            .to_string_lossy()
            .into();
        paths.etc = Path::new(root_override).join("etc/toren").to_string_lossy().into();
        paths.config = Path::new(root_override)
            .join("home/.config/toren")
            .to_string_lossy()
            .into();
        paths.edits = Path::new(&paths.config)
            .join(toren_overlay::EDITS_DIR)
            .to_string_lossy()
            .into();
        paths.state = Path::new(root_override)
            .join("home/.local/state/toren")
            .to_string_lossy()
            .into();
    }
    Ok(paths)
}

pub fn parse_upgradable(output: &str) -> Vec<UpdateItem> {
    let re = Regex::new(r"^(\S+?)-([0-9]\S*)\s+update to\s+(\S+)").expect("upgradable regex");
    let mut items = Vec::new();
    for line in output.lines() {
        let trimmed = line.trim();
        let clean = trimmed.trim_start_matches("[*]").trim();
        if let Some(caps) = re.captures(clean) {
            let new_ver = caps[3].trim_end_matches([',', ')']).to_string();
            items.push(UpdateItem {
                name: caps[1].to_string(),
                old: caps[2].to_string(),
                new: new_ver,
            });
        }
    }
    items
}

pub fn build_status_report(root: &str, run: &dyn Runner) -> StatusReport {
    let mut channel = "stable".to_string();
    if let Ok(ch) = xbps_channel(root) {
        if !ch.is_empty() {
            channel = ch;
        }
    }
    let mut report = StatusReport {
        installed: VERSION.to_string(),
        latest: VERSION.to_string(),
        available: false,
        behind: 0,
        updates: Vec::new(),
        recent: Vec::new(),
        channel,
        packages: Vec::new(),
        system_pending: 0,
    };
    if let Ok(out) = run.run("xbps-query", &["-p", "pkgver", "toren"]) {
        let trimmed = out.trim();
        if !trimmed.is_empty() {
            report.installed = trimmed.trim_start_matches("toren-").to_string();
            report.latest = report.installed.clone();
        }
    }
    if let Ok(out) = run.run("xbps-install", &["-un"]) {
        for item in parse_upgradable(&out) {
            if item.name == "toren" {
                report.latest = item.new.clone();
                report.updates.push(item);
            } else if item.name.starts_with("toren-") {
                report.updates.push(item);
            } else {
                report.packages.push(item);
            }
        }
    }
    report.behind = report.updates.len() as i32;
    report.available = report.behind > 0;
    report.system_pending = report.packages.len() as i32;
    report
}

pub fn status_json(root: &str, out: &mut dyn Write, run: &dyn Runner) -> i32 {
    match serde_json::to_string(&build_status_report(root, run)) {
        Ok(encoded) => {
            let _ = writeln!(out, "{encoded}");
            EXIT_OK
        }
        Err(err) => {
            let _ = writeln!(out, "{err}");
            EXIT_FAIL
        }
    }
}

fn first_output(run: &dyn Runner, name: &str, args: &[&str]) -> String {
    run.run(name, args)
        .map(|s| s.trim().to_string())
        .unwrap_or_default()
}

pub fn unit_summary(run: &dyn Runner, service: &str) -> String {
    let svc_path = Path::new(&user_service_dir()).join(service);
    let svc = svc_path.to_string_lossy();
    match run.run("sv", &["status", &svc]) {
        Err(err) => {
            let text = format!("{err}");
            if text.contains("file does not exist") {
                "not installed".into()
            } else {
                "unknown (the user service manager is not reachable)".into()
            }
        }
        Ok(out) => {
            let line = out.trim();
            if line.starts_with("run:") {
                "active (running)".into()
            } else if line.starts_with("down:") {
                "inactive".into()
            } else if line.starts_with("want:") {
                "active (waiting)".into()
            } else if line.starts_with("fail:") && line.contains("file does not exist") {
                "not installed".into()
            } else {
                "active".into()
            }
        }
    }
}

fn print_live_status(run: &dyn Runner) {
    println!("shell:     {}", unit_summary(run, "quickshell"));
    println!("daemon:    {}", unit_summary(run, "torend"));
    let mut versions = vec![format!("toren {VERSION}")];
    let qs = first_output(run, "quickshell", &["--version"]);
    let fields: Vec<&str> = qs.split_whitespace().collect();
    if fields.len() > 1 {
        versions.push(format!("quickshell {}", fields[1]));
    }
    let hypr = first_output(run, "hyprctl", &["version", "-j"]);
    if let Ok(value) = serde_json::from_str::<serde_json::Value>(&hypr) {
        if let Some(v) = value.get("version").and_then(|v| v.as_str()) {
            if !v.is_empty() {
                versions.push(format!("hyprland {v}"));
            }
        }
    }
    println!("versions:  {}", versions.join(", "));
}

pub fn toren_status(args: &[String]) -> i32 {
    let mut set = new_flags();
    set.string("root", "");
    set.bool("json", false);
    if parse_flags(&mut set, args).is_err() {
        eprint!("{STATUS_USAGE}");
        return EXIT_USAGE;
    }
    let root = set.get_string("root");
    if set.get_bool("json") {
        return status_json(&root, &mut std::io::stdout(), &exec(Duration::from_secs(120)));
    }
    let paths = match overlay_paths(&root) {
        Ok(p) => p,
        Err(err) => {
            eprintln!("toren status: {err}");
            return EXIT_FAIL;
        }
    };
    let status = match status_of(&paths) {
        Ok(s) => s,
        Err(err) => {
            eprintln!("toren status: {err}");
            return EXIT_FAIL;
        }
    };
    println!("revision:  {}", or_none(&status.revision));
    println!("previous:  {}", or_none(&status.previous));
    println!("base:      {}", paths.base);
    println!("config:    {}", paths.config);
    println!("overlay:   {}", paths.edits);
    println!("edits:     {}", status.edits);
    println!("drift:     {} stale, {} missing", status.stale, status.missing);
    if root.is_empty() {
        print_live_status(&exec(Duration::from_secs(5)));
    }
    EXIT_OK
}
