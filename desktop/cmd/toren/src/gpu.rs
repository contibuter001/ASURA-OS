//! `toren gpu` — inspect GPUs and offload commands to discrete graphics.

use std::env;
use std::fs;
use std::os::unix::process::ExitStatusExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::Mutex;

use serde::Serialize;

use crate::helpers::{look_path, EXIT_FAIL, EXIT_OK, EXIT_USAGE};
use crate::sys::run_privileged;

pub const GPU_USAGE: &str = r#"Usage: toren gpu <verb> [arguments...]

Verbs:
  status                   report detected GPUs, drivers, and runtime power status
  switch [mode]            switch GPU mode (hybrid | integrated | discrete)
  run <cmd...>             execute command offloaded to discrete NVIDIA/AMD GPU
"#;

static GPU_PRIV: Mutex<Option<fn(&[&str]) -> Result<(), String>>> = Mutex::new(None);

pub fn set_gpu_privileged(f: Option<fn(&[&str]) -> Result<(), String>>) {
    *GPU_PRIV.lock().unwrap_or_else(|e| e.into_inner()) = f;
}

fn gpu_privileged(args: &[&str]) -> Result<(), String> {
    if let Some(f) = *GPU_PRIV.lock().unwrap_or_else(|e| e.into_inner()) {
        return f(args);
    }
    run_privileged(args)
}

#[derive(Clone, Debug, Serialize)]
pub struct GpuInfo {
    pub address: String,
    pub vendor: String,
    pub model: String,
    pub driver: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub runtime_status: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub power_control: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub power_state: String,
}

pub fn scan_gpus() -> Vec<GpuInfo> {
    let mut gpus = Vec::new();
    let Ok(entries) = fs::read_dir("/sys/bus/pci/devices") else {
        return gpus;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let class = fs::read_to_string(path.join("class")).unwrap_or_default();
        let class = class.trim();
        if !class.starts_with("0x0300") && !class.starts_with("0x0302") {
            continue;
        }
        let addr = entry.file_name().to_string_lossy().into_owned();
        let vendor_id = fs::read_to_string(path.join("vendor")).unwrap_or_default();
        let driver_link = fs::read_link(path.join("driver")).ok();
        let runtime_status = fs::read_to_string(path.join("power/runtime_status")).unwrap_or_default();
        let power_control = fs::read_to_string(path.join("power/control")).unwrap_or_default();
        let v = vendor_id.trim();
        let vendor_name = match v {
            "0x10de" => "NVIDIA Corporation",
            "0x8086" => "Intel Corporation",
            "0x1002" => "Advanced Micro Devices, Inc. [AMD/ATI]",
            _ => "Unknown",
        };
        let r_status = runtime_status.trim().to_string();
        let p_state = match r_status.as_str() {
            "suspended" => "D3cold (Suspended, 0W idle)",
            "active" => "D0 (Active)",
            _ => "Unknown",
        };
        let driver = driver_link
            .as_ref()
            .and_then(|p| p.file_name())
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        gpus.push(GpuInfo {
            address: addr,
            vendor: vendor_name.into(),
            model: String::new(),
            driver,
            runtime_status: r_status,
            power_control: power_control.trim().to_string(),
            power_state: p_state.into(),
        });
    }
    gpus
}

fn run_gpu_status(args: &[String]) -> i32 {
    let gpus = scan_gpus();
    if !args.is_empty() && args[0] == "--json" {
        println!("{}", serde_json::to_string_pretty(&gpus).unwrap_or_else(|_| "[]".into()));
        return EXIT_OK;
    }
    if gpus.is_empty() {
        println!("No PCI display controllers detected.");
        return EXIT_OK;
    }
    for gpu in gpus {
        println!("[{}] {}", gpu.address, gpu.vendor);
        println!("  Driver:         {}", gpu.driver);
        if !gpu.runtime_status.is_empty() {
            println!("  Runtime Power:  {} (control: {})", gpu.runtime_status, gpu.power_control);
            println!("  Power State:    {}", gpu.power_state);
        }
    }
    EXIT_OK
}

fn run_gpu_switch(args: &[String]) -> i32 {
    let gpus = scan_gpus();
    let dgpu = gpus
        .iter()
        .find(|g| g.vendor.contains("NVIDIA") || g.vendor.contains("AMD"))
        .cloned();
    if args.is_empty() {
        match &dgpu {
            None => println!("Current GPU mode: integrated (no discrete GPU detected)"),
            Some(g) if g.power_control == "on" => {
                println!("Current GPU mode: discrete (dGPU kept awake in D0)")
            }
            Some(_) => println!("Current GPU mode: hybrid (dynamic RTD3 / D3cold power management)"),
        }
        return EXIT_OK;
    }
    let mode = args[0].to_ascii_lowercase();
    match mode.as_str() {
        "hybrid" | "auto" => {
            if let Some(g) = &dgpu {
                let ctrl = format!("/sys/bus/pci/devices/{}/power/control", g.address);
                let _ = gpu_privileged(&["sh", "-c", &format!("echo auto > {ctrl}")]);
                println!("GPU mode switched to hybrid: dGPU will enter D3cold dynamically when idle.");
            } else {
                println!("GPU mode set to hybrid.");
            }
        }
        "discrete" | "performance" => {
            if let Some(g) = &dgpu {
                let ctrl = format!("/sys/bus/pci/devices/{}/power/control", g.address);
                let _ = gpu_privileged(&["sh", "-c", &format!("echo on > {ctrl}")]);
                println!("GPU mode switched to discrete: dGPU kept awake in D0.");
            } else {
                println!("GPU mode set to discrete.");
            }
        }
        "integrated" => {
            if let Some(g) = &dgpu {
                let ctrl = format!("/sys/bus/pci/devices/{}/power/control", g.address);
                let _ = gpu_privileged(&["sh", "-c", &format!("echo auto > {ctrl}")]);
                println!("GPU mode switched to integrated: dGPU dynamic power management active.");
            } else {
                println!("GPU mode set to integrated.");
            }
        }
        other => {
            eprintln!("toren gpu switch: unknown mode {other:?} (must be hybrid, integrated, or discrete)");
            return EXIT_USAGE;
        }
    }
    EXIT_OK
}

fn run_gpu_offload(args: &[String]) -> i32 {
    if args.is_empty() {
        eprintln!("toren gpu run: command required");
        return EXIT_USAGE;
    }
    let Some(path) = look_path(&args[0]) else {
        eprintln!("toren gpu run: executable {:?} not found", args[0]);
        return EXIT_FAIL;
    };
    let mut env: Vec<(String, String)> = env::vars().collect();
    for v in [
        ("__NV_PRIME_RENDER_OFFLOAD", "1"),
        ("__GLX_VENDOR_LIBRARY_NAME", "nvidia"),
        ("__VK_LAYER_NV_optimus", "NVIDIA_only"),
        ("DRI_PRIME", "1"),
    ] {
        if let Some((_, val)) = env.iter_mut().find(|(k, _)| k == v.0) {
            *val = v.1.into();
        } else {
            env.push((v.0.into(), v.1.into()));
        }
    }
    let mut cmd = Command::new(&path);
    cmd.args(&args[1..])
        .env_clear()
        .envs(env)
        .stdin(Stdio::inherit())
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit());
    match cmd.status() {
        Ok(status) => {
            if let Some(code) = status.code() {
                code
            } else if let Some(sig) = status.signal() {
                128 + sig
            } else {
                EXIT_FAIL
            }
        }
        Err(err) => {
            eprintln!("toren gpu run error: {err}");
            EXIT_FAIL
        }
    }
}

pub fn toren_gpu(args: &[String]) -> i32 {
    if args.is_empty() {
        eprint!("{GPU_USAGE}");
        return EXIT_USAGE;
    }
    match args[0].as_str() {
        "status" => run_gpu_status(&args[1..]),
        "switch" => run_gpu_switch(&args[1..]),
        "run" => run_gpu_offload(&args[1..]),
        "-h" | "--help" | "help" => {
            print!("{GPU_USAGE}");
            EXIT_OK
        }
        other => {
            eprint!("toren gpu: unknown verb {other:?}\n\n{GPU_USAGE}");
            EXIT_USAGE
        }
    }
}

#[allow(dead_code)]
fn _path_join() {
    let _ = Path::new("/");
}
