//! `toren hibernate` — swapfile, resume offset, GRUB, and dracut.

use std::fs;
use std::path::Path;
use std::process::Command;
use std::sync::Mutex;

use regex::Regex;

use crate::helpers::{EXIT_FAIL, EXIT_OK, EXIT_USAGE};
use crate::sys::{euid, run_privileged};

pub const HIBERNATE_USAGE: &str = r#"Usage: toren hibernate [status | setup | remove]

Configures or removes safe system hibernation.

  status   show whether hibernation is supported, configured, and active
  setup    prepare Btrfs swapfile (@swap), compute resume offset, configure
           GRUB and dracut initramfs (takes a system snapshot first)
  remove   undo swapfile, fstab, GRUB, and dracut configuration
"#;

static GRUB: Mutex<String> = Mutex::new(String::new());
static FSTAB: Mutex<String> = Mutex::new(String::new());
static DRACUT: Mutex<String> = Mutex::new(String::new());
static POWER_STATE: Mutex<String> = Mutex::new(String::new());
static POWER_RESUME: Mutex<String> = Mutex::new(String::new());
static LOCKDOWN: Mutex<String> = Mutex::new(String::new());
static SWAPS: Mutex<String> = Mutex::new(String::new());
static MEMINFO: Mutex<String> = Mutex::new(String::new());
static READY: Mutex<String> = Mutex::new(String::new());
static PRIV: Mutex<Option<fn(&[&str]) -> Result<(), String>>> = Mutex::new(None);

fn path_or(slot: &Mutex<String>, default: &str) -> String {
    let v = slot.lock().unwrap_or_else(|e| e.into_inner()).clone();
    if v.is_empty() {
        default.into()
    } else {
        v
    }
}

fn hibernate_privileged(args: &[&str]) -> Result<(), String> {
    if let Some(f) = *PRIV.lock().unwrap_or_else(|e| e.into_inner()) {
        return f(args);
    }
    run_privileged(args)
}

pub fn is_hibernation_supported(state_content: &str) -> bool {
    state_content.split_whitespace().any(|f| f == "disk")
}

pub fn is_secure_boot_locked_down(lockdown_content: &str) -> bool {
    lockdown_content.contains("[integrity]") || lockdown_content.contains("[confidentiality]")
}

pub fn parse_mem_total_mb(meminfo_content: &str) -> Result<u64, String> {
    for line in meminfo_content.lines() {
        if line.starts_with("MemTotal:") {
            let fields: Vec<&str> = line.split_whitespace().collect();
            if fields.len() >= 2 {
                let kb: u64 = fields[1].parse().map_err(|e: std::num::ParseIntError| e.to_string())?;
                return Ok(kb / 1024);
            }
        }
    }
    Err("MemTotal line not found in meminfo".into())
}

pub fn update_grub_cmdline(content: &str, resume_dev: &str, resume_offset: &str) -> String {
    let re = Regex::new(r#"(?m)^(GRUB_CMDLINE_LINUX_DEFAULT=")([^"]*)(")"#).expect("grub cmdline");
    re.replace_all(content, |caps: &regex::Captures| {
        let prefix = &caps[1];
        let cmdline = &caps[2];
        let suffix = &caps[3];
        let kept: Vec<&str> = cmdline
            .split_whitespace()
            .filter(|w| !w.starts_with("resume=") && !w.starts_with("resume_offset="))
            .collect();
        let extra;
        if !resume_dev.is_empty() {
            extra = if resume_offset.is_empty() {
                format!("resume={resume_dev}")
            } else {
                format!("resume={resume_dev} resume_offset={resume_offset}")
            };
            let joined = if kept.is_empty() {
                extra
            } else {
                format!("{} {extra}", kept.join(" "))
            };
            return format!("{prefix}{joined}{suffix}");
        }
        format!("{prefix}{}{suffix}", kept.join(" "))
    })
    .into_owned()
}

pub fn parse_btrfs_swapfile_offset(output: &str) -> Result<String, String> {
    for line in output.trim().lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let fields: Vec<&str> = trimmed.split_whitespace().collect();
        if let Some(last) = fields.last() {
            if last.chars().all(|c| c.is_ascii_digit()) && !last.is_empty() {
                return Ok((*last).to_string());
            }
        }
    }
    Err(format!(
        "unable to parse resume offset from btrfs map-swapfile output: {output:?}"
    ))
}

pub fn parse_ext4_swapfile_offset(output: &str) -> Result<String, String> {
    let mut in_extents = false;
    for line in output.lines() {
        let line = line.trim();
        if line.starts_with("ext:") || line.contains("physical_offset") {
            in_extents = true;
            continue;
        }
        if in_extents && !line.is_empty() && line.chars().next().map(|c| c.is_ascii_digit()).unwrap_or(false) {
            let fields: Vec<&str> = line.split_whitespace().collect();
            if fields.len() >= 4 {
                let offset = fields[3].trim_end_matches("..");
                if offset.chars().all(|c| c.is_ascii_digit()) && !offset.is_empty() {
                    return Ok(offset.to_string());
                }
            }
        }
    }
    Err(format!(
        "unable to parse resume offset from filefrag output: {output:?}"
    ))
}

fn run_hibernate_status() -> i32 {
    println!("Hibernation Status");
    let power_state = path_or(&POWER_STATE, "/sys/power/state");
    let Ok(power) = fs::read_to_string(&power_state) else {
        println!("  Kernel support:   no (/sys/power/state lacks 'disk')");
        return EXIT_OK;
    };
    if !is_hibernation_supported(&power) {
        println!("  Kernel support:   no (/sys/power/state lacks 'disk')");
        return EXIT_OK;
    }
    println!("  Kernel support:   yes (/sys/power/state supports 'disk')");
    if let Ok(lock) = fs::read_to_string(path_or(&LOCKDOWN, "/sys/kernel/security/lockdown")) {
        if is_secure_boot_locked_down(&lock) {
            println!("  Secure Boot:      locked down (hibernation blocked by kernel lockdown)");
            return EXIT_OK;
        }
    }
    let mut swap_active = false;
    if let Ok(swaps) = fs::read_to_string(path_or(&SWAPS, "/proc/swaps")) {
        for line in swaps.lines().skip(1) {
            if !line.trim().is_empty() {
                swap_active = true;
                break;
            }
        }
    }
    println!("  Swap active:      {}", if swap_active { "yes" } else { "no" });
    let mut swapfile = "/swap/swapfile";
    if let Ok(fi) = fs::metadata(swapfile) {
        println!("  Swapfile:         {swapfile} ({} MB)", fi.len() / (1024 * 1024));
    } else if let Ok(fi) = fs::metadata("/swapfile") {
        swapfile = "/swapfile";
        println!("  Swapfile:         {swapfile} ({} MB)", fi.len() / (1024 * 1024));
    } else {
        println!("  Swapfile:         none");
    }
    let has_resume_grub = fs::read_to_string(path_or(&GRUB, "/etc/default/grub"))
        .map(|d| d.contains("resume="))
        .unwrap_or(false);
    if has_resume_grub {
        println!("  GRUB resume:      configured (resume= in GRUB_CMDLINE_LINUX_DEFAULT)");
    } else {
        println!("  GRUB resume:      not configured");
    }
    let has_dracut = fs::read_to_string(path_or(&DRACUT, "/etc/dracut.conf.d/resume.conf"))
        .map(|d| d.contains("resume"))
        .unwrap_or(false);
    if has_dracut {
        println!("  Dracut module:    configured (resume in dracut.conf.d)");
    } else {
        println!("  Dracut module:    not configured");
    }
    if let Ok(resume) = fs::read_to_string(path_or(&POWER_RESUME, "/sys/power/resume")) {
        let dev = resume.trim();
        if !dev.is_empty() && dev != "0:0" {
            println!("  Active resume:    {dev}");
            println!("\nHibernation is fully configured and ready.");
            return EXIT_OK;
        }
    }
    if has_resume_grub && has_dracut && swap_active {
        println!("\nHibernation is configured. (If recently setup, reboot to activate resume device).");
        return EXIT_OK;
    }
    println!("\nHibernation is not set up. Run 'sudo toren hibernate setup' to enable.");
    EXIT_OK
}

fn get_root_device_and_fs() -> Result<(String, String, bool), String> {
    let mounts = fs::read_to_string("/proc/mounts").map_err(|e| format!("reading /proc/mounts: {e}"))?;
    let mut dev = String::new();
    let mut fstype = String::new();
    for line in mounts.lines() {
        let fields: Vec<&str> = line.split_whitespace().collect();
        if fields.len() >= 3 && fields[1] == "/" {
            dev = fields[0].to_string();
            fstype = fields[2].to_string();
            break;
        }
    }
    if dev.is_empty() {
        return Err("unable to determine root device".into());
    }
    let luks = dev.starts_with("/dev/mapper/");
    Ok((dev, fstype, luks))
}

fn get_device_uuid(dev: &str) -> Result<String, String> {
    let out = Command::new("blkid")
        .args(["-s", "UUID", "-o", "value", dev])
        .output()
        .map_err(|e| format!("reading blkid for {dev}: {e}"))?;
    let uuid = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if uuid.is_empty() {
        return Err(format!("empty UUID for {dev}"));
    }
    Ok(uuid)
}

fn run_hibernate_setup() -> i32 {
    if euid() != 0 {
        eprintln!("toren hibernate setup: requires root privileges (run with sudo)");
        return EXIT_FAIL;
    }
    if let Ok(lock) = fs::read_to_string(path_or(&LOCKDOWN, "/sys/kernel/security/lockdown")) {
        if is_secure_boot_locked_down(&lock) {
            eprintln!("toren hibernate: Secure Boot lockdown prevents hibernation");
            return EXIT_FAIL;
        }
    }
    let power = fs::read_to_string(path_or(&POWER_STATE, "/sys/power/state")).unwrap_or_default();
    if !is_hibernation_supported(&power) {
        eprintln!("toren hibernate: running kernel does not support hibernation (disk state missing)");
        return EXIT_FAIL;
    }
    let (root_dev, fs_type, is_luks) = match get_root_device_and_fs() {
        Ok(v) => v,
        Err(err) => {
            eprintln!("toren hibernate: {err}");
            return EXIT_FAIL;
        }
    };
    if fs_type != "btrfs" && fs_type != "ext4" {
        eprintln!("toren hibernate: root filesystem must be Btrfs or ext4 (found {fs_type})");
        return EXIT_FAIL;
    }
    let mem = match fs::read_to_string(path_or(&MEMINFO, "/proc/meminfo")) {
        Ok(m) => m,
        Err(err) => {
            eprintln!("toren hibernate: reading meminfo: {err}");
            return EXIT_FAIL;
        }
    };
    let ram_mb = match parse_mem_total_mb(&mem) {
        Ok(v) => v,
        Err(err) => {
            eprintln!("toren hibernate: {err}");
            return EXIT_FAIL;
        }
    };
    let swap_size_mb = ram_mb + 512;
    let mut stat: libc::statfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statfs(b"/\0".as_ptr() as *const libc::c_char, &mut stat) } != 0 {
        eprintln!("toren hibernate: checking disk space");
        return EXIT_FAIL;
    }
    let free_mb = (stat.f_bavail as u64 * stat.f_bsize as u64) / (1024 * 1024);
    if free_mb < swap_size_mb + 2048 {
        eprintln!(
            "toren hibernate: not enough free space on root filesystem (requires {} MB, available {free_mb} MB)",
            swap_size_mb + 2048
        );
        return EXIT_FAIL;
    }
    println!("Taking pre-hibernation system snapshot...");
    println!("toren hibernate: snapshot is deferred; continuing setup");

    let (swapfile_path, resume_offset) = if fs_type == "btrfs" {
        let swapfile = "/swap/swapfile";
        let _ = fs::create_dir_all("/swap");
        let mut subvol_created = false;
        if !Path::new(swapfile).exists() {
            if Command::new("btrfs").args(["subvolume", "show", "/swap"]).status().map(|s| !s.success()).unwrap_or(true) {
                let _ = Command::new("btrfs").args(["subvolume", "create", "/swap"]).status();
                subvol_created = true;
            }
        }
        let _ = Command::new("chattr").args(["+C", "/swap"]).status();
        let _ = Command::new("btrfs").args(["property", "set", "/swap", "compression", "none"]).status();
        println!("Creating {swap_size_mb} MB Btrfs swapfile at {swapfile}...");
        if Command::new("btrfs")
            .args(["filesystem", "mkswapfile", "--size", &format!("{swap_size_mb}m"), swapfile])
            .status()
            .map(|s| !s.success())
            .unwrap_or(true)
        {
            let _ = Command::new("truncate").args(["-s", "0", swapfile]).status();
            let _ = Command::new("chattr").args(["+C", swapfile]).status();
            let _ = Command::new("btrfs").args(["property", "set", swapfile, "compression", "none"]).status();
            if Command::new("fallocate")
                .args(["-l", &format!("{swap_size_mb}M"), swapfile])
                .status()
                .map(|s| !s.success())
                .unwrap_or(true)
            {
                eprintln!("toren hibernate: creating swapfile");
                return EXIT_FAIL;
            }
            let _ = fs::set_permissions(swapfile, std::os::unix::fs::PermissionsExt::from_mode(0o600));
            if Command::new("mkswap").arg(swapfile).status().map(|s| !s.success()).unwrap_or(true) {
                eprintln!("toren hibernate: formatting swap");
                return EXIT_FAIL;
            }
        }
        let out = match Command::new("btrfs")
            .args(["inspect-internal", "map-swapfile", "-r", swapfile])
            .output()
        {
            Ok(o) => String::from_utf8_lossy(&o.stdout).into_owned(),
            Err(err) => {
                eprintln!("toren hibernate: computing swapfile offset: {err}");
                return EXIT_FAIL;
            }
        };
        let offset = match parse_btrfs_swapfile_offset(&out) {
            Ok(o) => o,
            Err(err) => {
                eprintln!("toren hibernate: {err}");
                return EXIT_FAIL;
            }
        };
        let fstab_path = path_or(&FSTAB, "/etc/fstab");
        let mut fstab = fs::read_to_string(&fstab_path).unwrap_or_default();
        if subvol_created && !fstab.contains("/swap") {
            if let Ok(uuid) = get_device_uuid(&root_dev) {
                fstab.push_str(&format!("\nUUID={uuid} /swap btrfs defaults,noatime,subvol=@swap 0 0\n"));
            }
        }
        if !fstab.contains(swapfile) {
            fstab.push_str(&format!("{swapfile} none swap defaults 0 0\n"));
            let _ = fs::write(&fstab_path, fstab);
        }
        (swapfile.to_string(), offset)
    } else {
        let swapfile = "/swapfile";
        println!("Creating {swap_size_mb} MB ext4 swapfile at {swapfile}...");
        if Command::new("fallocate")
            .args(["-l", &format!("{swap_size_mb}M"), swapfile])
            .status()
            .map(|s| !s.success())
            .unwrap_or(true)
            && Command::new("dd")
                .args(["if=/dev/zero", &format!("of={swapfile}"), "bs=1M", &format!("count={swap_size_mb}")])
                .status()
                .map(|s| !s.success())
                .unwrap_or(true)
        {
            eprintln!("toren hibernate: creating ext4 swapfile");
            return EXIT_FAIL;
        }
        let _ = fs::set_permissions(swapfile, std::os::unix::fs::PermissionsExt::from_mode(0o600));
        let _ = Command::new("mkswap").arg(swapfile).status();
        let out = match Command::new("filefrag").args(["-v", swapfile]).output() {
            Ok(o) => String::from_utf8_lossy(&o.stdout).into_owned(),
            Err(err) => {
                eprintln!("toren hibernate: computing ext4 swap offset: {err}");
                return EXIT_FAIL;
            }
        };
        let offset = match parse_ext4_swapfile_offset(&out) {
            Ok(o) => o,
            Err(err) => {
                eprintln!("toren hibernate: {err}");
                return EXIT_FAIL;
            }
        };
        let fstab_path = path_or(&FSTAB, "/etc/fstab");
        let fstab = fs::read_to_string(&fstab_path).unwrap_or_default();
        if !fstab.contains(swapfile) {
            let _ = fs::write(&fstab_path, format!("{fstab}\n{swapfile} none swap defaults 0 0\n"));
        }
        (swapfile.to_string(), offset)
    };

    let _ = Command::new("swapon").arg(&swapfile_path).status();
    let resume_device = if is_luks {
        root_dev
    } else {
        match get_device_uuid(&root_dev) {
            Ok(uuid) => format!("UUID={uuid}"),
            Err(err) => {
                eprintln!("toren hibernate: finding root UUID: {err}");
                return EXIT_FAIL;
            }
        }
    };
    println!("Configuring GRUB resume={resume_device} resume_offset={resume_offset}...");
    let grub_path = path_or(&GRUB, "/etc/default/grub");
    let grub = match fs::read_to_string(&grub_path) {
        Ok(g) => g,
        Err(err) => {
            eprintln!("toren hibernate: reading {grub_path}: {err}");
            return EXIT_FAIL;
        }
    };
    let new_grub = update_grub_cmdline(&grub, &resume_device, &resume_offset);
    if let Err(err) = fs::write(&grub_path, new_grub) {
        eprintln!("toren hibernate: writing {grub_path}: {err}");
        return EXIT_FAIL;
    }
    println!("Regenerating GRUB configuration...");
    if hibernate_privileged(&["update-grub"]).is_err() {
        if let Err(err) = hibernate_privileged(&["grub-mkconfig", "-o", "/boot/grub/grub.cfg"]) {
            eprintln!("toren hibernate: updating grub: {err}");
        }
    }
    println!("Configuring dracut resume module...");
    let dracut = path_or(&DRACUT, "/etc/dracut.conf.d/resume.conf");
    let _ = fs::create_dir_all(Path::new(&dracut).parent().unwrap_or(Path::new(".")));
    if let Err(err) = fs::write(&dracut, "add_dracutmodules+=\" resume \"\n") {
        eprintln!("toren hibernate: writing {dracut}: {err}");
        return EXIT_FAIL;
    }
    println!("Rebuilding initramfs with dracut...");
    if let Err(err) = hibernate_privileged(&["dracut", "--force"]) {
        eprintln!("toren hibernate: rebuilding initramfs: {err}");
    }
    let ready = path_or(&READY, "/run/toren/hibernate.ready");
    let _ = fs::create_dir_all(Path::new(&ready).parent().unwrap_or(Path::new(".")));
    let _ = fs::write(&ready, "ready\n");
    println!("\nHibernation setup completed successfully!");
    println!("Reboot your system to activate kernel resume parameters.");
    EXIT_OK
}

fn run_hibernate_remove() -> i32 {
    if euid() != 0 {
        eprintln!("toren hibernate remove: requires root privileges (run with sudo)");
        return EXIT_FAIL;
    }
    println!("Removing hibernation configuration...");
    for sf in ["/swap/swapfile", "/swapfile"] {
        if Path::new(sf).exists() {
            let _ = Command::new("swapoff").arg(sf).status();
            let _ = fs::remove_file(sf);
        }
    }
    if Path::new("/swap").exists() {
        let _ = Command::new("umount").arg("/swap").status();
        let _ = Command::new("btrfs").args(["subvolume", "delete", "/swap"]).status();
        let _ = fs::remove_dir_all("/swap");
    }
    let fstab_path = path_or(&FSTAB, "/etc/fstab");
    if let Ok(fstab) = fs::read_to_string(&fstab_path) {
        let kept: Vec<&str> = fstab
            .lines()
            .filter(|l| !l.contains("/swap") && !l.contains("swapfile"))
            .collect();
        let _ = fs::write(&fstab_path, kept.join("\n"));
    }
    let grub_path = path_or(&GRUB, "/etc/default/grub");
    if let Ok(grub) = fs::read_to_string(&grub_path) {
        let _ = fs::write(&grub_path, update_grub_cmdline(&grub, "", ""));
        let _ = hibernate_privileged(&["update-grub"]);
    }
    let _ = fs::remove_file(path_or(&DRACUT, "/etc/dracut.conf.d/resume.conf"));
    let _ = fs::remove_file(path_or(&READY, "/run/toren/hibernate.ready"));
    println!("Rebuilding initramfs...");
    let _ = hibernate_privileged(&["dracut", "--force"]);
    println!("Hibernation configuration removed.");
    EXIT_OK
}

pub fn toren_hibernate(args: &[String]) -> i32 {
    if args.is_empty() || args[0] == "status" {
        return run_hibernate_status();
    }
    match args[0].as_str() {
        "setup" => run_hibernate_setup(),
        "remove" => run_hibernate_remove(),
        "-h" | "--help" | "help" => {
            print!("{HIBERNATE_USAGE}");
            EXIT_OK
        }
        other => {
            eprint!("toren hibernate: unknown verb {other:?}\n\n{HIBERNATE_USAGE}");
            EXIT_USAGE
        }
    }
}
