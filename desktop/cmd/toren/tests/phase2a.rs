//! Phase 2A CLI tests. Every env-mutating case takes TEST_LOCK and a temp HOME.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use toren::adopt::{check_adopt_preflight, run_adopt_execute, run_adopt_undo, run_adopt_verify};
use toren::apps::{
    classify_applications, current_app_env, desktop_exec_argv, list_applications, parse_desktop_entry,
    split_command,
};
use toren::apps_defaults::{run_apps_defaults, set_defaults_exec, set_defaults_ghostty};
use toren::bundle::{
    gpu_vendors_in, install_bundles, plan_bundles, reset_bundle_seams, set_bundle_seams, toren_bundle,
};
use toren::channel::toren_channel;
use toren::channel_follow::{
    ci_verdict, fetch_channel, gated_target, github_repo_of, publishing_check, set_ci_api_base,
    sync_to_target, CiState,
};
use toren::doctor::{
    chown_fix, desktop_shell_stable, installed_compositor_config, owner_of, parse_sv_status,
    recommended_absent, report_login_stack, report_overlay_ownership, report_plugins, report_prowl,
    session_checks, toren_commands, SvState,
};
use toren::doctor_json::{doctor_json, section_from_text};
use toren::fingerprint::{
    apply_pam_to_target, fprint_block_begin, fprint_block_end, fprint_block_line, inject_pam_block,
    remove_pam_block, revert_pam_from_target, set_fprint_privileged, target_pam_files,
};
use toren::gpu::{set_gpu_privileged, toren_gpu};
use toren::greeter::{
    greeter_image_file, greeter_proxy, greeter_sync_home, reset_greeter, set_greeter_capture,
    set_greeter_root, set_greeter_test_time, toren_greeter, GREETER_CONFIG, GREETER_DAEMON,
    GREETER_DEFAULT_WALLPAPER, GREETER_ENTRY, GREETER_FALLBACK, GREETER_INSTALLED_CONFIG,
    GREETER_INSTALLED_SUDOERS, GREETER_OLD_SERVICE_LINK, GREETER_QUICKSHELL, GREETER_SERVICE,
    GREETER_SERVICE_LINK, GREETER_SUDOERS, GREETER_WALLPAPER_FILE, GREETER_WALLPAPER_MODE,
    GREETER_WALLPAPER_SOURCE, GREETER_WALLPAPER_STATE, GREETER_WESTON, GREETER_WRAPPER,
};
use toren::hardware::{hardware_report, profile_candidates, set_open_browser};
use toren::helpers::{
    checkout_root, scan_desktop_files, xbps_channel, xdg_data_dirs, TEST_LOCK,
};
use toren::hibernate::{
    is_hibernation_supported, is_secure_boot_locked_down, parse_btrfs_swapfile_offset,
    parse_ext4_swapfile_offset, parse_mem_total_mb, update_grub_cmdline,
};
use toren::hold::{hold_main, unhold_main};
use toren::hooks::{hooks_log_path, run_user_hooks, toren_hooks};
use toren::install::toren_install;
use toren::kernel::{
    get_installed_kernels, kernel_remove, kernel_set, set_kernel_boot_dir, set_kernel_uname,
};
use toren::layout::{
    float_box, layout_lua_path, layout_main, layout_state_path, load_layout_state, next_layout,
    render_layout_lua, LayoutState, FLOAT_STEP,
};
use toren::machinemap::MachineMap;
use toren::plugin_env::{plugin_config_file, plugin_data_root};
use toren::status::overlay_paths;
use toren::sys::{capture_stdout, check_applyable, git_out, set_pkg_sudo_pick, uid};
use toren_overlay::Paths;
use toren_runner::runnertest::Fake;
use toren_runner::Runner;

static TEMP_N: AtomicU64 = AtomicU64::new(1);

fn tempdir() -> PathBuf {
    let n = TEMP_N.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "toren-p2a-{}-{}-{}",
        std::process::id(),
        n,
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn write_file(path: &Path, body: &str) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, body).unwrap();
}

fn write_mode(path: &Path, body: &str, mode: u32) {
    write_file(path, body);
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
}

fn lock() -> std::sync::MutexGuard<'static, ()> {
    TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

fn set_env(pairs: &[(&str, &str)]) {
    for (k, v) in pairs {
        std::env::set_var(k, v);
    }
}

fn s(args: &[&str]) -> Vec<String> {
    args.iter().map(|a| a.to_string()).collect()
}

fn compositor_config() -> String {
    let root = checkout_root();
    installed_compositor_config(
        root.to_str().unwrap(),
        "session/hyprland/hyprland.conf",
    )
    .expect("checkout compositor config")
}

fn ipc_targets(config: &str) -> Vec<(usize, String)> {
    let mut out = Vec::new();
    for (i, line) in config.lines().enumerate() {
        if let Some(rest) = line.split("toren ipc call ").nth(1) {
            let target = rest.split_whitespace().next().unwrap_or("");
            if !target.is_empty() {
                out.push((i + 1, target.to_string()));
            }
        }
    }
    out
}

// --- adopt ---

#[test]
fn adopt_preflight_rejections() {
    let _g = lock();
    let tmp = tempdir();
    let rep = check_adopt_preflight(tmp.to_str().unwrap());
    assert!(!rep.passed, "expected preflight to fail on missing /etc/os-release");

    let etc = tmp.join("etc");
    fs::create_dir_all(&etc).unwrap();
    write_file(&etc.join("os-release"), "ID=ubuntu\nNAME=Ubuntu\n");
    let rep = check_adopt_preflight(tmp.to_str().unwrap());
    assert!(!rep.passed && rep.error.contains("strictly requires Void Linux"), "{}", rep.error);

    write_file(&etc.join("os-release"), "ID=void\nNAME=\"Void Linux\"\n");
    let lib = tmp.join("lib");
    fs::create_dir_all(&lib).unwrap();
    write_mode(&lib.join("ld-musl-x86_64.so.1"), "musl", 0o755);
    let rep = check_adopt_preflight(tmp.to_str().unwrap());
    assert!(!rep.passed && rep.error.contains("musl detected"), "{}", rep.error);

    fs::remove_file(lib.join("ld-musl-x86_64.so.1")).unwrap();
    let rep = check_adopt_preflight(tmp.to_str().unwrap());
    assert!(rep.passed, "expected preflight to pass for Void glibc: {}", rep.error);
}

#[test]
fn adopt_lifecycle_execute_verify_undo() {
    let _g = lock();
    let tmp = tempdir();
    let etc = tmp.join("etc");
    fs::create_dir_all(&etc).unwrap();
    write_file(&etc.join("os-release"), "ID=void\nNAME=\"Void Linux\"\n");
    let orig_sddm = "[Theme]\nCurrent=breeze\n";
    let orig_env = "LANG=en_US.UTF-8\n";
    write_file(&etc.join("sddm.conf"), orig_sddm);
    write_file(&etc.join("environment"), orig_env);

    let rc = run_adopt_execute(tmp.to_str().unwrap());
    assert_eq!(rc, 0, "runAdoptExecute failed with code {rc}");

    let state_path = tmp.join("etc/toren/adopt/state.json");
    assert!(state_path.exists(), "expected state.json");
    let session_path = tmp.join("usr/share/wayland-sessions/toren.desktop");
    assert!(session_path.exists(), "expected toren.desktop");
    let portal_path = tmp.join("usr/share/xdg-desktop-portal/asura-portals.conf");
    assert!(portal_path.exists(), "expected asura-portals.conf");

    assert_eq!(run_adopt_verify(tmp.to_str().unwrap(), false), 0);
    assert_eq!(run_adopt_undo(tmp.to_str().unwrap()), 0);
    assert!(!session_path.exists(), "expected toren.desktop to be removed after undo");
    assert!(!portal_path.exists(), "expected asura-portals.conf to be removed after undo");
    assert_eq!(fs::read_to_string(etc.join("sddm.conf")).unwrap(), orig_sddm);
    assert_eq!(fs::read_to_string(etc.join("environment")).unwrap(), orig_env);
    assert!(!state_path.exists(), "expected state.json to be removed after undo");
}

// --- apps ---

fn apps_test_session() -> (PathBuf, PathBuf) {
    let root = tempdir();
    let home = root.join("home");
    let system = root.join("system");
    set_env(&[
        ("HOME", root.join("user").to_str().unwrap()),
        ("XDG_DATA_HOME", home.to_str().unwrap()),
        ("XDG_DATA_DIRS", system.to_str().unwrap()),
        ("XDG_CURRENT_DESKTOP", "Toren"),
        ("XDG_CONFIG_HOME", root.join("config").to_str().unwrap()),
        ("LC_ALL", ""),
        ("LC_MESSAGES", ""),
        ("LANGUAGE", ""),
        ("LANG", "C"),
    ]);
    (home, system)
}

#[test]
fn parse_desktop_entry_reads_what_a_launcher_needs() {
    let _g = lock();
    let (home, _) = apps_test_session();
    let icon = home.join("icons/hicolor/scalable/apps/com.mitchellh.ghostty.svg");
    write_file(&icon, "<svg xmlns='http://www.w3.org/2000/svg'/>\n");
    let body = "[Desktop Entry]\nType=Application\nName=Terminal\nGenericName=Terminal Emulator\nComment=Fast, native\nExec=ghostty --title=Toren %U\nIcon=com.mitchellh.ghostty\nTerminal=false\nKeywords=shell;prompt;\nCategories=System;TerminalEmulator;\nPath=/tmp\nStartupWMClass=com.mitchellh.ghostty\n";
    let app = parse_desktop_entry("com.mitchellh.ghostty", body).expect("a valid application was not offered");
    assert_eq!(app.name, "Terminal");
    assert_eq!(app.icon, format!("file://{}", icon.display()));
    assert_eq!(app.exec, "ghostty");
    assert_eq!(app.args, vec!["--title=Toren"]);
    assert_eq!(app.generic_name, "Terminal Emulator");
    assert_eq!(app.comment, "Fast, native");
    assert_eq!(app.keywords, vec!["shell", "prompt"]);
    assert_eq!(app.categories, vec!["System", "TerminalEmulator"]);
    assert_eq!(app.working_dir, "/tmp");
    assert_eq!(app.wm_class, "com.mitchellh.ghostty");
}

#[test]
fn parse_desktop_entry_drops_what_is_not_launchable() {
    let _g = lock();
    apps_test_session();
    let cases = [
        ("not an application", "[Desktop Entry]\nType=Link\nName=A Link\n"),
        ("no display", "[Desktop Entry]\nType=Application\nName=Hidden\nExec=thing\nNoDisplay=true\n"),
        ("hidden", "[Desktop Entry]\nType=Application\nName=Hidden\nExec=thing\nHidden=true\n"),
        ("no name", "[Desktop Entry]\nType=Application\nExec=thing\n"),
        ("no command", "[Desktop Entry]\nType=Application\nName=Thing\n"),
        ("another section", "[Desktop Action New]\nName=New Window\nType=Application\nExec=thing\n"),
        ("only a field code", "[Desktop Entry]\nType=Application\nName=Thing\nExec=%U\n"),
    ];
    for (name, body) in cases {
        assert!(parse_desktop_entry("thing", body).is_none(), "{name} was offered to the launcher");
    }
}

#[test]
fn desktop_entry_honours_the_session_desktop() {
    let _g = lock();
    apps_test_session();
    let entry = |extra: &str| format!("[Desktop Entry]\nType=Application\nName=Thing\nExec=thing\n{extra}");
    let cases = [
        ("Toren", "", true),
        ("Toren", "OnlyShowIn=GNOME;Unity;\n", false),
        ("Toren", "OnlyShowIn=Toren;\n", true),
        ("Toren", "NotShowIn=GNOME;\n", true),
        ("Toren", "NotShowIn=GNOME;Toren;\n", false),
        ("", "OnlyShowIn=Toren;\n", true),
        ("", "OnlyShowIn=GNOME;\n", false),
        ("ubuntu:GNOME", "OnlyShowIn=GNOME;\n", true),
        ("ubuntu:GNOME", "NotShowIn=GNOME;\n", false),
    ];
    for (desktop, extra, offered) in cases {
        std::env::set_var("XDG_CURRENT_DESKTOP", desktop);
        let ok = parse_desktop_entry("thing", &entry(extra)).is_some();
        assert_eq!(ok, offered, "desktop {desktop:?} with {extra:?}");
    }
}

#[test]
fn try_exec_hides_what_is_not_installed() {
    let _g = lock();
    apps_test_session();
    let entry = |try_exec: &str| {
        format!("[Desktop Entry]\nType=Application\nName=Thing\nExec=thing\nTryExec={try_exec}\n")
    };
    assert!(parse_desktop_entry("thing", &entry("/no/such/toren-binary")).is_none());
    assert!(parse_desktop_entry("thing", &entry("toren-no-such-binary")).is_none());
    assert!(parse_desktop_entry("thing", &entry("sh")).is_some());
}

#[test]
fn split_command_removes_field_codes() {
    let (command, args) = split_command("firefox %u");
    assert_eq!(command, "firefox");
    assert!(args.is_empty());
    let (command, args) = split_command("code --new-window %F");
    assert_eq!(command, "code");
    assert_eq!(args, vec!["--new-window"]);
}

#[test]
fn exec_line_follows_the_quoting_rules() {
    let cases: &[(&str, &[&str])] = &[
        (r#"sh -c "echo hello world""#, &["sh", "-c", "echo hello world"]),
        ("env FOO=bar app --flag %U", &["env", "FOO=bar", "app", "--flag"]),
        (r#"app "a \"quoted\" word" tail"#, &["app", r#"a "quoted" word"#, "tail"]),
        ("app --title=%c", &["app", "--title="]),
        ("app 100%% %i", &["app", "100%", "--icon", "star"]),
        (r#"app "" last"#, &["app", "", "last"]),
        (r#""/opt/My App/run" %F"#, &["/opt/My App/run"]),
    ];
    for (line, want) in cases {
        let got = desktop_exec_argv(line, "", "star", "");
        assert_eq!(&got, want, "{line:?}");
    }
    let got = desktop_exec_argv("app --title=%c", "Some App", "", "");
    assert_eq!(got[1], "--title=Some App");
}

#[test]
fn user_entry_shadows_system_entry() {
    let _g = lock();
    let (home, system) = apps_test_session();
    write_file(
        &system.join("applications/edit.desktop"),
        "[Desktop Entry]\nType=Application\nName=Theirs\nExec=theirs\n",
    );
    write_file(
        &home.join("applications/edit.desktop"),
        "[Desktop Entry]\nType=Application\nName=Mine\nExec=mine\n",
    );
    write_file(
        &system.join("applications/noisy.desktop"),
        "[Desktop Entry]\nType=Application\nName=Noisy\nExec=noisy\n",
    );
    write_file(
        &home.join("applications/noisy.desktop"),
        "[Desktop Entry]\nType=Application\nName=Noisy\nExec=noisy\nHidden=true\n",
    );
    let offered = classify_applications(&scan_desktop_files(&xdg_data_dirs()), &current_app_env(), false);
    let mut edit = None;
    for app in &offered {
        if app.id == "edit" {
            edit = Some(app);
        }
        assert_ne!(app.id, "noisy", "a system entry the user hid was offered");
    }
    let edit = edit.expect("the user's entry did not win");
    assert_eq!(edit.name, "Mine");
    assert_eq!(edit.source, "user");
}

#[test]
fn flatpak_exports_are_searched() {
    let _g = lock();
    let (home, _) = apps_test_session();
    let real = home.join("flatpak/app/org.example.App/export/share/applications/org.example.App.desktop");
    write_file(
        &real,
        "[Desktop Entry]\nType=Application\nName=Flat\nExec=flatpak run org.example.App\n",
    );
    let link = home.join("flatpak/exports/share/applications/org.example.App.desktop");
    fs::create_dir_all(link.parent().unwrap()).unwrap();
    std::os::unix::fs::symlink(&real, &link).unwrap();
    let offered = classify_applications(&scan_desktop_files(&xdg_data_dirs()), &current_app_env(), false);
    assert_eq!(offered.len(), 1, "{offered:?}");
    assert_eq!(offered[0].id, "org.example.App");
    assert_eq!(offered[0].source, "flatpak");
}

#[test]
fn subdirectory_ids_use_dashes() {
    let _g = lock();
    let (_, system) = apps_test_session();
    write_file(
        &system.join("applications/kde4/okular.desktop"),
        "[Desktop Entry]\nType=Application\nName=Okular\nExec=okular\n",
    );
    let ids: Vec<String> = list_applications().into_iter().map(|a| a.id).collect();
    assert_eq!(ids, vec!["kde4-okular"]);
}

#[test]
fn localised_name_follows_the_locale() {
    let _g = lock();
    apps_test_session();
    let body = "[Desktop Entry]\nType=Application\nName=Files\nName[de]=Dateien\nName[de_AT]=Dateien AT\nName[fr]=Fichiers\nExec=files\n";
    let cases = [
        ("C", "", "Files"),
        ("en_US.UTF-8", "", "Files"),
        ("de_DE.UTF-8", "", "Dateien"),
        ("de_AT.UTF-8", "", "Dateien AT"),
        ("de_DE.UTF-8", "fr:de", "Fichiers"),
        ("C", "fr", "Files"),
    ];
    for (lang, language, want) in cases {
        std::env::set_var("LANG", lang);
        std::env::set_var("LANGUAGE", language);
        let app = parse_desktop_entry("files", body).expect("files");
        assert_eq!(app.name, want, "LANG={lang} LANGUAGE={language}");
    }
}

#[test]
fn desktop_actions_are_read() {
    let _g = lock();
    apps_test_session();
    let body = "[Desktop Entry]\nType=Application\nName=Browser\nExec=browser %U\nActions=new-window;private;missing;\n\n[Desktop Action new-window]\nName=New Window\nExec=browser --new-window\n\n[Desktop Action private]\nName=Private Window\nExec=browser --private-window\nIcon=browser-private\n";
    let app = parse_desktop_entry("browser", body).expect("the application was not offered");
    assert_eq!(app.actions.len(), 2);
    assert_eq!(app.actions[0].id, "new-window");
    assert_eq!(app.actions[0].exec, "browser");
    assert_eq!(app.actions[0].args, vec!["--new-window"]);
    assert_eq!(app.actions[1].name, "Private Window");
    assert_eq!(app.actions[1].icon, "browser-private");
}

#[test]
fn list_applications_finds_the_machine_applications() {
    let _g = lock();
    let (home, _) = apps_test_session();
    write_file(
        &home.join("applications/toren-p2a-fixture.desktop"),
        "[Desktop Entry]\nType=Application\nName=Fixture\nExec=fixture\n",
    );
    let found = list_applications();
    assert!(!found.is_empty(), "sandboxed catalogue was empty");
    for app in &found {
        assert!(!app.name.is_empty(), "{} has no name", app.id);
        assert!(!app.exec.is_empty(), "{} has no command", app.id);
        assert!(!app.id.is_empty(), "an application has no id");
    }
}

// --- apps defaults ---

static DEFAULTS_CALLS: Mutex<Vec<String>> = Mutex::new(Vec::new());
static DEFAULTS_ALT: Mutex<String> = Mutex::new(String::new());
static DEFAULTS_BIN: Mutex<String> = Mutex::new(String::new());

fn defaults_exec_fake(name: &str, args: &[&str]) -> Result<String, String> {
    DEFAULTS_CALLS
        .lock()
        .unwrap()
        .push(format!("{name} {}", args.join(" ")));
    if name == "gsettings" && args.first() == Some(&"get") && args.get(2) == Some(&"exec") {
        return Ok("'xdg-terminal-exec'".into());
    }
    if name == "gsettings" && args.first() == Some(&"get") {
        return Ok("'--'".into());
    }
    if name == "update-alternatives" {
        let alt = DEFAULTS_ALT.lock().unwrap().clone();
        let bin = DEFAULTS_BIN.lock().unwrap().clone();
        return Ok(alt.replace("GHOSTTY", &bin));
    }
    Ok(String::new())
}

#[test]
fn apps_defaults_applies_what_the_user_owns_and_only_prints_the_rest() {
    let _g = lock();
    let home = tempdir();
    set_env(&[
        ("HOME", home.to_str().unwrap()),
        ("XDG_CONFIG_HOME", home.join(".config").to_str().unwrap()),
        ("ZDOTDIR", ""),
    ]);
    let bin = tempdir().join("ghostty");
    write_mode(&bin, "", 0o755);
    set_defaults_ghostty(bin.to_str().unwrap());
    *DEFAULTS_BIN.lock().unwrap() = bin.to_string_lossy().into_owned();
    *DEFAULTS_ALT.lock().unwrap() = "Value: /usr/bin/ptyxis\n\nAlternative: GHOSTTY\nPriority: 50".into();
    DEFAULTS_CALLS.lock().unwrap().clear();
    set_defaults_exec(Some(defaults_exec_fake));

    assert_eq!(
        toren::run(&s(&["apps", "defaults", "--check"])),
        0,
        "toren apps defaults --check"
    );
    let _ = capture_stdout(|| run_apps_defaults(true));
    let list = home.join(".config/toren-xdg-terminals.list");
    assert!(!list.exists(), "--check wrote the terminal list");
    for call in DEFAULTS_CALLS.lock().unwrap().iter() {
        assert!(!call.starts_with("gsettings set"), "--check ran {call:?}");
    }

    DEFAULTS_CALLS.lock().unwrap().clear();
    let (shown, code) = capture_stdout(|| run_apps_defaults(false));
    assert_eq!(code, 0, "{shown}");
    let joined = DEFAULTS_CALLS.lock().unwrap().join("\n");
    for want in [
        "gsettings set org.gnome.desktop.default-applications.terminal exec 'ghostty'",
        "gsettings set org.gnome.desktop.default-applications.terminal exec-arg '-e'",
    ] {
        assert!(joined.contains(want), "missing call {want:?} in\n{joined}");
    }
    for call in DEFAULTS_CALLS.lock().unwrap().iter() {
        if call.starts_with("update-alternatives") {
            assert!(call.contains("--query"), "ran root command {call:?}");
        }
    }
    assert_eq!(
        fs::read_to_string(&list).unwrap(),
        "com.mitchellh.ghostty.desktop\n"
    );
    for want in [
        format!("sudo update-alternatives --set x-terminal-emulator {}", bin.display()),
        "config-file = ?~/.config/toren/apps/ghostty/config".into(),
        r#". "$HOME/.config/toren/apps/zsh/toren.zsh""#.into(),
    ] {
        assert!(shown.contains(&want), "output lacks {want:?}:\n{shown}");
    }
    assert!(!shown.contains("--install"), "asked to register an alternative that already exists:\n{shown}");

    write_file(
        &home.join(".config/ghostty/config"),
        "config-file = ?~/.config/toren/apps/ghostty/config\n",
    );
    write_file(
        &home.join(".zshrc"),
        ". \"$HOME/.config/toren/apps/zsh/toren.zsh\"\n",
    );
    let (again, _) = capture_stdout(|| run_apps_defaults(false));
    assert!(!again.contains("add this line"), "asked again for lines that are there:\n{again}");

    set_defaults_exec(None);
    set_defaults_ghostty("");
}

fn hex_colors(body: &str) -> Vec<String> {
    let bytes = body.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i + 7 <= bytes.len() {
        if bytes[i] == b'#'
            && bytes[i + 1..i + 7].iter().all(|c| c.is_ascii_hexdigit())
            && (i + 7 == bytes.len() || !bytes[i + 7].is_ascii_alphanumeric())
        {
            out.push(body[i + 1..i + 7].to_ascii_uppercase());
            i += 7;
        } else {
            i += 1;
        }
    }
    out
}

fn luminance(h: &str) -> f64 {
    let weights = [0.2126, 0.7152, 0.0722];
    let mut l = 0.0;
    for (i, w) in weights.iter().enumerate() {
        let v = u8::from_str_radix(&h[2 * i..2 * i + 2], 16).unwrap() as f64 / 255.0;
        let c = if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        };
        l += w * c;
    }
    l
}

#[test]
fn shipped_apps_stay_monochrome() {
    let exceptions: HashSet<&str> = ["E5484D", "F98080", "F5A524"].into_iter().collect();
    let bg = luminance("101010");
    let root = checkout_root();
    for file in ["apps/ghostty/colors", "apps/starship/starship.toml", "apps/zsh/toren.zsh"] {
        let body = fs::read_to_string(root.join(file)).unwrap();
        for h in hex_colors(&body) {
            if h[0..2] != h[2..4] || h[2..4] != h[4..6] {
                assert!(exceptions.contains(h.as_str()), "{file}: #{h} is neither grey nor an allowed exception");
            }
        }
    }
    let body = fs::read_to_string(root.join("apps/ghostty/colors")).unwrap();
    for line in body.lines() {
        let Some(rest) = line.trim().strip_prefix("palette = ") else { continue };
        let Some((idx, color)) = rest.split_once("=#") else { continue };
        if idx == "0" {
            continue;
        }
        let ratio = (luminance(&color.to_ascii_uppercase()) + 0.05) / (bg + 0.05);
        assert!(ratio >= 4.5, "palette {idx} #{color} has contrast {ratio:.2}:1");
    }
}

// --- bundle ---

static BUNDLE_REPO: Mutex<Option<HashSet<String>>> = Mutex::new(None);
static BUNDLE_INSTALLED: Mutex<Option<HashSet<String>>> = Mutex::new(None);
static BUNDLE_GPUS: Mutex<Vec<String>> = Mutex::new(Vec::new());
static BUNDLE_ROOT: Mutex<Vec<String>> = Mutex::new(Vec::new());
static BUNDLE_USER: Mutex<Vec<String>> = Mutex::new(Vec::new());
static BUNDLE_ENABLED: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn bundle_repo_has(p: &str) -> bool {
    match BUNDLE_REPO.lock().unwrap().as_ref() {
        None => true,
        Some(set) => set.contains(p),
    }
}
fn bundle_installed(p: &str) -> bool {
    BUNDLE_INSTALLED
        .lock()
        .unwrap()
        .as_ref()
        .map(|s| s.contains(p))
        .unwrap_or(false)
}
fn bundle_gpus() -> Vec<String> {
    BUNDLE_GPUS.lock().unwrap().clone()
}
fn bundle_root(a: &[&str]) -> Result<(), String> {
    BUNDLE_ROOT.lock().unwrap().push(a.join(" "));
    Ok(())
}
fn bundle_user(a: &[&str]) -> Result<(), String> {
    BUNDLE_USER.lock().unwrap().push(a.join(" "));
    Ok(())
}
fn bundle_true() -> bool {
    true
}
fn bundle_enable(n: &str) -> i32 {
    BUNDLE_ENABLED.lock().unwrap().push(n.to_string());
    0
}

fn fake_bundles(repo: Option<&[&str]>, installed: &[&str], gpus: &[&str]) {
    *BUNDLE_REPO.lock().unwrap() = repo.map(|r| r.iter().map(|s| s.to_string()).collect());
    *BUNDLE_INSTALLED.lock().unwrap() = Some(installed.iter().map(|s| s.to_string()).collect());
    *BUNDLE_GPUS.lock().unwrap() = gpus.iter().map(|s| s.to_string()).collect();
    BUNDLE_ROOT.lock().unwrap().clear();
    BUNDLE_USER.lock().unwrap().clear();
    BUNDLE_ENABLED.lock().unwrap().clear();
    set_bundle_seams(
        bundle_repo_has,
        bundle_installed,
        bundle_gpus,
        bundle_root,
        bundle_user,
        bundle_true,
        bundle_true,
        bundle_enable,
    );
}

#[test]
fn bundle_plan_skips_missing_and_installed_and_adds_gpu_drivers() {
    let _g = lock();
    fake_bundles(
        Some(&[
            "steam",
            "lutris",
            "mesa-dri-32bit",
            "mesa-vulkan-intel-32bit",
            "nvidia-libs-32bit",
        ]),
        &["lutris", "nvidia"],
        &["intel", "nvidia"],
    );
    let plan = plan_bundles(&s(&["gaming"]));
    let got = plan.packages.join(" ");
    for want in ["steam", "mesa-vulkan-intel-32bit", "nvidia-libs-32bit"] {
        assert!(got.contains(want), "plan lacks {want}: {got}");
    }
    assert!(!got.contains("lutris"), "an installed package was planned: {got}");
    assert!(plan.missing.join(" ").contains("retroarch"), "{:?}", plan.missing);
    reset_bundle_seams();
}

#[test]
fn bundle_uses_mesa_when_nvidia_driver_is_absent() {
    let _g = lock();
    fake_bundles(None, &[], &["nvidia"]);
    let got = plan_bundles(&s(&["gaming"])).packages.join(" ");
    assert!(!got.contains("nvidia-libs-32bit") && got.contains("mesa-dri-32bit"), "{got}");
    reset_bundle_seams();
}

#[test]
fn bundle_install_snapshots_installs_flatpaks_and_enables_services() {
    let _g = lock();
    fake_bundles(None, &[], &[]);
    assert_eq!(install_bundles(&s(&["dev", "apps"])), 0);
    let root = BUNDLE_ROOT.lock().unwrap().join("\n");
    assert!(root.contains("snapshot create --reason install"), "{root}");
    assert!(root.contains("xbps-install -y base-devel"), "{root}");
    assert!(
        root.find("snapshot create").unwrap() < root.find("xbps-install -y").unwrap(),
        "the snapshot must come before the install"
    );
    let user = BUNDLE_USER.lock().unwrap().join("\n");
    assert!(
        user.contains("flatpak install --user -y --noninteractive flathub org.signal.Signal"),
        "{user}"
    );
    assert_eq!(BUNDLE_ENABLED.lock().unwrap().join(" "), "docker tailscale");
    reset_bundle_seams();
}

#[test]
fn bundle_rejects_unknown_names() {
    let _g = lock();
    fake_bundles(None, &[], &[]);
    assert_eq!(toren_bundle(&s(&["install", "dev", "everything"])), 2);
    reset_bundle_seams();
}

#[test]
fn gpu_vendors_from_lspci() {
    let out = "00:02.0 VGA compatible controller: Intel Corporation Alder Lake-P GT2\n01:00.0 3D controller: NVIDIA Corporation GA107M [GeForce RTX 3050 Mobile]\n00:1f.3 Audio device: Intel Corporation\n";
    assert_eq!(gpu_vendors_in(out).join(" "), "intel nvidia");
}

#[test]
fn every_bundle_service_is_switchable() {
    let _g = lock();
    fake_bundles(None, &[], &[]);
    let switchable: HashSet<&str> = [
        "docker",
        "bluetooth",
        "printing",
        "ssh",
        "libvirt",
        "tailscale",
        "fingerprint",
    ]
    .into_iter()
    .collect();
    for name in ["gaming", "dev", "editors", "apps", "creative", "office"] {
        for svc in plan_bundles(&s(&[name])).services {
            assert!(
                switchable.contains(svc.as_str()),
                "bundle {name} switches on {svc:?}, which toren enable does not know"
            );
        }
    }
    reset_bundle_seams();
}

// --- channel ---

#[test]
fn xbps_channel_cases() {
    let cases = [
        (
            "channel key",
            "channel=stable\nrepository=https://repo.torenos.dev/current\n",
            "stable",
            "",
        ),
        (
            "repository key",
            "repository=https://repo.torenos.dev/current\n",
            "https://repo.torenos.dev/current",
            "",
        ),
        (
            "comment and spacing",
            "# Toren OS\n  repository = https://repo.torenos.dev/testing  \n",
            "https://repo.torenos.dev/testing",
            "",
        ),
        ("empty file", "# Only comments\n\n", "", "names no channel or repository"),
        ("not configured", "", "", "no Toren repository is configured"),
    ];
    for (name, sources, want, want_err) in cases {
        let root = tempdir();
        if !sources.is_empty() {
            write_file(&root.join("etc/xbps.d/toren.conf"), sources);
        }
        match xbps_channel(root.to_str().unwrap()) {
            Err(err) if !want_err.is_empty() => {
                assert!(err.contains(want_err), "{name}: {err}");
            }
            Ok(got) if want_err.is_empty() => assert_eq!(got, want, "{name}"),
            other => panic!("{name}: {other:?}"),
        }
    }
}

#[test]
fn channel_only_has_get() {
    let _g = lock();
    assert_eq!(toren_channel(&s(&["set", "testing"])), 2);
    assert_eq!(toren_channel(&[]), 2);
}

// --- channel follow ---

fn git(dir: &str, args: &[&str]) -> String {
    let mut cmd = Command::new("git");
    cmd.args(["-c", "commit.gpgsign=false", "-c", "user.name=t", "-c", "user.email=t@t"]);
    cmd.args(args);
    if !dir.is_empty() {
        cmd.current_dir(dir);
    }
    let out = cmd.output().unwrap();
    if !out.status.success() && !(args.len() > 1 && args[0] == "remote" && args[1] == "remove") {
        panic!("git {args:?}: {}\n{}", out.status, String::from_utf8_lossy(&out.stderr));
    }
    String::from_utf8_lossy(&out.stdout).into_owned()
}

#[test]
fn ci_verdict_cases() {
    let cases: &[(&str, &[(&str, &str)], CiState)] = &[
        ("none", &[], CiState::Unchecked),
        (
            "all passed",
            &[
                ("completed", "success"),
                ("completed", "skipped"),
                ("completed", "neutral"),
            ],
            CiState::Passed,
        ),
        (
            "one running",
            &[("completed", "success"), ("in_progress", "")],
            CiState::Running,
        ),
        (
            "one failed",
            &[("completed", "success"), ("completed", "failure")],
            CiState::Failed,
        ),
        (
            "failed beats running",
            &[("queued", ""), ("completed", "cancelled")],
            CiState::Failed,
        ),
        ("timed out", &[("completed", "timed_out")], CiState::Failed),
    ];
    for (name, runs, want) in cases {
        let owned: Vec<(String, String)> = runs
            .iter()
            .map(|(a, b)| (a.to_string(), b.to_string()))
            .collect();
        let got = ci_verdict(owned.len(), &owned);
        assert_eq!(got, *want, "{name}");
    }
}

#[test]
fn github_repo_of_cases() {
    let dir = tempdir();
    git(dir.to_str().unwrap(), &["init", "-q"]);
    for (url, want) in [
        (
            "https://github.com/mohitjoer/Toren-Linux.git",
            "mohitjoer/Toren-Linux",
        ),
        (
            "https://github.com/mohitjoer/Toren-Linux",
            "mohitjoer/Toren-Linux",
        ),
        (
            "git@github.com:contibuter001/Toren-Linux.git",
            "contibuter001/Toren-Linux",
        ),
    ] {
        git(dir.to_str().unwrap(), &["remote", "remove", "origin"]);
        git(dir.to_str().unwrap(), &["remote", "add", "origin", url]);
        assert_eq!(github_repo_of(dir.to_str().unwrap()).as_deref(), Some(want), "{url}");
    }
    git(
        dir.to_str().unwrap(),
        &["remote", "set-url", "origin", "https://gitlab.com/x/y.git"],
    );
    assert!(github_repo_of(dir.to_str().unwrap()).is_none());
}

fn start_ci_server(commits: Vec<String>, states: HashMap<usize, String>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let mut buf = [0u8; 4096];
            let n = stream.read(&mut buf).unwrap_or(0);
            let req = String::from_utf8_lossy(&buf[..n]);
            let path = req.lines().next().unwrap_or("").split_whitespace().nth(1).unwrap_or("");
            let mut status = "404 Not Found";
            let mut body = String::new();
            for (i, sha) in commits.iter().enumerate() {
                if path.contains(&format!("/commits/{sha}/check-runs")) {
                    match states.get(&i).map(String::as_str).unwrap_or("") {
                        "passed" => {
                            status = "200 OK";
                            body = r#"{"total_count":2,"check_runs":[{"status":"completed","conclusion":"success"},{"status":"completed","conclusion":"skipped"}]}"#.into();
                        }
                        "running" => {
                            status = "200 OK";
                            body = r#"{"total_count":1,"check_runs":[{"status":"in_progress","conclusion":null}]}"#.into();
                        }
                        "failed" => {
                            status = "200 OK";
                            body = r#"{"total_count":1,"check_runs":[{"status":"completed","conclusion":"failure"}]}"#.into();
                        }
                        "down" => {
                            status = "403 Forbidden";
                            body = "rate limited".into();
                        }
                        _ => {
                            status = "200 OK";
                            body = r#"{"total_count":0,"check_runs":[]}"#.into();
                        }
                    }
                    break;
                }
            }
            let resp = format!(
                "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = stream.write_all(resp.as_bytes());
        }
    });
    format!("http://{addr}")
}

fn gate_fixture(states: HashMap<usize, String>) -> (String, Vec<String>, String) {
    let origin = tempdir();
    git(origin.to_str().unwrap(), &["init", "-q", "-b", "dev-unstable"]);
    let mut commits = Vec::new();
    for i in 0..3 {
        write_file(&origin.join("f"), &i.to_string());
        git(origin.to_str().unwrap(), &["add", "f"]);
        git(
            origin.to_str().unwrap(),
            &["commit", "-q", "-m", &format!("c{i}")],
        );
        commits.push(git(origin.to_str().unwrap(), &["rev-parse", "HEAD"]).trim().to_string());
    }
    let clone = tempdir().join("src");
    git(
        "",
        &[
            "clone",
            "-q",
            "-b",
            "dev-unstable",
            origin.to_str().unwrap(),
            clone.to_str().unwrap(),
        ],
    );
    let base = start_ci_server(commits.clone(), states);
    (clone.to_string_lossy().into_owned(), commits, base)
}

#[test]
fn gated_target_cases() {
    let _g = lock();
    let cases: &[(&str, &[(usize, &str)], i32, &str, bool)] = &[
        ("tip passed", &[(2, "passed"), (1, "passed")], 2, "", false),
        ("tip running", &[(2, "running"), (1, "passed")], 1, "still running", false),
        (
            "tip failed",
            &[(2, "failed"), (1, "failed"), (0, "passed")],
            0,
            "failed CI",
            false,
        ),
        ("tip unchecked", &[(1, "passed")], 1, "no CI result", false),
        (
            "nothing passed",
            &[(2, "failed"), (1, "failed"), (0, "failed")],
            -1,
            "none of the last",
            false,
        ),
        ("GitHub unreachable", &[(2, "down")], -1, "", true),
    ];
    for (name, states, want, want_note, want_error) in cases {
        let map: HashMap<usize, String> = states.iter().map(|(i, s)| (*i, s.to_string())).collect();
        let (clone, commits, base) = gate_fixture(map);
        set_ci_api_base(&base);
        match gated_target(&clone, "o/r", "refs/remotes/origin/dev-unstable") {
            Err(_) if *want_error => {}
            Ok((target, note)) if !*want_error => {
                let expect = if *want >= 0 {
                    commits[*want as usize].clone()
                } else {
                    String::new()
                };
                assert_eq!(target, expect, "{name}");
                assert!(note.contains(want_note), "{name}: note {note:?} lacks {want_note:?}");
            }
            other => panic!("{name}: {other:?}"),
        }
        set_ci_api_base("");
    }
}

#[test]
fn sync_to_target_keeps_local_work() {
    let _g = lock();
    let (clone, commits, _) = gate_fixture(HashMap::new());
    git(&clone, &["reset", "-q", "--hard", &commits[0]]);
    let (head, note, err) = match sync_to_target(&clone, "dev-unstable", &commits[1]) {
        Ok(v) => (v.0, v.1, None),
        Err(e) => (String::new(), String::new(), Some(e)),
    };
    assert!(err.is_none() && head == commits[1] && note.is_empty(), "{head} {note} {err:?}");

    write_file(&Path::new(&clone).join("f"), "local edit");
    let (head, note) = sync_to_target(&clone, "dev-unstable", &commits[2]).unwrap();
    assert_eq!(head, commits[1]);
    assert!(note.contains("uncommitted changes"), "{note}");
    git(&clone, &["commit", "-qam", "mine"]);
    let (head, note) = sync_to_target(&clone, "dev-unstable", &commits[2]).unwrap();
    assert!(note.contains("commits of its own"), "{head} {note}");
    assert_eq!(fs::read_to_string(Path::new(&clone).join("f")).unwrap(), "local edit");
}

#[test]
fn fetch_channel_offline() {
    let _g = lock();
    let (clone, commits, _) = gate_fixture(HashMap::new());
    let r#ref = fetch_channel(&clone, "dev-unstable").unwrap();
    assert_eq!(git_out(&clone, &["rev-parse", &r#ref]), commits[2]);
    git(
        &clone,
        &[
            "remote",
            "set-url",
            "origin",
            tempdir().join("gone").to_str().unwrap(),
        ],
    );
    let (r#ref, err) = match fetch_channel(&clone, "dev-unstable") {
        Ok(r) => (r, None),
        Err(e) => (String::new(), Some(e)),
    };
    assert!(err.is_none() && !r#ref.is_empty(), "{err:?}");
    assert!(fetch_channel(&clone, "no-such-branch").is_err());
}

#[test]
fn publishing_stage_does_not_gate_updates() {
    for name in [
        "Packages — build, sign and publish",
        "Packages — build, sign and publish / XBPS — build and install the package",
    ] {
        assert!(publishing_check(name), "{name:?} should not gate updates");
    }
    for name in ["Go — desktop module", "ISO — build Toren OS", "Contract — full suite"] {
        assert!(!publishing_check(name), "{name:?} must gate updates");
    }
}

#[test]
fn check_applyable_refuses_what_ci_never_saw() {
    let dir = tempdir();
    git(dir.to_str().unwrap(), &["init", "-q"]);
    write_file(&dir.join("apply.sh"), "echo ok\n");
    git(dir.to_str().unwrap(), &["add", "apply.sh"]);
    git(dir.to_str().unwrap(), &["commit", "-q", "-m", "checked"]);
    let checked = git(dir.to_str().unwrap(), &["rev-parse", "HEAD"]).trim().to_string();
    assert!(check_applyable(dir.to_str().unwrap(), &checked, &checked).is_ok());

    write_file(&dir.join("apply.sh"), "echo pwned\n");
    assert!(check_applyable(dir.to_str().unwrap(), &checked, &checked).is_err());
    git(dir.to_str().unwrap(), &["checkout", "--", "apply.sh"]);

    write_file(&dir.join("apply.sh"), "echo later\n");
    git(dir.to_str().unwrap(), &["commit", "-q", "-am", "unchecked"]);
    let head = git(dir.to_str().unwrap(), &["rev-parse", "HEAD"]).trim().to_string();
    assert!(check_applyable(dir.to_str().unwrap(), &head, &checked).is_err());
}

// --- doctor json / contract / checks ---

#[test]
fn section_from_text_takes_the_heading_as_title() {
    let s = section_from_text("\nPortals\n  configuration   none found\n\n  problem  x\n", 1, "check 1");
    assert_eq!(s.section, "Portals");
    assert!(!s.ok);
    assert_eq!(s.lines.len(), 2);
    assert_eq!(s.lines[0], "configuration   none found");
    let s = section_from_text("", 0, "check 2");
    assert_eq!(s.section, "check 2");
    assert!(s.ok);
}

#[test]
fn capture_stdout_returns_what_a_check_prints() {
    let _g = lock();
    let (text, code) = capture_stdout(|| {
        toren::toren_println!("Hub");
        toren::toren_println!("  all fine");
        1
    });
    assert_eq!(text, "Hub\n  all fine\n");
    assert_eq!(code, 1);
}

#[test]
fn doctor_json_is_one_object() {
    let _g = lock();
    let root = tempdir();
    let home = tempdir();
    set_env(&[
        ("HOME", home.to_str().unwrap()),
        ("XDG_CONFIG_HOME", home.join(".config").to_str().unwrap()),
        ("XDG_DATA_HOME", home.join(".local/share").to_str().unwrap()),
        ("XDG_STATE_HOME", home.join(".local/state").to_str().unwrap()),
        ("XDG_CACHE_HOME", home.join(".cache").to_str().unwrap()),
        ("ASURA_PLUGINS_DIR", home.join("dev").to_str().unwrap()),
    ]);
    let mut out = Vec::new();
    let code = doctor_json(root.to_str().unwrap(), false, &mut out);
    let report: serde_json::Value = serde_json::from_slice(&out).unwrap_or_else(|e| {
        panic!("not JSON: {e}\n{}", String::from_utf8_lossy(&out));
    });
    let paths = overlay_paths(root.to_str().unwrap()).unwrap_or_else(|_| Paths {
        home: String::new(),
        base: String::new(),
        etc: String::new(),
        config: String::new(),
        edits: String::new(),
        state: String::new(),
    });
    let want = 1 + session_checks(root.to_str().unwrap(), &paths, false).len();
    let sections = report["sections"].as_array().unwrap();
    assert_eq!(sections.len(), want, "{} sections, want {want}", sections.len());
    assert!(!report["ok"].as_bool().unwrap() && code != 0, "an empty tree passed");
    assert_eq!(sections[0]["section"], "Config drift");
}

#[test]
fn doctor_contract_ipc_targets() {
    let config = compositor_config();
    let valid: HashSet<&str> = ["toren", "shell", "qsbar"].into_iter().collect();
    for (line, target) in ipc_targets(&config) {
        assert!(
            valid.contains(target.as_str()),
            "line {line}: toren ipc call target {target:?} is not a registered handler"
        );
    }
}

#[test]
fn doctor_contract_flags_invalid_target() {
    let bad = "\n# Valid line\nbind = SUPER, Space, exec, toren ipc call toren togglePopover launcher\n# Invalid line\nbind = SUPER, X, exec, toren ipc call nosuch doSomething\n";
    let valid: HashSet<&str> = ["toren", "shell", "qsbar"].into_iter().collect();
    let mut found = false;
    for (line, target) in ipc_targets(bad) {
        if !valid.contains(target.as_str()) {
            found = true;
            assert_eq!(target, "nosuch", "line {line}");
        }
    }
    assert!(found, "the test config contains an invalid target but the checker did not flag it");
}

#[test]
fn doctor_contract_live_config_has_expected_calls() {
    let config = compositor_config();
    for call in [
        "toren ipc call toren togglePopover launcher",
        "toren ipc call toren toggleCheatsheet",
        "toren ipc call toren toggleOverview",
        "toren ipc call toren advanceSwitcher",
        "toren ipc call toren closeSwitcher",
    ] {
        assert!(config.contains(call), "the live config does not call {call:?}");
    }
    for (_, target) in ipc_targets(&config) {
        assert_eq!(target, "toren", "bind calls target {target:?}");
    }
}

#[test]
fn toren_commands_from_config() {
    let config = "\n# bind = SUPER, X, exec, toren-commented-out\nbind = SUPER, Space, exec, toren ipc call toren togglePopover launcher\nbind = SUPER, 1, exec, toren-workspace focus 1\nbind = SUPER, 2, exec, toren-workspace focus 2\nbindr = ALT, Tab, exec, [float] toren-app terminal\nbind = SUPER, A, exec, hyprctl dispatch 'hl.dsp.window.float()'\nbind = ,XF86AudioMute, exec, wpctl set-mute @DEFAULT_AUDIO_SINK@ toggle\nbind = SUPER, Q, killactive,\nexec-once = command -v toren-monitor >/dev/null 2>&1 && toren-monitor autoscale\nexec-once = /usr/bin/toren-welcome --if-first-run\nexec-once = /usr/share/toren/session/toren-activate\n";
    assert_eq!(
        toren_commands(config),
        vec!["toren", "toren-app", "toren-welcome", "toren-workspace"]
    );
}

#[test]
fn recommended_absent_only_portal() {
    let fake = Fake::new();
    fake.out(
        "xbps-query -l",
        "ii hyprland-0.49.0_1 Dynamic tiling Wayland compositor\nii quickshell-0.0.1_1 Quickshell desktop shell\nii pipewire-1.0.0_1 PipeWire audio server\nii wireplumber-0.5.0_1 Session manager for PipeWire\nii seatd-0.8.0_1 Seat management daemon\nii NetworkManager-1.44.0_1 Network management daemon\nii ghostty-1.0.0_1 Fast native terminal\n",
    );
    let (absent, total, err) = match recommended_absent(&fake as &dyn Runner) {
        Ok((a, t)) => (a, t, None),
        Err(e) => (Vec::new(), 0, Some(e)),
    };
    assert!(err.is_none(), "{err:?}");
    assert_eq!(absent, vec!["xdg-desktop-portal-hyprland"]);
    assert_eq!(total, 8);
}

#[test]
fn report_prowl_cases() {
    let _g = lock();
    let root = tempdir();
    assert_eq!(report_prowl(root.to_str().unwrap()), 1);
    let bin = root.join("usr/bin/toren-prowl");
    write_mode(&bin, "#!/bin/sh\n", 0o644);
    assert_eq!(report_prowl(root.to_str().unwrap()), 1);
    fs::set_permissions(&bin, fs::Permissions::from_mode(0o755)).unwrap();
    let (_, code) = capture_stdout(|| report_prowl(root.to_str().unwrap()));
    assert_eq!(code, 0);
}

#[test]
fn parse_sv_status_cases() {
    let cases = [
        (
            "run: turnstiled: (pid 1328) 826s; run: log: (pid 1327) 826s\n",
            SvState::Running,
        ),
        (
            "down: elogind: 1s, normally up, want up; run: log: (pid 1324) 826s\n",
            SvState::Flapping,
        ),
        (
            "down: tlp: 40s, normally up; run: log: (pid 9) 40s\n",
            SvState::Stopped,
        ),
        (
            "fail: scx-lavd: unable to change to service directory: file does not exist\n",
            SvState::Missing,
        ),
        (
            "warning: x: unable to open supervise/ok: file does not exist\n",
            SvState::Missing,
        ),
        ("", SvState::Unknown),
    ];
    for (input, want) in cases {
        assert_eq!(parse_sv_status(input), want, "{input:?}");
    }
}

fn lay_out_greeter() -> PathBuf {
    let root = tempdir();
    for d in [
        "etc/runit/runsvdir/default",
        "etc/sv/greetd",
        "etc/greetd",
        "usr/bin",
        "usr/share/toren/session/greetd",
        "usr/share/toren/greeter",
    ] {
        fs::create_dir_all(root.join(d)).unwrap();
    }
    for bin in [
        "usr/bin/greetd",
        "usr/bin/weston",
        "usr/bin/quickshell",
        "usr/share/toren/session/toren-greeter",
        "usr/share/toren/session/toren-session",
    ] {
        write_mode(&root.join(bin), "#!/bin/sh\n", 0o755);
    }
    for file in [
        "etc/sv/greetd/run",
        "usr/share/toren/greeter/shell.qml",
        "usr/share/toren/session/greetd/config.toml",
        "usr/share/toren/session/greetd/sudoers",
        "usr/share/toren/session/greetd/agreety.toml",
        "etc/greetd/config.toml",
    ] {
        write_file(&root.join(file), "# fixture\n");
    }
    std::os::unix::fs::symlink("/etc/sv/greetd", root.join("etc/runit/runsvdir/default/greetd")).unwrap();
    root
}

#[test]
fn doctor_passes_a_complete_login_screen() {
    let _g = lock();
    let root = lay_out_greeter();
    let (out, code) = capture_stdout(|| report_login_stack(root.to_str().unwrap()));
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("greetd            enabled"), "{out}");
}

#[test]
fn doctor_fails_an_incomplete_login_screen() {
    let _g = lock();
    let root = lay_out_greeter();
    fs::remove_file(root.join("usr/bin/quickshell")).unwrap();
    let (out, code) = capture_stdout(|| report_login_stack(root.to_str().unwrap()));
    assert_ne!(code, 0, "{out}");
    assert!(out.contains("/usr/bin/quickshell"), "{out}");
}

#[test]
fn doctor_fails_greetd_without_its_configuration() {
    let _g = lock();
    let root = lay_out_greeter();
    fs::remove_file(root.join("etc/greetd/config.toml")).unwrap();
    let (out, code) = capture_stdout(|| report_login_stack(root.to_str().unwrap()));
    assert_ne!(code, 0, "{out}");
    assert!(out.contains("/etc/greetd/config.toml"), "{out}");
}

#[test]
fn doctor_accepts_sddm_as_a_working_login_screen() {
    let _g = lock();
    let root = tempdir();
    fs::create_dir_all(root.join("etc/runit/runsvdir/default")).unwrap();
    std::os::unix::fs::symlink("/etc/sv/sddm", root.join("etc/runit/runsvdir/default/sddm")).unwrap();
    let (out, code) = capture_stdout(|| report_login_stack(root.to_str().unwrap()));
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("sddm") && out.contains("toren greeter enable"), "{out}");
}

#[test]
fn doctor_fails_when_no_display_manager_is_enabled() {
    let _g = lock();
    let root = tempdir();
    let (out, code) = capture_stdout(|| report_login_stack(root.to_str().unwrap()));
    assert_ne!(code, 0, "{out}");
    assert!(out.contains("no display manager"), "{out}");
}

#[test]
fn doctor_ownership() {
    let _g = lock();
    let home = tempdir();
    let paths = Paths {
        home: home.to_string_lossy().into_owned(),
        base: String::new(),
        etc: String::new(),
        config: home.join(".config/toren").to_string_lossy().into_owned(),
        edits: String::new(),
        state: home.join(".local/state/toren").to_string_lossy().into_owned(),
    };
    fs::create_dir_all(&paths.config).unwrap();
    fs::create_dir_all(&paths.state).unwrap();
    let (out, code) = capture_stdout(|| report_overlay_ownership(&paths));
    assert_eq!(code, 0, "{out}");
    if unsafe { libc::geteuid() } == 0 {
        unsafe {
            libc::chown(
                std::ffi::CString::new(paths.config.as_str()).unwrap().as_ptr(),
                1000,
                1000,
            );
        }
    } else {
        fs::set_permissions(&paths.state, fs::Permissions::from_mode(0o555)).unwrap();
    }
    let (out, code) = capture_stdout(|| report_overlay_ownership(&paths));
    assert_ne!(code, 0, "{out}");
    assert!(out.contains("sudo chown -R"), "{out}");
}

#[test]
fn chown_fix_names_the_account() {
    let fix = chown_fix(uid() as i32, unsafe { libc::getgid() } as i32, &["/home/someone/.config/toren"]);
    assert!(fix.contains("sudo chown -R ") && fix.contains("/home/someone/.config/toren"), "{fix}");
}

#[test]
fn owner_of_reads_the_file() {
    let dir = tempdir();
    let meta = fs::symlink_metadata(&dir).unwrap();
    assert_eq!(owner_of(&dir), [meta.uid() as i32, meta.gid() as i32]);
}

#[test]
fn desktop_shell_stable_clears_stale_crash_loop() {
    let _g = lock();
    let state = tempdir();
    let toren_state = state.join("toren");
    fs::create_dir_all(&toren_state).unwrap();
    write_file(&toren_state.join("desktop-quick-exits"), "8\n");
    let stale = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs() - 30;
    write_file(&toren_state.join("desktop-last-start"), &format!("{stale}\n"));
    let alive = Fake::new();
    alive.out(&format!("pgrep -u {} -x quickshell", uid()), "1234\n");
    assert!(desktop_shell_stable(state.to_str().unwrap(), &alive as &dyn Runner));
    let dead = Fake::new();
    assert!(!desktop_shell_stable(state.to_str().unwrap(), &dead as &dyn Runner));
}

fn plugin_test_env() -> (String, String) {
    let root = tempdir();
    let dev = root.join("dev");
    set_env(&[
        ("HOME", root.to_str().unwrap()),
        ("XDG_DATA_HOME", root.join("data").to_str().unwrap()),
        ("XDG_CONFIG_HOME", root.join("config").to_str().unwrap()),
        ("XDG_STATE_HOME", root.join("state").to_str().unwrap()),
        ("XDG_CACHE_HOME", root.join("cache").to_str().unwrap()),
        ("ASURA_PLUGINS_DIR", dev.to_str().unwrap()),
    ]);
    (plugin_data_root(), dev.to_string_lossy().into_owned())
}

fn plugin_test_write_folder(root: &str, id: &str, manifest: &str) {
    let dir = Path::new(root).join(id);
    write_file(&dir.join("manifest.json"), manifest);
    write_file(&dir.join("main/Main.qml"), "import QtQuick\n");
    write_file(&dir.join("content/Widget.qml"), "import QtQuick\n");
}

const PLUGIN_TEST_DESKTOP_WIDGET_MANIFEST: &str = r#"{
  "id": "testwidget",
  "name": "Test Widget",
  "version": "1.0.0",
  "hosts": ["desktopWidget"],
  "entryPoints": {"main": "main/Main.qml", "content": "content/Widget.qml"}
}"#;

const PLUGIN_TEST_OLD_INTERFACE_MANIFEST: &str = r#"{
  "id": "oldiface",
  "name": "Old Interface",
  "version": "1.0.0",
  "hosts": ["slot:bar"],
  "interfaces": {"slot:bar": "0.9"},
  "entryPoints": {"main": "main/Main.qml", "content": "content/Widget.qml"}
}"#;

#[test]
fn report_plugins_empty_slots() {
    let _g = lock();
    plugin_test_env();
    let (out, code) = capture_stdout(|| report_plugins("", false));
    assert_eq!(code, 1, "{out}");
    assert!(
        out.contains("slot:bar is empty or broken; falls back to the built-in toren-bar-ii"),
        "{out}"
    );
    assert!(out.contains("the lock must never be empty or broken"), "{out}");
    assert!(out.contains("toren plugin enable toren-lock-ii"), "{out}");
}

#[test]
fn report_plugins_bad_manifest() {
    let _g = lock();
    plugin_test_env();
    plugin_test_write_folder(
        &plugin_data_root(),
        "bad",
        r#"{"id":"bad","version":"1.0.0","hosts":["desktopWidget"]}"#,
    );
    let (out, code) = capture_stdout(|| report_plugins("", false));
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("plugin bad manifest is invalid"), "{out}");
}

#[test]
fn report_plugins_old_interface_version() {
    let _g = lock();
    plugin_test_env();
    plugin_test_write_folder(&plugin_data_root(), "oldiface", PLUGIN_TEST_OLD_INTERFACE_MANIFEST);
    let (out, code) = capture_stdout(|| report_plugins("", false));
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("plugin oldiface needs update"), "{out}");
}

#[test]
fn report_plugins_duplicate_id() {
    let _g = lock();
    let (data, _) = plugin_test_env();
    let data_path = PathBuf::from(&data);
    let parent = data_path.parent().unwrap();
    let dev1 = parent.join("dev1");
    let dev2 = parent.join("dev2");
    plugin_test_write_folder(dev1.to_str().unwrap(), "dup", PLUGIN_TEST_DESKTOP_WIDGET_MANIFEST);
    plugin_test_write_folder(dev2.to_str().unwrap(), "dup", PLUGIN_TEST_DESKTOP_WIDGET_MANIFEST);
    std::env::set_var(
        "ASURA_PLUGINS_DIR",
        format!("{}:{}", dev1.display(), dev2.display()),
    );
    let (out, code) = capture_stdout(|| report_plugins("", false));
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("duplicate plugin id testwidget"), "{out}");
}

#[test]
fn report_plugins_fix_resets_slot() {
    let _g = lock();
    plugin_test_env();
    let _ = capture_stdout(|| report_plugins("", true));
    let body = fs::read(plugin_config_file()).unwrap();
    let state: serde_json::Value = serde_json::from_slice(&body).unwrap();
    for id in [
        "toren-bar-ii",
        "toren-background-ii",
        "toren-lock-ii",
        "toren-launcher-ii",
        "toren-notifications-ii",
        "toren-osd-ii",
        "toren-session-ii",
    ] {
        assert_eq!(state[id]["enabled"], true, "after fix, {id} is not enabled: {state}");
    }
    let (out, code) = capture_stdout(|| report_plugins("", false));
    assert_eq!(code, 0, "{out}");
}

// --- fingerprint ---

#[test]
fn inject_and_remove_pam_block() {
    let cases = [
        (
            "sudo pam with common-auth",
            "#%PAM-1.0\nsession    required   pam_limits.so\nsession    required   pam_env.so readenv=1 user_readenv=0\n\n@include common-auth\n@include common-account\n@include common-session-noninteractive\n",
        ),
        (
            "hyprlock pam with auth include login",
            "#%PAM-1.0\nauth include login\naccount include login\n",
        ),
        (
            "polkit pam with system-auth",
            "#%PAM-1.0\nauth       include      system-auth\naccount    include      system-auth\npassword   include      system-auth\nsession    include      system-auth\n",
        ),
        (
            "direct pam_unix auth line",
            "#%PAM-1.0\nauth required pam_unix.so nullok\naccount required pam_unix.so\n",
        ),
    ];
    for (name, original) in cases {
        let injected = inject_pam_block(original);
        assert!(injected.contains(fprint_block_begin()), "{name}");
        assert!(injected.contains(fprint_block_line()), "{name}");
        assert!(injected.contains(fprint_block_end()), "{name}");
        let block_idx = injected.find(fprint_block_begin()).unwrap();
        if original.contains("@include common-auth") {
            assert!(block_idx < injected.find("@include common-auth").unwrap(), "{name}");
        }
        if original.contains("auth include login") {
            assert!(block_idx < injected.find("auth include login").unwrap(), "{name}");
        }
        assert_eq!(inject_pam_block(&injected), injected, "{name} not idempotent");
        assert_eq!(remove_pam_block(&injected), original, "{name} restore");
    }
}

fn fprint_priv_mock(args: &[&str]) -> Result<(), String> {
    if args.is_empty() {
        return Ok(());
    }
    if args[0] == "cp" && args.len() == 3 {
        fs::copy(args[1], args[2]).map_err(|e| e.to_string())?;
        return Ok(());
    }
    if args[0] == "rm" {
        for arg in &args[1..] {
            if *arg != "-f" {
                let _ = fs::remove_file(arg);
            }
        }
        return Ok(());
    }
    Ok(())
}

#[test]
fn pam_byte_for_byte_restore_with_backup() {
    let _g = lock();
    let tmp = tempdir();
    let test_pam = tmp.join("sudo");
    let orig = b"#%PAM-1.0\nsession    required   pam_limits.so\n\n@include common-auth\n@include common-account\n";
    fs::write(&test_pam, orig).unwrap();
    set_fprint_privileged(Some(fprint_priv_mock));
    apply_pam_to_target(test_pam.to_str().unwrap()).unwrap();
    let bak = format!("{}.toren-fprint-bak", test_pam.display());
    assert_eq!(fs::read(&bak).unwrap(), orig);
    revert_pam_from_target(test_pam.to_str().unwrap()).unwrap();
    assert_eq!(fs::read(&test_pam).unwrap(), orig);
    assert!(!Path::new(&bak).exists());
    set_fprint_privileged(None);
}

#[test]
fn target_pam_files_excludes_greeters() {
    for target in target_pam_files() {
        let lower = target.to_ascii_lowercase();
        for bad in ["greetd", "sddm", "lightdm", "login"] {
            assert!(!lower.contains(bad), "targetPamFiles must NEVER include login greeter: {target}");
        }
    }
}

// --- gpu ---

fn gpu_priv_ok(_: &[&str]) -> Result<(), String> {
    Ok(())
}

#[test]
fn gpu_subcommand() {
    let _g = lock();
    set_gpu_privileged(Some(gpu_priv_ok));
    assert_eq!(toren_gpu(&s(&["--help"])), 0);
    assert_eq!(toren_gpu(&s(&["status"])), 0);
    assert_eq!(toren_gpu(&s(&["status", "--json"])), 0);
    assert_eq!(toren_gpu(&s(&["switch"])), 0);
    assert_eq!(toren_gpu(&s(&["switch", "hybrid"])), 0);
    assert_eq!(toren_gpu(&s(&["switch", "invalid-mode"])), 2);
    assert_eq!(toren_gpu(&s(&["nonexistent-verb"])), 2);
    set_gpu_privileged(None);
}

// --- hardware ---

#[test]
fn profile_candidates_are_not_one_directory_too_high() {
    let candidates = profile_candidates();
    assert!(!candidates.is_empty());
    let installed = &candidates[0];
    let want = Path::new("share/toren/hardware/profiles");
    assert!(
        installed.ends_with(want.to_str().unwrap()),
        "installed candidate = {installed:?}"
    );
    let executable = std::env::current_exe().unwrap();
    let want_one_hop = executable
        .parent()
        .unwrap()
        .join("..")
        .join(want);
    let cleaned = executable.parent().unwrap().parent().unwrap().join(want);
    assert!(
        installed == want_one_hop.to_str().unwrap() || installed == cleaned.to_str().unwrap(),
        "installed candidate = {installed:?}, want {cleaned:?}"
    );
    assert_eq!(candidates.last().unwrap(), "system/hardware/profiles");
}

static OPENED_URL: Mutex<String> = Mutex::new(String::new());

fn capture_browser(url: &str) -> Result<(), String> {
    *OPENED_URL.lock().unwrap() = url.to_string();
    Ok(())
}

#[test]
fn hardware_report_submit() {
    let _g = lock();
    let home = tempdir();
    set_env(&[
        ("HOME", home.to_str().unwrap()),
        ("XDG_STATE_HOME", home.join(".local/state").to_str().unwrap()),
    ]);
    OPENED_URL.lock().unwrap().clear();
    set_open_browser(Some(capture_browser));
    let fixture = checkout_root().join("system/hardware/probe/testdata/hybrid-laptop");
    let code = hardware_report(&s(&[
        "--root",
        fixture.to_str().unwrap(),
        "--submit",
    ]));
    assert_eq!(code, 0);
    let url = OPENED_URL.lock().unwrap().clone();
    assert!(!url.is_empty(), "expected browser to be opened");
    assert!(url.contains("https://github.com/mohitjoer/Toren-Linux/issues/new"), "{url}");
    assert!(url.contains("template=hardware-support.yml"), "{url}");
    assert!(url.contains("title=%5Bhardware%5D"), "{url}");
    set_open_browser(None);
}

// --- hibernate ---

#[test]
fn update_grub_cmdline_cases() {
    let cases = [
        (
            r#"GRUB_CMDLINE_LINUX_DEFAULT="loglevel=4 splash""#,
            "UUID=abcd-1234",
            "123456",
            r#"GRUB_CMDLINE_LINUX_DEFAULT="loglevel=4 splash resume=UUID=abcd-1234 resume_offset=123456""#,
        ),
        (
            r#"GRUB_CMDLINE_LINUX_DEFAULT="loglevel=4 resume=UUID=old-uuid resume_offset=9999 splash""#,
            "UUID=new-uuid",
            "456789",
            r#"GRUB_CMDLINE_LINUX_DEFAULT="loglevel=4 splash resume=UUID=new-uuid resume_offset=456789""#,
        ),
        (
            r#"GRUB_CMDLINE_LINUX_DEFAULT="loglevel=4 resume=UUID=old-uuid resume_offset=9999 splash""#,
            "",
            "",
            r#"GRUB_CMDLINE_LINUX_DEFAULT="loglevel=4 splash""#,
        ),
        (
            "# GRUB Configuration\nGRUB_TIMEOUT=5\nGRUB_CMDLINE_LINUX_DEFAULT=\"quiet\"\nGRUB_DISABLE_OS_PROBER=false\n",
            "/dev/mapper/cryptroot",
            "777",
            "# GRUB Configuration\nGRUB_TIMEOUT=5\nGRUB_CMDLINE_LINUX_DEFAULT=\"quiet resume=/dev/mapper/cryptroot resume_offset=777\"\nGRUB_DISABLE_OS_PROBER=false\n",
        ),
    ];
    for (input, dev, offset, expected) in cases {
        assert_eq!(update_grub_cmdline(input, dev, offset), expected);
    }
}

#[test]
fn parse_btrfs_swapfile_offset_cases() {
    for out in ["12345678\n", " 12345678 ", "12345678"] {
        assert_eq!(parse_btrfs_swapfile_offset(out).unwrap(), "12345678");
    }
    for out in ["", "ERROR: not a swapfile", "abc"] {
        assert!(parse_btrfs_swapfile_offset(out).is_err(), "{out:?}");
    }
}

#[test]
fn parse_ext4_swapfile_offset_cases() {
    let filefrag = "Filesystem type is: ef53\nFile size of /swapfile is 4294967296 (1048576 blocks of 4096 bytes)\n ext:     logical_offset:        physical_offset: length:   expected: flags:\n   0:        0..   32767:      34816..     67583:  32768:            \n   1:    32768..   65535:      67584..    100351:  32768:            \n";
    assert_eq!(parse_ext4_swapfile_offset(filefrag).unwrap(), "34816");
    assert!(parse_ext4_swapfile_offset("invalid filefrag").is_err());
}

#[test]
fn parse_mem_total_mb_case() {
    let meminfo = "MemTotal:       16301384 kB\nMemFree:         4123456 kB\nMemAvailable:    8901234 kB\nBuffers:          345678 kB\n";
    assert_eq!(parse_mem_total_mb(meminfo).unwrap(), 16301384 / 1024);
}

#[test]
fn is_secure_boot_locked_down_cases() {
    assert!(is_secure_boot_locked_down("none [integrity] confidentiality"));
    assert!(is_secure_boot_locked_down("none integrity [confidentiality]"));
    assert!(!is_secure_boot_locked_down("[none] integrity confidentiality"));
    assert!(!is_secure_boot_locked_down(""));
}

#[test]
fn is_hibernation_supported_cases() {
    assert!(is_hibernation_supported("freeze mem disk\n"));
    assert!(!is_hibernation_supported("freeze mem\n"));
}

// --- hold ---

fn with_no_sudo() {
    set_pkg_sudo_pick(Some(Vec::new()));
}

#[test]
fn hold_list() {
    let _g = lock();
    with_no_sudo();
    let fake = Fake::new();
    fake.out("xbps-query -H", "hyprland\nhyprutils\n");
    let mut out = Vec::new();
    let mut err = Vec::new();
    assert_eq!(hold_main(&[], &mut out, &mut err, &fake), 0);
    assert!(String::from_utf8_lossy(&out).contains("hyprland"));
    assert!(fake.ran("xbps-query -H"));
    set_pkg_sudo_pick(None);
}

#[test]
fn hold_list_empty() {
    let _g = lock();
    with_no_sudo();
    let fake = Fake::new();
    fake.out("xbps-query -H", "");
    let mut out = Vec::new();
    let mut err = Vec::new();
    assert_eq!(hold_main(&[], &mut out, &mut err, &fake), 0);
    assert!(String::from_utf8_lossy(&out).contains("No packages are currently held."));
    set_pkg_sudo_pick(None);
}

#[test]
fn hold_packages() {
    let _g = lock();
    with_no_sudo();
    let fake = Fake::new();
    fake.out("xbps-pkgdb -m hold hyprland hyprutils", "");
    let mut out = Vec::new();
    let mut err = Vec::new();
    assert_eq!(hold_main(&s(&["hyprland", "hyprutils"]), &mut out, &mut err, &fake), 0);
    assert!(fake.ran("xbps-pkgdb -m hold hyprland hyprutils"));
    assert!(String::from_utf8_lossy(&out).contains("Held package(s): hyprland hyprutils"));
    set_pkg_sudo_pick(None);
}

#[test]
fn unhold_usage_without_args() {
    let _g = lock();
    with_no_sudo();
    let fake = Fake::new();
    let mut out = Vec::new();
    let mut err = Vec::new();
    assert_eq!(unhold_main(&[], &mut out, &mut err, &fake), 2);
    set_pkg_sudo_pick(None);
}

#[test]
fn unhold_packages() {
    let _g = lock();
    with_no_sudo();
    let fake = Fake::new();
    fake.out("xbps-pkgdb -m unhold hyprland", "");
    let mut out = Vec::new();
    let mut err = Vec::new();
    assert_eq!(unhold_main(&s(&["hyprland"]), &mut out, &mut err, &fake), 0);
    assert!(fake.ran("xbps-pkgdb -m unhold hyprland"));
    assert!(String::from_utf8_lossy(&out).contains("Unheld package(s): hyprland"));
    set_pkg_sudo_pick(None);
}

// --- hooks ---

#[test]
fn run_user_hooks_writes_marker_and_log() {
    let _g = lock();
    let home = tempdir();
    set_env(&[
        ("HOME", home.to_str().unwrap()),
        ("XDG_CONFIG_HOME", home.join(".config").to_str().unwrap()),
        ("XDG_STATE_HOME", home.join(".local/state").to_str().unwrap()),
    ]);
    let hook_dir = home.join(".config/toren/hooks/post-theme");
    fs::create_dir_all(&hook_dir).unwrap();
    let marker = home.join("marker.txt");
    write_mode(
        &hook_dir.join("01-test-hook.sh"),
        &format!(
            "#!/bin/sh\necho \"EVENT=$ASURA_EVENT THEME=$ASURA_THEME_NAME USER=$ASURA_USER\" >> \"{}\"\n",
            marker.display()
        ),
        0o755,
    );
    write_mode(&hook_dir.join("02-failing.sh"), "#!/bin/sh\nexit 42\n", 0o755);
    run_user_hooks("post-theme", &[("ASURA_THEME_NAME", "cyberpunk")]);
    let out = fs::read_to_string(&marker).expect("hook did not write marker file");
    assert!(out.contains("EVENT=post-theme") && out.contains("THEME=cyberpunk"), "{out}");
    let log = fs::read_to_string(hooks_log_path()).expect("hooks.log not created");
    assert!(log.contains("01-test-hook.sh -> SUCCESS"), "{log}");
    assert!(log.contains("02-failing.sh -> FAILED"), "{log}");
}

#[test]
fn hook_cli() {
    let _g = lock();
    let home = tempdir();
    set_env(&[
        ("HOME", home.to_str().unwrap()),
        ("XDG_CONFIG_HOME", home.join(".config").to_str().unwrap()),
    ]);
    assert_eq!(toren_hooks(&s(&["list"])), 0);
    assert_eq!(toren_hooks(&s(&["run"])), 2);
    assert_eq!(toren_hooks(&s(&["run", "post-login"])), 0);
}

// --- install ---

#[test]
fn install_subcommand() {
    let _g = lock();
    assert_eq!(toren_install(&s(&["--help"])), 0);
}

// --- kernel ---

#[test]
fn get_installed_kernels_from_boot_dir() {
    let boot = tempdir();
    write_file(&boot.join("vmlinuz-6.12.10_1"), "kernel");
    write_file(&boot.join("vmlinuz-6.6.68_1"), "kernel");
    write_file(&boot.join("initramfs-6.12.10_1.img"), "initrd");
    let installed = get_installed_kernels(boot.to_str().unwrap());
    assert_eq!(installed.len(), 2, "{installed:?}");
}

#[test]
fn kernel_set_unsupported() {
    assert_eq!(kernel_set("freebsd-kernel"), 1);
}

fn kernel_uname_mock() -> Result<String, String> {
    Ok("6.12.10_1".into())
}

#[test]
fn kernel_remove_refuses_running_or_last() {
    let _g = lock();
    set_kernel_uname(Some(kernel_uname_mock));
    let boot = tempdir();
    set_kernel_boot_dir(boot.to_str().unwrap());
    write_file(&boot.join("vmlinuz-6.12.10_1"), "kernel");
    assert_eq!(kernel_remove("6.12.10_1"), 1);
    assert_eq!(kernel_remove("linux-lts"), 1);
    set_kernel_uname(None);
    set_kernel_boot_dir("");
}

// --- layout ---

#[test]
fn render_layout_lua_orders_workspaces() {
    let mut workspaces = HashMap::new();
    workspaces.insert("10".into(), "master".into());
    workspaces.insert("2".into(), "scroll".into());
    workspaces.insert("5".into(), "float".into());
    workspaces.insert("1".into(), "tile".into());
    let got = render_layout_lua(&LayoutState { workspaces });
    for want in [
        r#"hl.workspace_rule({ workspace = "1", layout = "dwindle" })"#,
        r#"hl.workspace_rule({ workspace = "2", layout = "scrolling" })"#,
        r#"hl.window_rule({ name = "toren-layout-float-5", match = { workspace = "5" }, float = true })"#,
        r#"hl.workspace_rule({ workspace = "10", layout = "master" })"#,
    ] {
        assert!(got.contains(want), "layouts.lua lacks {want}:\n{got}");
    }
    assert!(got.find(r#"workspace = "2""#).unwrap() < got.find(r#"workspace = "10""#).unwrap());
}

#[test]
fn next_layout_cycles() {
    assert_eq!(next_layout("tile", 1), "scroll");
    assert_eq!(next_layout("float", 1), "tile");
    assert_eq!(next_layout("tile", -1), "float");
}

#[test]
fn layout_set_float_and_back() {
    let _g = lock();
    let cfg = tempdir();
    set_env(&[
        ("XDG_CONFIG_HOME", cfg.to_str().unwrap()),
        ("XDG_RUNTIME_DIR", tempdir().to_str().unwrap()),
    ]);
    let clients = r#"[{"address":"0xa","floating":false,"workspace":{"id":3}},{"address":"0xb","floating":true,"workspace":{"id":3}},{"address":"0xc","floating":false,"workspace":{"id":4}}]"#;
    let fake = Fake::new();
    fake.out("hyprctl -j activeworkspace", r#"{"id":3,"name":"3"}"#)
        .out("hyprctl reload", "ok")
        .out("hyprctl -r eval return true", "ok")
        .out("hyprctl -j clients", clients)
        .out(
            r#"hyprctl dispatch hl.dsp.window.float({ action = "enable", window = "address:0xa" })"#,
            "ok",
        )
        .out(
            "notify-send -a Toren -r 47213 -t 1500 -i view-grid-symbolic Workspace 3: Floating layout",
            "",
        );
    let mut out = Vec::new();
    let mut err = Vec::new();
    assert_eq!(
        layout_main(&s(&["set", "float"]), &mut out, &mut err, &fake),
        0,
        "{}",
        String::from_utf8_lossy(&err)
    );
    assert!(fake.ran(r#"hyprctl dispatch hl.dsp.window.float({ action = "enable", window = "address:0xa" })"#));
    for c in fake.calls() {
        assert!(!c.contains("0xb") && !c.contains("0xc"), "touched a window it should not: {c}");
    }
    let lua = fs::read_to_string(layout_lua_path()).unwrap();
    assert!(lua.contains("\"toren-layout-float-3\""), "{lua}");

    let clients_floated = r#"[{"address":"0xa","floating":true,"workspace":{"id":3}},{"address":"0xb","floating":true,"workspace":{"id":3}}]"#;
    let fake = Fake::new();
    fake.out("hyprctl -j activeworkspace", r#"{"id":3,"name":"3"}"#)
        .out("hyprctl reload", "ok")
        .out("hyprctl -r eval return true", "ok")
        .out("hyprctl -j clients", clients_floated)
        .out(
            r#"hyprctl dispatch hl.dsp.window.float({ action = "disable", window = "address:0xa" })"#,
            "ok",
        )
        .out(
            "notify-send -a Toren -r 47213 -t 1500 -i view-grid-symbolic Workspace 3: Tiling layout",
            "",
        );
    out.clear();
    err.clear();
    assert_eq!(layout_main(&s(&["set", "tile"]), &mut out, &mut err, &fake), 0);
    assert!(fake.ran(r#"hyprctl dispatch hl.dsp.window.float({ action = "disable", window = "address:0xa" })"#));
    assert!(!fake.ran(r#"hyprctl dispatch hl.dsp.window.float({ action = "disable", window = "address:0xb" })"#));
    assert_eq!(load_layout_state(&layout_state_path()).workspaces.get("3").map(String::as_str), Some("tile"));
}

#[test]
fn float_shrinks_the_windows_it_floats() {
    let _g = lock();
    set_env(&[
        ("XDG_CONFIG_HOME", tempdir().to_str().unwrap()),
        ("XDG_RUNTIME_DIR", tempdir().to_str().unwrap()),
    ]);
    let before = r#"[{"address":"0xa","floating":false,"monitor":0,"at":[0,40],"size":[1920,1040],"workspace":{"id":2}},{"address":"0xb","floating":true,"monitor":0,"at":[100,100],"size":[400,300],"workspace":{"id":2}}]"#;
    let after = r#"[{"address":"0xa","floating":true,"monitor":0,"at":[0,40],"size":[1920,1040],"workspace":{"id":2}},{"address":"0xb","floating":true,"monitor":0,"at":[100,100],"size":[400,300],"workspace":{"id":2}}]"#;
    let shrunk = r#"[{"address":"0xa","floating":true,"monitor":0,"at":[384,222],"size":[1152,676],"workspace":{"id":2}},{"address":"0xb","floating":true,"monitor":0,"at":[100,100],"size":[400,300],"workspace":{"id":2}}]"#;
    let monitors = r#"[{"id":0,"x":0,"y":0,"width":1920,"height":1080,"scale":1,"reserved":[0,40,0,0]}]"#;
    let fake = Fake::new();
    fake.out("hyprctl -j activeworkspace", r#"{"id":2,"name":"2"}"#)
        .out("hyprctl reload", "ok")
        .out("hyprctl -r eval return true", "ok")
        .out("hyprctl -j clients", before)
        .out("hyprctl -j clients", after)
        .out("hyprctl -j clients", shrunk)
        .out("hyprctl -j monitors", monitors)
        .out(
            r#"hyprctl dispatch hl.dsp.window.float({ action = "enable", window = "address:0xa" })"#,
            "ok",
        )
        .out(
            r#"hyprctl dispatch hl.dsp.window.resize({ x = 1152, y = 676, window = "address:0xa" })"#,
            "ok",
        )
        .out(
            r#"hyprctl dispatch hl.dsp.window.move({ x = 384, y = 222, window = "address:0xa" })"#,
            "ok",
        )
        .out(
            "notify-send -a Toren -r 47213 -t 1500 -i view-grid-symbolic Workspace 2: Floating layout",
            "",
        );
    let mut out = Vec::new();
    let mut err = Vec::new();
    assert_eq!(
        layout_main(&s(&["set", "float"]), &mut out, &mut err, &fake),
        0,
        "{}",
        String::from_utf8_lossy(&err)
    );
    assert!(
        fake.ran(r#"hyprctl dispatch hl.dsp.window.resize({ x = 1152, y = 676, window = "address:0xa" })"#),
        "{:?}",
        fake.calls()
    );
    assert!(fake.ran(r#"hyprctl dispatch hl.dsp.window.move({ x = 384, y = 222, window = "address:0xa" })"#));
    for c in fake.calls() {
        assert!(!c.contains("0xb"), "touched a window the app floated itself: {c}");
    }
}

#[test]
fn float_box_cascades() {
    let (x0, y0, _, _) = float_box(0, 3, 0, 0, 1000, 1000);
    let (x1, y1, _, _) = float_box(1, 3, 0, 0, 1000, 1000);
    assert_eq!(x1 - x0, FLOAT_STEP);
    assert_eq!(y1 - y0, FLOAT_STEP);
    let (x, y, w, h) = float_box(2, 3, 0, 0, 1000, 1000);
    assert!(x + w <= 1000 && y + h <= 1000);
}

#[test]
fn layout_rejects_unknown() {
    let _g = lock();
    set_env(&[("XDG_CONFIG_HOME", tempdir().to_str().unwrap())]);
    let fake = Fake::new();
    fake.out("hyprctl -j activeworkspace", r#"{"id":1,"name":"1"}"#);
    let mut out = Vec::new();
    let mut err = Vec::new();
    assert_eq!(layout_main(&s(&["set", "spiral"]), &mut out, &mut err, &fake), 2);
}

#[test]
fn layout_set_all_workspaces() {
    let _g = lock();
    set_env(&[
        ("XDG_CONFIG_HOME", tempdir().to_str().unwrap()),
        ("XDG_RUNTIME_DIR", tempdir().to_str().unwrap()),
    ]);
    let fake = Fake::new();
    fake.out("hyprctl workspaces -j", r#"[{"id":1,"name":"1"},{"id":2,"name":"2"}]"#)
        .out("hyprctl reload", "ok")
        .out("hyprctl -r eval return true", "ok")
        .out(
            "notify-send -a Toren -r 47213 -t 1500 -i view-grid-symbolic Workspace 1: Tiling layout",
            "",
        )
        .out(
            "notify-send -a Toren -r 47213 -t 1500 -i view-grid-symbolic Workspace 2: Tiling layout",
            "",
        );
    let mut out = Vec::new();
    let mut err = Vec::new();
    assert_eq!(
        layout_main(&s(&["set", "tile", "--workspace", "all"]), &mut out, &mut err, &fake),
        0,
        "{}",
        String::from_utf8_lossy(&err)
    );
    let st = load_layout_state(&layout_state_path());
    assert_eq!(st.workspaces.get("1").map(String::as_str), Some("tile"));
    assert_eq!(st.workspaces.get("2").map(String::as_str), Some("tile"));
}

#[test]
fn layout_set_all_workspaces_float() {
    let _g = lock();
    set_env(&[
        ("XDG_CONFIG_HOME", tempdir().to_str().unwrap()),
        ("XDG_RUNTIME_DIR", tempdir().to_str().unwrap()),
    ]);
    let clients = r#"[{"address":"0xa","floating":false,"workspace":{"id":1}},{"address":"0xb","floating":true,"workspace":{"id":1}}]"#;
    let fake = Fake::new();
    fake.out("hyprctl workspaces -j", r#"[{"id":1,"name":"1"}]"#)
        .out("hyprctl reload", "ok")
        .out("hyprctl -r eval return true", "ok")
        .out("hyprctl -j clients", clients)
        .out(
            r#"hyprctl dispatch hl.dsp.window.float({ action = "enable", window = "address:0xa" })"#,
            "ok",
        )
        .out(
            "notify-send -a Toren -r 47213 -t 1500 -i view-grid-symbolic Workspace 1: Floating layout",
            "",
        );
    let mut out = Vec::new();
    let mut err = Vec::new();
    assert_eq!(
        layout_main(&s(&["set", "float", "--workspace", "all"]), &mut out, &mut err, &fake),
        0,
        "{}",
        String::from_utf8_lossy(&err)
    );
    assert!(fake.ran(r#"hyprctl dispatch hl.dsp.window.float({ action = "enable", window = "address:0xa" })"#));
    assert_eq!(
        load_layout_state(&layout_state_path()).workspaces.get("1").map(String::as_str),
        Some("float")
    );
}

// --- machinemap ---

#[test]
fn machine_map_writes_the_four_files() {
    let sys = tempdir();
    let home = tempdir();
    let out = tempdir();
    let put = |root: &Path, rel: &str, body: &str| write_file(&root.join(rel), body);
    put(&sys, "etc/os-release", "NAME=Toren\nPRETTY_NAME=\"Toren Linux\"\n");
    put(&sys, "sys/class/dmi/id/sys_vendor", "ASUSTeK COMPUTER INC.\n");
    put(&sys, "sys/class/dmi/id/product_name", "TUF Gaming F15\n");
    put(
        &sys,
        "proc/cpuinfo",
        "processor\t: 0\nmodel name\t: 12th Gen Intel(R) Core(TM) i5-12500H\nprocessor\t: 1\nmodel name\t: 12th Gen Intel(R) Core(TM) i5-12500H\n",
    );
    put(&sys, "proc/meminfo", "MemTotal:       16169940 kB\n");
    put(&sys, "sys/class/power_supply/BAT1/capacity", "47\n");
    put(&sys, "sys/class/power_supply/BAT1/status", "Discharging\n");
    put(&sys, "sys/class/power_supply/BAT1/charge_control_end_threshold", "80\n");
    put(&sys, "etc/toren/charge-limit", "80\n");
    put(&sys, "usr/share/toren/shell-desktop/shell.qml", "ShellRoot {}\n");
    put(
        &home,
        ".local/share/toren/plugins/sysmon-glance/manifest.json",
        r#"{"id":"sysmon-glance","version":"1.2.0"}"#,
    );
    put(&home, ".config/toren/user_edits/hyprland/user.lua", "-- secret line\n");
    put(&home, ".config/toren/desktop/config.json", r#"{"apiKey":"SECRETVALUE"}"#);

    let fake = Fake::new();
    fake.out("toren channel get", "unstable")
        .out("uname -r", "6.18.4_1")
        .out("hyprctl version -j", r#"{"version":"0.57.2"}"#)
        .out(
            "lspci -mm",
            "00:02.0 \"VGA compatible controller\" \"Intel Corporation\" \"Alder Lake-P GT1\" -r0c \"ASUSTeK\" \"Device\"\n01:00.0 \"3D controller\" \"NVIDIA Corporation\" \"GA107M [GeForce RTX 3050]\" -ra1 \"ASUSTeK\" \"Device\"",
        )
        .out(
            "hyprctl monitors -j",
            r#"[{"name":"eDP-1","description":"BOE 0x0A1C","width":1920,"height":1080,"refreshRate":144.0,"scale":1}]"#,
        )
        .out("xbps-query -m", "firefox-150.0_1\nbtop-1.4_1\n")
        .out("flatpak list --app --columns=application,version", "com.spotify.Client\t1.2\n");

    let now = UNIX_EPOCH + Duration::from_secs(1_798_000_000); // overwritten below
    let _ = now;
    // 2026-11-29 10:00 UTC
    let now = UNIX_EPOCH + Duration::from_secs(1795946400);
    let m = MachineMap {
        run: fake,
        sys: sys.to_string_lossy().into_owned(),
        home: home.to_string_lossy().into_owned(),
        now,
    };
    m.write(out.to_str().unwrap()).unwrap();
    let read = |name: &str| fs::read_to_string(out.join(name)).unwrap();
    let wants: &[(&str, &[&str])] = &[
        (
            "README.md",
            &[
                "Toren Linux",
                "| Channel | unstable |",
                "6.18.4_1",
                "the Toren desktop",
                "| Hyprland | 0.57.2 |",
                "2026-11-29 10:00",
            ],
        ),
        (
            "hardware.md",
            &[
                "ASUSTeK COMPUTER INC. TUF Gaming F15",
                "i5-12500H (2 threads)",
                "15.4 GiB",
                "NVIDIA Corporation GA107M [GeForce RTX 3050]",
                "| eDP-1 | BOE 0x0A1C | 1920x1080 @ 144 Hz | 1 |",
                "BAT1: 47%, discharging, charge limit 80%",
                "**Configured charge limit:** 80%",
            ],
        ),
        (
            "software.md",
            &[
                "Packages installed by hand (2)",
                "- btop-1.4_1",
                "- com.spotify.Client 1.2",
                "- sysmon-glance (1.2.0)",
            ],
        ),
        (
            "changes.md",
            &["- hyprland/user.lua", "`~/.config/toren/desktop/config.json`"],
        ),
    ];
    for (name, needles) in wants {
        let body = read(name);
        for w in *needles {
            assert!(body.contains(w), "{name} lacks {w:?}:\n{body}");
        }
        assert!(
            !body.contains("SECRETVALUE") && !body.contains("secret line"),
            "{name} copied a file's contents"
        );
    }
}

// --- greeter ---

struct GreeterGuard;

impl Drop for GreeterGuard {
    fn drop(&mut self) {
        reset_greeter();
        std::env::remove_var("TOREN_GREETER_LAST_USER_FILE");
        std::env::remove_var("TOREN_GREETER_SYNC_HOME");
    }
}

fn greeter_machine() -> (PathBuf, Arc<Mutex<String>>, Arc<Mutex<String>>, GreeterGuard) {
    std::env::remove_var("TOREN_GREETER_LAST_USER_FILE");
    std::env::remove_var("TOREN_GREETER_SYNC_HOME");
    let root = tempdir();
    let write = |path: &str, body: &str, mode: u32| {
        write_mode(&root.join(path.trim_start_matches('/')), body, mode);
    };
    write(GREETER_DAEMON, "#!/bin/sh\n", 0o755);
    write(&format!("{GREETER_SERVICE}/run"), "#!/bin/sh\nexec greetd\n", 0o755);
    write(GREETER_QUICKSHELL, "#!/bin/sh\n", 0o755);
    write(GREETER_WESTON, "#!/bin/sh\n", 0o755);
    write(GREETER_ENTRY, "", 0o644);
    write(GREETER_WRAPPER, "#!/bin/sh\n", 0o755);
    write(GREETER_CONFIG, "[terminal]\nvt = 7\n", 0o644);
    write(
        GREETER_SUDOERS,
        "_greeter ALL=(root) NOPASSWD: /usr/bin/loginctl poweroff\n",
        0o440,
    );
    write(
        GREETER_FALLBACK,
        "[terminal]\nvt = 7\n\n[default_session]\ncommand = \"agreety --cmd /bin/sh\"\nuser = \"_greeter\"\n",
        0o644,
    );
    set_greeter_root(root.to_str().unwrap());
    let (out, err) = set_greeter_capture();
    (root, out, err, GreeterGuard)
}

fn gout(buf: &Arc<Mutex<String>>) -> String {
    buf.lock().unwrap().clone()
}

#[test]
fn greeter_enable_checks_then_only_prints() {
    let _g = lock();
    let (root, out, err, _guard) = greeter_machine();
    fs::remove_file(root.join(GREETER_WESTON.trim_start_matches('/'))).unwrap();
    assert_eq!(toren_greeter(&s(&["enable"])), 1);
    assert!(gout(&err).contains("sudo xbps-install -S weston") && gout(&out).is_empty());

    write_mode(&root.join(GREETER_WESTON.trim_start_matches('/')), "", 0o755);
    fs::remove_file(root.join(format!("{GREETER_SERVICE}/run").trim_start_matches('/'))).unwrap();
    err.lock().unwrap().clear();
    assert_eq!(toren_greeter(&s(&["enable"])), 1);
    assert!(gout(&err).contains(&format!("{GREETER_SERVICE}/run")));
    write_mode(
        &root.join(format!("{GREETER_SERVICE}/run").trim_start_matches('/')),
        "",
        0o755,
    );

    out.lock().unwrap().clear();
    err.lock().unwrap().clear();
    assert_eq!(toren_greeter(&s(&["enable"])), 0, "{}", gout(&err));
    let shown = gout(&out);
    for want in [
        format!("sudo install -D -m 0644 {GREETER_CONFIG} {GREETER_INSTALLED_CONFIG}"),
        format!("sudo install -D -m 0440 {GREETER_SUDOERS} {GREETER_INSTALLED_SUDOERS}"),
        format!("sudo ln -sf {GREETER_SERVICE} {GREETER_SERVICE_LINK}"),
        "sudo sv restart greetd".into(),
    ] {
        assert!(shown.contains(&want), "missing {want:?}:\n{shown}");
    }
    for path in [GREETER_INSTALLED_CONFIG, GREETER_SERVICE_LINK] {
        assert!(
            !root.join(path.trim_start_matches('/')).exists(),
            "enable wrote {path} itself"
        );
    }
}

#[test]
fn greeter_enable_warns_about_the_old_sddm_link() {
    let _g = lock();
    let (root, out, _, _guard) = greeter_machine();
    fs::create_dir_all(root.join(GREETER_OLD_SERVICE_LINK.trim_start_matches('/'))).unwrap();
    assert_eq!(toren_greeter(&s(&["enable"])), 0);
    assert!(gout(&out).contains(&format!("sudo rm -f {GREETER_OLD_SERVICE_LINK}")));
}

#[test]
fn greeter_disable_prints_the_text_greeter_only_when_enabled() {
    let _g = lock();
    let (root, out, _, _guard) = greeter_machine();
    toren_greeter(&s(&["disable"]));
    assert!(!gout(&out).contains("sudo install"), "{}", gout(&out));
    write_file(
        &root.join(GREETER_INSTALLED_CONFIG.trim_start_matches('/')),
        "",
    );
    out.lock().unwrap().clear();
    toren_greeter(&s(&["disable"]));
    let shown = gout(&out);
    for want in [
        format!("sudo install -D -m 0644 {GREETER_FALLBACK} {GREETER_INSTALLED_CONFIG}"),
        "sudo sv restart greetd".into(),
    ] {
        assert!(shown.contains(&want), "{shown}");
    }
}

#[test]
fn greeter_test_runs_the_surface() {
    let _g = lock();
    let (root, _, _, _guard) = greeter_machine();
    std::env::set_var("WAYLAND_DISPLAY", "wayland-test");
    let args = root.join("args");
    let script = format!(
        "#!/bin/sh\nprintf '%s\\n' \"$TOREN_GREETER_TEST\" \"$TOREN_BIN\" \"$@\" > {}\n",
        args.display()
    );
    write_mode(&root.join(GREETER_QUICKSHELL.trim_start_matches('/')), &script, 0o755);
    set_greeter_test_time(10);
    assert_eq!(toren_greeter(&s(&["test"])), 0);
    let got = fs::read_to_string(&args).unwrap();
    let lines: Vec<&str> = got.trim().split('\n').collect();
    assert_eq!(lines.len(), 4, "{got:?}");
    assert_eq!(lines[0], "1");
    assert!(!lines[1].is_empty());
    let want = format!("-p {}{GREETER_ENTRY}", root.display());
    assert_eq!(format!("{} {}", lines[2], lines[3]), want);
}

#[test]
fn greeter_users_filters_accounts_and_names_the_last_one() {
    let _g = lock();
    let (root, out, err, _guard) = greeter_machine();
    let passwd = "root:x:0:0:root:/root:/bin/bash\ndaemon:x:2:2:daemon:/:/sbin/nologin\nalice:x:1000:1000:Alice Doe,,,:/home/alice:/bin/zsh\nbob:x:1001:1001::/home/bob:/bin/bash\ncarol:x:1002:1002:Carol:/home/carol:/sbin/nologin\nnobody:x:65534:65534:nobody:/:/sbin/nologin\n";
    write_file(&root.join("etc/passwd"), passwd);
    write_file(&root.join("var/lib/AccountsService/icons/alice"), "png");
    let last = root.join("last-user");
    write_file(&last, "bob\n");
    std::env::set_var("TOREN_GREETER_LAST_USER_FILE", last.to_str().unwrap());
    assert_eq!(toren_greeter(&s(&["users"])), 0, "{}", gout(&err));
    let got: serde_json::Value = serde_json::from_str(gout(&out).trim()).unwrap();
    assert_eq!(got["last"], "bob");
    let users = got["users"].as_array().unwrap();
    assert_eq!(users.len(), 2);
    assert_eq!(users[0]["name"], "alice");
    assert_eq!(users[1]["name"], "bob");
    assert_eq!(users[0]["label"], "Alice Doe");
    assert_eq!(users[1]["label"], "bob");
    assert_eq!(users[0]["face"], "file:///var/lib/AccountsService/icons/alice");

    write_file(&last, "ghost\n");
    out.lock().unwrap().clear();
    toren_greeter(&s(&["users"]));
    let got: serde_json::Value = serde_json::from_str(gout(&out).trim()).unwrap();
    assert_eq!(got["last"], "");
}

#[test]
fn greeter_remember_writes_the_last_account() {
    let _g = lock();
    let (root, _, err, _guard) = greeter_machine();
    write_file(&root.join("etc/passwd"), "alice:x:1000:1000::/home/alice:/bin/bash\n");
    let path = root.join("last");
    std::env::set_var("TOREN_GREETER_LAST_USER_FILE", path.to_str().unwrap());
    assert_eq!(toren_greeter(&s(&["remember", "alice"])), 0, "{}", gout(&err));
    assert_eq!(fs::read_to_string(&path).unwrap().trim(), "alice");
    err.lock().unwrap().clear();
    assert_eq!(toren_greeter(&s(&["remember", "ghost"])), 1);
    assert!(gout(&err).contains("not an account"), "{}", gout(&err));
}

#[test]
fn greeter_sessions_parse_desktop_files() {
    let _g = lock();
    let (root, out, err, _guard) = greeter_machine();
    let files = [
        (
            "usr/share/wayland-sessions/hyprland.desktop",
            "[Desktop Entry]\nName=Hyprland\nName[de]=Hyprland DE\nExec=/usr/bin/Hyprland --verbose %U\nType=Application\n",
        ),
        (
            "usr/share/wayland-sessions/toren.desktop",
            "[Desktop Entry]\nName=Toren\nExec=/usr/share/toren/session/toren-session %f\nType=Application\n",
        ),
        (
            "usr/local/share/wayland-sessions/other.desktop",
            "[Desktop Entry]\nName=Other\nExec=\"/opt/other session/bin\" --flag='a b' %%U\nType=Application\n",
        ),
        (
            "usr/share/wayland-sessions/broken.desktop",
            "[Desktop Entry]\nName=Broken\n",
        ),
    ];
    for (path, body) in files {
        write_file(&root.join(path), body);
    }
    assert_eq!(toren_greeter(&s(&["sessions"])), 0, "{}", gout(&err));
    let got: Vec<serde_json::Value> = serde_json::from_str(gout(&out).trim()).unwrap();
    assert_eq!(got.len(), 3, "{got:?}");
    assert_eq!(got[0]["name"], "Toren");
    assert_eq!(got[0]["argv"], serde_json::json!(["/usr/share/toren/session/toren-session"]));
    let by_name = |name: &str| got.iter().find(|s| s["name"] == name).unwrap().clone();
    assert_eq!(by_name("Hyprland")["argv"], serde_json::json!(["/usr/bin/Hyprland", "--verbose"]));
    assert_eq!(
        by_name("Other")["argv"],
        serde_json::json!(["/opt/other session/bin", "--flag=a b", "%U"])
    );
    assert_eq!(by_name("Other")["file"], "/usr/local/share/wayland-sessions/other.desktop");
}

struct LockedBuf(Arc<Mutex<Vec<u8>>>);

impl Write for LockedBuf {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn frame(payload: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(4 + payload.len());
    out.extend_from_slice(&(payload.len() as u32).to_ne_bytes());
    out.extend_from_slice(payload.as_bytes());
    out
}

fn wait_for(what: &str, cond: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < deadline {
        if cond() {
            return;
        }
        thread::sleep(Duration::from_millis(5));
    }
    panic!("timed out waiting for {what}");
}

#[test]
fn greeter_proxy_frames_both_directions() {
    let (greeter_side, mut daemon_side) = UnixStream::pair().unwrap();
    let (reader, mut writer) = std::io::pipe().unwrap();
    let out = Arc::new(Mutex::new(Vec::new()));
    let sink = LockedBuf(out.clone());
    let done = thread::spawn(move || greeter_proxy(greeter_side, reader, sink));

    let request = r#"{"type":"create_session","username":"alice"}"#;
    writer.write_all(format!("{request}\n").as_bytes()).unwrap();
    let mut header = [0u8; 4];
    daemon_side.read_exact(&mut header).unwrap();
    let len = u32::from_ne_bytes(header) as usize;
    let mut payload = vec![0u8; len];
    daemon_side.read_exact(&mut payload).unwrap();
    assert_eq!(String::from_utf8_lossy(&payload), request);

    let response = r#"{"type":"success"}"#;
    daemon_side.write_all(&frame(response)).unwrap();
    wait_for("the response line", || {
        String::from_utf8_lossy(&out.lock().unwrap()).contains(&format!("{response}\n"))
    });
    drop(daemon_side);
    drop(writer);
    done.join().unwrap().unwrap();
}

#[test]
fn greeter_proxy_rejects_invalid_json_without_sending_it() {
    let (greeter_side, mut daemon_side) = UnixStream::pair().unwrap();
    let (reader, mut writer) = std::io::pipe().unwrap();
    let out = Arc::new(Mutex::new(Vec::new()));
    let sink = LockedBuf(out.clone());
    let done = thread::spawn(move || greeter_proxy(greeter_side, reader, sink));
    writer.write_all(b"this is not json\n").unwrap();
    wait_for("the error line", || {
        String::from_utf8_lossy(&out.lock().unwrap()).contains("invalid JSON")
    });
    daemon_side
        .set_read_timeout(Some(Duration::from_millis(50)))
        .unwrap();
    let mut header = [0u8; 4];
    assert!(daemon_side.read_exact(&mut header).is_err(), "the bridge forwarded a malformed message");
    drop(daemon_side);
    drop(writer);
    let _ = done.join();
}

#[test]
fn greeter_proxy_refuses_an_oversized_frame() {
    let (greeter_side, mut daemon_side) = UnixStream::pair().unwrap();
    let (reader, writer) = std::io::pipe().unwrap();
    let out = LockedBuf(Arc::new(Mutex::new(Vec::new())));
    let done = thread::spawn(move || greeter_proxy(greeter_side, reader, out));
    daemon_side
        .write_all(&(2u32 << 20).to_ne_bytes())
        .unwrap();
    let start = Instant::now();
    loop {
        if done.is_finished() {
            break;
        }
        if start.elapsed() > Duration::from_secs(2) {
            panic!("greeterProxy kept waiting after an oversized frame");
        }
        thread::sleep(Duration::from_millis(5));
    }
    let err = done.join().unwrap().unwrap_err();
    assert!(err.contains("message"), "{err}");
    drop(writer);
}

#[test]
fn greeter_ipc_without_socket_explains_itself() {
    let _g = lock();
    let (out, _, _guard) = {
        reset_greeter();
        let cap = set_greeter_capture();
        (cap.0, cap.1, GreeterGuard)
    };
    std::env::set_var("GREETD_SOCK", "");
    assert_eq!(toren_greeter(&s(&["ipc"])), 1);
    let msg: serde_json::Value = serde_json::from_str(gout(&out).trim()).unwrap();
    assert_eq!(msg["type"], "error");
    assert!(msg["description"].as_str().unwrap().contains("GREETD_SOCK"), "{msg}");
}

fn greeter_image(path: &Path) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, b"\xff\xd8\xff\xe0Toren test image").unwrap();
}

#[test]
fn greeter_wallpaper_defaults_to_following_the_desktop() {
    let _g = lock();
    let (_, out, _, _guard) = greeter_machine();
    assert_eq!(toren_greeter(&s(&["wallpaper"])), 0);
    let shown = gout(&out);
    for want in [
        "Login wallpaper: default",
        GREETER_DEFAULT_WALLPAPER,
        "follows the desktop wallpaper",
    ] {
        assert!(shown.contains(want), "{shown}");
    }
}

#[test]
fn greeter_wallpaper_set_copies_the_image() {
    let _g = lock();
    let (root, out, err, _guard) = greeter_machine();
    let src = tempdir().join("picture.jpg");
    greeter_image(&src);
    assert_eq!(
        toren_greeter(&s(&["wallpaper", "set", src.to_str().unwrap()])),
        0,
        "{}",
        gout(&err)
    );
    let copied = root.join(GREETER_WALLPAPER_FILE.trim_start_matches('/'));
    let info = fs::metadata(&copied).expect("the image was not copied");
    assert_eq!(info.permissions().mode() & 0o777, 0o644);
    let state = fs::read_to_string(root.join(GREETER_WALLPAPER_STATE.trim_start_matches('/'))).unwrap();
    assert_eq!(state.trim(), GREETER_WALLPAPER_FILE);
    let mode = fs::read_to_string(root.join(GREETER_WALLPAPER_MODE.trim_start_matches('/'))).unwrap();
    assert_eq!(mode.trim(), "custom");
    out.lock().unwrap().clear();
    assert_eq!(toren_greeter(&s(&["wallpaper", "show"])), 0);
    let shown = gout(&out);
    assert!(shown.contains("Login wallpaper: custom") && shown.contains(src.to_str().unwrap()), "{shown}");
}

#[test]
fn greeter_wallpaper_set_refuses_a_non_image() {
    let _g = lock();
    let (root, _, err, _guard) = greeter_machine();
    let src = tempdir().join("notes.txt");
    write_file(&src, "not a picture");
    assert_eq!(toren_greeter(&s(&["wallpaper", "set", src.to_str().unwrap()])), 1);
    assert!(gout(&err).contains("not a PNG"), "{}", gout(&err));
    assert!(!root.join(GREETER_WALLPAPER_STATE.trim_start_matches('/')).exists());
}

#[test]
fn greeter_wallpaper_sync_copies_the_desktop_wallpaper() {
    let _g = lock();
    let (root, out, err, _guard) = greeter_machine();
    let home = tempdir();
    let src = home.join("Pictures/desktop.jpg");
    greeter_image(&src);
    let link = home.join(".config/toren/current/background");
    fs::create_dir_all(link.parent().unwrap()).unwrap();
    std::os::unix::fs::symlink(&src, &link).unwrap();
    std::env::set_var("TOREN_GREETER_SYNC_HOME", home.to_str().unwrap());
    assert_eq!(toren_greeter(&s(&["wallpaper", "sync"])), 0, "{}", gout(&err));
    let shown = gout(&out);
    assert!(shown.contains("Login wallpaper: sync") && shown.contains(src.to_str().unwrap()), "{shown}");
    let mode = fs::read_to_string(root.join(GREETER_WALLPAPER_MODE.trim_start_matches('/'))).unwrap();
    assert_eq!(mode.trim(), "sync");
    assert!(greeter_image_file(
        root.join(GREETER_WALLPAPER_FILE.trim_start_matches('/'))
            .to_str()
            .unwrap()
    ));
}

#[test]
fn greeter_sync_home_uses_the_pkexec_caller() {
    let _g = lock();
    set_env(&[
        ("TOREN_GREETER_SYNC_HOME", ""),
        ("SUDO_USER", ""),
        ("PKEXEC_UID", &uid().to_string()),
    ]);
    let passwd = fs::read_to_string("/etc/passwd").unwrap();
    let uid_s = uid().to_string();
    let home = passwd.lines().find_map(|line| {
        let f: Vec<&str> = line.split(':').collect();
        if f.len() >= 6 && f[2] == uid_s {
            Some(f[5].to_string())
        } else {
            None
        }
    });
    let Some(account_home) = home else {
        return;
    };
    assert_eq!(greeter_sync_home().unwrap(), account_home);
    std::env::set_var("PKEXEC_UID", "999999999");
    let err = greeter_sync_home().unwrap_err();
    assert!(err.contains("pkexec caller"), "{err}");
}

#[test]
fn greeter_wallpaper_sync_uses_a_still_for_a_video() {
    let _g = lock();
    let (root, _, err, _guard) = greeter_machine();
    let home = tempdir();
    let thumb = home.join(".cache/frame.jpg");
    greeter_image(&thumb);
    write_file(
        &home.join(".config/toren/desktop/config.json"),
        &format!(
            r#"{{"background":{{"wallpaperPath":"{}","thumbnailPath":"{}"}}}}"#,
            home.join("clip.mp4").display(),
            thumb.display()
        ),
    );
    std::env::set_var("TOREN_GREETER_SYNC_HOME", home.to_str().unwrap());
    assert_eq!(toren_greeter(&s(&["wallpaper", "sync"])), 0, "{}", gout(&err));
    assert!(greeter_image_file(
        root.join(GREETER_WALLPAPER_FILE.trim_start_matches('/'))
            .to_str()
            .unwrap()
    ));
}

#[test]
fn greeter_wallpaper_default_pins_the_shipped_picture() {
    let _g = lock();
    let (root, out, _, _guard) = greeter_machine();
    let src = tempdir().join("picture.png");
    greeter_image(&src);
    assert_eq!(toren_greeter(&s(&["wallpaper", "set", src.to_str().unwrap()])), 0);
    assert_eq!(toren_greeter(&s(&["wallpaper", "default"])), 0);
    let state = fs::read_to_string(root.join(GREETER_WALLPAPER_STATE.trim_start_matches('/'))).unwrap();
    assert_eq!(state.trim(), GREETER_DEFAULT_WALLPAPER);
    let mode = fs::read_to_string(root.join(GREETER_WALLPAPER_MODE.trim_start_matches('/'))).unwrap();
    assert_eq!(mode.trim(), "default");
    out.lock().unwrap().clear();
    assert_eq!(toren_greeter(&s(&["wallpaper", "show"])), 0);
    let shown = gout(&out);
    assert!(
        shown.contains("Login wallpaper: default") && shown.contains(GREETER_DEFAULT_WALLPAPER),
        "{shown}"
    );
}

fn greeter_write_passwd(root: &Path, body: &str) {
    write_file(&root.join("etc/passwd"), body);
}

fn greeter_set_desktop_wallpaper(home: &Path, image: &str) {
    write_file(
        &home.join(".config/toren/desktop/config.json"),
        &format!(r#"{{"background":{{"wallpaperPath":"{image}"}}}}"#),
    );
}

fn greeter_remember_for_test(root: &Path, name: &str) {
    write_mode(
        &root.join("var/lib/_greeter/.toren-greeter-last-user"),
        &format!("{name}\n"),
        0o600,
    );
}

#[test]
fn greeter_wallpaper_follow_copies_the_last_users_desktop() {
    let _g = lock();
    let (root, out, err, _guard) = greeter_machine();
    let alice_home = tempdir();
    let bob_home = tempdir();
    let alice_pic = alice_home.join("Pictures/alice.jpg");
    let bob_pic = bob_home.join("Pictures/bob.jpg");
    greeter_image(&alice_pic);
    greeter_image(&bob_pic);
    greeter_set_desktop_wallpaper(&alice_home, alice_pic.to_str().unwrap());
    greeter_set_desktop_wallpaper(&bob_home, bob_pic.to_str().unwrap());
    greeter_write_passwd(
        &root,
        &format!(
            "alice:x:1000:1000::{}:/bin/bash\nbob:x:1001:1001::{}:/bin/zsh\n",
            alice_home.display(),
            bob_home.display()
        ),
    );
    greeter_remember_for_test(&root, "bob");
    assert_eq!(toren_greeter(&s(&["wallpaper", "follow"])), 0, "{}", gout(&err));
    assert!(greeter_image_file(
        root.join(GREETER_WALLPAPER_FILE.trim_start_matches('/'))
            .to_str()
            .unwrap()
    ));
    let mode = fs::read_to_string(root.join(GREETER_WALLPAPER_MODE.trim_start_matches('/'))).unwrap();
    assert_eq!(mode.trim(), "sync");
    let src = fs::read_to_string(root.join(GREETER_WALLPAPER_SOURCE.trim_start_matches('/'))).unwrap();
    assert_eq!(src.trim(), bob_pic.to_str().unwrap());
    let shown = gout(&out);
    assert!(shown.contains("Login wallpaper: sync") && shown.contains(bob_pic.to_str().unwrap()), "{shown}");
}

#[test]
fn greeter_wallpaper_follow_falls_back_to_an_account_with_wallpaper() {
    let _g = lock();
    let (root, _, err, _guard) = greeter_machine();
    let alice_home = tempdir();
    let bob_home = tempdir();
    let bob_pic = bob_home.join("Pictures/bob.jpg");
    greeter_image(&bob_pic);
    greeter_set_desktop_wallpaper(&bob_home, bob_pic.to_str().unwrap());
    greeter_write_passwd(
        &root,
        &format!(
            "alice:x:1000:1000::{}:/bin/bash\nbob:x:1001:1001::{}:/bin/zsh\n",
            alice_home.display(),
            bob_home.display()
        ),
    );
    greeter_remember_for_test(&root, "ghost");
    assert_eq!(toren_greeter(&s(&["wallpaper", "follow"])), 0, "{}", gout(&err));
    let src = fs::read_to_string(root.join(GREETER_WALLPAPER_SOURCE.trim_start_matches('/'))).unwrap();
    assert_eq!(src.trim(), bob_pic.to_str().unwrap());
}

#[test]
fn greeter_wallpaper_follow_refreshes_sync_and_keeps_pinned_choices() {
    let _g = lock();
    let (root, _, err, _guard) = greeter_machine();
    let home = tempdir();
    let first = home.join("Pictures/first.jpg");
    let second = home.join("Pictures/second.jpg");
    greeter_image(&first);
    greeter_image(&second);
    greeter_set_desktop_wallpaper(&home, first.to_str().unwrap());
    greeter_write_passwd(
        &root,
        &format!("alice:x:1000:1000::{}:/bin/zsh\n", home.display()),
    );
    greeter_remember_for_test(&root, "alice");
    assert_eq!(toren_greeter(&s(&["wallpaper", "follow"])), 0, "{}", gout(&err));
    greeter_set_desktop_wallpaper(&home, second.to_str().unwrap());
    assert_eq!(toren_greeter(&s(&["wallpaper", "follow"])), 0, "{}", gout(&err));
    let src = fs::read_to_string(root.join(GREETER_WALLPAPER_SOURCE.trim_start_matches('/'))).unwrap();
    assert_eq!(src.trim(), second.to_str().unwrap());

    let custom = tempdir().join("custom.jpg");
    greeter_image(&custom);
    assert_eq!(toren_greeter(&s(&["wallpaper", "set", custom.to_str().unwrap()])), 0);
    assert_eq!(toren_greeter(&s(&["wallpaper", "follow"])), 0);
    let mode = fs::read_to_string(root.join(GREETER_WALLPAPER_MODE.trim_start_matches('/'))).unwrap();
    let src = fs::read_to_string(root.join(GREETER_WALLPAPER_SOURCE.trim_start_matches('/'))).unwrap();
    assert_eq!(mode.trim(), "custom");
    assert_eq!(src.trim(), custom.to_str().unwrap());

    assert_eq!(toren_greeter(&s(&["wallpaper", "default"])), 0);
    assert_eq!(toren_greeter(&s(&["wallpaper", "follow"])), 0);
    let mode = fs::read_to_string(root.join(GREETER_WALLPAPER_MODE.trim_start_matches('/'))).unwrap();
    let state = fs::read_to_string(root.join(GREETER_WALLPAPER_STATE.trim_start_matches('/'))).unwrap();
    assert_eq!(mode.trim(), "default");
    assert_eq!(state.trim(), GREETER_DEFAULT_WALLPAPER);
}

#[test]
fn greeter_wallpaper_follow_refuses_a_file_the_account_cannot_read() {
    let _g = lock();
    let (root, _, err, _guard) = greeter_machine();
    let home = tempdir();
    let secret = home.join("Pictures/private.jpg");
    greeter_image(&secret);
    fs::set_permissions(&secret, fs::Permissions::from_mode(0o600)).unwrap();
    greeter_set_desktop_wallpaper(&home, secret.to_str().unwrap());
    let mut uid_n = 4242;
    if unsafe { libc::geteuid() } == uid_n {
        uid_n = 4243;
    }
    greeter_write_passwd(
        &root,
        &format!("alice:x:{uid_n}:{uid_n}::{}:/bin/zsh\n", home.display()),
    );
    greeter_remember_for_test(&root, "alice");
    assert_eq!(toren_greeter(&s(&["wallpaper", "follow"])), 0, "{}", gout(&err));
    assert!(!root.join(GREETER_WALLPAPER_STATE.trim_start_matches('/')).exists());
}

#[test]
fn greeter_wallpaper_follow_without_an_account_leaves_the_shipped_fallback() {
    let _g = lock();
    let (root, _, err, _guard) = greeter_machine();
    assert_eq!(toren_greeter(&s(&["wallpaper", "follow"])), 0, "{}", gout(&err));
    assert!(!root.join(GREETER_WALLPAPER_STATE.trim_start_matches('/')).exists());
}

#[test]
fn greeter_wallpaper_sync_resolves_a_relative_thumbnail() {
    let _g = lock();
    let (root, _, err, _guard) = greeter_machine();
    let home = tempdir();
    let thumb = home.join(".cache/frame.jpg");
    greeter_image(&thumb);
    write_file(
        &home.join(".config/toren/desktop/config.json"),
        r#"{"background":{"wallpaperPath":"clip.webm","thumbnailPath":".cache/frame.jpg"}}"#,
    );
    std::env::set_var("TOREN_GREETER_SYNC_HOME", home.to_str().unwrap());
    assert_eq!(toren_greeter(&s(&["wallpaper", "sync"])), 0, "{}", gout(&err));
    assert!(greeter_image_file(
        root.join(GREETER_WALLPAPER_FILE.trim_start_matches('/'))
            .to_str()
            .unwrap()
    ));
}
