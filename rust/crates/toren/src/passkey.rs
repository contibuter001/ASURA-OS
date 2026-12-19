//! `toren passkey` — sign in with a FIDO2 security key.

use std::env;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::Mutex;

use serde::Serialize;

use crate::helpers::{home_dir, look_path, EXIT_FAIL, EXIT_OK, EXIT_USAGE};
use crate::pamblock::PamBlock;
use crate::sys::run_privileged;

pub const PASSKEY_USAGE: &str = r#"Usage: toren passkey [status | list | add | remove <n|all> | enable | disable] [--login]

Sign in with a security key (YubiKey, SoloKey, Nitrokey or any FIDO2 key).
Your password always keeps working.

  status     show the keys you have and where they are accepted (--json for scripts)
  list       number the keys you have added
  add        record a new key: plug it in and touch it when it blinks
  remove N   forget key N (from list); "remove all" forgets every key
  enable     accept your keys for sudo and admin prompts (on after the first add)
  disable    stop accepting keys anywhere and restore PAM byte for byte

  --login    with add or enable: also accept the key on the login screen
             with disable: stop accepting it on the login screen only

Once enabled, the lock screen accepts your keys too.
"#;

const PASSKEY_BLOCK_BEGIN: &str = "# BEGIN TOREN PASSKEY";
const PASSKEY_BLOCK_LINE: &str = "auth sufficient pam_u2f.so cue nouserok";
const PASSKEY_BLOCK_END: &str = "# END TOREN PASSKEY";

static PAM_SUDO: Mutex<String> = Mutex::new(String::new());
static PAM_POLKIT: Mutex<String> = Mutex::new(String::new());
static PAM_GREETD: Mutex<String> = Mutex::new(String::new());
static MODULE: Mutex<String> = Mutex::new(String::new());
static PRIV: Mutex<Option<fn(&[&str]) -> Result<(), String>>> = Mutex::new(None);
static INSTALLED: Mutex<Option<fn() -> bool>> = Mutex::new(None);
static INSTALL: Mutex<Option<fn() -> Result<(), String>>> = Mutex::new(None);
static REGISTER: Mutex<Option<fn(&[&str]) -> Result<String, String>>> = Mutex::new(None);
static HOME: Mutex<Option<fn() -> String>> = Mutex::new(None);
static USER: Mutex<Option<fn() -> String>> = Mutex::new(None);

pub fn set_passkey_pam_paths(sudo: &str, polkit: &str, greetd: &str) {
    *PAM_SUDO.lock().unwrap_or_else(|e| e.into_inner()) = sudo.to_string();
    *PAM_POLKIT.lock().unwrap_or_else(|e| e.into_inner()) = polkit.to_string();
    *PAM_GREETD.lock().unwrap_or_else(|e| e.into_inner()) = greetd.to_string();
}

pub fn set_passkey_module(path: &str) {
    *MODULE.lock().unwrap_or_else(|e| e.into_inner()) = path.to_string();
}

pub fn set_passkey_privileged(f: Option<fn(&[&str]) -> Result<(), String>>) {
    *PRIV.lock().unwrap_or_else(|e| e.into_inner()) = f;
    crate::pamblock::set_pamblock_privileged(f);
}

pub fn set_passkey_installed(f: Option<fn() -> bool>) {
    *INSTALLED.lock().unwrap_or_else(|e| e.into_inner()) = f;
}

pub fn set_passkey_install(f: Option<fn() -> Result<(), String>>) {
    *INSTALL.lock().unwrap_or_else(|e| e.into_inner()) = f;
}

pub fn set_passkey_register(f: Option<fn(&[&str]) -> Result<String, String>>) {
    *REGISTER.lock().unwrap_or_else(|e| e.into_inner()) = f;
}

pub fn set_passkey_home(f: Option<fn() -> String>) {
    *HOME.lock().unwrap_or_else(|e| e.into_inner()) = f;
}

pub fn set_passkey_user(f: Option<fn() -> String>) {
    *USER.lock().unwrap_or_else(|e| e.into_inner()) = f;
}

fn pam_sudo() -> String {
    let v = PAM_SUDO.lock().unwrap_or_else(|e| e.into_inner()).clone();
    if v.is_empty() {
        "/etc/pam.d/sudo".into()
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

fn pam_greetd() -> String {
    let v = PAM_GREETD.lock().unwrap_or_else(|e| e.into_inner()).clone();
    if v.is_empty() {
        "/etc/pam.d/greetd".into()
    } else {
        v
    }
}

fn module_path() -> String {
    let v = MODULE.lock().unwrap_or_else(|e| e.into_inner()).clone();
    if v.is_empty() {
        "/usr/lib/security/pam_u2f.so".into()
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

fn passkey_installed() -> bool {
    if let Some(f) = *INSTALLED.lock().unwrap_or_else(|e| e.into_inner()) {
        return f();
    }
    Path::new(&module_path()).exists() && look_path("pamu2fcfg").is_some()
}

fn passkey_install() -> Result<(), String> {
    if let Some(f) = *INSTALL.lock().unwrap_or_else(|e| e.into_inner()) {
        return f();
    }
    privileged(&["xbps-install", "-Sy", "pam-u2f"])
}

fn passkey_register(args: &[&str]) -> Result<String, String> {
    if let Some(f) = *REGISTER.lock().unwrap_or_else(|e| e.into_inner()) {
        return f(args);
    }
    let mut cmd = Command::new("pamu2fcfg");
    cmd.args(args)
        .stdin(Stdio::inherit())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit());
    let out = cmd.output().map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(format!("pamu2fcfg exited {}", out.status.code().unwrap_or(1)));
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

fn passkey_home() -> String {
    if let Some(f) = *HOME.lock().unwrap_or_else(|e| e.into_inner()) {
        return f();
    }
    home_dir()
}

fn passkey_user() -> String {
    if let Some(f) = *USER.lock().unwrap_or_else(|e| e.into_inner()) {
        return f();
    }
    if let Ok(v) = env::var("USER") {
        if !v.is_empty() {
            return v;
        }
    }
    env::var("LOGNAME").unwrap_or_default()
}

pub fn passkey_pam_block() -> PamBlock {
    PamBlock::new(
        PASSKEY_BLOCK_BEGIN,
        PASSKEY_BLOCK_END,
        &[PASSKEY_BLOCK_LINE],
        ".toren-passkey-bak",
    )
}

pub fn passkey_block_line() -> &'static str {
    PASSKEY_BLOCK_LINE
}

fn passkey_targets() -> Vec<String> {
    vec![pam_sudo(), pam_polkit()]
}

pub fn toren_passkey(args: &[String]) -> i32 {
    let mut login = false;
    let mut json_out = false;
    let mut rest = Vec::new();
    for a in args {
        match a.as_str() {
            "--login" => login = true,
            "--json" => json_out = true,
            _ => rest.push(a.clone()),
        }
    }
    let verb = rest.first().map(String::as_str).unwrap_or("status");
    let rest = if rest.is_empty() { &[][..] } else { &rest[1..] };
    match verb {
        "status" => run_passkey_status(json_out),
        "list" => run_passkey_list(),
        "add" => run_passkey_add(login),
        "remove" | "rm" => run_passkey_remove(rest),
        "enable" => run_passkey_enable(login),
        "disable" => run_passkey_disable(login),
        "-h" | "--help" | "help" => {
            print!("{PASSKEY_USAGE}");
            EXIT_OK
        }
        other => {
            eprintln!("toren passkey: unknown verb {other:?}\n\n{PASSKEY_USAGE}");
            EXIT_USAGE
        }
    }
}

fn passkey_file() -> Result<String, String> {
    let home = passkey_home();
    if home.is_empty() {
        return Err("cannot find your home directory".into());
    }
    Ok(Path::new(&home)
        .join(".config/Yubico/u2f_keys")
        .to_string_lossy()
        .into())
}

pub fn parse_passkeys(content: &str, name: &str) -> Vec<String> {
    for line in content.split('\n') {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let parts: Vec<&str> = line.split(':').collect();
        if parts.first().copied() != Some(name) {
            continue;
        }
        return parts[1..]
            .iter()
            .map(|c| c.trim().to_string())
            .filter(|c| !c.is_empty())
            .collect();
    }
    Vec::new()
}

pub fn write_passkeys(content: &str, name: &str, creds: &[String]) -> String {
    let mut out = Vec::new();
    let mut done = false;
    for line in content.trim_end_matches('\n').split('\n') {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if trimmed.split(':').next() == Some(name) && !trimmed.starts_with('#') {
            if !done && !creds.is_empty() {
                out.push(format!("{name}:{}", creds.join(":")));
            }
            done = true;
            continue;
        }
        out.push(line.to_string());
    }
    if !done && !creds.is_empty() {
        out.push(format!("{name}:{}", creds.join(":")));
    }
    if out.is_empty() {
        return String::new();
    }
    format!("{}\n", out.join("\n"))
}

fn read_passkeys() -> Result<(String, String, Vec<String>), String> {
    let path = passkey_file()?;
    let content = match fs::read_to_string(&path) {
        Ok(s) => s,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(err) => return Err(err.to_string()),
    };
    let creds = parse_passkeys(&content, &passkey_user());
    Ok((path, content, creds))
}

pub fn save_passkeys(path: &str, content: &str) -> Result<(), String> {
    if content.is_empty() {
        match fs::remove_file(path) {
            Ok(()) => return Ok(()),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(err) => return Err(err.to_string()),
        }
    }
    if let Some(parent) = Path::new(path).parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        let _ = fs::set_permissions(parent, fs::Permissions::from_mode(0o700));
    }
    let tmp = format!("{path}.tmp");
    fs::write(&tmp, content).map_err(|e| e.to_string())?;
    fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600)).map_err(|e| e.to_string())?;
    fs::rename(&tmp, path).map_err(|e| e.to_string())
}

pub fn passkey_label(cred: &str) -> String {
    let h = cred.split(',').next().unwrap_or(cred);
    if h.len() > 12 {
        h[..12].to_string()
    } else {
        h.to_string()
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct PasskeyState {
    pub installed: bool,
    pub keys: Vec<String>,
    pub sudo: bool,
    pub polkit: bool,
    pub login: bool,
    pub lock: bool,
}

pub fn current_passkey_state() -> PasskeyState {
    let b = passkey_pam_block();
    let creds = read_passkeys().map(|(_, _, c)| c).unwrap_or_default();
    let labels: Vec<String> = creds.iter().map(|c| passkey_label(c)).collect();
    let mut st = PasskeyState {
        installed: passkey_installed(),
        keys: labels,
        sudo: b.present(&pam_sudo()),
        polkit: b.present(&pam_polkit()),
        login: b.present(&pam_greetd()),
        lock: false,
    };
    st.lock = st.installed && !st.keys.is_empty() && (st.sudo || st.polkit);
    st
}

fn run_passkey_status(json_out: bool) -> i32 {
    let st = current_passkey_state();
    if json_out {
        println!("{}", serde_json::to_string(&st).unwrap_or_else(|_| "{}".into()));
        return EXIT_OK;
    }
    let yes = |b: bool| if b { "yes" } else { "no" };
    println!("Passkey sign-in");
    println!();
    println!(
        "  pam-u2f       {}",
        if st.installed {
            "installed"
        } else {
            "not installed (toren passkey add installs it)"
        }
    );
    println!("  keys          {}", st.keys.len());
    println!("  lock screen   {}", yes(st.lock));
    println!("  sudo          {}", yes(st.sudo));
    println!("  admin prompts {}", yes(st.polkit));
    println!("  login screen  {}", yes(st.login));
    if st.keys.is_empty() {
        println!();
        println!("  Plug in a security key and run 'toren passkey add'.");
    } else if (st.sudo || st.polkit || st.login) && !st.installed {
        println!();
        println!("  WARNING: PAM asks for a key but pam_u2f is missing. Run 'toren passkey disable'.");
    }
    EXIT_OK
}

fn run_passkey_list() -> i32 {
    let creds = match read_passkeys() {
        Ok((_, _, c)) => c,
        Err(err) => {
            eprintln!("toren passkey list: {err}");
            return EXIT_FAIL;
        }
    };
    if creds.is_empty() {
        println!("No security keys added. Run 'toren passkey add'.");
        return EXIT_OK;
    }
    for (i, c) in creds.iter().enumerate() {
        println!("  {}  key {}", i + 1, passkey_label(c));
    }
    EXIT_OK
}

fn apply_passkey_pam(targets: &[String]) -> Result<(), String> {
    let b = passkey_pam_block();
    for t in targets {
        b.apply(t).map_err(|e| format!("configuring {t}: {e}"))?;
    }
    Ok(())
}

fn revert_passkey_pam(targets: &[String]) -> Result<(), String> {
    let b = passkey_pam_block();
    for t in targets {
        b.revert(t).map_err(|e| format!("restoring {t}: {e}"))?;
    }
    Ok(())
}

fn run_passkey_add(login: bool) -> i32 {
    if !passkey_installed() {
        println!("installing pam-u2f...");
        if let Err(err) = passkey_install() {
            eprintln!("toren passkey add: installing pam-u2f: {err}");
            return EXIT_FAIL;
        }
    }
    let (path, content, mut creds) = match read_passkeys() {
        Ok(v) => v,
        Err(err) => {
            eprintln!("toren passkey add: {err}");
            return EXIT_FAIL;
        }
    };
    println!("Plug in your security key. When it blinks, touch it.");
    let out = match passkey_register(&["-n"]) {
        Ok(s) if !s.is_empty() => s,
        Ok(_) => {
            eprintln!("toren passkey add: no key was recorded: the key returned nothing");
            return EXIT_FAIL;
        }
        Err(err) => {
            eprintln!("toren passkey add: no key was recorded: {err}");
            return EXIT_FAIL;
        }
    };
    let added: Vec<String> = out
        .trim_matches(':')
        .split(':')
        .map(|c| c.trim().to_string())
        .filter(|c| !c.is_empty())
        .collect();
    for c in &added {
        for old in &creds {
            if passkey_label(old) == passkey_label(c) {
                println!("That key is already added.");
                return EXIT_OK;
            }
        }
    }
    creds.extend(added.iter().cloned());
    if let Err(err) = save_passkeys(&path, &write_passkeys(&content, &passkey_user(), &creds)) {
        eprintln!("toren passkey add: saving {path}: {err}");
        return EXIT_FAIL;
    }
    println!(
        "Key {} added ({} in total).",
        passkey_label(added.first().map(String::as_str).unwrap_or("")),
        creds.len()
    );
    run_passkey_enable(login)
}

fn run_passkey_remove(args: &[String]) -> i32 {
    if args.len() != 1 {
        eprintln!("toren passkey remove: name a key number from 'toren passkey list', or all");
        return EXIT_USAGE;
    }
    let (path, content, mut creds) = match read_passkeys() {
        Ok(v) => v,
        Err(err) => {
            eprintln!("toren passkey remove: {err}");
            return EXIT_FAIL;
        }
    };
    if creds.is_empty() {
        println!("No security keys to remove.");
        return EXIT_OK;
    }
    if args[0] == "all" {
        creds.clear();
    } else {
        let n: usize = match args[0].parse() {
            Ok(n) if n >= 1 && n <= creds.len() => n,
            _ => {
                eprintln!(
                    "toren passkey remove: there is no key {:?} (you have {})",
                    args[0],
                    creds.len()
                );
                return EXIT_USAGE;
            }
        };
        creds.remove(n - 1);
    }
    if let Err(err) = save_passkeys(&path, &write_passkeys(&content, &passkey_user(), &creds)) {
        eprintln!("toren passkey remove: saving {path}: {err}");
        return EXIT_FAIL;
    }
    if !creds.is_empty() {
        println!("Key removed. {} left.", creds.len());
        return EXIT_OK;
    }
    println!("All keys removed.");
    println!("Run 'toren passkey disable' to take the key step out of PAM as well.");
    EXIT_OK
}

fn run_passkey_enable(login: bool) -> i32 {
    let creds = match read_passkeys() {
        Ok((_, _, c)) => c,
        Err(err) => {
            eprintln!("toren passkey enable: {err}");
            return EXIT_FAIL;
        }
    };
    if creds.is_empty() {
        eprintln!("toren passkey enable: add a key first with 'toren passkey add'");
        return EXIT_FAIL;
    }
    if !passkey_installed() {
        eprintln!("toren passkey enable: pam-u2f is not installed; 'toren passkey add' installs it");
        return EXIT_FAIL;
    }
    let mut targets = passkey_targets();
    if login {
        targets.push(pam_greetd());
    }
    if let Err(err) = apply_passkey_pam(&targets) {
        eprintln!("toren passkey enable: {err}");
        return EXIT_FAIL;
    }
    let where_ = if login {
        "the login screen, the lock screen, sudo and admin prompts"
    } else {
        "the lock screen, sudo and admin prompts"
    };
    println!("Your security key now works on {where_}. Your password still works too.");
    EXIT_OK
}

fn run_passkey_disable(login: bool) -> i32 {
    let mut targets = passkey_targets();
    targets.push(pam_greetd());
    if login {
        targets = vec![pam_greetd()];
    }
    if let Err(err) = revert_passkey_pam(&targets) {
        eprintln!("toren passkey disable: {err}");
        return EXIT_FAIL;
    }
    if login {
        println!("The login screen no longer accepts a security key.");
    } else {
        println!("Security keys are no longer accepted anywhere. PAM is restored; your keys stay saved.");
    }
    EXIT_OK
}
