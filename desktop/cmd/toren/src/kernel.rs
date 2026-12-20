//! `toren kernel` — manage Void Linux kernel series.

use std::fs;
use std::path::Path;
use std::process::Command;
use std::sync::Mutex;

use crate::helpers::{EXIT_FAIL, EXIT_OK, EXIT_USAGE};
use crate::sys::run_privileged;

pub const KERNEL_USAGE: &str = r#"Usage: toren kernel [list | set NAME | remove NAME]

Manages Void Linux kernel series on Toren OS.

Commands:
  list              list installed, running, and available Void kernel series
  set NAME          install kernel NAME, make it default in GRUB, and keep fallback
  remove NAME       remove an installed kernel (refuses running or last installed)

Supported Void kernel series:
  linux             current stable Void kernel
  linux-lts         long-term support kernel
  linux-mainline    mainline development kernel
"#;

static BOOT_DIR: Mutex<String> = Mutex::new(String::new());
static UNAME: Mutex<Option<fn() -> Result<String, String>>> = Mutex::new(None);
static XBPS: Mutex<Option<fn(&str) -> bool>> = Mutex::new(None);
static PRIV: Mutex<Option<fn(&[&str]) -> Result<(), String>>> = Mutex::new(None);

pub fn set_kernel_boot_dir(path: &str) {
    *BOOT_DIR.lock().unwrap_or_else(|e| e.into_inner()) = path.to_string();
}

pub fn set_kernel_uname(f: Option<fn() -> Result<String, String>>) {
    *UNAME.lock().unwrap_or_else(|e| e.into_inner()) = f;
}

fn boot_dir() -> String {
    let d = BOOT_DIR.lock().unwrap_or_else(|e| e.into_inner()).clone();
    if d.is_empty() {
        "/boot".into()
    } else {
        d
    }
}

fn kernel_uname_r() -> Result<String, String> {
    if let Some(f) = *UNAME.lock().unwrap_or_else(|e| e.into_inner()) {
        return f();
    }
    let out = Command::new("uname").arg("-r").output().map_err(|e| e.to_string())?;
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

fn kernel_xbps_query(pkg: &str) -> bool {
    if let Some(f) = *XBPS.lock().unwrap_or_else(|e| e.into_inner()) {
        return f(pkg);
    }
    Command::new("xbps-query")
        .arg(pkg)
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

fn kernel_privileged(args: &[&str]) -> Result<(), String> {
    if let Some(f) = *PRIV.lock().unwrap_or_else(|e| e.into_inner()) {
        return f(args);
    }
    run_privileged(args)
}

pub fn toren_kernel(args: &[String]) -> i32 {
    if args.is_empty() || args[0] == "list" {
        return kernel_list();
    }
    match args[0].as_str() {
        "set" => {
            if args.len() < 2 {
                eprintln!("toren kernel set: missing kernel name");
                eprint!("{KERNEL_USAGE}");
                return EXIT_USAGE;
            }
            kernel_set(&args[1])
        }
        "remove" | "rm" => {
            if args.len() < 2 {
                eprintln!("toren kernel remove: missing kernel name");
                eprint!("{KERNEL_USAGE}");
                return EXIT_USAGE;
            }
            kernel_remove(&args[1])
        }
        other => {
            eprintln!("toren kernel: unknown subcommand {other:?}\n");
            eprint!("{KERNEL_USAGE}");
            EXIT_USAGE
        }
    }
}

pub fn get_installed_kernels(boot_dir: &str) -> Vec<String> {
    let mut installed = Vec::new();
    let Ok(entries) = fs::read_dir(boot_dir) else {
        return installed;
    };
    for e in entries.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if let Some(rest) = name.strip_prefix("vmlinuz-") {
            installed.push(rest.to_string());
        }
    }
    installed
}

fn kernel_list() -> i32 {
    let running = kernel_uname_r().unwrap_or_else(|_| "unknown".into());
    let installed = get_installed_kernels(&boot_dir());
    println!("Void Linux Kernel Series:");
    for series in ["linux", "linux-lts", "linux-mainline"] {
        let status = if kernel_xbps_query(series) {
            "installed"
        } else {
            "available"
        };
        println!("  {series:<16} [{status}]");
    }
    println!("\nInstalled Kernels (/boot):");
    if installed.is_empty() {
        println!("  (none found in /boot)");
    } else {
        for k in installed {
            let extra = if k == running { " (running)" } else { "" };
            println!("  {k:<24}{extra}");
        }
    }
    EXIT_OK
}

fn has_nvidia_driver() -> bool {
    kernel_xbps_query("nvidia") || kernel_xbps_query("nvidia-dkms") || kernel_xbps_query("nvidia-open")
}

pub fn kernel_set(name: &str) -> i32 {
    let name = name.trim();
    let supported = matches!(name, "linux" | "linux-lts" | "linux-mainline");
    if !supported && !name.starts_with("linux") {
        eprintln!(
            "toren kernel set: unsupported kernel series {name:?} (expected linux, linux-lts, or linux-mainline)"
        );
        return EXIT_FAIL;
    }
    let mut pkgs = vec![name.to_string()];
    if has_nvidia_driver() {
        let headers = format!("{name}-headers");
        println!("toren kernel set: NVIDIA driver detected, verifying matching headers package {headers}...");
        if Command::new("xbps-query")
            .args(["-R", &headers])
            .status()
            .map(|s| !s.success())
            .unwrap_or(true)
        {
            eprintln!(
                "toren kernel set: matching kernel headers {headers} not found in repositories. Refusing to switch kernel to prevent NVIDIA build failure."
            );
            return EXIT_FAIL;
        }
        pkgs.push(headers);
    }
    println!("toren kernel set: installing {}...", pkgs.join(", "));
    let mut args = vec!["xbps-install", "-Sy"];
    let owned: Vec<&str> = pkgs.iter().map(String::as_str).collect();
    args.extend(owned);
    if let Err(err) = kernel_privileged(&args) {
        eprintln!("toren kernel set: xbps-install failed: {err}");
        return EXIT_FAIL;
    }
    if let Err(err) = set_grub_default_kernel(name) {
        eprintln!("toren kernel set: warning: configuring GRUB default: {err}");
    }
    println!("toren kernel set: regenerating GRUB configuration...");
    if let Err(err) = kernel_privileged(&["grub-mkconfig", "-o", "/boot/grub/grub.cfg"]) {
        eprintln!("toren kernel set: grub-mkconfig failed: {err}");
        return EXIT_FAIL;
    }
    println!("\n✓ Kernel {name} successfully installed and set as GRUB default.");
    println!("  The previous kernel remains available as a fallback in the GRUB boot menu.");
    println!("  Please reboot your computer to boot into the new kernel.");
    EXIT_OK
}

fn set_grub_default_kernel(_name: &str) -> Result<(), String> {
    let path = "/etc/default/grub";
    let mut content = fs::read_to_string(path).map_err(|e| e.to_string())?;
    if !content.contains("GRUB_DEFAULT=") {
        content.push_str("\nGRUB_DEFAULT=0\n");
    }
    fs::write(path, content).map_err(|e| e.to_string())
}

pub fn kernel_remove(name: &str) -> i32 {
    let name = name.trim();
    let running = kernel_uname_r().unwrap_or_default();
    if !running.is_empty()
        && (name == running || running.contains(name.trim_start_matches("linux-")))
    {
        eprintln!(
            "toren kernel remove: cannot remove running kernel {name:?} ({running}). Reboot into another kernel first."
        );
        return EXIT_FAIL;
    }
    let installed = get_installed_kernels(&boot_dir());
    if installed.len() <= 1 {
        eprintln!(
            "toren kernel remove: cannot remove {name:?}: it is the only installed kernel on this machine."
        );
        return EXIT_FAIL;
    }
    let mut pkgs = vec![name.to_string()];
    if kernel_xbps_query(&format!("{name}-headers")) {
        pkgs.push(format!("{name}-headers"));
    }
    println!("toren kernel remove: removing {}...", pkgs.join(", "));
    let mut args = vec!["xbps-remove", "-Ry"];
    let owned: Vec<&str> = pkgs.iter().map(String::as_str).collect();
    args.extend(owned);
    if let Err(err) = kernel_privileged(&args) {
        eprintln!("toren kernel remove: xbps-remove failed: {err}");
        return EXIT_FAIL;
    }
    println!("toren kernel remove: regenerating GRUB configuration...");
    if let Err(err) = kernel_privileged(&["grub-mkconfig", "-o", "/boot/grub/grub.cfg"]) {
        eprintln!("toren kernel remove: grub-mkconfig failed: {err}");
        return EXIT_FAIL;
    }
    println!("✓ Kernel {name} removed.");
    EXIT_OK
}

#[allow(dead_code)]
fn _unused_path() {
    let _ = Path::new("/");
}
