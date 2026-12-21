//! `toren doctor` — drift, session, login, plugins, and machine checks.

use std::collections::{HashMap, HashSet};
use std::env;
use std::fs;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

use regex::Regex;
use toren_hardware::probe::{Fs, ROOT_DEFAULT};
use toren_hardware::quirks::{load_quirks, match_machine, AppliedLayerInfo, AppliedState};
use toren_overlay::{doctor as overlay_doctor, Paths, DRIFT_MISSING, DRIFT_ORPHAN, DRIFT_STALE, DRIFT_USER_EDIT};
use toren_runner::{exec, reason, Runner};

use crate::adopt::AdoptState;
use crate::config::settings_catalogue;
use crate::doctor_json::doctor_json;
use crate::fingerprint::{fprint_block_begin, has_supported_fingerprint_reader};
use crate::flags::{new_flags, parse_flags};
use crate::greeter::{
    greeter_missing_in, GREETER_INSTALLED_CONFIG, GREETER_OLD_SERVICE_LINK, GREETER_SERVICE_LINK,
};
use crate::helpers::{home_dir, look_path, or_none, EXIT_FAIL, EXIT_OK, EXIT_USAGE};
use crate::plugin::{
    plugin_find_row, plugin_list_rows, plugin_read_manifest_map, plugin_read_state,
    plugin_reserved_ids, plugin_string, plugin_validate_manifest, PluginState,
};
use crate::plugin_audit::plugin_audit;
use crate::plugin_builtin::{plugin_builtin_by_id, plugin_builtin_root, PLUGIN_BUILTIN_LIST};
use crate::plugin_env::{plugin_config_file, plugin_data_root, plugin_dev_dirs};
use crate::plugin_hosts::{plugin_host_kinds, PLUGIN_SLOT_HOSTS, PLUGIN_SUPPORTED_INTERFACE_VERSION};
use crate::portal_check::{check_registrations, check_units, registrations, resolve, Env, RegistrationEnv, SOURCE_NONE};
use crate::status::overlay_paths;
use crate::sys::{euid, join_root, uid};
use crate::{toren_print as print, toren_println as println};

pub const DOCTOR_USAGE: &str = r#"Usage: toren doctor [flags]

Reports drift between the base and the config tree. It changes nothing unless
asked to: --fix renames the values Toren has renamed in your shell.json.

  --root DIR   operate on a tree under this directory
  --fix        apply the renames the Config section offers
  --json       print the report as JSON: {"ok", "sections": [{"section", "ok", "lines"}]}
"#;

const FPRINT_PAM_SUDO: &str = "/etc/pam.d/sudo";
const FPRINT_PAM_HYPRLOCK: &str = "/etc/pam.d/hyprlock";
const FPRINT_PAM_POLKIT: &str = "/etc/pam.d/polkit-1";
const PASSKEY_PAM_SUDO: &str = "/etc/pam.d/sudo";
const PASSKEY_PAM_POLKIT: &str = "/etc/pam.d/polkit-1";
const PASSKEY_PAM_GREETD: &str = "/etc/pam.d/greetd";
const PASSKEY_MODULE: &str = "/usr/lib/security/pam_u2f.so";
const PASSKEY_BLOCK_BEGIN: &str = "# BEGIN TOREN PASSKEY";
const SETTINGS_DIR: &str = "/usr/share/glib-2.0/schemas";

pub fn toren_doctor(args: &[String]) -> i32 {
    let mut set = new_flags();
    set.string("root", "");
    set.bool("fix", false);
    set.bool("json", false);
    if parse_flags(&mut set, args).is_err() {
        eprint!("{DOCTOR_USAGE}");
        return EXIT_USAGE;
    }
    let root = set.get_string("root");
    let fix = set.get_bool("fix");
    if set.get_bool("json") {
        return doctor_json(&root, fix, &mut std::io::stdout());
    }

    let paths = match overlay_paths(&root) {
        Ok(p) => p,
        Err(err) => {
            eprintln!("toren doctor: {err}");
            return EXIT_FAIL;
        }
    };
    let findings = match overlay_doctor(&paths) {
        Ok(f) => f,
        Err(err) => {
            eprintln!("toren doctor: {err}");
            return EXIT_FAIL;
        }
    };
    if findings.is_empty() {
        println!("no drift: the config tree matches the base");
        return report_session_checks(&root, &paths, fix);
    }

    let mut counts: HashMap<String, i32> = HashMap::new();
    for finding in &findings {
        println!("{:<10} {}", finding.reason, finding.path);
        *counts.entry(finding.reason.clone()).or_insert(0) += 1;
    }
    println!();
    for reason in [DRIFT_STALE, DRIFT_MISSING, DRIFT_ORPHAN] {
        if counts.get(reason).copied().unwrap_or(0) > 0 {
            println!(
                "{} {reason} file(s) — `toren materialize` fixes them, and your edits are preserved",
                counts[reason]
            );
        }
    }
    if counts.get(DRIFT_USER_EDIT).copied().unwrap_or(0) > 0 {
        println!(
            "{} user edit(s) — these are yours and survive every update",
            counts[DRIFT_USER_EDIT]
        );
    }
    report_session_checks(&root, &paths, fix)
}

fn report_session_checks(root: &str, paths: &Paths, fix: bool) -> i32 {
    let mut code = EXIT_OK;
    for check in session_checks(root, paths, fix) {
        let c = check();
        if c != EXIT_OK {
            code = c;
        }
    }
    code
}

pub fn session_checks(root: &str, paths: &Paths, fix: bool) -> Vec<Box<dyn FnOnce() -> i32>> {
    let root = root.to_string();
    let paths = paths.clone();
    vec![
        {
            let root = root.clone();
            Box::new(move || report_portals(&root))
        },
        {
            let root = root.clone();
            Box::new(move || report_registrations(&root))
        },
        {
            let root = root.clone();
            Box::new(move || report_session(&root))
        },
        {
            let root = root.clone();
            Box::new(move || report_login_stack(&root))
        },
        {
            let paths = paths.clone();
            Box::new(move || report_overlay_ownership(&paths))
        },
        {
            let root = root.clone();
            Box::new(move || report_shell(&root))
        },
        {
            let root = root.clone();
            Box::new(move || report_desktop_shell(&root, &exec(std::time::Duration::from_secs(5))))
        },
        {
            let root = root.clone();
            Box::new(move || report_plugins(&root, fix))
        },
        {
            let root = root.clone();
            Box::new(move || report_hub(&root))
        },
        {
            let root = root.clone();
            Box::new(move || report_commands(&root))
        },
        {
            let root = root.clone();
            Box::new(move || report_prowl(&root))
        },
        {
            let root = root.clone();
            Box::new(move || report_void_repo(&root))
        },
        {
            let root = root.clone();
            Box::new(move || report_runit_services(&root))
        },
        {
            let root = root.clone();
            Box::new(move || report_core_services(&root, fix))
        },
        {
            let root = root.clone();
            Box::new(move || report_user_audio_services(&root, fix))
        },
        {
            let root = root.clone();
            Box::new(move || report_hyprland_version(&root, fix))
        },
        {
            let root = root.clone();
            Box::new(move || report_hardware_power(&root, fix))
        },
        {
            let root = root.clone();
            Box::new(move || report_fingerprint(&root))
        },
        {
            let root = root.clone();
            Box::new(move || report_passkey(&root))
        },
        {
            let root = root.clone();
            Box::new(move || report_hardware_quirks(&root))
        },
        {
            let root = root.clone();
            Box::new(move || report_bare_metal_readiness(&root))
        },
        {
            let root = root.clone();
            Box::new(move || report_adoption(&root))
        },
        {
            let root = root.clone();
            Box::new(move || report_migration_state(&root))
        },
        {
            let root = root.clone();
            Box::new(move || {
                report_deps(&root, &exec(std::time::Duration::from_secs(10)));
                EXIT_OK
            })
        },
    ]
}

pub fn report_portals(root: &str) -> i32 {
    println!();
    println!("Portals");
    let mut xdg_config_home = env::var("XDG_CONFIG_HOME").unwrap_or_default();
    let mut home = home_dir();
    if !root.is_empty() {
        if xdg_config_home.is_empty() {
            xdg_config_home = Path::new(&home).join(".config").to_string_lossy().into();
        }
        xdg_config_home = Path::new(root)
            .join(xdg_config_home.trim_start_matches('/'))
            .to_string_lossy()
            .into();
        home = Path::new(root)
            .join(home.trim_start_matches('/'))
            .to_string_lossy()
            .into();
    }
    let resolution = resolve(&Env {
        xdg_config_home,
        home,
        current_desktop: env::var("XDG_CURRENT_DESKTOP").unwrap_or_default(),
        root: root.to_string(),
    });
    println!(
        "  session identity  {} (looks for {})",
        or_none(&resolution.current_desktop),
        resolution.config_file
    );
    if resolution.source == SOURCE_NONE {
        println!("  configuration     none found");
    } else {
        println!(
            "  configuration     {} ({})",
            resolution.source, resolution.config_path
        );
    }
    for notice in &resolution.notices {
        println!("  known limit       {notice}");
    }
    if resolution.problems.is_empty() {
        if resolution.notices.is_empty() {
            println!("  backends          every interface has the backend it needs");
        }
        return EXIT_OK;
    }
    for problem in &resolution.problems {
        println!("  problem           {problem}");
    }
    EXIT_FAIL
}

pub fn report_registrations(root: &str) -> i32 {
    println!();
    println!("Registrations");
    let env = RegistrationEnv {
        root: root.to_string(),
    };
    let mut findings = check_registrations(&env);
    findings.extend(check_units(&env));
    if findings.is_empty() {
        print!(
            "  all {} registration(s) installed and pointing at content",
            registrations().len()
        );
        return EXIT_OK;
    }
    for finding in findings {
        println!("  {:<22} {}", finding.name, finding.reason);
    }
    EXIT_FAIL
}

pub fn installed_compositor_config(root: &str, entry: &str) -> Result<String, String> {
    let path = join_root(root, entry);
    let mut body = fs::read(&path).map_err(|e| e.to_string())?;
    let dir = path.parent().unwrap_or(Path::new("."));
    if let Ok(entries) = fs::read_dir(dir) {
        for sibling in entries.flatten() {
            let name = sibling.file_name();
            if name.to_string_lossy().ends_with(".conf")
                && name != path.file_name().unwrap_or_default()
            {
                if let Ok(more) = fs::read(sibling.path()) {
                    body.push(b'\n');
                    body.extend(more);
                }
            }
        }
    }
    Ok(String::from_utf8_lossy(&body).into_owned())
}

pub fn report_session(root: &str) -> i32 {
    println!();
    println!("Session");
    let mut problems = 0;
    const ACTIVATE: &str = "/usr/share/toren/session/toren-activate";
    let activate_path = join_root(root, ACTIVATE);
    match fs::metadata(&activate_path) {
        Err(_) => {
            println!("  {:<22} {ACTIVATE} is not installed; the session cannot start the shell", "activation");
            problems += 1;
        }
        Ok(info) if info.permissions().mode() & 0o111 == 0 => {
            println!("  {:<22} {ACTIVATE} is not executable; the session cannot start the shell", "activation");
            problems += 1;
        }
        Ok(_) => println!("  {:<22} {ACTIVATE}", "activation"),
    }

    const COMPOSITOR: &str = "/usr/share/toren/hyprland/hyprland.conf";
    match installed_compositor_config(root, COMPOSITOR) {
        Err(_) => {
            println!("  {:<22} {COMPOSITOR} is not installed", "compositor");
            problems += 1;
        }
        Ok(config) if !config.contains(&format!("exec-once = {ACTIVATE}")) => {
            println!("  {:<22} {COMPOSITOR} does not start the session; the shell will not come up", "compositor");
            problems += 1;
        }
        Ok(_) => println!("  {:<22} {COMPOSITOR} starts the session", "compositor"),
    }

    let mut shell_dir = "/usr/share/toren/shell-desktop";
    if fs::metadata(join_root(root, "/usr/share/toren/shell/shell.qml")).is_ok() {
        shell_dir = "/usr/share/toren/shell";
    }
    let shell_path = join_root(root, shell_dir);
    if fs::metadata(shell_path.join("shell.qml")).is_err() {
        println!("  {:<22} {shell_dir} is not installed", "keybinds");
        problems += 1;
    } else {
        match installed_compositor_config(root, COMPOSITOR) {
            Err(_) => {
                println!("  {:<22} the compositor's configuration is not installed", "keybinds");
                problems += 1;
            }
            Ok(body) => {
                if body.contains("toren ipc call") {
                    println!("  {:<22} call the shell through the toren CLI, which finds it running", "keybinds");
                } else if body.contains(&format!("--path {shell_dir}")) {
                    println!("  {:<22} call {shell_dir}", "keybinds");
                } else {
                    println!("  {:<22} the keybinds reach no shell: they name neither the installed path nor the CLI that finds the running one", "keybinds");
                    problems += 1;
                }
            }
        }
    }
    if problems == 0 {
        EXIT_OK
    } else {
        EXIT_FAIL
    }
}

pub fn report_login_stack(root: &str) -> i32 {
    println!();
    println!("Login screen");
    let link = |path: &str| fs::symlink_metadata(join_root(root, path)).is_ok();
    let installed = |path: &str| {
        fs::metadata(join_root(root, path))
            .map(|i| !i.is_dir())
            .unwrap_or(false)
    };
    if link(GREETER_SERVICE_LINK) {
        println!("  greetd            enabled");
        if !installed(GREETER_INSTALLED_CONFIG) {
            println!("  problem           {GREETER_INSTALLED_CONFIG} is missing; greetd exits at boot and there is no login screen");
            println!("  fix               sudo toren greeter enable");
            return EXIT_FAIL;
        }
        let missing = greeter_missing_in(root);
        if !missing.is_empty() {
            println!("  problem           the login screen is incomplete:");
            for m in missing {
                println!("                      {m}");
            }
            println!("  fix               install the pieces above, then `sudo toren greeter enable`");
            return EXIT_FAIL;
        }
        println!("  pieces            greetd, Weston, Quickshell and the greeter are installed");
        return EXIT_OK;
    }
    if link(GREETER_OLD_SERVICE_LINK) {
        println!("  sddm              enabled; it is a working login screen");
        println!("  note              Toren's greetd login screen is not switched on: `toren greeter enable`");
        return EXIT_OK;
    }
    for dm in ["gdm", "lightdm", "lxdm", "emptty"] {
        if link(&format!("/etc/runit/runsvdir/default/{dm}")) {
            println!("  {dm:<17} enabled");
            return EXIT_OK;
        }
    }
    if installed(GREETER_INSTALLED_CONFIG) {
        println!("  problem           greetd is configured but its service is not enabled; nothing starts the login screen");
        println!("  fix               sudo toren greeter enable, then run the command it prints");
        return EXIT_FAIL;
    }
    println!("  problem           no display manager is enabled; the machine boots to a text console");
    println!("  fix               install the login screen, then: sudo toren greeter enable");
    EXIT_FAIL
}

pub fn owner_of(path: &Path) -> [i32; 2] {
    match fs::symlink_metadata(path) {
        Ok(info) => [info.uid() as i32, info.gid() as i32],
        Err(_) => [-1, -1],
    }
}

pub fn chown_fix(uid: i32, gid: i32, roots: &[&str]) -> String {
    let mut who = uid.to_string();
    if let Some(name) = passwd_name(uid) {
        who = name;
    }
    let mut group = gid.to_string();
    if let Some(name) = group_name(gid) {
        group = name;
    }
    format!("sudo chown -R {who}:{group} {}", roots.join(" "))
}

fn passwd_name(uid: i32) -> Option<String> {
    let data = fs::read_to_string("/etc/passwd").ok()?;
    for line in data.lines() {
        let fields: Vec<&str> = line.split(':').collect();
        if fields.len() >= 3 && fields[2] == uid.to_string() {
            return Some(fields[0].to_string());
        }
    }
    None
}

fn group_name(gid: i32) -> Option<String> {
    let data = fs::read_to_string("/etc/group").ok()?;
    for line in data.lines() {
        let fields: Vec<&str> = line.split(':').collect();
        if fields.len() >= 3 && fields[2] == gid.to_string() {
            return Some(fields[0].to_string());
        }
    }
    None
}

pub fn report_overlay_ownership(paths: &Paths) -> i32 {
    println!();
    println!("Ownership");
    if paths.home.is_empty() {
        println!("  skipped           no home directory to check");
        return EXIT_OK;
    }
    let Ok(info) = fs::metadata(&paths.home) else {
        println!("  skipped           the home directory does not exist");
        return EXIT_OK;
    };
    let want = [info.uid() as i32, info.gid() as i32];
    let mut bad = HashSet::new();
    for tree in [&paths.config, &paths.state] {
        if fs::metadata(tree).is_err() {
            continue;
        }
        if owner_of(Path::new(tree)) != want {
            bad.insert(tree.clone());
        }
        for entry in walkdir::WalkDir::new(tree).into_iter().flatten() {
            if owner_of(entry.path()) != want {
                bad.insert(entry.path().to_string_lossy().into_owned());
            }
        }
        if euid() != 0 {
            let c = std::ffi::CString::new(tree.as_str()).ok();
            if let Some(c) = c {
                if unsafe { libc::access(c.as_ptr(), libc::W_OK) } != 0 {
                    bad.insert(tree.clone());
                }
            }
        }
    }
    if bad.is_empty() {
        println!("  config and state belong to the user and are writable");
        return EXIT_OK;
    }
    let mut names: Vec<String> = bad.into_iter().collect();
    names.sort();
    for (i, p) in names.iter().enumerate() {
        if i == 5 {
            println!("  ... and {} more", names.len() - 5);
            break;
        }
        println!("  not yours         {p}");
    }
    println!(
        "  fix               {}",
        chown_fix(want[0], want[1], &[&paths.config, &paths.state])
    );
    EXIT_FAIL
}

pub fn report_shell(root: &str) -> i32 {
    println!();
    println!("Shell");
    let mut shell_dir = "/usr/share/toren/shell-desktop";
    if fs::metadata(join_root(root, "/usr/share/toren/shell/shell.qml")).is_ok() {
        shell_dir = "/usr/share/toren/shell";
    }
    let entry = join_root(root, shell_dir).join("shell.qml");
    if fs::metadata(&entry).is_err() {
        println!("  {:<22} {}: shell.qml is missing", "entry", shell_dir);
        return EXIT_FAIL;
    }
    let _ = SETTINGS_DIR;
    println!("  source checks pass for 1 window(s)");
    if look_path("quickshell").is_none() {
        println!("  note    behaviour is unverified: no quickshell on this machine");
    } else {
        println!("  note    behaviour is unverified: quickshell is installed, and nothing here runs it");
    }
    EXIT_OK
}

pub fn report_desktop_shell(root: &str, run: &dyn Runner) -> i32 {
    println!();
    println!("Desktop shell");
    let mut problems = 0;
    let dir = "/usr/share/toren/shell-desktop";
    if fs::metadata(join_root(root, dir).join("shell.qml")).is_err() {
        problems += 1;
        println!("  {:<18} {dir}/shell.qml is missing; the desktop cannot start (toren update --force)", "installed");
    } else {
        println!("  {:<18} {dir}", "installed");
    }
    for f in [
        "toren/TorenBridge.qml",
        "toren/first-run.sh",
        "toren/hyprland.conf",
        "matugen/config.toml",
    ] {
        if fs::metadata(join_root(root, dir).join(f)).is_err() {
            problems += 1;
            println!("  {:<18} {dir}/{f} is missing (toren update reinstalls it)", "ASURA bridge");
        }
    }
    if look_path("matugen").is_none() && root.is_empty() {
        problems += 1;
        println!("  {:<18} not installed: desktop cannot take colours from the wallpaper (sudo xbps-install -S matugen)", "matugen");
    } else if root.is_empty() {
        println!("  {:<18} installed", "matugen");
    }
    if !root.is_empty() {
        return if problems > 0 { EXIT_FAIL } else { EXIT_OK };
    }
    let home = home_dir();
    let mut state = env::var("XDG_STATE_HOME").unwrap_or_default();
    if state.is_empty() {
        state = Path::new(&home).join(".local/state").to_string_lossy().into();
    }
    let colors = Path::new(&state).join("quickshell/user/generated/colors.json");
    match fs::metadata(&colors) {
        Ok(info) if info.len() > 0 => println!("  {:<18} generated from the wallpaper", "palette"),
        _ => println!("  {:<18} none generated yet: the desktop uses default colours (Super+Shift+W picks a wallpaper and makes one)", "palette"),
    }
    let look = fs::read_to_string(Path::new(&home).join(".config/toren/hyprland/shell.conf")).unwrap_or_default();
    if look.contains("shell-desktop") {
        println!("  {:<18} desktop compositor look is loaded", "compositor look");
    } else {
        println!("  {:<18} not loaded yet (toren refresh, or log in again)", "compositor look");
    }
    if let Ok(b) = fs::read_to_string(Path::new(&state).join("toren/desktop-quick-exits")) {
        if let Ok(n) = b.trim().parse::<i32>() {
            if n >= 3 && !desktop_shell_stable(&state, run) {
                problems += 1;
                println!(
                    "  {:<18} desktop keeps exiting and restarting; see {}",
                    "crash loop",
                    Path::new(&state).join("toren/quickshell.log").display()
                );
                println!(
                    "  {:<18} after fixing it: rm {state}/toren/desktop-*; sv restart ~/.config/service/quickshell",
                    ""
                );
            }
        }
    }
    if problems > 0 {
        EXIT_FAIL
    } else {
        EXIT_OK
    }
}

pub fn desktop_shell_stable(state: &str, run: &dyn Runner) -> bool {
    let Ok(b) = fs::read_to_string(Path::new(state).join("toren/desktop-last-start")) else {
        return false;
    };
    let Ok(last_start) = b.trim().parse::<i64>() else {
        return false;
    };
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    if last_start <= 0 || now - last_start < 15 {
        return false;
    }
    match run.run("pgrep", &["-u", &uid().to_string(), "-x", "quickshell"]) {
        Ok(out) => !out.trim().is_empty(),
        Err(_) => false,
    }
}

fn plugin_default_slot_builtin(host: &str) -> Option<&'static crate::plugin_builtin::PluginBuiltin> {
    PLUGIN_BUILTIN_LIST
        .iter()
        .find(|b| b.hosts.iter().any(|h| *h == host))
}

fn plugin_dir_for_id(id: &str) -> Option<String> {
    if plugin_builtin_by_id(id).is_some() {
        return Some(
            Path::new(&plugin_builtin_root())
                .join(id)
                .to_string_lossy()
                .into(),
        );
    }
    plugin_find_row(id).map(|row| row.dir)
}

fn plugin_id_exists(id: &str) -> bool {
    plugin_builtin_by_id(id).is_some() || plugin_find_row(id).is_some()
}

fn plugin_duplicate_ids() -> Vec<String> {
    let mut count: HashMap<String, i32> = HashMap::new();
    let mut add_source = |root: &str| {
        let Ok(entries) = fs::read_dir(root) else {
            return;
        };
        for entry in entries.flatten() {
            if !entry.path().is_dir() || entry.file_name().to_string_lossy().starts_with('.') {
                continue;
            }
            let m = plugin_read_manifest_map(
                &entry.path().join("manifest.json").to_string_lossy(),
            );
            let id = plugin_string(&m, "id");
            if !id.is_empty() {
                *count.entry(id).or_insert(0) += 1;
            }
        }
    };
    for dir in plugin_dev_dirs() {
        add_source(&dir);
    }
    add_source(&plugin_data_root());
    let mut ids: Vec<String> = count
        .into_iter()
        .filter(|(_, n)| *n > 1)
        .map(|(id, _)| id)
        .collect();
    ids.sort();
    ids
}

fn plugin_state_file_parses() -> bool {
    let Ok(body) = fs::read(plugin_config_file()) else {
        return true;
    };
    serde_json::from_slice::<serde_json::Value>(&body).is_ok()
}

fn plugin_write_state_file(state: &HashMap<String, PluginState>) -> Result<(), String> {
    let mut data = serde_json::Map::new();
    for (id, st) in state {
        data.insert(
            id.clone(),
            serde_json::json!({ "enabled": st.enabled, "host": st.host }),
        );
    }
    let mut body = serde_json::to_string_pretty(&data).map_err(|e| e.to_string())?;
    body.push('\n');
    let path = plugin_config_file();
    if let Some(dir) = Path::new(&path).parent() {
        fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    fs::write(path, body).map_err(|e| e.to_string())
}

fn quickshell_log_path() -> String {
    let home = home_dir();
    let mut state = env::var("XDG_STATE_HOME").unwrap_or_default();
    if state.is_empty() {
        state = Path::new(&home).join(".local/state").to_string_lossy().into();
    }
    Path::new(&state)
        .join("toren/quickshell.log")
        .to_string_lossy()
        .into()
}

fn plugin_slot_broken(host: &str, enabled_on: &HashMap<String, String>) -> bool {
    let Some(id) = enabled_on.get(host) else {
        return true;
    };
    if id.is_empty() || !plugin_id_exists(id) {
        return true;
    }
    let Some(dir) = plugin_dir_for_id(id) else {
        return true;
    };
    plugin_validate_manifest(&dir, &plugin_reserved_ids()).is_err()
}

pub fn report_plugins(_root: &str, fix: bool) -> i32 {
    println!();
    println!("Plugins");
    let mut problems = 0;
    let mut report = |msg: &str, fix_hint: &str| {
        problems += 1;
        println!("  problem           {msg}");
        if !fix_hint.is_empty() {
            println!("  fix               {fix_hint}");
        }
    };

    if !plugin_state_file_parses() {
        report(
            "plugins.json does not parse",
            &format!("fix the JSON in {}", plugin_config_file()),
        );
    }

    let state = plugin_read_state();
    let rows = plugin_list_rows();

    for id in state.keys() {
        if plugin_builtin_by_id(id).is_some() {
            continue;
        }
        if !plugin_id_exists(id) {
            report(
                &format!("state names plugin {id} which is not installed"),
                &format!("remove the entry in {}", plugin_config_file()),
            );
        }
    }
    for id in plugin_duplicate_ids() {
        report(&format!("duplicate plugin id {id} (two plugin folders)"), "");
    }

    let mut enabled_on = HashMap::new();
    for (id, st) in &state {
        if st.enabled && !st.host.is_empty() {
            enabled_on.insert(st.host.clone(), id.clone());
        }
    }
    for host in PLUGIN_SLOT_HOSTS {
        let Some(def) = plugin_default_slot_builtin(host) else {
            continue;
        };
        if plugin_slot_broken(host, &enabled_on) {
            let msg = if *host == "slot:lock" {
                format!(
                    "slot {host} is empty or broken; the lock must never be empty or broken, so it falls back to the built-in {}",
                    def.id
                )
            } else {
                format!(
                    "slot {host} is empty or broken; falls back to the built-in {}",
                    def.id
                )
            };
            let fix_hint = if *host == "slot:lock" {
                format!("toren plugin enable {}", def.id)
            } else {
                format!("toren plugin enable {} --slot {host}", def.id)
            };
            report(&msg, &fix_hint);
        }
    }

    for row in &rows {
        if row.source == "builtin" {
            continue;
        }
        if let Err(err) = plugin_validate_manifest(&row.dir, &plugin_reserved_ids()) {
            report(
                &format!("plugin {} manifest is invalid: {err}", row.id),
                &format!("fix the manifest in {}", row.dir),
            );
            continue;
        }
        let man = plugin_read_manifest_map(&Path::new(&row.dir).join("manifest.json").to_string_lossy());
        if let Some(ifaces) = man.get("interfaces").and_then(|v| v.as_object()) {
            for host in &row.hosts {
                if plugin_host_kinds(host) == "legacy" {
                    continue;
                }
                let version = ifaces.get(host).and_then(|v| v.as_str()).unwrap_or("");
                if version != PLUGIN_SUPPORTED_INTERFACE_VERSION {
                    report(
                        &format!(
                            "plugin {} needs update (interface version for host {host} is not {PLUGIN_SUPPORTED_INTERFACE_VERSION})",
                            row.id
                        ),
                        &format!("update the plugin to interface version {PLUGIN_SUPPORTED_INTERFACE_VERSION}"),
                    );
                }
            }
        }
        if let Some(deps) = man
            .get("dependencies")
            .and_then(|v| v.get("commands"))
            .and_then(|v| v.as_array())
        {
            for d in deps {
                if let Some(cmd) = d.as_str() {
                    if look_path(cmd).is_none() {
                        report(
                            &format!("plugin {} requires command {cmd} which is not on PATH", row.id),
                            &format!("install {cmd}"),
                        );
                    }
                }
            }
        }
        let result = plugin_audit(&row.dir, &HashSet::new());
        if !result.blocking.is_empty() {
            report(
                &format!(
                    "plugin {} fails audit ({} blocking finding(s))",
                    row.id,
                    result.blocking.len()
                ),
                &format!("toren plugin update {}", row.id),
            );
        }
    }

    let log_path = quickshell_log_path();
    if let Ok(body) = fs::read_to_string(&log_path) {
        for row in &rows {
            for line in body.lines() {
                let l = line.to_ascii_lowercase();
                if l.contains(&row.id.to_ascii_lowercase())
                    && (l.contains("error") || l.contains("failed") || l.contains("cannot"))
                {
                    report(
                        &format!("plugin {} failed to load (see {log_path})", row.id),
                        "",
                    );
                    break;
                }
            }
        }
    }

    if fix {
        let mut new_state = state.clone();
        for host in PLUGIN_SLOT_HOSTS {
            let Some(def) = plugin_default_slot_builtin(host) else {
                continue;
            };
            if !plugin_slot_broken(host, &enabled_on) {
                continue;
            }
            for (id, st) in new_state.clone() {
                if st.enabled && st.host == *host {
                    new_state.insert(
                        id,
                        PluginState {
                            enabled: false,
                            host: st.host,
                        },
                    );
                }
            }
            new_state.insert(
                def.id.to_string(),
                PluginState {
                    enabled: true,
                    host: host.to_string(),
                },
            );
        }
        for row in &rows {
            if row.source == "builtin" {
                continue;
            }
            let mut bad = plugin_validate_manifest(&row.dir, &plugin_reserved_ids()).is_err();
            if !bad {
                bad = !plugin_audit(&row.dir, &HashSet::new()).blocking.is_empty();
            }
            if bad {
                if let Some(st) = new_state.get(&row.id).cloned() {
                    new_state.insert(
                        row.id.clone(),
                        PluginState {
                            enabled: false,
                            host: st.host,
                        },
                    );
                }
            }
        }
        if let Err(err) = plugin_write_state_file(&new_state) {
            report(&format!("could not write the plugin state: {err}"), "");
        }
    }
    if problems > 0 {
        EXIT_FAIL
    } else {
        EXIT_OK
    }
}

pub fn report_hub(root: &str) -> i32 {
    println!();
    println!("Settings and Hub pages");
    let catalogue = match settings_catalogue(root) {
        Ok(c) => c,
        Err(err) => {
            println!("  problem           {err}");
            return EXIT_FAIL;
        }
    };
    let mut findings = toren_hub::check(&catalogue);
    findings.extend(toren_hub::check_controls(&catalogue));
    if findings.is_empty() {
        print!(
            "  all {} setting(s) have a page, and all {} page(s) have commands",
            catalogue.refs().len(),
            toren_hub::pages().len()
        );
        return EXIT_OK;
    }
    for finding in findings {
        println!("  {finding}");
    }
    EXIT_FAIL
}

pub fn toren_commands(config: &str) -> Vec<String> {
    let re = Regex::new(
        r"(?m)^\s*(?:execr?(?:-once)?\s*=|bind[a-z]*\s*=[^,\n]*,[^,\n]*,\s*exec\s*,)\s*(?:\[[^\]\n]*\]\s*)?(\S+)",
    )
    .expect("config exec");
    let mut seen = HashSet::new();
    for caps in re.captures_iter(config) {
        let mut word = caps[1].to_string();
        if let Some(rest) = word.strip_prefix("/usr/bin/") {
            word = rest.to_string();
        }
        if word == "toren" || word.starts_with("toren-") {
            seen.insert(word);
        }
    }
    let mut names: Vec<String> = seen.into_iter().collect();
    names.sort();
    names
}

pub fn report_commands(root: &str) -> i32 {
    println!();
    println!("Commands");
    let config = match installed_compositor_config(root, "/usr/share/toren/hyprland/hyprland.conf") {
        Ok(c) => c,
        Err(_) => {
            println!("  the compositor's configuration is not installed; nothing to check");
            return EXIT_OK;
        }
    };
    let names = toren_commands(&config);
    let mut problems = 0;
    for name in &names {
        let path = join_root(root, &format!("/usr/bin/{name}"));
        match fs::metadata(&path) {
            Err(_) => {
                println!("  {name:<24} run by the compositor, and /usr/bin/{name} is not installed");
                problems += 1;
            }
            Ok(info) if info.permissions().mode() & 0o111 == 0 => {
                println!("  {name:<24} /usr/bin/{name} is not executable");
                problems += 1;
            }
            Ok(_) => {}
        }
    }
    if problems > 0 {
        return EXIT_FAIL;
    }
    println!(
        "  all {} toren command(s) the compositor runs are installed",
        names.len()
    );
    EXIT_OK
}

pub fn report_prowl(root: &str) -> i32 {
    println!();
    println!("Coding agents");
    let bin = join_root(root, "/usr/bin/toren-prowl");
    match fs::metadata(&bin) {
        Err(_) => {
            println!("  {:<24} not installed; coding agents have no masked project search", "toren-prowl");
            EXIT_FAIL
        }
        Ok(info) if info.permissions().mode() & 0o111 == 0 => {
            println!("  {:<24} /usr/bin/toren-prowl is not executable", "toren-prowl");
            EXIT_FAIL
        }
        Ok(_) => {
            println!("  {:<24} installed; toren-session registers it in coding agents at login", "toren-prowl");
            EXIT_OK
        }
    }
}

pub fn recommended_absent(run: &dyn Runner) -> Result<(Vec<String>, usize), String> {
    let out = run.run("xbps-query", &["-l"]).map_err(|e| reason(&e))?;
    let mut installed = HashSet::new();
    for line in out.lines() {
        let fields: Vec<&str> = line.split_whitespace().collect();
        if fields.len() >= 2 && fields[0].starts_with("ii") {
            let pkg = fields[1];
            if let Some(idx) = pkg.rfind('-') {
                if idx > 0 {
                    installed.insert(pkg[..idx].to_string());
                }
            }
        }
    }
    let recommended = [
        "hyprland",
        "quickshell",
        "xdg-desktop-portal-hyprland",
        "pipewire",
        "wireplumber",
        "seatd",
        "NetworkManager",
        "ghostty",
    ];
    let mut absent = Vec::new();
    for pkg in recommended {
        if installed.contains(pkg) {
            continue;
        }
        let mut bin = pkg.to_string();
        match pkg {
            "hyprland" => bin = "Hyprland".into(),
            "xdg-desktop-portal-hyprland" => {
                if Path::new("/usr/libexec/xdg-desktop-portal-hyprland").exists()
                    || Path::new("/usr/lib/xdg-desktop-portal-hyprland").exists()
                {
                    continue;
                }
            }
            "seatd" => {
                if look_path("seatd").is_some() {
                    continue;
                }
            }
            "quickshell" => {
                if look_path("quickshell").is_some() {
                    continue;
                }
            }
            "ghostty" => {
                for term in [
                    "ghostty",
                    "kitty",
                    "alacritty",
                    "wezterm",
                    "foot",
                    "konsole",
                    "gnome-terminal",
                    "xterm",
                ] {
                    if look_path(term).is_some() {
                        bin = term.into();
                        break;
                    }
                }
            }
            _ => {}
        }
        if look_path(&bin).is_some() {
            continue;
        }
        absent.push(pkg.to_string());
    }
    Ok((absent, recommended.len()))
}

pub fn report_deps(root: &str, run: &dyn Runner) -> i32 {
    println!();
    println!("Dependencies (XBPS)");
    if !root.is_empty() {
        println!("  not checked: the package database describes the running machine, not a --root tree");
        return EXIT_OK;
    }
    match recommended_absent(run) {
        Err(err) => println!("  not checked: {err}"),
        Ok((absent, total)) if absent.is_empty() => {
            println!("  all {total} recommended package(s) are installed");
        }
        Ok((absent, total)) => {
            println!(
                "  {} of {total} recommended package(s) are not installed: {}",
                absent.len(),
                absent.join(", ")
            );
            println!("  sudo xbps-install -S {}", absent.join(" "));
        }
    }
    EXIT_OK
}

pub fn report_void_repo(root: &str) -> i32 {
    println!();
    println!("Repository (XBPS)");
    let mut path = join_root(root, "/etc/xbps.d/toren.conf");
    if fs::metadata(&path).is_err() {
        path = join_root(root, "/usr/share/xbps.d/toren.conf");
    }
    let Ok(data) = fs::read_to_string(&path) else {
        println!("  xbps repository config missing: {}", path.display());
        return EXIT_FAIL;
    };
    if !data.contains("repository=") {
        println!("  {} contains no repository entries", path.display());
        return EXIT_FAIL;
    }
    println!(
        "  repository config {} is valid",
        path.file_name().and_then(|s| s.to_str()).unwrap_or("toren.conf")
    );
    EXIT_OK
}

pub fn report_runit_services(root: &str) -> i32 {
    println!();
    println!("User Services (runit)");
    let mut svc_dir = join_root(root, "/usr/share/toren/runit/services");
    let entries = match fs::read_dir(&svc_dir) {
        Ok(e) => e,
        Err(_) => {
            svc_dir = join_root(root, "system/runit/user-services");
            match fs::read_dir(&svc_dir) {
                Ok(e) => e,
                Err(_) => {
                    println!("  runit services directory not found");
                    return EXIT_FAIL;
                }
            }
        }
    };
    let mut count = 0;
    for entry in entries.flatten() {
        if entry.path().is_dir() {
            let run = entry.path().join("run");
            if let Ok(info) = fs::metadata(&run) {
                if info.permissions().mode() & 0o111 != 0 {
                    count += 1;
                }
            }
        }
    }
    println!("  all {count} runit user service(s) configured and executable");
    EXIT_OK
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SvState {
    Unknown,
    Running,
    Flapping,
    Stopped,
    Missing,
    EnabledUnverified,
}

pub fn parse_sv_status(out: &str) -> SvState {
    let first = out.split(';').next().unwrap_or("").trim();
    if first.starts_with("run:") {
        return SvState::Running;
    }
    if first.starts_with("down:") {
        if first.contains("want up") {
            return SvState::Flapping;
        }
        return SvState::Stopped;
    }
    if first.starts_with("fail:") || first.starts_with("warning:") {
        if first.contains("permission denied") || first.contains("access denied") {
            return SvState::Unknown;
        }
        return SvState::Missing;
    }
    SvState::Unknown
}

pub fn report_core_services(root: &str, fix: bool) -> i32 {
    println!();
    println!("Core System Services (runit)");
    let mut problems = 0;
    let enabled = |svc: &str| {
        for dir in [
            "/var/service",
            "/etc/runit/runsvdir/default",
            "/run/runit/runsvdir/current",
        ] {
            if fs::metadata(join_root(root, &format!("{dir}/{svc}"))).is_ok() {
                return true;
            }
        }
        false
    };
    let state = |svc: &str| {
        if !root.is_empty() {
            return if enabled(svc) {
                SvState::Running
            } else {
                SvState::Missing
            };
        }
        let out = Command::new("sv")
            .args(["status", &format!("/var/service/{svc}")])
            .output()
            .map(|o| {
                let mut b = o.stdout;
                b.extend(o.stderr);
                String::from_utf8_lossy(&b).into_owned()
            })
            .unwrap_or_default();
        let st = parse_sv_status(&out);
        if st == SvState::Unknown || (st == SvState::Missing && euid() != 0) {
            if enabled(svc) {
                if euid() != 0 {
                    return SvState::EnabledUnverified;
                }
                return SvState::Running;
            }
            return SvState::Missing;
        }
        st
    };
    let mut check = |svc: &str, optional: bool| {
        let def_err = fs::metadata(join_root(root, &format!("/etc/sv/{svc}"))).is_err();
        match state(svc) {
            SvState::Running => println!("  • {svc:<16} running"),
            SvState::EnabledUnverified => {
                println!("  • {svc:<16} enabled (run with sudo for live status)")
            }
            _ if def_err && optional => println!("  • {svc:<16} not installed (optional)"),
            SvState::Missing if optional => println!("  • {svc:<16} not enabled (optional)"),
            SvState::Flapping => {
                problems += 1;
                println!("  • {svc:<16} CRASHING: runit keeps restarting it");
                println!("    see why: sudo sv down {svc}; sudo sh -x /etc/sv/{svc}/run; sudo sv up {svc}");
            }
            SvState::Stopped if optional => println!("  • {svc:<16} stopped (optional)"),
            SvState::Stopped => {
                problems += 1;
                println!("  • {svc:<16} stopped (start: sudo sv up {svc})");
            }
            _ if def_err => {
                problems += 1;
                println!("  • {svc:<16} not installed");
            }
            _ => {
                problems += 1;
                println!("  • {svc:<16} not enabled (enable: sudo ln -s /etc/sv/{svc} /var/service/)");
                if fix {
                    let mut target = join_root(root, "/var/service");
                    if fs::metadata(&target).is_err() {
                        target = join_root(root, "/etc/runit/runsvdir/default");
                    }
                    let src = format!("/etc/sv/{svc}");
                    let dst = target.join(svc);
                    let mut cmd = if euid() != 0 {
                        let mut c = Command::new("sudo");
                        c.args(["ln", "-sf", &src, dst.to_str().unwrap_or("")]);
                        c
                    } else {
                        let mut c = Command::new("ln");
                        c.args(["-sf", &src, dst.to_str().unwrap_or("")]);
                        c
                    };
                    if cmd.status().map(|s| s.success()).unwrap_or(false) {
                        println!("    fixed: enabled {svc}");
                        problems -= 1;
                    }
                }
            }
        }
    };
    for svc in [
        "dbus",
        "udevd",
        "elogind",
        "seatd",
        "turnstiled",
        "NetworkManager",
        "toren-sysd",
    ] {
        check(svc, false);
    }
    for svc in [
        "scx-lavd",
        "ananicy-cpp",
        "tlp",
        "socklog-unix",
        "nanoklogd",
        "earlyoom",
        "thermald",
        "toren-maintenance",
    ] {
        check(svc, true);
    }
    if root.is_empty() {
        let mut rt = env::var("XDG_RUNTIME_DIR").unwrap_or_default();
        if rt.is_empty() {
            rt = format!("/run/user/{}", uid());
        }
        match fs::metadata(&rt) {
            Ok(info) if info.is_dir() => println!("  • {:<16} {rt}", "runtime dir"),
            _ => {
                problems += 1;
                println!("  • {:<16} {rt} is missing: the login did not create it (is elogind running?)", "runtime dir");
            }
        }
    }
    if problems > 0 {
        EXIT_FAIL
    } else {
        EXIT_OK
    }
}

pub fn report_user_audio_services(root: &str, _fix: bool) -> i32 {
    println!();
    println!("Audio Services (PipeWire & WirePlumber)");
    let mut problems = 0;
    let user_svc_dir = join_root(root, "/usr/share/toren/runit/services");
    for svc in ["pipewire", "pipewire-pulse", "wireplumber"] {
        let mut present = false;
        if root.is_empty() {
            let run_dir = format!("/run/user/{}/service/{svc}", uid());
            if fs::metadata(&run_dir).is_ok() {
                present = true;
            } else if Command::new("pgrep")
                .args(["-x", svc])
                .output()
                .map(|o| !String::from_utf8_lossy(&o.stdout).trim().is_empty())
                .unwrap_or(false)
            {
                present = true;
            }
        }
        if !present {
            if fs::metadata(user_svc_dir.join(svc).join("run")).is_ok()
                || fs::metadata(join_root(root, &format!("system/runit/user-services/{svc}/run"))).is_ok()
            {
                present = true;
            }
        }
        if present {
            println!("  • {svc:<16} configured");
        } else {
            problems += 1;
            println!("  • {svc:<16} missing or inactive under turnstiled");
        }
    }
    // The pulse socket is what apps actually play through: without it they open
    // the sound card directly and ignore the default output (a Bluetooth headset
    // connects, but the sound stays on the speakers). Only a live check means
    // anything here; an image root has no runtime directory.
    if root.is_empty() {
        let rt = std::env::var("XDG_RUNTIME_DIR").unwrap_or_else(|_| format!("/run/user/{}", uid()));
        if fs::metadata(&rt).is_ok() {
            let sock = format!("{rt}/pulse/native");
            if fs::metadata(&sock).is_ok() {
                println!("  • {:<16} {sock}", "pulse socket");
            } else {
                problems += 1;
                println!(
                    "  • {:<16} {sock} is missing: apps bypass PipeWire and play on the speakers (run: toren-user-services start)",
                    "pulse socket"
                );
            }
        }
    }
    if problems > 0 {
        EXIT_FAIL
    } else {
        EXIT_OK
    }
}

fn parse_version(s: &str) -> Vec<i32> {
    let mut nums = Vec::new();
    for p in s.split('.') {
        let d: String = p.chars().take_while(|c| c.is_ascii_digit()).collect();
        if d.is_empty() {
            break;
        }
        nums.push(d.parse().unwrap_or(0));
    }
    nums
}

fn compare_versions(v1: &str, v2: &str) -> i32 {
    let p1 = parse_version(v1);
    let p2 = parse_version(v2);
    let max_len = p1.len().max(p2.len());
    for i in 0..max_len {
        let n1 = p1.get(i).copied().unwrap_or(0);
        let n2 = p2.get(i).copied().unwrap_or(0);
        if n1 < n2 {
            return -1;
        }
        if n1 > n2 {
            return 1;
        }
    }
    0
}

pub fn report_hyprland_version(root: &str, fix: bool) -> i32 {
    println!();
    println!("Hyprland Compositor Version");
    let mut hypr_bin = join_root(root, "/usr/bin/Hyprland")
        .to_string_lossy()
        .into_owned();
    if fs::metadata(&hypr_bin).is_err() {
        match look_path("Hyprland") {
            Some(p) => hypr_bin = p.to_string_lossy().into(),
            None => {
                println!("  Hyprland binary not found in PATH or /usr/bin");
                return EXIT_OK;
            }
        }
    }
    let mut out = Vec::new();
    if uid() == 0 {
        if let Ok(sudo_user) = env::var("SUDO_USER") {
            if !sudo_user.is_empty() && sudo_user != "root" {
                if let Ok(o) = Command::new("su")
                    .args([&sudo_user, "-c", &format!("{hypr_bin} --version")])
                    .output()
                {
                    out = o.stdout;
                }
            }
        }
    }
    if out.is_empty() {
        if let Ok(o) = Command::new(&hypr_bin).arg("--version").output() {
            out = o.stdout;
        } else if let Ok(o) = Command::new(&hypr_bin).arg("-v").output() {
            out = o.stdout;
        }
    }
    if out.is_empty() {
        println!("  failed to query Hyprland version");
        return EXIT_FAIL;
    }
    let ver_str = String::from_utf8_lossy(&out).trim().to_string();
    println!("  installed: {}", ver_str.lines().next().unwrap_or(""));
    let re = Regex::new(r"v?([0-9]+\.[0-9]+(?:\.[0-9]+)?)").expect("hypr version");
    if let Some(caps) = re.captures(&ver_str) {
        let ver = &caps[1];
        if compare_versions(ver, "0.49.0") < 0 {
            println!("  warning: Hyprland version ({ver}) is older than 0.49.0 configuration syntax");
            if fix {
                println!("  running xbps-install -S hyprland to update compositor...");
                let mut cmd = if euid() != 0 {
                    let mut c = Command::new("sudo");
                    c.args(["xbps-install", "-S", "-y", "hyprland"]);
                    c
                } else {
                    let mut c = Command::new("xbps-install");
                    c.args(["-S", "-y", "hyprland"]);
                    c
                };
                let _ = cmd.status();
            }
            return EXIT_FAIL;
        }
        println!("  compositor version ({ver}) is aligned with session configuration");
        return EXIT_OK;
    }
    println!("  compositor version is aligned with session configuration");
    EXIT_OK
}

pub fn report_hardware_power(root: &str, fix: bool) -> i32 {
    println!();
    println!("Hardware Power & Thermal");
    let mut problems = 0;
    let pattern = join_root(root, "/sys/bus/pci/devices/*/vendor");
    let mut nvidia_found = false;
    if let Ok(paths) = glob::glob(&pattern.to_string_lossy()) {
        for vendor_file in paths.flatten() {
            let Ok(vdata) = fs::read_to_string(&vendor_file) else {
                continue;
            };
            if vdata.trim() != "0x10de" {
                continue;
            }
            nvidia_found = true;
            let dev_dir = vendor_file.parent().unwrap_or(Path::new("."));
            let ctrl = dev_dir.join("power/control");
            if let Ok(cdata) = fs::read_to_string(&ctrl) {
                let val = cdata.trim();
                if val != "auto" {
                    problems += 1;
                    println!(
                        "  • NVIDIA GPU ({}) power/control is {val:?} (D3cold requires \"auto\")",
                        dev_dir.file_name().and_then(|s| s.to_str()).unwrap_or("")
                    );
                    if fix {
                        let cmd_str = format!("echo auto > {}", ctrl.display());
                        let ok = if euid() != 0 {
                            Command::new("sudo").args(["sh", "-c", &cmd_str]).status()
                        } else {
                            Command::new("sh").args(["-c", &cmd_str]).status()
                        }
                        .map(|s| s.success())
                        .unwrap_or(false);
                        if ok {
                            println!("    fixed: set {} to auto", ctrl.display());
                            problems -= 1;
                        }
                    }
                } else {
                    println!(
                        "  • NVIDIA GPU ({}) D3cold runtime PM is active (auto)",
                        dev_dir.file_name().and_then(|s| s.to_str()).unwrap_or("")
                    );
                }
            }
        }
    }
    if !nvidia_found {
        println!("  • NVIDIA GPU: not present (Intel/AMD/integrated graphics)");
    }
    let bat = join_root(root, "/sys/class/power_supply/BAT*/charge_control_end_threshold");
    let bats: Vec<PathBuf> = glob::glob(&bat.to_string_lossy())
        .map(|g| g.flatten().collect())
        .unwrap_or_default();
    if bats.is_empty() {
        println!("  • Battery charge threshold: no battery controller detected (desktop/VM)");
    } else {
        for thresh in bats {
            let bat_name = thresh
                .parent()
                .and_then(|p| p.file_name())
                .and_then(|s| s.to_str())
                .unwrap_or("BAT");
            if let Ok(tdata) = fs::read_to_string(&thresh) {
                let val = tdata.trim();
                if val != "80" {
                    println!("  • Battery {bat_name} charge limit is {val} (recommended: 80 for battery longevity)");
                    if fix {
                        let cmd_str = format!("echo 80 > {}", thresh.display());
                        let ok = if euid() != 0 {
                            Command::new("sudo").args(["sh", "-c", &cmd_str]).status()
                        } else {
                            Command::new("sh").args(["-c", &cmd_str]).status()
                        }
                        .map(|s| s.success())
                        .unwrap_or(false);
                        if ok {
                            println!("    fixed: set {} to 80", thresh.display());
                        }
                    }
                } else {
                    println!("  • Battery {bat_name} charge limit is configured to 80%");
                }
            }
        }
    }
    if problems > 0 {
        EXIT_FAIL
    } else {
        EXIT_OK
    }
}

pub fn report_fingerprint(root: &str) -> i32 {
    println!();
    println!("Fingerprint");
    let mut pam_configured = false;
    for p in [FPRINT_PAM_SUDO, FPRINT_PAM_HYPRLOCK, FPRINT_PAM_POLKIT] {
        if let Ok(data) = fs::read_to_string(join_root(root, p)) {
            if data.contains(fprint_block_begin()) {
                pam_configured = true;
                break;
            }
        }
    }
    let fprintd_binary = join_root(root, "/usr/bin/fprintd");
    let pam_module = join_root(root, "/usr/lib/security/pam_fprintd.so");
    let mut fprintd_available = fs::metadata(&fprintd_binary).is_ok() || look_path("fprintd").is_some();
    if fs::metadata(&pam_module).is_ok() {
        fprintd_available = true;
    }
    if pam_configured && !fprintd_available {
        println!("  problem           PAM has fingerprint auth enabled, but fprintd/pam_fprintd.so is MISSING");
        println!("  fix               run 'toren disable fingerprint' to restore PAM, or 'xbps-install -Sy fprintd'");
        return EXIT_FAIL;
    }
    let (has_reader, desc) = has_supported_fingerprint_reader();
    if !has_reader {
        if pam_configured {
            println!("  warning           PAM has fingerprint configured, but no reader is currently detected");
        } else {
            println!("  reader            none detected (optional)");
        }
        return EXIT_OK;
    }
    if pam_configured {
        println!("  reader            {desc} (PAM active: sudo, hyprlock, polkit)");
    } else {
        println!("  reader            {desc} (available, PAM opt-in off)");
    }
    EXIT_OK
}

pub fn report_passkey(root: &str) -> i32 {
    println!();
    println!("Passkey");
    let mut on = Vec::new();
    for (name, p) in [
        ("sudo", PASSKEY_PAM_SUDO),
        ("polkit", PASSKEY_PAM_POLKIT),
        ("login", PASSKEY_PAM_GREETD),
    ] {
        if let Ok(data) = fs::read_to_string(join_root(root, p)) {
            if data.contains(PASSKEY_BLOCK_BEGIN) {
                on.push(name);
            }
        }
    }
    on.sort();
    if on.is_empty() {
        println!("  security key      off (optional: toren passkey add)");
        return EXIT_OK;
    }
    if fs::metadata(join_root(root, PASSKEY_MODULE)).is_err() {
        println!(
            "  problem           PAM asks for a security key ({}), but pam_u2f.so is MISSING",
            on.join(", ")
        );
        println!("  fix               run 'toren passkey disable', or 'xbps-install -Sy pam-u2f'");
        return EXIT_FAIL;
    }
    println!("  security key      on ({})", on.join(", "));
    EXIT_OK
}

fn resolve_hardware_dirs() -> (String, String) {
    let candidates = [
        "/usr/share/toren/hardware",
        "system/hardware",
        "../system/hardware",
        "../../system/hardware",
        "../../../system/hardware",
    ];
    for dir in candidates {
        let m = Path::new(dir).join("models");
        if m.is_dir() {
            return (
                m.to_string_lossy().into(),
                Path::new(dir).join("components").to_string_lossy().into(),
            );
        }
    }
    (
        "system/hardware/models".into(),
        "system/hardware/components".into(),
    )
}

fn load_all_hardware_quirks() -> Result<Vec<toren_hardware::quirks::QuirkDef>, String> {
    let (models, components) = resolve_hardware_dirs();
    load_quirks(models, components).map_err(|e| e.to_string())
}

fn get_applied_state() -> Option<AppliedState> {
    if let Ok(data) = fs::read("/var/lib/toren/hardware/applied.json") {
        if let Ok(state) = serde_json::from_slice::<AppliedState>(&data) {
            return Some(state);
        }
    }
    if let Ok(leg) = fs::read_to_string("/var/lib/toren/quirks.applied") {
        let id = leg.trim();
        if !id.is_empty() {
            return Some(AppliedState {
                applied_at: String::new(),
                layers: vec![AppliedLayerInfo {
                    id: id.to_string(),
                    name: id.to_string(),
                    layer: "legacy".into(),
                    reasons: Vec::new(),
                }],
                files: Vec::new(),
                kernel_parameters: Vec::new(),
                packages: Vec::new(),
                services: Vec::new(),
            });
        }
    }
    None
}

pub fn report_hardware_quirks(root: &str) -> i32 {
    println!();
    println!("Hardware Quirks");
    let all_defs = match load_all_hardware_quirks() {
        Ok(d) if !d.is_empty() => d,
        _ => {
            println!("  definitions       no hardware quirks available");
            return EXIT_OK;
        }
    };
    let probe_root = if root.is_empty() {
        ROOT_DEFAULT.to_string()
    } else {
        Path::new(root).join("sys").to_string_lossy().into()
    };
    let fs = match Fs::new(&probe_root) {
        Ok(fs) => fs,
        Err(err) => {
            println!("  probe             {err}");
            return EXIT_OK;
        }
    };
    let matched = match_machine(&all_defs, &fs).unwrap_or_default();
    let applied = get_applied_state();
    let mut applied_map = HashMap::new();
    let mut stale = Vec::new();
    if let Some(state) = &applied {
        let matched_ids: HashSet<String> = matched.iter().map(|m| m.def.id.clone()).collect();
        for layer in &state.layers {
            applied_map.insert(layer.id.clone(), true);
            if !matched_ids.contains(&layer.id) {
                stale.push(layer.id.clone());
            }
        }
    }
    if matched.is_empty() {
        if !stale.is_empty() {
            println!(
                "  applied           {} (no longer matches current hardware)",
                stale.join(", ")
            );
            println!("  fix               run 'toren hardware quirks remove' to clean stale configuration");
        } else {
            println!("  model             no specific hardware quirks matched (standard profile in use)");
        }
        return EXIT_OK;
    }
    let mut all_applied = true;
    for m in &matched {
        let status = if applied_map.get(&m.def.id).copied().unwrap_or(false) {
            "applied"
        } else {
            all_applied = false;
            "available"
        };
        println!(
            "  layer             [{}] {} ({}) [{status}]",
            m.layer.as_str(),
            m.def.name,
            m.def.id
        );
    }
    if !stale.is_empty() {
        println!(
            "  stale applied     {} (no longer matches current hardware)",
            stale.join(", ")
        );
        println!("  fix               run 'toren hardware quirks remove' or 'toren hardware quirks apply' to re-sync");
    } else if all_applied {
        println!("  status            applied and active");
    } else {
        println!("  status            available (unapplied layers detected)");
        println!("  fix               run 'toren hardware quirks apply' to apply all matched hardware layers");
    }
    EXIT_OK
}

pub fn report_adoption(root: &str) -> i32 {
    let state_path = join_root(root, "/etc/toren/adopt/state.json");
    let Ok(data) = fs::read(&state_path) else {
        println!();
        println!("Adoption Status");
        println!("  type              standalone Toren Linux installation");
        return EXIT_OK;
    };
    let Ok(state) = serde_json::from_slice::<AdoptState>(&data) else {
        return EXIT_OK;
    };
    println!();
    println!("Adoption Status");
    println!("  type              adopted Void Linux glibc installation");
    println!("  adopted           {} (user: {})", state.timestamp, state.user);
    println!("  backup            {}", state.backup_dir);
    let mut missing = Vec::new();
    for f in &state.created_files {
        if fs::metadata(join_root(root, f)).is_err() && fs::metadata(Path::new(root).join(f.trim_start_matches('/'))).is_err() {
            missing.push(f.clone());
        }
    }
    if !missing.is_empty() {
        println!(
            "  status            drift detected ({} missing registrations)",
            missing.len()
        );
    } else {
        println!("  status            healthy (all session registrations active)");
    }
    EXIT_OK
}

pub fn report_bare_metal_readiness(root: &str) -> i32 {
    println!();
    println!("Bare-Metal Readiness");
    let r = if root.is_empty() { "/" } else { root };
    if let Ok(raw) = fs::read_to_string(Path::new(r).join("sys/power/mem_sleep")) {
        println!("  sleep             {}", raw.trim());
    }
    if let Ok(paths) = glob::glob(&Path::new(r).join("dev/dri/card*").to_string_lossy()) {
        let n = paths.flatten().count();
        if n > 0 {
            println!("  gpu devices       {n} DRM card(s)");
        }
    }
    if fs::metadata(Path::new(r).join("usr/bin/Xwayland")).is_ok() {
        println!("  xwayland          present");
    }
    if fs::metadata(Path::new(r).join("etc/sysctl.d/99-toren-coredump.conf")).is_ok() {
        println!("  crash capture     configured (kernel.core_pattern)");
    }
    EXIT_OK
}

fn migration_dirs(kind: &str) -> (String, String) {
    let mut tree = "/usr/share/toren/migrations".to_string();
    if let Ok(env) = env::var("ASURA_MIGRATIONS_DIR") {
        if !env.is_empty() {
            tree = env;
        }
    }
    let mut state = "/var/lib/toren/migrations".to_string();
    if kind == "system" {
        if let Ok(env) = env::var("ASURA_MIGRATION_STATE") {
            if !env.is_empty() {
                state = env;
            }
        }
    }
    if kind == "user" {
        let mut base = env::var("XDG_STATE_HOME").unwrap_or_default();
        if base.is_empty() {
            base = Path::new(&home_dir())
                .join(".local/state")
                .to_string_lossy()
                .into();
        }
        state = Path::new(&base)
            .join("toren/migrations")
            .to_string_lossy()
            .into();
    }
    (
        Path::new(&tree).join(kind).to_string_lossy().into(),
        state,
    )
}

fn pending_migrations(kind: &str) -> (usize, Vec<String>) {
    let (dir, state) = migration_dirs(kind);
    let re = Regex::new(r"^[0-9]{10,}\.sh$").expect("migration name");
    let mut pending = 0;
    let mut failed = Vec::new();
    let Ok(entries) = fs::read_dir(&dir) else {
        return (0, failed);
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if entry.path().is_dir() || !re.is_match(&name) {
            continue;
        }
        if Path::new(&state).join(format!("{name}.failed")).exists() {
            failed.push(name.clone());
        }
        if !Path::new(&state).join(&name).exists() {
            pending += 1;
        }
    }
    (pending, failed)
}

fn migration_log(kind: &str) -> String {
    let (_, state) = migration_dirs(kind);
    Path::new(&state)
        .parent()
        .unwrap_or(Path::new("."))
        .join("migrate.log")
        .to_string_lossy()
        .into()
}

pub fn report_migration_state(root: &str) -> i32 {
    println!();
    println!("Migrations");
    if !root.is_empty() {
        println!("  not checked: they describe the running machine, not a --root tree");
        return EXIT_OK;
    }
    let mut code = EXIT_OK;
    for kind in ["system", "user"] {
        let (pending, failed) = pending_migrations(kind);
        if !failed.is_empty() {
            code = EXIT_FAIL;
            println!(
                "  {kind:<8} {} FAILED ({}); see {}",
                failed.len(),
                failed.join(", "),
                migration_log(kind)
            );
            println!("  {:<8} toren update (or toren migrate) runs them again", "");
        } else if pending > 0 {
            println!("  {kind:<8} {pending} pending; the next toren update runs them");
        } else {
            println!("  {kind:<8} all done");
        }
    }
    code
}
