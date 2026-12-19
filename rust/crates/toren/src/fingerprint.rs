//! `toren fingerprint` — reader, enrolment, and PAM authentication.

use std::env;
use std::fs;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::Mutex;

use regex::Regex;

use crate::helpers::{EXIT_FAIL, EXIT_OK, EXIT_USAGE};
use crate::sys::{run_privileged, sv_installed, SV_DEFINITIONS, SV_ENABLED};

pub const FINGERPRINT_USAGE: &str = r#"Usage: toren fingerprint [status | enroll | verify | enable | disable]
       toren enable fingerprint | toren disable fingerprint

Manages optional fingerprint authentication.

  status    show reader detection, enrolment status, service, and PAM configuration
  enroll    enroll a fingerprint with fprintd-enroll (activates PAM once enrolled)
  verify    verify an enrolled fingerprint with fprintd-verify
  enable    install fprintd/libfprint and enable the service (activates PAM if enrolled)
  disable   remove fingerprint from PAM (restores byte-for-byte) and stop service
"#;

const FPRINT_BLOCK_BEGIN: &str = "# BEGIN ASURA FINGERPRINT";
const FPRINT_BLOCK_LINE: &str = "auth sufficient pam_fprintd.so";
const FPRINT_BLOCK_END: &str = "# END ASURA FINGERPRINT";

static PAM_SUDO: Mutex<String> = Mutex::new(String::new());
static PAM_HYPRLOCK: Mutex<String> = Mutex::new(String::new());
static PAM_POLKIT: Mutex<String> = Mutex::new(String::new());
static PRIV: Mutex<Option<fn(&[&str]) -> Result<(), String>>> = Mutex::new(None);
static EXEC: Mutex<Option<fn(&str, &[&str]) -> Result<Vec<u8>, String>>> = Mutex::new(None);
static INSTALLED: Mutex<Option<fn(&str) -> bool>> = Mutex::new(None);

pub fn set_fprint_pam_paths(sudo: &str, hyprlock: &str, polkit: &str) {
    *PAM_SUDO.lock().unwrap_or_else(|e| e.into_inner()) = sudo.to_string();
    *PAM_HYPRLOCK.lock().unwrap_or_else(|e| e.into_inner()) = hyprlock.to_string();
    *PAM_POLKIT.lock().unwrap_or_else(|e| e.into_inner()) = polkit.to_string();
}

pub fn set_fprint_privileged(f: Option<fn(&[&str]) -> Result<(), String>>) {
    *PRIV.lock().unwrap_or_else(|e| e.into_inner()) = f;
}

pub fn set_fprint_command_exec(f: Option<fn(&str, &[&str]) -> Result<Vec<u8>, String>>) {
    *EXEC.lock().unwrap_or_else(|e| e.into_inner()) = f;
}

pub fn set_fprint_installed(f: Option<fn(&str) -> bool>) {
    *INSTALLED.lock().unwrap_or_else(|e| e.into_inner()) = f;
}

fn pam_sudo() -> String {
    let v = PAM_SUDO.lock().unwrap_or_else(|e| e.into_inner()).clone();
    if v.is_empty() {
        "/etc/pam.d/sudo".into()
    } else {
        v
    }
}
fn pam_hyprlock() -> String {
    let v = PAM_HYPRLOCK.lock().unwrap_or_else(|e| e.into_inner()).clone();
    if v.is_empty() {
        "/etc/pam.d/hyprlock".into()
    } else {
        v
    }
}
fn pam_polkit() -> String {
    let v = PAM_POLKIT.lock().unwrap_or_else(|e| e.into_inner()).clone();
    if v.is_empty() {
        "/etc/pam.d/polkit-1".into()
    } else {
        v
    }
}

fn fprint_privileged(args: &[&str]) -> Result<(), String> {
    if let Some(f) = *PRIV.lock().unwrap_or_else(|e| e.into_inner()) {
        return f(args);
    }
    run_privileged(args)
}

fn fprint_command_exec(name: &str, args: &[&str]) -> Result<Vec<u8>, String> {
    if let Some(f) = *EXEC.lock().unwrap_or_else(|e| e.into_inner()) {
        return f(name, args);
    }
    Command::new(name)
        .args(args)
        .output()
        .map(|o| o.stdout.into_iter().chain(o.stderr).collect())
        .map_err(|e| e.to_string())
}

fn fprint_installed(pkg: &str) -> bool {
    if let Some(f) = *INSTALLED.lock().unwrap_or_else(|e| e.into_inner()) {
        return f(pkg);
    }
    sv_installed(pkg)
}

fn pam_password_line_re() -> Regex {
    Regex::new(
        r#"(?m)^([ \t]*(?:auth\s+(?:(?:sufficient|required|requisite|include)\s+\S+|\[[^\]]+\]\s+pam_unix\.so)|@include\s+(?:common-auth|system-auth)).*)$"#,
    )
    .expect("pam password line")
}

pub struct PamBlock {
    pub begin: &'static str,
    pub end: &'static str,
    pub lines: &'static [&'static str],
    pub backup_suffix: &'static str,
}

impl PamBlock {
    fn text(&self) -> String {
        format!("{}\n{}\n{}\n", self.begin, self.lines.join("\n"), self.end)
    }

    pub fn inject(&self, content: &str) -> String {
        if content.contains(self.begin) {
            return content.to_string();
        }
        if let Some(m) = pam_password_line_re().find(content) {
            format!("{}{}{}", &content[..m.start()], self.text(), &content[m.start()..])
        } else {
            format!("{}{content}", self.text())
        }
    }

    pub fn remove(&self, content: &str) -> String {
        if !content.contains(self.begin) {
            return content.to_string();
        }
        let re = Regex::new(&format!(
            r"(?s){}\r?\n.*?{}\r?\n?",
            regex::escape(self.begin),
            regex::escape(self.end)
        ))
        .expect("pam block");
        re.replace_all(content, "").into_owned()
    }

    pub fn apply(&self, path: &str) -> Result<(), String> {
        let data = match fs::read(path) {
            Ok(d) => d,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(err) => return Err(err.to_string()),
        };
        let orig = String::from_utf8_lossy(&data).into_owned();
        if orig.contains(self.begin) {
            return Ok(());
        }
        let tmp_dir = env::temp_dir().join(format!("toren-pam-{}", std::process::id()));
        fs::create_dir_all(&tmp_dir).map_err(|e| format!("creating staging dir: {e}"))?;
        let backup = format!("{path}{}", self.backup_suffix);
        if !Path::new(&backup).exists() {
            if fs::write(&backup, &data).is_err() {
                let tmp_bak = tmp_dir.join(Path::new(&backup).file_name().unwrap_or_default());
                if fs::write(&tmp_bak, &data).is_ok() {
                    let _ = fprint_privileged(&["cp", tmp_bak.to_str().unwrap_or(""), &backup]);
                }
            }
        }
        let tmp = tmp_dir.join(Path::new(path).file_name().unwrap_or_default());
        fs::write(&tmp, self.inject(&orig)).map_err(|e| format!("writing temp PAM file: {e}"))?;
        let result = fprint_privileged(&["cp", tmp.to_str().unwrap_or(""), path])
            .map_err(|e| format!("updating {path}: {e}"));
        let _ = fs::remove_dir_all(&tmp_dir);
        result
    }

    pub fn revert(&self, path: &str) -> Result<(), String> {
        let data = match fs::read(path) {
            Ok(d) => d,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(err) => return Err(err.to_string()),
        };
        let orig = String::from_utf8_lossy(&data).into_owned();
        if !orig.contains(self.begin) {
            return Ok(());
        }
        let cleaned = self.remove(&orig);
        let backup = format!("{path}{}", self.backup_suffix);
        if let Ok(backup_data) = fs::read(&backup) {
            if backup_data == cleaned.as_bytes() {
                fprint_privileged(&["cp", &backup, path])
                    .map_err(|e| format!("restoring {path} from backup: {e}"))?;
                let _ = fprint_privileged(&["rm", "-f", &backup]);
                return Ok(());
            }
        }
        let tmp_dir = env::temp_dir().join(format!("toren-pam-revert-{}", std::process::id()));
        fs::create_dir_all(&tmp_dir).map_err(|e| format!("creating staging dir: {e}"))?;
        let tmp = tmp_dir.join(Path::new(path).file_name().unwrap_or_default());
        fs::write(&tmp, cleaned.as_bytes()).map_err(|e| e.to_string())?;
        fprint_privileged(&["cp", tmp.to_str().unwrap_or(""), path])
            .map_err(|e| format!("updating {path}: {e}"))?;
        if Path::new(&backup).exists() {
            let _ = fprint_privileged(&["rm", "-f", &backup]);
        }
        let _ = fs::remove_dir_all(&tmp_dir);
        Ok(())
    }
}

fn fprint_pam_block() -> PamBlock {
    PamBlock {
        begin: FPRINT_BLOCK_BEGIN,
        end: FPRINT_BLOCK_END,
        lines: &[FPRINT_BLOCK_LINE],
        backup_suffix: ".toren-fprint-bak",
    }
}

pub fn inject_pam_block(content: &str) -> String {
    fprint_pam_block().inject(content)
}

pub fn remove_pam_block(content: &str) -> String {
    fprint_pam_block().remove(content)
}

pub fn apply_pam_to_target(path: &str) -> Result<(), String> {
    fprint_pam_block().apply(path)
}

pub fn revert_pam_from_target(path: &str) -> Result<(), String> {
    fprint_pam_block().revert(path)
}

pub fn target_pam_files() -> Vec<String> {
    vec![pam_sudo(), pam_hyprlock(), pam_polkit()]
}

pub fn fprint_block_begin() -> &'static str {
    FPRINT_BLOCK_BEGIN
}

pub fn fprint_block_line() -> &'static str {
    FPRINT_BLOCK_LINE
}

pub fn fprint_block_end() -> &'static str {
    FPRINT_BLOCK_END
}

pub fn has_supported_fingerprint_reader() -> (bool, String) {
    if let Ok(out) = fprint_command_exec("fprintd-list", &[]) {
        let out_str = String::from_utf8_lossy(&out).trim().to_string();
        if !out_str.is_empty() && !out_str.to_ascii_lowercase().contains("no devices available") {
            for line in out_str.lines() {
                if line.to_ascii_lowercase().contains("device") {
                    return (true, line.trim().to_string());
                }
            }
            return (true, out_str.lines().next().unwrap_or("").to_string());
        }
    }
    let known = ["06cb", "27c6", "04f3", "138a", "2808", "1c7a", "0bda"];
    if let Ok(out) = fprint_command_exec("lsusb", &[]) {
        for line in String::from_utf8_lossy(&out).lines() {
            let lower = line.to_ascii_lowercase();
            if lower.contains("fingerprint") || lower.contains("biometric") {
                return (true, line.trim().to_string());
            }
            for vendor in known {
                if lower.contains(&format!("id {vendor}:"))
                    && (lower.contains("sensor") || lower.contains("reader") || lower.contains("fingerprint"))
                {
                    return (true, line.trim().to_string());
                }
            }
        }
    }
    if let Ok(entries) = fs::read_dir("/sys/bus/usb/devices") {
        for entry in entries.flatten() {
            let prod = entry.path().join("product");
            if let Ok(bytes) = fs::read(&prod) {
                let prod_str = String::from_utf8_lossy(&bytes).to_ascii_lowercase();
                if prod_str.contains("fingerprint") || prod_str.contains("biometric") {
                    return (true, String::from_utf8_lossy(&bytes).trim().to_string());
                }
            }
        }
    }
    (false, "no supported fingerprint reader found on this machine".into())
}

fn is_fingerprint_enrolled(user: &str) -> bool {
    let mut user = user.to_string();
    if user.is_empty() {
        user = env::var("USER").unwrap_or_else(|_| env::var("LOGNAME").unwrap_or_default());
    }
    if user.is_empty() {
        return false;
    }
    for dir in ["/var/lib/fprint", "/var/lib/fprintd"] {
        if let Ok(entries) = fs::read_dir(Path::new(dir).join(&user)) {
            if entries.flatten().next().is_some() {
                return true;
            }
        }
    }
    let Ok(out) = fprint_command_exec("fprintd-list", &[&user]) else {
        return false;
    };
    let out_str = String::from_utf8_lossy(&out);
    for kw in [
        "right-thumb",
        "right-index-finger",
        "right-middle-finger",
        "right-ring-finger",
        "right-little-finger",
        "left-thumb",
        "left-index-finger",
        "left-middle-finger",
        "left-ring-finger",
        "left-little-finger",
    ] {
        if out_str.contains(kw) {
            return true;
        }
    }
    out_str.to_ascii_lowercase().contains("enrolled: yes")
}

fn is_pam_configured() -> bool {
    target_pam_files().iter().any(|target| {
        fs::read_to_string(target)
            .map(|d| d.contains(FPRINT_BLOCK_BEGIN))
            .unwrap_or(false)
    })
}

fn run_fingerprint_status() -> i32 {
    println!("Fingerprint Status:");
    println!();
    let (has_reader, desc) = has_supported_fingerprint_reader();
    if has_reader {
        println!("  Reader:      OK ({desc})");
    } else {
        println!("  Reader:      None ({desc})");
    }
    println!(
        "  Packages:    fprintd={}, libfprint={}",
        fprint_installed("fprintd"),
        fprint_installed("libfprint")
    );
    let service_linked = Path::new(SV_ENABLED).join("fprintd").symlink_metadata().is_ok();
    println!("  Service:     fprintd running={service_linked}");
    let current_user = env::var("USER").unwrap_or_default();
    let enrolled = is_fingerprint_enrolled(&current_user);
    println!("  Enrolled:    {enrolled} (user: {current_user})");
    let pam_active = is_pam_configured();
    println!("  PAM Auth:    configured={pam_active} (sudo, hyprlock, polkit)");
    println!();
    if pam_active && !fprint_installed("fprintd") {
        println!("  WARNING: PAM has fingerprint authentication configured but fprintd is missing!");
        println!("           Run 'toren disable fingerprint' to restore PAM safely.");
    } else if has_reader && !enrolled {
        println!("  Ready to enroll. Run 'toren fingerprint enroll' to record a finger.");
    } else if enrolled && !pam_active {
        println!("  Enrolled but PAM is off. Run 'toren enable fingerprint' to activate.");
    }
    EXIT_OK
}

pub fn run_fingerprint_enable() -> i32 {
    let (has_reader, desc) = has_supported_fingerprint_reader();
    if !has_reader {
        eprintln!("toren enable fingerprint: refused — {desc}");
        return EXIT_FAIL;
    }
    for pkg in ["fprintd", "libfprint"] {
        if !fprint_installed(pkg) {
            println!("installing {pkg}...");
            if let Err(err) = fprint_privileged(&["xbps-install", "-Sy", pkg]) {
                eprintln!("toren enable fingerprint: installing {pkg}: {err}");
                return EXIT_FAIL;
            }
        }
    }
    let def = Path::new(SV_DEFINITIONS).join("fprintd");
    let link = Path::new(SV_ENABLED).join("fprintd");
    if def.exists() && link.symlink_metadata().is_err() {
        if let Err(err) = fprint_privileged(&["ln", "-s", def.to_str().unwrap_or(""), link.to_str().unwrap_or("")]) {
            eprintln!("toren enable fingerprint: linking service: {err}");
        }
    }
    let current_user = env::var("USER").unwrap_or_default();
    if !is_fingerprint_enrolled(&current_user) {
        println!("Fingerprint daemon enabled successfully.");
        println!("Note: PAM has NOT been modified because no fingerprint is enrolled yet.");
        println!("Run 'toren fingerprint enroll' to record your fingerprint and activate PAM login.");
        return EXIT_OK;
    }
    for target in target_pam_files() {
        if let Err(err) = apply_pam_to_target(&target) {
            eprintln!("toren enable fingerprint: configuring {target}: {err}");
            return EXIT_FAIL;
        }
    }
    println!("Fingerprint authentication enabled successfully for sudo, hyprlock, and polkit.");
    EXIT_OK
}

pub fn run_fingerprint_disable() -> i32 {
    for target in target_pam_files() {
        if let Err(err) = revert_pam_from_target(&target) {
            eprintln!("toren disable fingerprint: reverting {target}: {err}");
            return EXIT_FAIL;
        }
    }
    let link = Path::new(SV_ENABLED).join("fprintd");
    if link.symlink_metadata().is_ok() {
        let _ = fprint_privileged(&["rm", "-f", link.to_str().unwrap_or("")]);
    }
    println!("Fingerprint authentication disabled and PAM restored byte-for-byte.");
    EXIT_OK
}

fn run_fingerprint_enroll(args: &[String]) -> i32 {
    let (has_reader, desc) = has_supported_fingerprint_reader();
    if !has_reader {
        eprintln!("toren fingerprint enroll: refused — {desc}");
        return EXIT_FAIL;
    }
    if !fprint_installed("fprintd") {
        println!("installing fprintd and libfprint...");
        if let Err(err) = fprint_privileged(&["xbps-install", "-Sy", "fprintd", "libfprint"]) {
            eprintln!("toren fingerprint enroll: {err}");
            return EXIT_FAIL;
        }
    }
    let def = Path::new(SV_DEFINITIONS).join("fprintd");
    let link = Path::new(SV_ENABLED).join("fprintd");
    if def.exists() && link.symlink_metadata().is_err() {
        let _ = fprint_privileged(&["ln", "-s", def.to_str().unwrap_or(""), link.to_str().unwrap_or("")]);
    }
    println!("Place your finger on the fingerprint reader when prompted...");
    let mut cmd = Command::new("fprintd-enroll");
    cmd.args(args)
        .stdin(Stdio::inherit())
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit());
    if let Err(err) = cmd.status() {
        eprintln!("toren fingerprint enroll: enrolment failed: {err}");
        return EXIT_FAIL;
    }
    let current_user = env::var("USER").unwrap_or_default();
    if is_fingerprint_enrolled(&current_user) {
        println!("\nEnrolment successful! Activating PAM for sudo, lock screen, and polkit...");
        for target in target_pam_files() {
            if let Err(err) = apply_pam_to_target(&target) {
                eprintln!("toren fingerprint: warning: configuring {target}: {err}");
            }
        }
        println!("Fingerprint login is now active.");
    }
    EXIT_OK
}

fn run_fingerprint_verify(args: &[String]) -> i32 {
    println!("Swipe or touch the fingerprint reader to verify...");
    let mut cmd = Command::new("fprintd-verify");
    cmd.args(args)
        .stdin(Stdio::inherit())
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit());
    match cmd.status() {
        Ok(s) if s.success() => {
            println!("Fingerprint verified successfully!");
            EXIT_OK
        }
        Ok(s) => {
            eprintln!("verification failed: exit {}", s.code().unwrap_or(1));
            EXIT_FAIL
        }
        Err(err) => {
            eprintln!("verification failed: {err}");
            EXIT_FAIL
        }
    }
}

pub fn toren_fingerprint(args: &[String]) -> i32 {
    if args.is_empty() || args[0] == "status" {
        return run_fingerprint_status();
    }
    match args[0].as_str() {
        "enroll" => run_fingerprint_enroll(&args[1..]),
        "verify" => run_fingerprint_verify(&args[1..]),
        "enable" => run_fingerprint_enable(),
        "disable" => run_fingerprint_disable(),
        "-h" | "--help" | "help" => {
            print!("{FINGERPRINT_USAGE}");
            EXIT_OK
        }
        other => {
            eprint!("toren fingerprint: unknown verb {other:?}\n\n{FINGERPRINT_USAGE}");
            EXIT_USAGE
        }
    }
}
