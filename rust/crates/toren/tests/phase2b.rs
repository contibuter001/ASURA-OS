//! Phase 2B CLI tests. Every env-mutating case takes TEST_LOCK and a temp HOME.

use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::thread;
use std::time::Duration;

use toren::doctor::{installed_compositor_config, report_migration_state};
use toren::fingerprint::{fprint_block_line, inject_pam_block, remove_pam_block};
use toren::helpers::{applied_commit, checkout_root, EXIT_FAIL, EXIT_NO_MATCH, EXIT_OK, EXIT_USAGE, TEST_LOCK};
use toren::manual::{manual_chapters, set_manual_dir, set_manual_pager, toren_manual};
use toren::menu::toren_menu;
use toren::migrate::{
    list_migrations, mark_migrations_done, migration_done, migration_failed, migration_name_matches,
    pending_migrations, report_migrations, run_migrations,
};
use toren::mirror::{
    current_mirror, mirror_config, rank_mirrors, set_mirror_paths, set_mirror_write, toren_mirror,
    VOID_MIRRORS,
};
use toren::pamblock::toren_pamblock;
use toren::passkey::{
    current_passkey_state, parse_passkeys, passkey_block_line, passkey_pam_block, save_passkeys,
    set_passkey_home, set_passkey_install, set_passkey_installed, set_passkey_pam_paths,
    set_passkey_privileged, set_passkey_register, set_passkey_user, toren_passkey, write_passkeys,
};
use toren::pkg::{pkg_argv, pkg_main};
use toren::pkg_catalog::{pkg_catalog, pkg_catalog_list, resolve_pkg_catalog};
use toren::power::{apply_via_sysd, set_power_privileged, set_sysd_socket_path, toren_power};
use toren::quirks::{load_all_hardware_quirks, resolve_hardware_dirs, update_grub_cmdline_params};
use toren::recovery::{run_recovery_menu, RecoveryRunner};
use toren::refresh::{refresh_main, set_refresh_paths, sync_user_services};
use toren::reinstall::{reinstall_plan, set_reinstall_apply, toren_reinstall};
use toren::reload::reload_main;
use toren::reset::toren_reset;
use toren::role::toren_role;
use toren::rollback::{is_btrfs_snapshot, set_rollback_privileged, system_rollback_plan, toren_rollback};
use toren::services::{
    set_service_installed, set_service_paths, set_service_privileged, toren_disable, toren_enable,
};
use toren::share::{set_share_available, set_share_status, share_devices, share_send, toren_share};
use toren::snapshot::{
    describe_snapshot, list_snapshots_in, old_snapshots, set_snapshot_dir, toren_snapshot,
    SNAPSHOT_PRE_INSTALL, SNAPSHOT_PRE_UPDATE,
};
use toren::sys::{capture_stdout, git_out, set_pkg_sudo_pick};
use toren::update::{
    apply_repo, apply_repo_args, find_or_clone_repo, is_toren_repo, parse_broken_shlibs,
    resolve_update_branch, toren_update,
};
use toren::upkeep::{
    reboot_needed, set_booted_kernel, set_modules_dir, set_notify_send, set_update_check_output,
    toren_notify_updates,
};
use toren_hardware::probe::{AcpiState, Device, Fields};
use toren_hardware::quirks::{match_quirk, resolve_plan, Layer, MatchedLayer};
use toren_runner::runnertest::{exit, Fake};

static TEMP_N: AtomicU64 = AtomicU64::new(1);

fn tempdir() -> PathBuf {
    let n = TEMP_N.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "toren-p2b-{}-{}-{}",
        std::process::id(),
        n,
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn lock() -> std::sync::MutexGuard<'static, ()> {
    TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

fn s(args: &[&str]) -> Vec<String> {
    args.iter().map(|a| a.to_string()).collect()
}

fn write_file(path: &Path, body: &str, mode: u32) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, body).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
}

fn sandbox_home() -> PathBuf {
    let home = tempdir();
    std::env::set_var("HOME", &home);
    std::env::set_var("XDG_CONFIG_HOME", home.join(".config"));
    std::env::set_var("XDG_STATE_HOME", home.join(".local/state"));
    std::env::set_var("XDG_RUNTIME_DIR", home.join("runtime"));
    fs::create_dir_all(home.join(".config")).unwrap();
    fs::create_dir_all(home.join(".local/state")).unwrap();
    fs::create_dir_all(home.join("runtime")).unwrap();
    home
}

fn reset_seams() {
    set_manual_dir("");
    set_manual_pager(None);
    set_mirror_paths("", "");
    set_mirror_write(None);
    set_passkey_pam_paths("", "", "");
    set_passkey_privileged(None);
    set_passkey_installed(None);
    set_passkey_install(None);
    set_passkey_register(None);
    set_passkey_home(None);
    set_passkey_user(None);
    set_pkg_sudo_pick(None);
    set_power_privileged(None);
    set_sysd_socket_path("");
    set_refresh_paths("", "");
    set_reinstall_apply(None);
    set_rollback_privileged(None);
    set_service_paths("", "");
    set_service_privileged(None);
    set_service_installed(None);
    set_share_status(None);
    set_share_available(None);
    set_snapshot_dir("");
    set_modules_dir("");
    set_booted_kernel(None);
    set_notify_send(None);
    set_update_check_output(None);
}

// --- manage ---

#[test]
fn installed_compositor_config_reads_the_split_config() {
    let _g = lock();
    reset_seams();
    const ENTRY: &str = "/usr/share/toren/hyprland/hyprland.conf";
    let root = tempdir();
    let dir = root.join("usr/share/toren/hyprland");
    fs::create_dir_all(&dir).unwrap();
    write_file(&dir.join("hyprland.conf"), "source = autostart.conf\nsource = binds.conf\n", 0o644);
    write_file(
        &dir.join("autostart.conf"),
        "exec-once = /usr/share/toren/session/toren-activate\n",
        0o644,
    );
    write_file(
        &dir.join("binds.conf"),
        "bind = SUPER, Space, exec, toren ipc call toren togglePopover launcher\n",
        0o644,
    );
    let got = installed_compositor_config(root.to_str().unwrap(), ENTRY).unwrap();
    for want in [
        "exec-once = /usr/share/toren/session/toren-activate",
        "toren ipc call",
    ] {
        assert!(got.contains(want), "the split config lacks {want:?}:\n{got}");
    }
    assert!(installed_compositor_config(tempdir().to_str().unwrap(), ENTRY).is_err());
}

// --- manual ---

static MANUAL_SHOWN: Mutex<String> = Mutex::new(String::new());

fn capture_manual(text: &str) -> Result<(), String> {
    *MANUAL_SHOWN.lock().unwrap_or_else(|e| e.into_inner()) = text.to_string();
    Ok(())
}

#[test]
fn the_shipped_manual_has_its_chapters() {
    let dir = checkout_root().join("docs/manual");
    let chapters = manual_chapters(dir.to_str().unwrap()).unwrap();
    assert!(chapters.len() >= 8, "{} chapters", chapters.len());
    let mut names = std::collections::HashSet::new();
    for c in &chapters {
        assert!(!c.title.is_empty(), "{} has no # heading", c.path);
        names.insert(c.name.clone());
    }
    for want in [
        "desktop", "apps", "updates", "looks", "settings", "services", "hardware", "assistant",
        "trouble",
    ] {
        assert!(names.contains(want), "no chapter named {want}");
    }
}

#[test]
fn manual_shows_a_chapter_by_name_or_number() {
    let _g = lock();
    reset_seams();
    let dir = checkout_root().join("docs/manual");
    set_manual_dir(dir.to_str().unwrap());
    set_manual_pager(Some(capture_manual));
    assert_eq!(toren_manual(&s(&["updates"])), EXIT_OK);
    let shown = MANUAL_SHOWN.lock().unwrap().clone();
    assert!(shown.starts_with("# Updates"), "by name: {shown}");
    assert_eq!(toren_manual(&s(&["4"])), EXIT_OK);
    let shown = MANUAL_SHOWN.lock().unwrap().clone();
    assert!(shown.starts_with("# Updates"), "by number: {shown}");
    assert_eq!(toren_manual(&s(&["--all"])), EXIT_OK);
    let shown = MANUAL_SHOWN.lock().unwrap().clone();
    assert!(shown.contains("# When something goes wrong"));
    assert_eq!(toren_manual(&s(&["nonsense"])), EXIT_USAGE);
    reset_seams();
}

// --- menu / pamblock ---

#[test]
fn menu_usage() {
    assert_eq!(toren_menu(&s(&["--help"])), EXIT_OK);
    assert_eq!(toren_menu(&s(&["-h"])), EXIT_OK);
}

#[test]
fn pamblock_usage() {
    assert_eq!(toren_pamblock(&s(&["--help"])), EXIT_OK);
}

// --- migrate ---

fn migration_sandbox() -> (PathBuf, PathBuf, PathBuf, PathBuf) {
    let base = tempdir();
    let tree = base.join("migrations");
    std::env::set_var("ASURA_MIGRATIONS_DIR", &tree);
    std::env::set_var("ASURA_MIGRATION_STATE", base.join("var/migrations"));
    std::env::set_var("XDG_STATE_HOME", base.join("state"));
    for k in ["system", "user"] {
        fs::create_dir_all(tree.join(k)).unwrap();
    }
    (
        tree.join("system"),
        base.join("var/migrations"),
        base.join("state/toren/migrations"),
        base,
    )
}

fn write_migration(dir: &Path, name: &str, body: &str) {
    write_file(&dir.join(name), body, 0o755);
}

#[test]
fn migrations_run_in_numeric_order_and_ignore_other_names() {
    let _g = lock();
    reset_seams();
    let (sys_dir, _, _, _) = migration_sandbox();
    write_migration(&sys_dir, "10000000000.sh", "#!/bin/sh\necho \"third\"\n");
    write_migration(&sys_dir, "9999999999.sh", "#!/bin/sh\necho \"second\"\n");
    write_migration(&sys_dir, "1000000000.sh", "#!/bin/sh\necho 'first'\n");
    write_migration(&sys_dir, "123.sh", "#!/bin/sh\necho short\n");
    write_migration(&sys_dir, "1000000001.txt", "not a migration\n");
    write_migration(&sys_dir, ".keep", "");
    let list = list_migrations("system").unwrap();
    let got: Vec<String> = list.iter().map(|m| format!("{}={}", m.name, m.about)).collect();
    assert_eq!(
        got.join(" "),
        "1000000000.sh=first 9999999999.sh=second 10000000000.sh=third"
    );
}

#[test]
fn pending_migrations_run_once_and_are_recorded() {
    let _g = lock();
    reset_seams();
    let (sys_dir, sys_state, _, _) = migration_sandbox();
    let counter = tempdir().join("runs");
    let body = format!("#!/bin/sh\necho \"count a run\"\necho x >>{}\n", counter.display());
    write_migration(&sys_dir, "1000000000.sh", &body);
    write_migration(&sys_dir, "1000000001.sh", &body);
    let mut out = Vec::new();
    let mut err_out = Vec::new();
    assert_eq!(run_migrations("system", &mut out, &mut err_out), EXIT_OK);
    let text = String::from_utf8_lossy(&out);
    assert!(
        text.contains("migrations: system: 1000000000.sh\ncount a run"),
        "the description was not shown:\n{text}"
    );
    for n in ["1000000000.sh", "1000000001.sh"] {
        assert!(migration_done(sys_state.to_str().unwrap(), n), "{n} not recorded");
    }
    out.clear();
    assert_eq!(run_migrations("system", &mut out, &mut err_out), EXIT_OK);
    assert!(String::from_utf8_lossy(&out).contains("nothing to run"));
    let runs = fs::read_to_string(&counter).unwrap_or_default();
    assert_eq!(runs.matches('x').count(), 2);
    assert!(sys_state.parent().unwrap().join("migrate.log").exists());
}

#[test]
fn a_failed_migration_stops_the_run_and_runs_again() {
    let _g = lock();
    reset_seams();
    let (sys_dir, sys_state, _, _) = migration_sandbox();
    let flag = tempdir().join("fixed");
    write_migration(
        &sys_dir,
        "1000000000.sh",
        &format!("#!/bin/sh\necho \"fails until fixed\"\n[ -e {} ]\n", flag.display()),
    );
    write_migration(&sys_dir, "1000000001.sh", "#!/bin/sh\necho \"after\"\n");
    let mut out = Vec::new();
    let mut err_out = Vec::new();
    assert_ne!(run_migrations("system", &mut out, &mut err_out), EXIT_OK);
    assert!(!migration_done(sys_state.to_str().unwrap(), "1000000000.sh"));
    assert!(migration_failed(sys_state.to_str().unwrap(), "1000000000.sh"));
    assert!(!migration_done(sys_state.to_str().unwrap(), "1000000001.sh"));
    let (_, failed) = pending_migrations("system");
    assert_eq!(failed.len(), 1);
    fs::write(&flag, b"").unwrap();
    assert_eq!(run_migrations("system", &mut out, &mut err_out), EXIT_OK);
    assert!(!migration_failed(sys_state.to_str().unwrap(), "1000000000.sh"));
    assert!(migration_done(sys_state.to_str().unwrap(), "1000000001.sh"));
}

#[test]
fn reporting_changes_nothing_and_mark_done_records_all() {
    let _g = lock();
    reset_seams();
    let (sys_dir, sys_state, _, _) = migration_sandbox();
    let marker = tempdir().join("ran");
    write_migration(
        &sys_dir,
        "1000000000.sh",
        &format!("#!/bin/sh\necho \"touch\"\ntouch {}\n", marker.display()),
    );
    let mut out = Vec::new();
    assert_eq!(report_migrations("system", "pending", &mut out), EXIT_NO_MATCH);
    assert!(String::from_utf8_lossy(&out).contains("pending"));
    out.clear();
    assert_eq!(report_migrations("system", "list", &mut out), EXIT_NO_MATCH);
    assert!(!marker.exists());
    assert!(!migration_done(sys_state.to_str().unwrap(), "1000000000.sh"));
    assert_eq!(mark_migrations_done("system"), EXIT_OK);
    assert!(!marker.exists());
    assert!(migration_done(sys_state.to_str().unwrap(), "1000000000.sh"));
    out.clear();
    assert_eq!(report_migrations("system", "list", &mut out), EXIT_OK);
    assert!(String::from_utf8_lossy(&out).contains("done"));
}

#[test]
fn user_migrations_use_the_users_state() {
    let _g = lock();
    reset_seams();
    let (_, _, user_state, _) = migration_sandbox();
    let (user_dir, _) = toren::migrate::migration_dirs("user");
    write_migration(Path::new(&user_dir), "1000000000.sh", "#!/bin/sh\necho \"user fix\"\n");
    let mut out = Vec::new();
    let mut err_out = Vec::new();
    assert_eq!(run_migrations("user", &mut out, &mut err_out), EXIT_OK);
    assert!(migration_done(user_state.to_str().unwrap(), "1000000000.sh"));
}

#[test]
fn doctor_reports_pending_and_failed_migrations() {
    let _g = lock();
    reset_seams();
    let (sys_dir, sys_state, _, _) = migration_sandbox();
    write_migration(&sys_dir, "1000000000.sh", "#!/bin/sh\necho \"x\"\n");
    let (text, code) = capture_stdout(|| report_migration_state(""));
    assert_eq!(code, EXIT_OK);
    assert!(text.contains("1 pending"), "pending: {code} {text:?}");
    fs::create_dir_all(&sys_state).unwrap();
    fs::write(sys_state.join("1000000000.sh.failed"), b"").unwrap();
    let (text, code) = capture_stdout(|| report_migration_state(""));
    assert_ne!(code, EXIT_OK);
    assert!(text.contains("FAILED"), "failed: {code} {text:?}");
}

#[test]
fn repository_migrations_follow_the_rules() {
    let repo = checkout_root().join("migrations");
    let mut seen = std::collections::HashMap::new();
    let mut count = 0;
    for kind in ["system", "user"] {
        for entry in fs::read_dir(repo.join(kind)).unwrap() {
            let entry = entry.unwrap();
            let name = entry.file_name().to_string_lossy().into_owned();
            if name == ".keep" {
                continue;
            }
            let path = repo.join(kind).join(&name);
            assert!(
                migration_name_matches(&name),
                "{kind}/{name}: name must be a Unix time and .sh"
            );
            if let Some(other) = seen.get(&name) {
                panic!("{kind}/{name}: same time as {other}");
            }
            seen.insert(name.clone(), kind.to_string());
            let body = fs::read_to_string(&path).unwrap();
            let mut lines = body.splitn(3, '\n');
            let first = lines.next().unwrap_or("");
            let second = lines.next().unwrap_or("");
            assert_eq!(first, "#!/bin/sh", "{kind}/{name}");
            assert!(
                second.starts_with("echo \"") && second.ends_with('"') && second.len() > 7,
                "{kind}/{name}: line 2 echo \"what it does\""
            );
            let out = Command::new("sh").args(["-n", path.to_str().unwrap()]).output().unwrap();
            assert!(out.status.success(), "{kind}/{name}: {}", String::from_utf8_lossy(&out.stderr));
            count += 1;
        }
    }
    assert!(count > 0, "no migrations found");
}

// --- mirror ---

fn mirror_write_file(path: &str, content: &str) -> Result<(), String> {
    if content.is_empty() {
        let _ = fs::remove_file(path);
        return Ok(());
    }
    fs::write(path, content).map_err(|e| e.to_string())
}

fn rank_probe(url: &str) -> Result<Duration, String> {
    if url == VOID_MIRRORS[0].url {
        return Ok(Duration::from_millis(300));
    }
    if url == VOID_MIRRORS[1].url {
        return Err("timeout".into());
    }
    Ok(Duration::from_millis(100))
}

#[test]
fn mirror_config_keeps_the_hyprland_repository_first() {
    let conf = mirror_config(
        "https://repo-de.voidlinux.org",
        &[
            "# comment".into(),
            "repository=https://raw.githubusercontent.com/example/hyprland/".into(),
            "repository=https://repo-fastly.voidlinux.org/current".into(),
        ],
    );
    let lines: Vec<&str> = conf.trim().lines().collect();
    assert_eq!(lines[1], "repository=https://raw.githubusercontent.com/example/hyprland/");
    assert!(!conf.contains("fastly"));
    assert!(conf.contains("repository=https://repo-de.voidlinux.org/current/multilib/nonfree"));
}

#[test]
fn rank_mirrors_drops_the_silent_and_sorts_the_rest() {
    let got = rank_mirrors(&VOID_MIRRORS[..3], rank_probe);
    assert_eq!(got.len(), 2);
    assert_eq!(got[0].mirror.url, VOID_MIRRORS[2].url);
}

#[test]
fn mirror_set_writes_the_file_and_reset_removes_it() {
    let _g = lock();
    reset_seams();
    let dir = tempdir();
    let conf = dir.join("00-toren-mirror.conf");
    let asura = dir.join("toren.conf");
    set_mirror_paths(conf.to_str().unwrap(), asura.to_str().unwrap());
    set_mirror_write(Some(mirror_write_file));
    fs::write(&asura, "repository=https://repo-fastly.voidlinux.org/current\n").unwrap();
    assert_eq!(current_mirror(), "https://repo-fastly.voidlinux.org");
    assert_eq!(toren_mirror(&s(&["set", "de"])), EXIT_OK);
    assert_eq!(current_mirror(), "https://repo-de.voidlinux.org");
    assert_eq!(toren_mirror(&s(&["set", "http://insecure.example"])), EXIT_USAGE);
    assert_eq!(toren_mirror(&s(&["reset"])), EXIT_OK);
    assert_eq!(current_mirror(), "https://repo-fastly.voidlinux.org");
    reset_seams();
}

// --- passkey ---

static PASSKEY_HOME: Mutex<String> = Mutex::new(String::new());

fn passkey_home() -> String {
    PASSKEY_HOME.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

fn passkey_user() -> String {
    "alice".into()
}

fn passkey_installed() -> bool {
    true
}

fn passkey_install() -> Result<(), String> {
    Ok(())
}

fn passkey_priv(args: &[&str]) -> Result<(), String> {
    match args.first().copied() {
        Some("cp") => {
            let data = fs::read(args[1]).map_err(|e| e.to_string())?;
            fs::write(args[2], data).map_err(|e| e.to_string())
        }
        Some("rm") => {
            for a in &args[1..] {
                if *a != "-f" {
                    let _ = fs::remove_file(a);
                }
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

fn passkey_register(args: &[&str]) -> Result<String, String> {
    assert_eq!(args, &["-n"]);
    Ok(":HANDLE1234567890,pubkey,es256,+presence".into())
}

fn passkey_fixture() -> (PathBuf, PathBuf) {
    let dir = tempdir();
    let home = dir.join("home");
    let etc = dir.join("pam.d");
    fs::create_dir_all(&home).unwrap();
    fs::create_dir_all(&etc).unwrap();
    let pam = "#%PAM-1.0\nauth include system-auth\naccount include system-auth\n";
    for n in ["sudo", "polkit-1", "greetd"] {
        fs::write(etc.join(n), pam).unwrap();
    }
    *PASSKEY_HOME.lock().unwrap() = home.to_string_lossy().into_owned();
    set_passkey_pam_paths(
        etc.join("sudo").to_str().unwrap(),
        etc.join("polkit-1").to_str().unwrap(),
        etc.join("greetd").to_str().unwrap(),
    );
    set_passkey_privileged(Some(passkey_priv));
    set_passkey_installed(Some(passkey_installed));
    set_passkey_install(Some(passkey_install));
    set_passkey_home(Some(passkey_home));
    set_passkey_user(Some(passkey_user));
    (home, etc)
}

#[test]
fn parse_and_write_passkeys_keep_other_users() {
    let content = "bob:BOBKEY,pub,es256,+presence\nalice:AAA,p,es256,+presence:BBB,p,es256,+presence\n";
    let got = parse_passkeys(content, "alice");
    assert_eq!(got.len(), 2);
    assert!(got[1].starts_with("BBB"));
    assert!(parse_passkeys(content, "carol").is_empty());
    let out = write_passkeys(content, "alice", &["AAA,p,es256,+presence".into()]);
    assert!(out.contains("bob:BOBKEY"));
    assert!(!out.contains("BBB"));
    let out = write_passkeys(content, "alice", &[]);
    assert!(!out.contains("alice"));
    assert!(out.contains("bob:"));
    assert_eq!(write_passkeys("", "alice", &["K".into()]), "alice:K\n");
}

#[test]
fn passkey_add_records_key_and_enables_sudo_and_polkit_only() {
    let _g = lock();
    reset_seams();
    let (home, etc) = passkey_fixture();
    set_passkey_register(Some(passkey_register));
    assert_eq!(toren_passkey(&s(&["add"])), EXIT_OK);
    let keys = home.join(".config/Yubico/u2f_keys");
    let data = fs::read_to_string(&keys).unwrap();
    assert_eq!(data, "alice:HANDLE1234567890,pubkey,es256,+presence\n");
    assert_eq!(fs::metadata(&keys).unwrap().permissions().mode() & 0o777, 0o600);
    for n in ["sudo", "polkit-1"] {
        let body = fs::read_to_string(etc.join(n)).unwrap();
        assert!(body.contains(passkey_block_line()), "{n} has no pam_u2f line:\n{body}");
        assert!(
            body.find(passkey_block_line()).unwrap() < body.find("auth include system-auth").unwrap(),
            "{n}: the key line must come before the password line:\n{body}"
        );
    }
    let greetd = fs::read_to_string(etc.join("greetd")).unwrap();
    assert!(!greetd.contains("pam_u2f"));
    let st = current_passkey_state();
    assert!(st.lock && st.sudo && st.polkit && !st.login && st.keys.len() == 1);
    assert_eq!(toren_passkey(&s(&["add"])), EXIT_OK);
    let data = fs::read_to_string(&keys).unwrap();
    assert_eq!(data.matches("HANDLE").count(), 1);
    reset_seams();
}

#[test]
fn passkey_login_is_opt_in_and_disable_restores_bytes() {
    let _g = lock();
    reset_seams();
    let (home, etc) = passkey_fixture();
    let orig = fs::read(etc.join("greetd")).unwrap();
    let keys = home.join(".config/Yubico/u2f_keys");
    save_passkeys(keys.to_str().unwrap(), "alice:K1,p,es256,+presence\n").unwrap();
    assert_eq!(toren_passkey(&s(&["enable", "--login"])), EXIT_OK);
    assert!(current_passkey_state().login);
    assert_eq!(toren_passkey(&s(&["disable", "--login"])), EXIT_OK);
    let st = current_passkey_state();
    assert!(!st.login && st.sudo);
    assert_eq!(toren_passkey(&s(&["disable"])), EXIT_OK);
    for n in ["sudo", "polkit-1", "greetd"] {
        let body = fs::read(etc.join(n)).unwrap();
        assert_eq!(body, orig, "{n} not restored byte for byte");
        assert!(!etc.join(format!("{n}.toren-passkey-bak")).exists());
    }
    assert!(!current_passkey_state().lock);
    reset_seams();
}

#[test]
fn passkey_enable_refuses_without_a_key() {
    let _g = lock();
    reset_seams();
    let (_, etc) = passkey_fixture();
    assert_eq!(toren_passkey(&s(&["enable"])), EXIT_FAIL);
    let body = fs::read_to_string(etc.join("sudo")).unwrap();
    assert!(!body.contains("pam_u2f"));
    reset_seams();
}

#[test]
fn passkey_remove() {
    let _g = lock();
    reset_seams();
    let (home, _) = passkey_fixture();
    let keys = home.join(".config/Yubico/u2f_keys");
    save_passkeys(keys.to_str().unwrap(), "bob:B\nalice:K1:K2:K3\n").unwrap();
    assert_eq!(toren_passkey(&s(&["remove", "2"])), EXIT_OK);
    assert_eq!(fs::read_to_string(&keys).unwrap(), "bob:B\nalice:K1:K3\n");
    assert_eq!(toren_passkey(&s(&["remove", "9"])), EXIT_USAGE);
    assert_eq!(toren_passkey(&s(&["remove", "all"])), EXIT_OK);
    assert_eq!(fs::read_to_string(&keys).unwrap(), "bob:B\n");
    reset_seams();
}

#[test]
fn fingerprint_and_passkey_blocks_coexist() {
    let orig = "#%PAM-1.0\nauth include system-auth\n";
    let both = passkey_pam_block().inject(&inject_pam_block(orig));
    assert!(both.contains(fprint_block_line()));
    assert!(both.contains(passkey_block_line()));
    assert_eq!(remove_pam_block(&passkey_pam_block().remove(&both)), orig);
}

// --- pkg ---

fn with_no_sudo() {
    set_pkg_sudo_pick(Some(Vec::new()));
}

#[test]
fn pkg_argv_xbps() {
    let _g = lock();
    with_no_sudo();
    let cases: &[(&str, &str, &[&str], &str, &[&str])] = &[
        ("install", "install", &["cpu"], "", &["xbps-install", "-S", "-y", "cpu"]),
        ("sync", "update", &[], "", &["xbps-install", "-S"]),
        ("upgrade everything", "upgrade", &[], "", &["xbps-install", "-Su"]),
        ("remove", "remove", &["pkg2"], "", &["xbps-remove", "-y", "pkg2"]),
        ("search", "search", &["ghostty"], "", &["xbps-query", "-Rs", "ghostty"]),
        ("hold", "hold", &["hyprland"], "", &["xbps-pkgdb", "-m", "hold", "hyprland"]),
        ("unhold", "unhold", &["hyprland"], "", &["xbps-pkgdb", "-m", "unhold", "hyprland"]),
        (
            "the repository rides first",
            "install",
            &["cpu"],
            "https://torenos.dev/xbps/unstable",
            &[
                "xbps-install",
                "-R",
                "https://torenos.dev/xbps/unstable",
                "-S",
                "-y",
                "cpu",
            ],
        ),
    ];
    for (name, verb, packages, repo, want) in cases {
        let pkgs: Vec<String> = packages.iter().map(|p| p.to_string()).collect();
        let got = pkg_argv("xbps", verb, &pkgs, repo).unwrap_or_else(|| panic!("{name}: not composed"));
        let want: Vec<String> = want.iter().map(|p| p.to_string()).collect();
        assert_eq!(got, want, "{name}");
    }
    set_pkg_sudo_pick(None);
}

#[test]
fn pkg_search_needs_no_sudo() {
    let _g = lock();
    set_pkg_sudo_pick(Some(vec!["sudo".into()]));
    let got = pkg_argv("xbps", "search", &s(&["ghostty"]), "").unwrap();
    assert_eq!(got, s(&["xbps-query", "-Rs", "ghostty"]));
    set_pkg_sudo_pick(None);
}

#[test]
fn pkg_argv_needs_packages() {
    let _g = lock();
    with_no_sudo();
    assert!(pkg_argv("xbps", "install", &[], "").is_none());
    assert!(pkg_argv("xbps", "ghost", &[], "").is_none());
    assert!(pkg_argv("unknown", "install", &s(&["cpu"]), "").is_none());
    assert!(pkg_argv("xbps", "update", &[], "").is_some());
    set_pkg_sudo_pick(None);
}

#[test]
fn pkg_argv_mise() {
    let _g = lock();
    with_no_sudo();
    let cases: &[(&str, &[&str], &[&str])] = &[
        ("install", &["node"], &["mise", "use", "-g", "node"]),
        ("update", &[], &["mise", "upgrade"]),
        ("upgrade", &[], &["mise", "upgrade"]),
        ("remove", &["node"], &["mise", "uninstall", "node"]),
        ("search", &["node"], &["mise", "search", "node"]),
    ];
    for (verb, args, want) in cases {
        let pkgs: Vec<String> = args.iter().map(|p| p.to_string()).collect();
        let got = pkg_argv("mise", verb, &pkgs, "").unwrap();
        let want: Vec<String> = want.iter().map(|p| p.to_string()).collect();
        assert_eq!(got, want, "mise {verb}");
    }
    set_pkg_sudo_pick(None);
}

#[test]
fn pkg_catalog_resolves_aliases_and_falls_back() {
    let (backend, got, ok) = resolve_pkg_catalog("xbps", &s(&["spotify"]));
    assert!(ok);
    assert_eq!(backend, "flatpak");
    assert_eq!(got, s(&["com.spotify.Client"]));
    let (backend, got, ok) = resolve_pkg_catalog("xbps", &s(&["unlisted"]));
    assert!(ok);
    assert_eq!(backend, "xbps");
    assert_eq!(got, s(&["unlisted"]));
    let (_, _, ok) = resolve_pkg_catalog("xbps", &s(&["spotify", "node"]));
    assert!(!ok);
}

#[test]
fn pkg_catalog_lists_every_curated_alias() {
    let mut out = Vec::new();
    assert_eq!(pkg_catalog_list(&mut out), EXIT_OK);
    let text = String::from_utf8(out).unwrap();
    for alias in pkg_catalog().keys() {
        assert!(text.contains(&format!("{alias}\t")), "catalog lacks {alias:?}");
    }
}

#[test]
fn pkg_main_routes_to_flatpak() {
    let fake = Fake::new();
    fake.out("flatpak install -y org.mozilla.firefox", "installed\n");
    let mut out = Vec::new();
    let mut err_out = Vec::new();
    let code = pkg_main(
        &s(&["install", "org.mozilla.firefox"]),
        &mut out,
        &mut err_out,
        &fake,
        "xbps",
    );
    assert_eq!(code, EXIT_OK, "{}", String::from_utf8_lossy(&err_out));
    assert!(fake.ran("flatpak install -y org.mozilla.firefox"));
}

#[test]
fn pkg_main_routes_catalog_alias_to_flatpak() {
    let fake = Fake::new();
    fake.out("flatpak install -y com.spotify.Client", "installed\n");
    let mut out = Vec::new();
    let mut err_out = Vec::new();
    let code = pkg_main(&s(&["install", "spotify"]), &mut out, &mut err_out, &fake, "xbps");
    assert_eq!(code, EXIT_OK);
    assert!(fake.ran("flatpak install -y com.spotify.Client"));
}

#[test]
fn pkg_main_routes_catalog_alias_to_mise() {
    let fake = Fake::new();
    fake.out("mise use -g node", "installed\n");
    let mut out = Vec::new();
    let mut err_out = Vec::new();
    let code = pkg_main(&s(&["install", "node"]), &mut out, &mut err_out, &fake, "xbps");
    assert_eq!(code, EXIT_OK);
    assert!(fake.ran("mise use -g node"));
}

#[test]
fn pkg_main_explicit_backend_skips_catalog() {
    let fake = Fake::new();
    fake.out("flatpak install -y spotify", "installed\n");
    let mut out = Vec::new();
    let mut err_out = Vec::new();
    let code = pkg_main(
        &s(&["-flatpak", "install", "spotify"]),
        &mut out,
        &mut err_out,
        &fake,
        "xbps",
    );
    assert_eq!(code, EXIT_OK, "{}", String::from_utf8_lossy(&err_out));
    assert!(fake.ran("flatpak install -y spotify"));
}

#[test]
fn pkg_main_runs_the_delivered_backend() {
    let _g = lock();
    with_no_sudo();
    let fake = Fake::new();
    fake.out("xbps-remove -y cpu", "removed\n");
    let mut out = Vec::new();
    let mut err_out = Vec::new();
    let code = pkg_main(&s(&["remove", "cpu"]), &mut out, &mut err_out, &fake, "xbps");
    assert_eq!(code, EXIT_OK, "{}", String::from_utf8_lossy(&err_out));
    assert!(String::from_utf8_lossy(&out).contains("removed"));
    set_pkg_sudo_pick(None);
}

#[test]
fn pkg_main_passes_the_exit_code_through() {
    let _g = lock();
    with_no_sudo();
    let fake = Fake::new();
    fake.fail("xbps-install -S -y cpu", exit(1, "mospheric"));
    let mut out = Vec::new();
    let mut err_out = Vec::new();
    let code = pkg_main(&s(&["install", "cpu"]), &mut out, &mut err_out, &fake, "xbps");
    assert_eq!(code, EXIT_FAIL);
    assert!(String::from_utf8_lossy(&err_out).contains("xbps-install -S -y cpu"));
    set_pkg_sudo_pick(None);
}

#[test]
fn pkg_main_usage() {
    let mut out = Vec::new();
    let mut err_out = Vec::new();
    assert_eq!(
        pkg_main(&[], &mut out, &mut err_out, &Fake::new(), "xbps"),
        EXIT_USAGE
    );
}

// --- power ---

fn power_priv(_args: &[&str]) -> Result<(), String> {
    Ok(())
}

fn serve_sysd(sock: &Path, reply: &'static str) -> thread::JoinHandle<String> {
    let ln = UnixListener::bind(sock).unwrap();
    thread::spawn(move || {
        let (conn, _) = ln.accept().unwrap();
        let mut reader = BufReader::new(conn);
        let mut line = String::new();
        let _ = reader.read_line(&mut line);
        let mut conn = reader.into_inner();
        let _ = conn.write_all(reply.as_bytes());
        line
    })
}

#[test]
fn power_subcommand() {
    let _g = lock();
    reset_seams();
    sandbox_home();
    set_power_privileged(Some(power_priv));
    assert_eq!(toren_power(&s(&["--help"])), EXIT_OK);
    assert_eq!(toren_power(&s(&["status"])), EXIT_OK);
    assert_eq!(toren_power(&s(&["profile"])), EXIT_OK);
    let sock = tempdir().join("sysd.sock");
    set_sysd_socket_path(sock.to_str().unwrap());
    let handle = serve_sysd(&sock, "{\"status\":\"ok\"}\n");
    assert_eq!(toren_power(&s(&["profile", "balanced"])), EXIT_OK);
    let _ = handle.join();
    assert_eq!(toren_power(&s(&["profile", "invalid"])), EXIT_USAGE);
    assert_eq!(toren_power(&s(&["threshold"])), EXIT_OK);
    assert_eq!(toren_power(&s(&["threshold", "80"])), EXIT_OK);
    assert_eq!(toren_power(&s(&["threshold", "invalid"])), EXIT_USAGE);
    assert_eq!(toren_power(&s(&["sleep"])), EXIT_OK);
    assert_eq!(toren_power(&s(&["sleep", "s2idle"])), EXIT_OK);
    assert_eq!(toren_power(&s(&["sleep", "invalid"])), EXIT_USAGE);
    assert_eq!(toren_power(&s(&["unknown"])), EXIT_USAGE);
    reset_seams();
}

#[test]
fn apply_via_sysd_sends_set_power_profile_and_checks_response() {
    let _g = lock();
    reset_seams();
    let sock = tempdir().join("sysd.sock");
    set_sysd_socket_path(sock.to_str().unwrap());
    let handle = serve_sysd(
        &sock,
        "{\"status\":\"ok\",\"message\":\"applied performance\"}\n",
    );
    assert!(apply_via_sysd("performance", "performance", "performance"));
    let line = handle.join().unwrap();
    let req: serde_json::Value = serde_json::from_str(line.trim()).unwrap();
    assert_eq!(req["action"], "set_power_profile");
    assert_eq!(req["profile"], "performance");
    reset_seams();
}

// --- quirks ---

#[test]
fn hardware_quirks_layered_matching() {
    let _ = resolve_hardware_dirs();
    let all_defs = load_all_hardware_quirks().expect("load quirks");
    let tuf = Fields {
        sys_vendor: "ASUSTeK COMPUTER INC.".into(),
        product_name: "ASUS TUF Gaming F15 FX507ZC4_FX507ZC4".into(),
        product_family: "ASUS TUF Gaming F15".into(),
        board_name: "FX507ZC4".into(),
        chassis_type: "notebook".into(),
        ..Fields::default()
    };
    let tuf_pci = [Device {
        vendor: "0x10de".into(),
        device: "0x25a2".into(),
        ..Device::default()
    }];
    let mut matched_tuf = Vec::new();
    for d in &all_defs {
        let (ok, reasons) = match_quirk(d, &tuf, &tuf_pci, &[], &AcpiState::default(), &[]);
        if ok {
            matched_tuf.push(MatchedLayer {
                def: d.clone(),
                layer: d.layer,
                reasons,
            });
        }
    }
    assert!(
        matched_tuf.len() >= 4,
        "expected at least 4 layers matching TUF machine, got {}",
        matched_tuf.len()
    );
    let (files, _, _, _, _) = resolve_plan(&matched_tuf);
    assert!(!files.is_empty(), "expected resolved files, got 0");

    let tp = Fields {
        sys_vendor: "LENOVO".into(),
        product_name: "ThinkPad T14 Gen 2".into(),
        product_family: "ThinkPad T14".into(),
        chassis_type: "notebook".into(),
        ..Fields::default()
    };
    let mut has_generic = false;
    let mut has_thinkpad = false;
    for d in &all_defs {
        let (ok, _) = match_quirk(d, &tp, &[], &[], &AcpiState::default(), &[]);
        if ok {
            if d.id == "generic-laptop" {
                has_generic = true;
            }
            if d.id == "lenovo-thinkpad" {
                has_thinkpad = true;
            }
        }
    }
    assert!(has_generic && has_thinkpad);

    let xps = Fields {
        sys_vendor: "Dell Inc.".into(),
        product_name: "XPS 13 9310".into(),
        product_family: "XPS".into(),
        chassis_type: "notebook".into(),
        ..Fields::default()
    };
    let mut has_dell = false;
    let mut has_xps = false;
    for d in &all_defs {
        let (ok, _) = match_quirk(d, &xps, &[], &[], &AcpiState::default(), &[]);
        if ok {
            if d.id == "dell-laptop" {
                has_dell = true;
            }
            if d.id == "dell-xps" {
                has_xps = true;
            }
        }
    }
    assert!(has_dell && has_xps);

    let desktop = Fields {
        sys_vendor: "Micro-Star International Co., Ltd.".into(),
        product_name: "MS-7C37".into(),
        product_family: "Custom Desktop".into(),
        chassis_type: "desktop".into(),
        ..Fields::default()
    };
    let mut matched_desktop = Vec::new();
    for d in &all_defs {
        let (ok, _) = match_quirk(d, &desktop, &[], &[], &AcpiState::default(), &[]);
        if ok && d.layer < Layer::Component {
            matched_desktop.push(d.id.clone());
        }
    }
    assert!(
        matched_desktop.is_empty(),
        "desktop machine matched laptop layers: {matched_desktop:?}"
    );
}

#[test]
fn grub_kernel_parameters() {
    let dir = tempdir();
    let grub = dir.join("grub");
    let initial = "GRUB_DEFAULT=0\nGRUB_TIMEOUT=5\nGRUB_DISTRIBUTOR=\"Toren\"\nGRUB_CMDLINE_LINUX_DEFAULT=\"loglevel=4 quiet\"\n";
    fs::write(&grub, initial).unwrap();
    let params = s(&["nvidia-drm.modeset=1", "mem_sleep_default=deep"]);
    let data = fs::read_to_string(&grub).unwrap();
    fs::write(&grub, update_grub_cmdline_params(&data, &params, true)).unwrap();
    let after_add = fs::read_to_string(&grub).unwrap();
    assert!(after_add.contains("nvidia-drm.modeset=1"));
    assert!(after_add.contains("mem_sleep_default=deep"));
    let data = fs::read_to_string(&grub).unwrap();
    fs::write(&grub, update_grub_cmdline_params(&data, &params, false)).unwrap();
    let after_remove = fs::read_to_string(&grub).unwrap();
    assert!(!after_remove.contains("nvidia-drm.modeset=1"));
    assert!(!after_remove.contains("mem_sleep_default=deep"));
    assert!(after_remove.contains("loglevel=4 quiet"));
}

// --- recovery ---

static RECOVERY_CALLS: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn rec_doctor() -> i32 {
    RECOVERY_CALLS.lock().unwrap().push("doctor".into());
    EXIT_OK
}
fn rec_reset() -> i32 {
    RECOVERY_CALLS.lock().unwrap().push("reset".into());
    EXIT_OK
}
fn rec_reinstall() -> i32 {
    RECOVERY_CALLS.lock().unwrap().push("reinstall".into());
    EXIT_OK
}
fn rec_rollback() -> i32 {
    RECOVERY_CALLS.lock().unwrap().push("rollback".into());
    EXIT_OK
}
fn rec_safe() -> i32 {
    RECOVERY_CALLS.lock().unwrap().push("safemode".into());
    EXIT_OK
}
fn rec_logs() -> i32 {
    RECOVERY_CALLS.lock().unwrap().push("logs".into());
    EXIT_OK
}

#[test]
fn recovery_menu_choices() {
    let _g = lock();
    let cases: &[(&str, &str, &str)] = &[
        ("1\ny\n7\n", "doctor", "[Option 1: System Doctor]"),
        ("1\nn\n7\n", "", "[Option 1: System Doctor]"),
        ("2\ny\n7\n", "reset", "[Option 2: Reset Desktop Configuration]"),
        ("3\ny\n7\n", "reinstall", "[Option 3: Reinstall Shipped ASURA Files]"),
        ("4\ny\n7\n", "rollback", "[Option 4: System Snapshots]"),
        ("5\ny\n7\n", "safemode", "[Option 5: Safe-Mode Session]"),
        ("6\ny\n7\n", "logs", "[Option 6: View System & Session Logs]"),
        ("7\n", "", "Exiting recovery menu."),
        ("q\n", "", "Exiting recovery menu."),
    ];
    for (input, want_calls, want_output) in cases {
        RECOVERY_CALLS.lock().unwrap().clear();
        let mut out = Vec::new();
        let mut runner = RecoveryRunner {
            reader: BufReader::new(input.as_bytes()),
            out: &mut out,
            doctor: rec_doctor,
            reset: rec_reset,
            reinstall: rec_reinstall,
            rollback: rec_rollback,
            safe_mode: rec_safe,
            show_logs: rec_logs,
        };
        assert_eq!(run_recovery_menu(&mut runner), EXIT_OK);
        let got = RECOVERY_CALLS.lock().unwrap().join(",");
        assert_eq!(got, *want_calls, "input {input:?}");
        let text = String::from_utf8_lossy(&out);
        assert!(
            text.contains(want_output),
            "output missing {want_output:?}\n{text}"
        );
    }
}

// --- refresh ---

#[test]
fn refresh_syncs_services_and_restarts_the_session() {
    let _g = lock();
    reset_seams();
    let home = sandbox_home();
    std::env::set_var("HYPRLAND_INSTANCE_SIGNATURE", "sig1");
    let src = tempdir();
    write_file(&src.join("quickshell/run"), "new run\n", 0o755);
    write_file(&src.join("quickshell/log/run"), "new log\n", 0o755);
    write_file(&src.join("torend/run"), "daemon\n", 0o755);
    write_file(&src.join("torend/down"), "", 0o644);
    let svc = home.join(".config/service");
    write_file(&svc.join("quickshell/run"), "old run\n", 0o755);
    write_file(&svc.join("quickshell/supervise/stat"), "run\n", 0o644);
    let look = tempdir().join("hyprland.conf");
    write_file(&look, "# look\n", 0o644);
    set_refresh_paths(src.to_str().unwrap(), look.to_str().unwrap());
    let shell_restart = format!("sv restart {}", svc.join("quickshell").display());
    let fake = Fake::new();
    fake.out("env HYPRLAND_INSTANCE_SIGNATURE=sig1 hyprctl reload", "ok")
        .fail(&shell_restart, exit(1, "timeout: run: quickshell\n"))
        .out("pkill -x quickshell", "")
        .out(
            &format!("sv status {}", svc.join("torend").display()),
            "run: torend\n",
        )
        .out(&format!("sv restart {}", svc.join("torend").display()), "");
    let mut out = Vec::new();
    let mut err_out = Vec::new();
    let code = refresh_main(&mut out, &mut err_out, &fake);
    assert_eq!(
        code,
        EXIT_OK,
        "stderr {:?} stdout {:?}",
        String::from_utf8_lossy(&err_out),
        String::from_utf8_lossy(&out)
    );
    let stdout = String::from_utf8_lossy(&out);
    for w in [
        "services:   2 synced",
        "compositor: reloaded",
        "shell:      restarted",
        "daemons:    restarted torend",
    ] {
        assert!(stdout.contains(w), "stdout lacks {w:?}:\n{stdout}");
    }
    assert_eq!(fs::read_to_string(svc.join("quickshell/run")).unwrap(), "new run\n");
    assert_eq!(
        fs::read_to_string(svc.join("quickshell/supervise/stat")).unwrap(),
        "run\n"
    );
    assert!(!svc.join("torend/down").exists());
    let shell_conf = fs::read_to_string(home.join(".config/toren/hyprland/shell.conf")).unwrap();
    assert!(shell_conf.contains(&format!("source = {}", look.display())));
    reset_seams();
}

#[test]
fn sync_user_services_needs_a_service_dir() {
    let src = tempdir();
    fs::create_dir_all(src.join("quickshell")).unwrap();
    let (n, err) = match sync_user_services(src.to_str().unwrap(), tempdir().join("missing").to_str().unwrap())
    {
        Ok(n) => (n, None),
        Err(e) => (0, Some(e)),
    };
    assert!(err.is_none());
    assert_eq!(n, 0);
}

#[test]
fn refresh_without_a_desktop_session() {
    let _g = lock();
    reset_seams();
    let home = sandbox_home();
    std::env::set_var("HYPRLAND_INSTANCE_SIGNATURE", "");
    fs::create_dir_all(home.join(".config/service/quickshell")).unwrap();
    let mut out = Vec::new();
    let mut err_out = Vec::new();
    let code = refresh_main(&mut out, &mut err_out, &Fake::new());
    assert_eq!(code, EXIT_OK, "{}", String::from_utf8_lossy(&err_out));
    let stdout = String::from_utf8_lossy(&out);
    assert!(stdout.contains("compositor: no desktop session; skipped"));
    assert!(stdout.contains("shell:      no desktop session; skipped"));
    assert!(!String::from_utf8_lossy(&err_out).contains("not restarted"));
}

#[test]
fn refresh_says_when_the_shell_is_not_running() {
    let _g = lock();
    reset_seams();
    let home = sandbox_home();
    std::env::set_var("HYPRLAND_INSTANCE_SIGNATURE", "sig1");
    let svc = home.join(".config/service");
    fs::create_dir_all(svc.join("quickshell")).unwrap();
    let shell_path = svc.join("quickshell");
    let fake = Fake::new();
    fake.out("env HYPRLAND_INSTANCE_SIGNATURE=sig1 hyprctl reload", "ok")
        .fail(
            &format!("sv restart {}", shell_path.display()),
            exit(1, "timeout: run: quickshell\n"),
        )
        .fail("pkill -x quickshell", exit(1, ""))
        .fail("pgrep -x quickshell", exit(1, ""));
    let mut out = Vec::new();
    let mut err_out = Vec::new();
    assert_eq!(refresh_main(&mut out, &mut err_out, &fake), EXIT_OK);
    assert!(String::from_utf8_lossy(&out).contains("shell:      not running; nothing to restart"));
}

#[test]
fn refresh_fails_when_a_live_shell_cannot_be_restarted() {
    let _g = lock();
    reset_seams();
    let home = sandbox_home();
    std::env::set_var("HYPRLAND_INSTANCE_SIGNATURE", "sig1");
    let svc = home.join(".config/service");
    fs::create_dir_all(svc.join("quickshell")).unwrap();
    let shell_path = svc.join("quickshell");
    let fake = Fake::new();
    fake.out("env HYPRLAND_INSTANCE_SIGNATURE=sig1 hyprctl reload", "ok")
        .fail(
            &format!("sv restart {}", shell_path.display()),
            exit(1, "timeout\n"),
        )
        .fail("pkill -x quickshell", exit(1, "permission denied\n"))
        .out("pgrep -x quickshell", "1234\n");
    let mut out = Vec::new();
    let mut err_out = Vec::new();
    assert_ne!(refresh_main(&mut out, &mut err_out, &fake), EXIT_OK);
    assert!(String::from_utf8_lossy(&err_out).contains("not restarted"));
}

// --- reinstall ---

#[test]
fn reinstall_plan_targets_apply_repo() {
    let repo_dir = "/fake/repo";
    let commit = "abcdef1234567890";
    let root = "/target/root";
    let mut plan = reinstall_plan(repo_dir, commit, root);
    if unsafe { libc::geteuid() } != 0 {
        assert_eq!(plan[0], "sudo");
        plan.remove(0);
    }
    assert!(plan.len() >= 3, "{plan:?}");
    assert_eq!(plan[0], "sh");
    assert!(plan[1].ends_with("apply-repo.sh"));
    assert_eq!(plan[2], repo_dir);
    if plan.len() >= 4 {
        assert_eq!(plan[3], root);
    }
}

#[test]
fn reinstall_requires_applied_commit() {
    let tmp = tempdir();
    assert_ne!(toren_reinstall(&s(&["--root", tmp.to_str().unwrap()])), EXIT_OK);
}

#[test]
fn reinstall_detects_applied_commit() {
    let tmp = tempdir();
    let commit_file = tmp.join("usr/share/toren/applied-commit");
    write_file(&commit_file, "1122334455667788\n", 0o644);
    assert_eq!(applied_commit(tmp.to_str().unwrap()), "1122334455667788");
}

static REINSTALL_ROOT: Mutex<String> = Mutex::new(String::new());

fn reinstall_apply_stub(_repo: &str, root: &str) -> Result<(), String> {
    *REINSTALL_ROOT.lock().unwrap() = root.to_string();
    Ok(())
}

#[test]
fn reinstall_execution() {
    let _g = lock();
    reset_seams();
    let tmp = tempdir();
    let commit_file = tmp.join("usr/share/toren/applied-commit");
    fs::create_dir_all(commit_file.parent().unwrap()).unwrap();
    let head = git_out(".", &["rev-parse", "HEAD"]);
    if head.is_empty() {
        return;
    }
    fs::write(&commit_file, format!("{head}\n")).unwrap();
    REINSTALL_ROOT.lock().unwrap().clear();
    set_reinstall_apply(Some(reinstall_apply_stub));
    let code = toren_reinstall(&s(&["--root", tmp.to_str().unwrap()]));
    assert_eq!(code, EXIT_OK);
    assert_eq!(*REINSTALL_ROOT.lock().unwrap(), tmp.to_string_lossy());
    reset_seams();
}

// --- reload ---

#[test]
fn reload_covers_shell_and_daemon() {
    let _g = lock();
    reset_seams();
    let home = sandbox_home();
    let svc = home.join(".config/service");
    let shell = format!("sv restart {}", svc.join("quickshell").display());
    let status = format!("sv status {}", svc.join("torend").display());
    let daemon = format!("sv restart {}", svc.join("torend").display());

    let fake = Fake::new();
    fake.out(&shell, "")
        .out(&status, "run: torend: (pid 1234) 10s\n")
        .out(&daemon, "");
    let mut out = Vec::new();
    let mut err_out = Vec::new();
    assert_eq!(reload_main(&[], &mut out, &mut err_out, &fake), EXIT_OK);
    let stdout = String::from_utf8_lossy(&out);
    assert!(stdout.contains("shell:   reloaded"));
    assert!(stdout.contains("daemon:  reloaded"));
    assert!(fake.ran(&shell) && fake.ran(&status) && fake.ran(&daemon));

    let fake = Fake::new();
    fake.out(&shell, "").fail(
        &status,
        exit(
            1,
            "fail: torend: unable to change to service directory: file does not exist\n",
        ),
    );
    out.clear();
    err_out.clear();
    assert_eq!(reload_main(&[], &mut out, &mut err_out, &fake), EXIT_OK);
    let stdout = String::from_utf8_lossy(&out);
    assert!(stdout.contains("shell:   reloaded"));
    assert!(stdout.contains("daemon:  not running"));
    assert!(!fake.ran(&daemon));

    let fake = Fake::new();
    fake.fail(
        &shell,
        exit(1, "fail: quickshell: unable to change to service directory\n"),
    )
    .fail(
        &status,
        exit(1, "fail: torend: unable to change to service directory\n"),
    );
    out.clear();
    err_out.clear();
    assert_eq!(reload_main(&[], &mut out, &mut err_out, &fake), EXIT_FAIL);
    assert!(String::from_utf8_lossy(&err_out)
        .contains("shell:   not reloaded: fail: quickshell: unable to change to service directory"));
}

#[test]
fn reload_takes_no_arguments() {
    let fake = Fake::new();
    let mut out = Vec::new();
    let mut err_out = Vec::new();
    assert_eq!(
        reload_main(&s(&["shell"]), &mut out, &mut err_out, &fake),
        EXIT_USAGE
    );
    assert!(fake.calls().is_empty());
}

// --- reset ---

#[test]
fn reset_desktop_backup_and_restore() {
    let _g = lock();
    reset_seams();
    let tmp_home = sandbox_home();
    let fake_ii = br#"{"theme": "custom-neon", "dark_mode": true, "volume": 85}"#;
    let fake_user = b"# Custom user keybindings\nbind = SUPER, X, exec, custom-terminal\n";
    let fake_edits = b"custom user overlay edit content\n";
    let fake_walls = br#"{"wallpaper": "neon-city.png", "blur": 15}"#;
    let ii = tmp_home.join(".config/toren/desktop/config.json");
    let user_conf = tmp_home.join(".config/toren/hyprland/user.conf");
    let edits = tmp_home.join(".config/toren/user_edits/shell.json");
    let walls = tmp_home.join(".local/state/toren/toren-walls.json");
    write_file(&ii, std::str::from_utf8(fake_ii).unwrap(), 0o644);
    write_file(&user_conf, std::str::from_utf8(fake_user).unwrap(), 0o644);
    write_file(&edits, std::str::from_utf8(fake_edits).unwrap(), 0o644);
    write_file(&walls, std::str::from_utf8(fake_walls).unwrap(), 0o644);
    assert_eq!(
        toren_reset(&s(&["--desktop", "--root", tmp_home.to_str().unwrap()])),
        EXIT_OK
    );
    assert!(!ii.exists());
    assert!(!user_conf.exists());
    assert!(!edits.exists());
    assert!(!walls.exists());
    let backups = tmp_home.join(".local/state/toren/backups");
    let entries: Vec<_> = fs::read_dir(&backups).unwrap().flatten().collect();
    assert!(!entries.is_empty());
    let backup_dir = backups.join(entries[0].file_name());
    assert_eq!(
        toren_reset(&s(&[
            "--restore",
            backup_dir.to_str().unwrap(),
            "--root",
            tmp_home.to_str().unwrap()
        ])),
        EXIT_OK
    );
    assert_eq!(fs::read(&ii).unwrap(), fake_ii);
    assert_eq!(fs::read(&user_conf).unwrap(), fake_user);
    assert_eq!(fs::read(&edits).unwrap(), fake_edits);
    assert_eq!(fs::read(&walls).unwrap(), fake_walls);
}

// --- role ---

#[test]
fn toren_role_usage() {
    assert_eq!(toren_role(&s(&["--help"])), EXIT_OK);
    assert_eq!(toren_role(&s(&["status"])), EXIT_OK);
    assert_eq!(toren_role(&s(&["invalid-role"])), EXIT_USAGE);
}

// --- rollback ---

#[test]
fn rollback_usage() {
    assert_eq!(toren_rollback(&s(&["--invalid-flag"])), EXIT_USAGE);
}

#[test]
fn rollback_list_empty() {
    let _g = lock();
    reset_seams();
    sandbox_home();
    let snaps = tempdir();
    set_snapshot_dir(snaps.to_str().unwrap());
    let temp = tempdir();
    assert_eq!(
        toren_rollback(&s(&["--root", temp.to_str().unwrap(), "--list"])),
        EXIT_OK
    );
    reset_seams();
}

#[test]
fn rollback_system_list() {
    let _g = lock();
    reset_seams();
    sandbox_home();
    let snaps = tempdir();
    set_snapshot_dir(snaps.to_str().unwrap());
    assert_eq!(toren_rollback(&s(&["--system"])), EXIT_OK);
    reset_seams();
}

#[test]
fn rollback_nonexistent_system_snapshot() {
    let _g = lock();
    reset_seams();
    sandbox_home();
    let snaps = tempdir();
    set_snapshot_dir(snaps.to_str().unwrap());
    assert_eq!(
        toren_rollback(&s(&["--system", "non-existent-snapshot-12345"])),
        EXIT_FAIL
    );
    reset_seams();
}

#[test]
fn is_btrfs_snapshot_helper() {
    let _g = lock();
    reset_seams();
    let temp = tempdir();
    set_snapshot_dir(temp.to_str().unwrap());
    let snap = temp.join("snap1");
    assert!(!is_btrfs_snapshot(snap.to_str().unwrap()));
    fs::create_dir(&snap).unwrap();
    assert!(is_btrfs_snapshot(snap.to_str().unwrap()));
    reset_seams();
}

#[test]
fn system_rollback_plan_is_writable_and_ordered() {
    let (steps, aside) = system_rollback_plan("/dev/sda2", "/tmp/top", "pre-update-1", "20261118T000000Z");
    assert_eq!(aside, "@pre-rollback-20261118T000000Z");
    let want = [
        "mkdir -p /tmp/top",
        "mount -o subvolid=5 /dev/sda2 /tmp/top",
        "test -d /tmp/top/@snapshots/pre-update-1",
        "mv /tmp/top/@ /tmp/top/@pre-rollback-20261118T000000Z",
        "btrfs subvolume snapshot /tmp/top/@snapshots/pre-update-1 /tmp/top/@",
        "umount /tmp/top",
    ];
    assert_eq!(steps.len(), want.len());
    for (i, step) in steps.iter().enumerate() {
        assert_eq!(step.join(" "), want[i]);
        assert!(!step.join(" ").contains("-r "));
    }
}

// --- services ---

static SERVICE_RAN: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn service_priv(args: &[&str]) -> Result<(), String> {
    SERVICE_RAN
        .lock()
        .unwrap()
        .push(args.join(" "));
    match args.first().copied() {
        Some("ln") => std::os::unix::fs::symlink(args[2], args[3]).map_err(|e| e.to_string()),
        Some("rm") => fs::remove_file(args[2]).map_err(|e| e.to_string()),
        _ => Ok(()),
    }
}

fn service_installed_true(_pkg: &str) -> bool {
    true
}

fn service_installed_false(_pkg: &str) -> bool {
    false
}

fn service_sandbox(installed: bool) -> PathBuf {
    let base = tempdir();
    let defs = base.join("sv");
    let enabled = base.join("service");
    set_service_paths(defs.to_str().unwrap(), enabled.to_str().unwrap());
    for d in [enabled.clone(), defs.join("sshd"), defs.join("docker")] {
        fs::create_dir_all(d).unwrap();
    }
    SERVICE_RAN.lock().unwrap().clear();
    set_service_installed(Some(if installed {
        service_installed_true
    } else {
        service_installed_false
    }));
    set_service_privileged(Some(service_priv));
    std::env::set_var("SUDO_USER", "");
    enabled
}

#[test]
fn enable_links_the_service_and_disable_unlinks_it() {
    let _g = lock();
    reset_seams();
    let enabled = service_sandbox(true);
    assert_eq!(toren_enable(&s(&["ssh"])), EXIT_OK);
    assert!(enabled.join("sshd").symlink_metadata().is_ok());
    assert_eq!(toren_enable(&s(&["ssh"])), EXIT_OK);
    assert_eq!(SERVICE_RAN.lock().unwrap().len(), 1);
    assert_eq!(toren_disable(&s(&["ssh"])), EXIT_OK);
    assert!(enabled.join("sshd").symlink_metadata().is_err());
    reset_seams();
}

#[test]
fn enable_installs_a_missing_package_first() {
    let _g = lock();
    reset_seams();
    service_sandbox(false);
    let _ = toren_enable(&s(&["ssh"]));
    let ran = SERVICE_RAN.lock().unwrap().clone();
    assert!(!ran.is_empty());
    assert_eq!(ran[0], "xbps-install -Sy openssh");
    reset_seams();
}

#[test]
fn enable_refuses_unknown_services_and_ones_with_no_definition() {
    let _g = lock();
    reset_seams();
    service_sandbox(true);
    assert_eq!(toren_enable(&s(&["teleport"])), EXIT_USAGE);
    assert_eq!(toren_enable(&s(&["tailscale"])), EXIT_FAIL);
    reset_seams();
}

// --- share ---

static SHARE_JSON: Mutex<Vec<u8>> = Mutex::new(Vec::new());

fn share_status_stub() -> Result<Vec<u8>, String> {
    Ok(SHARE_JSON.lock().unwrap().clone())
}

fn share_unavailable() -> bool {
    false
}

fn share_available() -> bool {
    true
}

#[test]
fn share_unavailable_when_tailscale_off() {
    let _g = lock();
    reset_seams();
    set_share_available(Some(share_unavailable));
    assert_eq!(toren_share(&s(&["devices"])), EXIT_FAIL);
    reset_seams();
}

#[test]
fn share_send_missing_file() {
    let _g = lock();
    reset_seams();
    *SHARE_JSON.lock().unwrap() =
        br#"{"Self":{"HostName":"box","DNSName":"box.ts.net","Online":true},"Peer":{}}"#.to_vec();
    set_share_status(Some(share_status_stub));
    assert_eq!(share_send("/nonexistent/file.txt", "myphone"), EXIT_FAIL);
    reset_seams();
}

#[test]
fn share_devices_parse() {
    let _g = lock();
    reset_seams();
    *SHARE_JSON.lock().unwrap() = br#"{
			"Self": {"HostName": "toren-laptop", "DNSName": "toren-laptop.net", "Online": true},
			"Peer": {
				"peer1": {"HostName": "phone", "DNSName": "phone.net", "Online": true, "OS": "iOS"},
				"peer2": {"HostName": "workstation", "DNSName": "workstation.net", "Online": false, "OS": "linux"}
			}
		}"#
    .to_vec();
    set_share_status(Some(share_status_stub));
    set_share_available(Some(share_available));
    assert_eq!(share_devices(), EXIT_OK);
    reset_seams();
}

// --- snapshot ---

#[test]
fn snapshots_list_newest_first_across_kinds() {
    let dir = tempdir();
    for n in [
        "pre-update-20261101-120000",
        "pre-install-20261115-090000",
        "pre-update-20261120-080000",
        "manual-20261110-100000",
        "before-big-change",
    ] {
        fs::create_dir_all(dir.join(n)).unwrap();
    }
    let got = list_snapshots_in(dir.to_str().unwrap()).unwrap();
    let want = "pre-update-20261120-080000 pre-install-20261115-090000 manual-20261110-100000 pre-update-20261101-120000";
    assert!(got.join(" ").starts_with(want), "{got:?}");
    assert_eq!(got.len(), 5);
}

#[test]
fn describe_snapshot_says_when_why_and_which_asura() {
    let dir = tempdir();
    let name = "pre-install-20261115-090000";
    let commit_file = dir.join(name).join("usr/share/toren/applied-commit");
    write_file(&commit_file, "0123456789abcdef\n", 0o644);
    let line = describe_snapshot(dir.to_str().unwrap(), name);
    for want in [
        name,
        "2026-11-15 09:00",
        "before installing or removing packages",
        "(ASURA 01234567)",
    ] {
        assert!(line.contains(want), "{line:?} lacks {want:?}");
    }
    fs::create_dir_all(dir.join("by-hand")).unwrap();
    let line = describe_snapshot(dir.to_str().unwrap(), "by-hand");
    assert!(line.contains("by hand or by another tool"), "{line}");
}

#[test]
fn pruning_keeps_the_newest_of_each_kind_and_never_manual_ones() {
    let names = s(&[
        "pre-update-1",
        "pre-update-2",
        "pre-update-3",
        "pre-install-1",
        "pre-install-2",
        "manual-1",
        "manual-2",
        "manual-3",
    ]);
    assert_eq!(
        old_snapshots(&names, SNAPSHOT_PRE_UPDATE, 2).join(" "),
        "pre-update-1"
    );
    assert!(old_snapshots(&names, SNAPSHOT_PRE_INSTALL, 2).is_empty());
}

#[test]
fn snapshot_create_rejects_an_unknown_reason() {
    assert_eq!(
        toren_snapshot(&s(&["create", "--reason", "whenever"])),
        EXIT_USAGE
    );
}

// --- update ---

#[test]
fn is_toren_repo_detects_shell_hub() {
    let tmp = tempdir();
    assert!(!is_toren_repo(tmp.to_str().unwrap()));
    fs::create_dir(tmp.join(".git")).unwrap();
    assert!(!is_toren_repo(tmp.to_str().unwrap()));
    fs::create_dir_all(tmp.join("shell/hub")).unwrap();
    assert!(is_toren_repo(tmp.to_str().unwrap()));
}

#[test]
fn find_or_clone_repo_from_env() {
    let _g = lock();
    let tmp = tempdir();
    fs::create_dir(tmp.join(".git")).unwrap();
    fs::create_dir_all(tmp.join("shell/hub")).unwrap();
    std::env::set_var("ASURA_SRC_DIR", &tmp);
    let repo = find_or_clone_repo("main").unwrap();
    assert_eq!(repo, tmp.to_string_lossy());
    std::env::remove_var("ASURA_SRC_DIR");
}

#[test]
fn toren_update_dry_run_unprivileged() {
    let _g = lock();
    reset_seams();
    sandbox_home();
    let tmp = tempdir();
    fs::create_dir_all(tmp.join("home/.config/toren")).unwrap();
    fs::create_dir_all(tmp.join("usr/share/toren")).unwrap();
    assert_eq!(
        toren_update(&s(&["--root", tmp.to_str().unwrap(), "--dry-run", "--no-snapshot"])),
        EXIT_OK
    );
}

#[test]
fn apply_repo_args_include_root() {
    let mut args = apply_repo_args("/src/toren", "/");
    let want = Path::new("/src/toren").join("installation/apply-repo.sh");
    if unsafe { libc::geteuid() } != 0 {
        assert_eq!(args[0], "sudo");
        args.remove(0);
    }
    assert_eq!(args.len(), 3);
    assert_eq!(args[0], "sh");
    assert_eq!(args[1], want.to_string_lossy());
    assert_eq!(args[2], "/src/toren");
    let args = apply_repo_args("/src/toren", "/mnt/target");
    assert_eq!(args.last().unwrap(), "/mnt/target");
}

#[test]
fn apply_repo_refuses_old_checkout() {
    assert!(apply_repo(tempdir().to_str().unwrap(), "/").is_err());
}

#[test]
fn parse_broken_shlibs_collects_packages_and_libs() {
    let out = "[*] Updating repository ...\n\
aquamarine-0.8.0_2: broken, unresolvable shlib `libdisplay-info.so.2'\n\
hyprgraphics-0.1.3_2: broken, unresolvable shlib `libjxl.so.0.11'\n\
hyprgraphics-0.1.3_2: broken, unresolvable shlib `libjxl_threads.so.0.11'\n\
ERROR: Transaction aborted due to unresolved shlibs.\n";
    let (pkgs, libs) = parse_broken_shlibs(out);
    assert_eq!(pkgs.join(" "), "aquamarine hyprgraphics");
    assert_eq!(
        libs.join(" "),
        "libdisplay-info.so.2 libjxl.so.0.11 libjxl_threads.so.0.11"
    );
}

#[test]
fn old_update_snapshots_keeps_newest() {
    let names = s(&[
        "pre-update-20261101-100000",
        "manual-backup",
        "pre-update-20261103-100000",
        "pre-update-20261102-100000",
        "pre-update-20261105-100000",
        "pre-update-20261104-100000",
    ]);
    let got = toren::snapshot::old_update_snapshots(&names, 3);
    assert_eq!(
        got.join(" "),
        "pre-update-20261101-100000 pre-update-20261102-100000"
    );
    assert!(toren::snapshot::old_update_snapshots(&names, 10).is_empty());
}

#[test]
fn resolve_update_branch_honours_flags() {
    let tmp = tempdir();
    assert_eq!(resolve_update_branch(false, "", "", tmp.to_str().unwrap()), "main");
    assert_eq!(
        resolve_update_branch(true, "", "", tmp.to_str().unwrap()),
        "dev-unstable"
    );
    assert_eq!(
        resolve_update_branch(false, "custom", "", tmp.to_str().unwrap()),
        "custom"
    );
    assert_eq!(
        resolve_update_branch(false, "", "unstable", tmp.to_str().unwrap()),
        "dev-unstable"
    );
    assert_eq!(
        resolve_update_branch(false, "", "stable", tmp.to_str().unwrap()),
        "main"
    );
}

// --- upkeep ---

static BOOTED_KERNEL: Mutex<String> = Mutex::new(String::new());
static NOTIFY_SENT: Mutex<Vec<String>> = Mutex::new(Vec::new());
static CHECK_TEXT: Mutex<String> = Mutex::new(String::new());
static CHECK_CODE: Mutex<i32> = Mutex::new(0);

fn booted_kernel() -> String {
    BOOTED_KERNEL.lock().unwrap().clone()
}

fn notify_send_stub(title: &str, body: &str) -> Result<(), String> {
    NOTIFY_SENT
        .lock()
        .unwrap()
        .push(format!("{title}: {body}"));
    Ok(())
}

fn update_check_stub() -> (String, i32) {
    (
        CHECK_TEXT.lock().unwrap().clone(),
        *CHECK_CODE.lock().unwrap(),
    )
}

fn with_kernels(running: &str, installed: &[&str]) {
    let dir = tempdir();
    for k in installed {
        fs::create_dir_all(dir.join(k)).unwrap();
    }
    set_modules_dir(dir.to_str().unwrap());
    *BOOTED_KERNEL.lock().unwrap() = running.to_string();
    set_booted_kernel(Some(booted_kernel));
}

#[test]
fn reboot_needed_when_a_newer_kernel_is_installed() {
    let _g = lock();
    reset_seams();
    with_kernels("6.12.9_1", &["6.12.9_1", "6.12.10_1", "6.6.70_1"]);
    let (newest, ok) = reboot_needed();
    assert!(ok);
    assert_eq!(newest, "6.12.10_1");
    reset_seams();
}

#[test]
fn no_reboot_when_running_the_newest() {
    let _g = lock();
    reset_seams();
    with_kernels("6.12.10_1", &["6.12.9_1", "6.12.10_1"]);
    assert!(!reboot_needed().1);
    with_kernels("6.12.10_1", &["6.6.70_1"]);
    assert!(!reboot_needed().1);
    reset_seams();
}

#[test]
fn notify_updates_announces_each_update_once() {
    let _g = lock();
    reset_seams();
    let home = sandbox_home();
    std::env::set_var("XDG_STATE_HOME", home.join("state"));
    with_kernels("6.12.10_1", &["6.12.10_1"]);
    NOTIFY_SENT.lock().unwrap().clear();
    set_notify_send(Some(notify_send_stub));
    *CHECK_TEXT.lock().unwrap() = "update available: aaaaaaaa -> bbbbbbbb\n".into();
    *CHECK_CODE.lock().unwrap() = EXIT_NO_MATCH;
    set_update_check_output(Some(update_check_stub));
    toren_notify_updates(&[]);
    toren_notify_updates(&[]);
    let sent = NOTIFY_SENT.lock().unwrap().clone();
    assert_eq!(sent.len(), 1);
    assert!(sent[0].contains("bbbbbbbb"));
    *CHECK_TEXT.lock().unwrap() = "update available: aaaaaaaa -> cccccccc\n".into();
    toren_notify_updates(&[]);
    assert_eq!(NOTIFY_SENT.lock().unwrap().len(), 2);
    *CHECK_TEXT.lock().unwrap() = "up to date\n".into();
    *CHECK_CODE.lock().unwrap() = EXIT_OK;
    toren_notify_updates(&[]);
    assert_eq!(NOTIFY_SENT.lock().unwrap().len(), 2);
    reset_seams();
}

#[test]
fn no_deferred_phase2_commands_remain() {
    assert!(toren::phase2_command_names().is_empty());
}
