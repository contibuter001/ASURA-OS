//! Hardware quirks engine with layered matching.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use regex::Regex;
use toren_hardware::probe::{Fs, ROOT_DEFAULT};
use toren_hardware::quirks::{
    load_quirks, match_machine, resolve_plan, AppliedFileInfo, AppliedLayerInfo, AppliedState,
    MatchedLayer, QuirkDef,
};

use crate::helpers::{checkout_root, EXIT_FAIL, EXIT_OK, EXIT_USAGE};
use crate::snapshot::{create_btrfs_snapshot_as, is_btrfs_root, SNAPSHOT_MANUAL};
use crate::sys::{run_privileged, sv_installed};

pub const QUIRKS_USAGE: &str = r#"Usage: toren hardware quirks [list | show | apply | remove]

Manages hardware fixes and device tuning with layered precedence.

  list            list available hardware quirks and highlight matches for this machine
  show [id]       display configuration, matched layers, and tuning plan
  apply [id]      apply hardware fixes across all matched layers
  remove [id]     revert all applied hardware fixes
"#;

static APPLIED_JSON: Mutex<String> = Mutex::new(String::new());
static LEGACY: Mutex<String> = Mutex::new(String::new());
static BACKUPS: Mutex<String> = Mutex::new(String::new());
static GRUB: Mutex<String> = Mutex::new(String::new());
static PRIV: Mutex<Option<fn(&[&str]) -> Result<(), String>>> = Mutex::new(None);
static HW_DIR: Mutex<String> = Mutex::new(String::new());

pub fn set_quirks_paths(applied: &str, legacy: &str, backups: &str, grub: &str) {
    *APPLIED_JSON.lock().unwrap_or_else(|e| e.into_inner()) = applied.to_string();
    *LEGACY.lock().unwrap_or_else(|e| e.into_inner()) = legacy.to_string();
    *BACKUPS.lock().unwrap_or_else(|e| e.into_inner()) = backups.to_string();
    *GRUB.lock().unwrap_or_else(|e| e.into_inner()) = grub.to_string();
}

pub fn set_quirks_privileged(f: Option<fn(&[&str]) -> Result<(), String>>) {
    *PRIV.lock().unwrap_or_else(|e| e.into_inner()) = f;
}

pub fn set_hardware_dir(dir: &str) {
    *HW_DIR.lock().unwrap_or_else(|e| e.into_inner()) = dir.to_string();
}

fn privileged(args: &[&str]) -> Result<(), String> {
    if let Some(f) = *PRIV.lock().unwrap_or_else(|e| e.into_inner()) {
        return f(args);
    }
    run_privileged(args)
}

fn applied_state_json() -> String {
    let v = APPLIED_JSON.lock().unwrap_or_else(|e| e.into_inner()).clone();
    if v.is_empty() {
        "/var/lib/toren/hardware/applied.json".into()
    } else {
        v
    }
}

fn legacy_applied() -> String {
    let v = LEGACY.lock().unwrap_or_else(|e| e.into_inner()).clone();
    if v.is_empty() {
        "/var/lib/toren/quirks.applied".into()
    } else {
        v
    }
}

fn backups_dir() -> String {
    let v = BACKUPS.lock().unwrap_or_else(|e| e.into_inner()).clone();
    if v.is_empty() {
        "/var/lib/toren/hardware/backups".into()
    } else {
        v
    }
}

fn grub_default() -> String {
    let v = GRUB.lock().unwrap_or_else(|e| e.into_inner()).clone();
    if v.is_empty() {
        "/etc/default/grub".into()
    } else {
        v
    }
}

pub fn resolve_hardware_dirs() -> (String, String) {
    let override_dir = HW_DIR.lock().unwrap_or_else(|e| e.into_inner()).clone();
    if !override_dir.is_empty() {
        return (
            Path::new(&override_dir)
                .join("models")
                .to_string_lossy()
                .into(),
            Path::new(&override_dir)
                .join("components")
                .to_string_lossy()
                .into(),
        );
    }
    let checkout = checkout_root();
    let candidates = [
        PathBuf::from("/usr/share/toren/hardware"),
        PathBuf::from("system/hardware"),
        PathBuf::from("../system/hardware"),
        PathBuf::from("../../system/hardware"),
        PathBuf::from("../../../system/hardware"),
        checkout.join("system/hardware"),
    ];
    for dir in candidates {
        let m = dir.join("models");
        if m.is_dir() {
            return (
                m.to_string_lossy().into(),
                dir.join("components").to_string_lossy().into(),
            );
        }
    }
    (
        "system/hardware/models".into(),
        "system/hardware/components".into(),
    )
}

pub fn load_all_hardware_quirks() -> Result<Vec<QuirkDef>, String> {
    let (models, components) = resolve_hardware_dirs();
    load_quirks(&models, &components).map_err(|e| e.to_string())
}

fn get_applied_state() -> Option<AppliedState> {
    if let Ok(data) = fs::read_to_string(applied_state_json()) {
        if let Ok(state) = serde_json::from_str::<AppliedState>(&data) {
            return Some(state);
        }
    }
    if let Ok(leg) = fs::read_to_string(legacy_applied()) {
        let id = leg.trim();
        if !id.is_empty() {
            return Some(AppliedState {
                applied_at: utc_rfc3339(),
                layers: vec![AppliedLayerInfo {
                    id: id.to_string(),
                    name: id.to_string(),
                    layer: "legacy".into(),
                    reasons: Vec::new(),
                }],
                ..AppliedState::default()
            });
        }
    }
    None
}

fn get_applied_quirk_ids() -> std::collections::HashSet<String> {
    let mut res = std::collections::HashSet::new();
    if let Some(state) = get_applied_state() {
        for l in state.layers {
            res.insert(l.id);
        }
    }
    res
}

pub fn toren_quirks(args: &[String]) -> i32 {
    hardware_quirks(args)
}

pub fn hardware_quirks(args: &[String]) -> i32 {
    if args.is_empty() || args[0] == "list" {
        return run_quirks_list();
    }
    match args[0].as_str() {
        "show" => run_quirks_show(&args[1..]),
        "apply" => run_quirks_apply(&args[1..]),
        "remove" => run_quirks_remove(&args[1..]),
        "-h" | "--help" | "help" => {
            print!("{QUIRKS_USAGE}");
            EXIT_OK
        }
        other => {
            eprintln!("toren hardware quirks: unknown verb {other:?}\n\n{QUIRKS_USAGE}");
            EXIT_USAGE
        }
    }
}

fn run_quirks_list() -> i32 {
    let all = match load_all_hardware_quirks() {
        Ok(d) => d,
        Err(err) => {
            eprintln!("toren hardware quirks: {err}");
            return EXIT_FAIL;
        }
    };
    let fs = Fs::new(ROOT_DEFAULT).ok();
    let matched = fs
        .as_ref()
        .and_then(|f| match_machine(&all, f).ok())
        .unwrap_or_default();
    let matched_map: std::collections::HashSet<String> =
        matched.iter().map(|m| m.def.id.clone()).collect();
    let applied = get_applied_quirk_ids();
    let (models, components) = resolve_hardware_dirs();
    println!(
        "Hardware Quirks ({} definition(s) across {models} and {components}):\n",
        all.len()
    );
    for d in &all {
        let mut tag = "";
        let is_matched = matched_map.contains(&d.id);
        let is_applied = applied.contains(&d.id);
        if is_matched && is_applied {
            tag = " [MATCHES THIS MACHINE, APPLIED]";
        } else if is_matched {
            tag = " [MATCHES THIS MACHINE]";
        } else if is_applied {
            tag = " [APPLIED]";
        }
        println!(
            "  {:<12} {:<24} {}{}",
            format!("[{}]", d.layer.as_str()),
            d.id,
            d.name,
            tag
        );
    }
    println!();
    if !matched.is_empty() {
        let all_applied = matched.iter().all(|m| applied.contains(&m.def.id));
        if !all_applied {
            println!("Run 'toren hardware quirks apply' to apply all matched hardware layers.");
        }
    }
    EXIT_OK
}

fn run_quirks_show(args: &[String]) -> i32 {
    let all = match load_all_hardware_quirks() {
        Ok(d) => d,
        Err(err) => {
            eprintln!("toren hardware quirks: {err}");
            return EXIT_FAIL;
        }
    };
    if let Some(target_id) = args.first() {
        let Some(target) = all.iter().find(|d| d.id == *target_id) else {
            eprintln!("toren hardware quirks: quirk {target_id:?} not found");
            return EXIT_FAIL;
        };
        println!("ID:          {}", target.id);
        println!("Name:        {}", target.name);
        println!("Layer:       {}", target.layer.as_str());
        println!("Description: {}", target.description);
        println!();
        println!("Match Criteria:");
        if !target.r#match.chassis.is_empty() {
            println!("  chassis:        {}", target.r#match.chassis);
        }
        if !target.r#match.sys_vendor.is_empty() {
            println!("  sys_vendor:     {}", target.r#match.sys_vendor);
        }
        if !target.r#match.product_name.is_empty() {
            println!("  product_name:   {}", target.r#match.product_name);
        }
        if !target.r#match.product_family.is_empty() {
            println!("  product_family: {}", target.r#match.product_family);
        }
        if !target.r#match.board_name.is_empty() {
            println!("  board_name:     {}", target.r#match.board_name);
        }
        if !target.r#match.pci.is_empty() {
            println!("  pci:            {}", target.r#match.pci.join(", "));
        }
        if !target.r#match.usb.is_empty() {
            println!("  usb:            {}", target.r#match.usb.join(", "));
        }
        if !target.r#match.module.is_empty() {
            println!("  module:         {}", target.r#match.module.join(", "));
        }
        if !target.r#match.acpi.is_empty() {
            println!("  acpi:           {}", target.r#match.acpi.join(", "));
        }
        println!();
        if !target.packages.is_empty() {
            println!("Packages:");
            for p in &target.packages {
                println!("  - {p}");
            }
            println!();
        }
        if !target.kernel_parameters.is_empty() {
            println!("Kernel Parameters:");
            for kp in &target.kernel_parameters {
                println!("  - {kp}");
            }
            println!();
        }
        if !target.files.is_empty() {
            println!("Configuration Files:");
            for f in &target.files {
                let ov = if f.override_file { " (override)" } else { "" };
                println!("  - {} ({}){ov}: {}", f.target, f.kind, f.reason);
            }
            println!();
        }
        if !target.notes.is_empty() {
            println!("Hardware Notes:");
            for n in &target.notes {
                println!("  * {n}");
            }
        }
        return EXIT_OK;
    }
    let fs = match Fs::new(ROOT_DEFAULT) {
        Ok(f) => f,
        Err(_) => {
            println!("No hardware quirks match this machine.");
            return EXIT_OK;
        }
    };
    let matched = match_machine(&all, &fs).unwrap_or_default();
    if matched.is_empty() {
        println!("No hardware quirks match this machine.");
        return EXIT_OK;
    }
    let (files, overridden, pkgs, params, _) = resolve_plan(&matched);
    println!(
        "Matched Hardware Layers ({} layer(s) ordered generic -> vendor -> family -> model -> component):\n",
        matched.len()
    );
    for (i, m) in matched.iter().enumerate() {
        println!(
            "[{}/{}] {} layer: {} ({})",
            i + 1,
            matched.len(),
            m.layer.as_str(),
            m.def.name,
            m.def.id
        );
        if !m.reasons.is_empty() {
            println!("  Match Reason:      {}", m.reasons.join("; "));
        }
        if !m.def.packages.is_empty() {
            println!("  Packages:          {}", m.def.packages.join(", "));
        }
        if !m.def.kernel_parameters.is_empty() {
            println!(
                "  Kernel Parameters: {}",
                m.def.kernel_parameters.join(", ")
            );
        }
        if !m.def.files.is_empty() {
            println!("  Files:");
            for f in &m.def.files {
                if let Some(ov) = overridden
                    .iter()
                    .find(|o| o.file.target == f.target && o.original_quirk_id == m.def.id)
                {
                    println!(
                        "    - {} ({}) [OVERRIDDEN by {} layer {}]",
                        f.target,
                        f.kind,
                        ov.overridden_by.as_str(),
                        ov.overridden_by_id
                    );
                } else {
                    println!("    - {} ({}): {}", f.target, f.kind, f.reason);
                }
            }
        }
        println!();
    }
    println!("Resolved Active Configuration Plan:");
    if !pkgs.is_empty() {
        println!("  Packages to install:       {}", pkgs.join(", "));
    }
    if !params.is_empty() {
        println!("  Kernel parameters to set:  {}", params.join(", "));
    }
    if !files.is_empty() {
        println!("  Files to lay down:");
        for f in files {
            println!(
                "    - {} (from [{}] {})",
                f.file.target,
                f.from_layer.as_str(),
                f.from_quirk_id
            );
        }
    }
    EXIT_OK
}

fn run_quirks_apply(args: &[String]) -> i32 {
    let all = match load_all_hardware_quirks() {
        Ok(d) => d,
        Err(err) => {
            eprintln!("toren hardware quirks: {err}");
            return EXIT_FAIL;
        }
    };
    let layers: Vec<MatchedLayer> = if let Some(target_id) = args.first() {
        let Some(d) = all.iter().find(|d| d.id == *target_id) else {
            eprintln!("toren hardware quirks: quirk {target_id:?} not found");
            return EXIT_FAIL;
        };
        vec![MatchedLayer {
            layer: d.layer,
            def: d.clone(),
            reasons: Vec::new(),
        }]
    } else {
        let fs = match Fs::new(ROOT_DEFAULT) {
            Ok(f) => f,
            Err(_) => {
                println!("No hardware quirks match this machine.");
                return EXIT_OK;
            }
        };
        match match_machine(&all, &fs) {
            Ok(m) if !m.is_empty() => m,
            _ => {
                println!("No hardware quirks match this machine.");
                return EXIT_OK;
            }
        }
    };
    println!("Applying {} hardware quirk layer(s)...", layers.len());
    for m in &layers {
        println!("  + [{}] {} ({})", m.layer.as_str(), m.def.name, m.def.id);
    }
    if is_btrfs_root() {
        println!("Taking pre-quirk system snapshot...");
        if let Ok(snap) = create_btrfs_snapshot_as(SNAPSHOT_MANUAL) {
            if !snap.is_empty() {
                println!("Created snapshot {snap} before applying quirks.");
            }
        }
    }
    let (files, _, pkgs, params, svcs) = resolve_plan(&layers);
    for pkg in &pkgs {
        if !sv_installed(pkg) {
            println!("Installing {pkg}...");
            let _ = privileged(&["xbps-install", "-Sy", pkg]);
        }
    }
    let mut applied_files = Vec::new();
    let _ = fs::create_dir_all(backups_dir());
    for rf in files {
        let mut content = Vec::new();
        if !rf.file.content.is_empty() {
            content = rf.file.content.as_bytes().to_vec();
        } else if !rf.file.source.is_empty() {
            for c in [
                rf.file.source.clone(),
                format!("../{}", rf.file.source),
                format!("../../{}", rf.file.source),
            ] {
                if let Ok(data) = fs::read(&c) {
                    content = data;
                    break;
                }
            }
        }
        if content.is_empty() {
            continue;
        }
        let mut backup_path = String::new();
        if let Ok(orig) = fs::read(&rf.file.target) {
            let safe = rf.file.target.trim_start_matches('/').replace('/', "_");
            backup_path = Path::new(&backups_dir())
                .join(format!("{safe}.bak"))
                .to_string_lossy()
                .into();
            if !Path::new(&backup_path).exists() {
                let _ = fs::write(&backup_path, orig);
            }
        }
        if let Some(parent) = Path::new(&rf.file.target).parent() {
            let _ = fs::create_dir_all(parent);
        }
        if quirk_write_privileged(&rf.file.target, &content).is_ok() {
            println!(
                "Laid down {} (from [{}] {}): {}",
                rf.file.target,
                rf.from_layer.as_str(),
                rf.from_quirk_id,
                rf.file.reason
            );
            applied_files.push(AppliedFileInfo {
                target: rf.file.target,
                kind: rf.file.kind,
                from_quirk: rf.from_quirk_id,
                reason: rf.file.reason,
                backup_path,
            });
        }
    }
    if !params.is_empty() {
        apply_grub_kernel_parameters(&params);
    }
    let _ = privileged(&["udevadm", "control", "--reload-rules"]);
    let _ = privileged(&["udevadm", "trigger"]);
    let applied_layers: Vec<AppliedLayerInfo> = layers
        .iter()
        .map(|m| AppliedLayerInfo {
            id: m.def.id.clone(),
            name: m.def.name.clone(),
            layer: m.layer.as_str().to_string(),
            reasons: m.reasons.clone(),
        })
        .collect();
    let state = AppliedState {
        applied_at: utc_rfc3339(),
        layers: applied_layers.clone(),
        files: applied_files,
        kernel_parameters: params,
        packages: pkgs,
        services: svcs,
    };
    if let Some(parent) = Path::new(&applied_state_json()).parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(data) = serde_json::to_string_pretty(&state) {
        let _ = fs::write(applied_state_json(), data);
    }
    if let Some(last) = applied_layers.last() {
        let _ = fs::write(legacy_applied(), format!("{}\n", last.id));
    }
    println!("Successfully applied hardware quirks.");
    EXIT_OK
}

fn run_quirks_remove(_args: &[String]) -> i32 {
    let Some(state) = get_applied_state() else {
        println!("No hardware quirks are currently applied.");
        return EXIT_OK;
    };
    println!(
        "Reverting {} applied hardware quirk layer(s)...",
        state.layers.len()
    );
    for f in &state.files {
        if !f.backup_path.is_empty() && Path::new(&f.backup_path).exists() {
            let _ = privileged(&["cp", &f.backup_path, &f.target]);
            let _ = privileged(&["rm", "-f", &f.backup_path]);
            println!("Restored {} from backup", f.target);
            continue;
        }
        let legacy = format!("{}.toren-quirk-bak", f.target);
        if Path::new(&legacy).exists() {
            let _ = privileged(&["cp", &legacy, &f.target]);
            let _ = privileged(&["rm", "-f", &legacy]);
            println!("Restored {} from backup", f.target);
            continue;
        }
        let _ = privileged(&["rm", "-f", &f.target]);
        println!("Removed {}", f.target);
    }
    if !state.kernel_parameters.is_empty() {
        remove_grub_kernel_parameters(&state.kernel_parameters);
    }
    let _ = privileged(&["udevadm", "control", "--reload-rules"]);
    let _ = privileged(&["udevadm", "trigger"]);
    let _ = fs::remove_file(applied_state_json());
    let _ = fs::remove_file(legacy_applied());
    println!("Hardware quirks removed.");
    EXIT_OK
}

pub fn update_grub_cmdline_params(content: &str, params: &[String], add: bool) -> String {
    let re = Regex::new(r#"(?m)^(GRUB_CMDLINE_LINUX_DEFAULT=")([^"]*)(")"#).expect("grub cmdline");
    re.replace_all(content, |caps: &regex::Captures| {
        let mut opts: Vec<String> = caps[2].split_whitespace().map(|s| s.to_string()).collect();
        if add {
            for p in params {
                if !opts.iter().any(|o| o == p) {
                    opts.push(p.clone());
                }
            }
        } else {
            opts.retain(|o| !params.iter().any(|p| p == o));
        }
        format!("{}{}{}", &caps[1], opts.join(" "), &caps[3])
    })
    .into_owned()
}

fn quirk_write_privileged(target: &str, data: &[u8]) -> Result<(), String> {
    let dir = std::env::temp_dir().join(format!(
        "toren-quirk-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let tmp = dir.join(Path::new(target).file_name().unwrap_or_default());
    fs::write(&tmp, data).map_err(|e| e.to_string())?;
    let result = privileged(&["cp", tmp.to_str().unwrap_or(""), target]);
    let _ = fs::remove_dir_all(&dir);
    result
}

fn apply_grub_kernel_parameters(params: &[String]) {
    let Ok(content) = fs::read_to_string(grub_default()) else {
        return;
    };
    let updated = update_grub_cmdline_params(&content, params, true);
    if updated != content && quirk_write_privileged(&grub_default(), updated.as_bytes()).is_ok() {
        let _ = privileged(&["update-grub"]);
    }
}

fn remove_grub_kernel_parameters(params: &[String]) {
    let Ok(content) = fs::read_to_string(grub_default()) else {
        return;
    };
    let updated = update_grub_cmdline_params(&content, params, false);
    if updated != content && quirk_write_privileged(&grub_default(), updated.as_bytes()).is_ok() {
        let _ = privileged(&["update-grub"]);
    }
}

fn utc_rfc3339() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0) as libc::time_t;
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    unsafe { libc::gmtime_r(&secs, &mut tm) };
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z",
        tm.tm_year + 1900,
        tm.tm_mon + 1,
        tm.tm_mday,
        tm.tm_hour,
        tm.tm_min,
        tm.tm_sec
    )
}
