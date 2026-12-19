//! `toren share` — share files across devices with Tailscale.

use std::fs;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::Mutex;

use serde::Deserialize;

use crate::helpers::{home_dir, look_path, EXIT_FAIL, EXIT_OK, EXIT_USAGE};

pub const SHARE_USAGE: &str = r#"Usage: toren share send FILE DEVICE
       toren share receive
       toren share devices

File sharing over Tailscale Taildrop.

Commands:
  send FILE DEVICE  send FILE to a Tailscale DEVICE
  receive           fetch incoming files into ~/Downloads
  devices           list available Tailscale devices

Requirements:
  Requires Tailscale to be enabled and running (toren enable tailscale).
"#;

static STATUS: Mutex<Option<fn() -> Result<Vec<u8>, String>>> = Mutex::new(None);
static EXEC: Mutex<Option<fn(&[&str]) -> Result<(), String>>> = Mutex::new(None);
static AVAILABLE: Mutex<Option<fn() -> bool>> = Mutex::new(None);

pub fn set_share_status(f: Option<fn() -> Result<Vec<u8>, String>>) {
    *STATUS.lock().unwrap_or_else(|e| e.into_inner()) = f;
}

pub fn set_share_exec(f: Option<fn(&[&str]) -> Result<(), String>>) {
    *EXEC.lock().unwrap_or_else(|e| e.into_inner()) = f;
}

pub fn set_share_available(f: Option<fn() -> bool>) {
    *AVAILABLE.lock().unwrap_or_else(|e| e.into_inner()) = f;
}

fn share_status() -> Result<Vec<u8>, String> {
    if let Some(f) = *STATUS.lock().unwrap_or_else(|e| e.into_inner()) {
        return f();
    }
    Command::new("tailscale")
        .args(["status", "--json"])
        .output()
        .map(|o| o.stdout)
        .map_err(|e| e.to_string())
}

fn share_exec(args: &[&str]) -> Result<(), String> {
    if let Some(f) = *EXEC.lock().unwrap_or_else(|e| e.into_inner()) {
        return f(args);
    }
    let mut cmd = Command::new("tailscale");
    cmd.args(args).stdout(Stdio::inherit()).stderr(Stdio::inherit());
    match cmd.status() {
        Ok(s) if s.success() => Ok(()),
        Ok(s) => Err(format!("tailscale exited {}", s.code().unwrap_or(1))),
        Err(err) => Err(err.to_string()),
    }
}

pub fn is_tailscale_available() -> bool {
    if let Some(f) = *AVAILABLE.lock().unwrap_or_else(|e| e.into_inner()) {
        return f();
    }
    look_path("tailscale").is_some() && Path::new("/var/service/tailscaled").exists()
}

pub fn toren_share(args: &[String]) -> i32 {
    if !is_tailscale_available() {
        eprintln!("toren share: Tailscale is not enabled or running.");
        eprintln!("Enable it with:  toren enable tailscale");
        eprintln!("And log in with: sudo tailscale up");
        return EXIT_FAIL;
    }
    if args.is_empty() || args[0] == "devices" || args[0] == "list" {
        return share_devices();
    }
    match args[0].as_str() {
        "send" => {
            if args.len() < 3 {
                eprintln!("toren share send: missing FILE or DEVICE argument");
                eprint!("{SHARE_USAGE}");
                return EXIT_USAGE;
            }
            share_send(&args[1], &args[2])
        }
        "receive" => share_receive(),
        other => {
            eprintln!("toren share: unknown subcommand {other:?}\n");
            eprint!("{SHARE_USAGE}");
            EXIT_USAGE
        }
    }
}

#[derive(Deserialize, Default)]
struct TailscaleStatus {
    #[serde(rename = "Self", default)]
    self_: TailscalePeer,
    #[serde(rename = "Peer", default)]
    peer: std::collections::HashMap<String, TailscalePeer>,
}

#[derive(Deserialize, Default)]
struct TailscalePeer {
    #[serde(rename = "HostName", default)]
    host_name: String,
    #[serde(rename = "DNSName", default)]
    dns_name: String,
    #[serde(rename = "Online", default)]
    online: bool,
    #[serde(rename = "OS", default)]
    os: String,
}

pub fn share_devices() -> i32 {
    let out = match share_status() {
        Ok(o) => o,
        Err(err) => {
            eprintln!("toren share: tailscale status failed: {err}");
            return EXIT_FAIL;
        }
    };
    let status: TailscaleStatus = match serde_json::from_slice(&out) {
        Ok(s) => s,
        Err(err) => {
            eprintln!("toren share: could not parse tailscale status: {err}");
            return EXIT_FAIL;
        }
    };
    println!("Self: {} ({})", status.self_.host_name, status.self_.dns_name);
    println!();
    println!("{:<24} {:<10} {:<10}", "DEVICE", "STATUS", "OS");
    println!("{}", "-".repeat(50));
    for p in status.peer.values() {
        let st = if p.online { "online" } else { "offline" };
        println!("{:<24} {:<10} {:<10}", p.host_name, st, p.os);
    }
    EXIT_OK
}

pub fn share_send(file: &str, device: &str) -> i32 {
    if !Path::new(file).exists() {
        eprintln!("toren share send: file {file:?} not found");
        return EXIT_FAIL;
    }
    let mut target = device.to_string();
    if !target.ends_with(':') {
        target.push(':');
    }
    println!(
        "toren share: sending {} to {device}...",
        Path::new(file)
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| file.to_string())
    );
    if let Err(err) = share_exec(&["file", "cp", file, &target]) {
        eprintln!("toren share: send failed: {err}");
        return EXIT_FAIL;
    }
    println!("✓ File sent successfully.");
    EXIT_OK
}

fn share_receive() -> i32 {
    let downloads = Path::new(&home_dir()).join("Downloads");
    let _ = fs::create_dir_all(&downloads);
    println!("toren share: checking for incoming Taildrop files...");
    let output = Command::new("tailscale")
        .args(["file", "get", downloads.to_str().unwrap_or("")])
        .output();
    match output {
        Ok(o) if o.status.success() => {
            let text = String::from_utf8_lossy(&o.stdout);
            let trimmed = text.trim();
            if !trimmed.is_empty() {
                println!("{trimmed}");
            }
            println!("✓ Files received into {}", downloads.display());
            let _ = Command::new("notify-send")
                .args([
                    "-a",
                    "Toren Share",
                    "-i",
                    "preferences-desktop-remote-desktop",
                    "File Received",
                    &format!("Tailscale files received into {}", downloads.display()),
                ])
                .status();
            EXIT_OK
        }
        Ok(o) => {
            eprintln!(
                "toren share: receive failed: {}\n{}",
                o.status,
                String::from_utf8_lossy(&o.stdout)
            );
            EXIT_FAIL
        }
        Err(err) => {
            eprintln!("toren share: receive failed: {err}");
            EXIT_FAIL
        }
    }
}
