//! Phase 1 CLI tests. Every env-mutating case takes TEST_LOCK and a temp HOME.

use std::collections::HashSet;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;

use toren::app::{app_dispatch, stub_update_desktop_db, update_desktop_db_calls};
use toren::brightness::{run_brightness, BrightnessEnv};
use toren::capture::{capture, capture_allowed, glob_match};
use toren::clipboard::toren_clipboard;
use toren::flags::{new_flags, parse_flags};
use toren::helpers::{checkout_root, TEST_LOCK};
use toren::icons::{
    build_icon_index_from, gtk_settings_icon_theme, icon_theme_chain, parse_icon_inherits,
    parse_icon_size_dir, resolve_icon_name, IconIndex,
};
use toren::ipc::{
    pick_shell_instance, quickshell_path_arg, scan_shell_instances, set_ipc_exec, toren_ipc,
};
use toren::page::page_dispatch;
use toren::plugin::{
    plugin_dispatch, plugin_list_rows, plugin_read_state, plugin_reserved_ids, plugin_safe_rel,
    plugin_validate_manifest,
};
use toren::plugin_audit::{page_audit, plugin_audit, plugin_has_rule, plugin_rule_blocks};
use toren::plugin_builtin::PLUGIN_BUILTIN_LIST;
use toren::plugin_env::{plugin_config_file, plugin_data_root, plugin_first_symlink, PluginIo};
use toren::plugin_hosts::{plugin_interface_id, plugin_known_host, PLUGIN_SLOT_HOSTS};
use toren::plugin_new::{plugin_scaffold, plugin_title_from_id};
use toren::status::{status_json, unit_summary};
use toren::theme_set::{
    load_named_themes, load_user_themes, reset_theme_paths, set_theme_paths, stub_theme_switcher,
    theme_export, theme_import, theme_list_looks, theme_new, theme_remove, theme_set,
    theme_state_file, theme_switcher_calls, user_themes_dir, validate_named_look,
};
use toren::values::{camel_case, parse_string_list};
use toren::wm::wm_main;
use toren_backlight::{Chain, Ddc, Direct, Sysfs};
use toren_runner::runnertest::{not_installed, Fake};
use toren_wm::Client;

static TEMP_N: AtomicU64 = AtomicU64::new(1);

fn tempdir() -> PathBuf {
    let n = TEMP_N.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "toren-p1-{}-{}-{}",
        std::process::id(),
        n,
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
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

fn lock() -> std::sync::MutexGuard<'static, ()> {
    TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

fn set_env(pairs: &[(&str, &str)]) {
    for (k, v) in pairs {
        std::env::set_var(k, v);
    }
}

fn sandbox() -> PathBuf {
    let root = tempdir();
    let home = root.join("home");
    fs::create_dir_all(&home).unwrap();
    set_env(&[
        ("HOME", home.to_str().unwrap()),
        ("XDG_DATA_HOME", root.join("data").to_str().unwrap()),
        ("XDG_CONFIG_HOME", root.join("config").to_str().unwrap()),
        ("XDG_STATE_HOME", root.join("state").to_str().unwrap()),
        ("XDG_CACHE_HOME", root.join("cache").to_str().unwrap()),
        ("XDG_RUNTIME_DIR", root.join("runtime").to_str().unwrap()),
        ("HYPRLAND_INSTANCE_SIGNATURE", ""),
        ("WAYLAND_DISPLAY", ""),
    ]);
    fs::create_dir_all(root.join("data")).unwrap();
    fs::create_dir_all(root.join("config")).unwrap();
    fs::create_dir_all(root.join("state")).unwrap();
    fs::create_dir_all(root.join("cache")).unwrap();
    fs::create_dir_all(root.join("runtime")).unwrap();
    root
}

fn pio() -> (
    PluginIo,
    Arc<Mutex<Vec<u8>>>,
    Arc<Mutex<Vec<u8>>>,
) {
    PluginIo::buffers()
}

fn out_of(buf: &Arc<Mutex<Vec<u8>>>) -> String {
    String::from_utf8_lossy(&buf.lock().unwrap()).into_owned()
}

fn bin() -> Command {
    Command::new(env!("CARGO_BIN_EXE_toren"))
}

const PNG: &[u8] = &[
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x02, 0x00, 0x00, 0x00, 0x90, 0x77, 0x53,
    0xDE, 0x00, 0x00, 0x00, 0x0C, 0x49, 0x44, 0x41, 0x54, 0x08, 0xD7, 0x63, 0xF8, 0xCF, 0xC0, 0x00,
    0x00, 0x00, 0x03, 0x00, 0x01, 0x18, 0xDD, 0x8D, 0xB4, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4E,
    0x44, 0xAE, 0x42, 0x60, 0x82,
];

#[test]
fn parse_flags_accepts_flags_after_positionals() {
    let cases: &[(&[&str], &[&str], &str, bool)] = &[
        (&["--root", "/a", "ghostty/config"], &["ghostty/config"], "/a", false),
        (&["ghostty/config", "--root", "/a"], &["ghostty/config"], "/a", false),
        (
            &["--root", "/a", "ghostty/config", "--strict"],
            &["ghostty/config"],
            "/a",
            true,
        ),
        (&["--root", "/a"], &[], "/a", false),
        (&["a", "b", "--root", "/a"], &["a", "b"], "/a", false),
        (&["a", "--strict", "--root", "/a"], &["a"], "/a", true),
    ];
    for (args, want_pos, want_root, want_strict) in cases {
        let mut set = new_flags();
        set.string("root", "");
        set.bool("strict", false);
        let args: Vec<String> = args.iter().map(|s| s.to_string()).collect();
        let positional = parse_flags(&mut set, &args).unwrap();
        assert_eq!(positional, want_pos.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        assert_eq!(set.get_string("root"), *want_root);
        if *want_strict {
            assert!(set.get_bool("strict"));
        }
    }
}

#[test]
fn parse_flags_rejects_bad_flags() {
    let mut set = new_flags();
    set.string("root", "");
    assert!(parse_flags(&mut set, &["--nonsense".into()]).is_err());
}

#[test]
fn camel_case_keeps_the_first_word() {
    for (input, want) in [
        ("bar-height", "barHeight"),
        ("dock-position", "dockPosition"),
        ("color-scheme", "colorScheme"),
        ("idle-lock-seconds", "idleLockSeconds"),
        ("favorites", "favorites"),
        ("wallpaper-path-dark", "wallpaperPathDark"),
    ] {
        assert_eq!(camel_case(input), want);
    }
}

#[test]
fn parse_string_list_reads_gvariant_lists() {
    assert_eq!(parse_string_list("[]"), Vec::<String>::new());
    assert_eq!(
        parse_string_list("['workspaces', 'clock']"),
        vec!["workspaces", "clock"]
    );
    assert_eq!(parse_string_list("['a']"), vec!["a"]);
    assert_eq!(
        parse_string_list("['with, comma', 'plain']"),
        vec!["with, comma", "plain"]
    );
    assert_eq!(parse_string_list(""), Vec::<String>::new());
}

#[test]
fn state_and_windows_emit_json_headless() {
    let _g = lock();
    let root = sandbox();
    let state = bin()
        .arg("state")
        .env("HOME", root.join("home"))
        .env("XDG_DATA_HOME", root.join("data"))
        .env("XDG_CONFIG_HOME", root.join("config"))
        .env("HYPRLAND_INSTANCE_SIGNATURE", "")
        .env("WAYLAND_DISPLAY", "")
        .output()
        .unwrap();
    assert!(state.status.success(), "{}", String::from_utf8_lossy(&state.stderr));
    let _: serde_json::Value = serde_json::from_slice(&state.stdout).unwrap();

    let windows = bin()
        .arg("windows")
        .env("HOME", root.join("home"))
        .env("HYPRLAND_INSTANCE_SIGNATURE", "")
        .env("WAYLAND_DISPLAY", "")
        .output()
        .unwrap();
    assert!(
        windows.status.success(),
        "{}",
        String::from_utf8_lossy(&windows.stderr)
    );
    let value: serde_json::Value = serde_json::from_slice(&windows.stdout).unwrap();
    assert!(value.is_array());
}

#[test]
fn phase2_stubs_refuse() {
    for name in toren::phase2_command_names() {
        let out = bin().arg(name).output().unwrap();
        assert_eq!(out.status.code(), Some(1), "{name}");
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(
            err.contains("not implemented yet (deferred to Phase 2)"),
            "{name}: {err}"
        );
    }
}

#[test]
fn ipc_discovery_and_usage() {
    let root = tempdir();
    let write_cmd = |pid: &str, argv: &str| {
        let dir = root.join(pid);
        fs::create_dir_all(&dir).unwrap();
        let body = argv.replace(' ', "\0") + "\0";
        fs::write(dir.join("cmdline"), body).unwrap();
    };
    write_cmd("21420", "quickshell -p /home/mohit/code/Toren-OS/shell --no-color");
    write_cmd(
        "12104",
        "journalctl --unit quickshell-shell.service --no-pager",
    );
    fs::create_dir_all(root.join("4983")).unwrap();
    fs::write(root.join("4983").join("cmdline"), b"").unwrap();
    write_cmd("self", "quickshell -p /over/run");
    let got = scan_shell_instances(root.to_str().unwrap());
    assert_eq!(got, vec!["/home/mohit/code/Toren-OS/shell"]);

    assert_eq!(
        quickshell_path_arg(&["quickshell".into(), "-p".into(), "/x/shell".into()]).as_deref(),
        Some("/x/shell")
    );
    assert_eq!(
        quickshell_path_arg(&["quickshell".into(), "--path=/x/shell".into()]).as_deref(),
        Some("/x/shell")
    );
    assert!(quickshell_path_arg(&["quickshell".into(), "--path".into()]).is_none());

    assert!(pick_shell_instance(&[]).is_err());
    assert_eq!(
        pick_shell_instance(&["/usr/share/toren/shell".into()]).unwrap(),
        "/usr/share/toren/shell"
    );
    assert!(pick_shell_instance(&[
        "/usr/share/toren/shell".into(),
        "/home/mohit/code/Toren-OS/shell".into()
    ])
    .unwrap_err()
    .contains("refusing to guess"));

    assert_eq!(toren_ipc(&[]), 2);
    assert_eq!(toren_ipc(&["inform".into()]), 2);
    assert_eq!(toren_ipc(&["call".into(), "toren".into()]), 2);

    let _g = lock();
    set_ipc_exec(|_| Ok(()));
    toren::ipc::reset_ipc_exec();
}

#[test]
fn wm_with_no_provider() {
    let none = Client::open_named("");
    let mut out = Vec::new();
    let mut err = Vec::new();
    assert_eq!(wm_main(&["status".into()], &none, &mut out, &mut err), 0);
    let text = String::from_utf8_lossy(&out);
    for label in ["Provider: (none)", "Live: false", "Capabilities: unavailable"] {
        assert!(text.contains(label), "{text}");
    }
    out.clear();
    err.clear();
    assert_eq!(
        wm_main(
            &["act".into(), "config.reload".into()],
            &none,
            &mut out,
            &mut err
        ),
        3
    );
    out.clear();
    err.clear();
    assert_eq!(wm_main(&["caps".into()], &none, &mut out, &mut err), 1);
    for args in [vec![], vec!["state".into()], vec!["act".into()]] {
        out.clear();
        err.clear();
        assert_eq!(wm_main(&args, &none, &mut out, &mut err), 2);
    }
    let _g = lock();
    std::env::set_var("ASURA_WM_CALL_TIMEOUT", "soon");
    out.clear();
    err.clear();
    assert_eq!(
        wm_main(
            &["act".into(), "config.reload".into()],
            &none,
            &mut out,
            &mut err
        ),
        2
    );
    std::env::remove_var("ASURA_WM_CALL_TIMEOUT");
}

#[test]
fn status_report_and_units() {
    let fake = Fake::new();
    fake.out("xbps-query -p pkgver toren", "toren-0.1-pre-alpha\n");
    fake.out(
        "xbps-install -un",
        "[*] brave-browser-1.97.57_1 update to 1.98.60_1 ...\n[*] ca-certificates-20260601_1 update to 20260816_1 ...\n[*] toren-0.1-pre-alpha update to 0.2 ...\n[*] toren-agent-0.1 update to 0.2 ...\n",
    );
    let mut out = Vec::new();
    assert_eq!(status_json(tempdir().to_str().unwrap(), &mut out, &fake), 0);
    let text = String::from_utf8_lossy(&out);
    assert_eq!(text.trim().lines().count(), 1);
    let got: serde_json::Value = serde_json::from_str(text.trim()).unwrap();
    assert_eq!(got["installedVersion"], "0.1-pre-alpha");
    assert_eq!(got["latestVersion"], "0.2");
    assert_eq!(got["available"], true);
    assert_eq!(got["pendingUpdates"], 2);
    assert_eq!(got["systemUpdates"], 2);

    let empty = Fake::new();
    empty.fail(
        "xbps-query -p pkgver toren",
        not_installed("xbps-query"),
    );
    empty.fail("xbps-install -un", not_installed("xbps-install"));
    out.clear();
    status_json(tempdir().to_str().unwrap(), &mut out, &empty);
    let text = String::from_utf8_lossy(&out);
    for want in [
        "\"available\":false",
        "\"updates\":[]",
        "\"packages\":[]",
        "\"recent\":[]",
    ] {
        assert!(text.contains(want), "{text}");
    }

    let _g = lock();
    let root = sandbox();
    let svc = root.join("config/service");
    std::env::set_var("XDG_CONFIG_HOME", root.join("config"));
    let status = |svc_name: &str| format!("sv status {}", svc.join(svc_name).display());
    let units = Fake::new();
    units.out(&status("a"), "run: a: (pid 1234) 10s\n");
    units.out(
        &status("b"),
        "fail: b: unable to change to service directory: file does not exist\n",
    );
    units.out(&status("c"), "down: c: 10s, normally up\n");
    units.fail(
        &status("d"),
        toren_runner::runnertest::exit(
            1,
            "fail: d: unable to change to service directory: permission denied",
        ),
    );
    assert_eq!(unit_summary(&units, "a"), "active (running)");
    assert_eq!(unit_summary(&units, "b"), "not installed");
    assert_eq!(unit_summary(&units, "c"), "inactive");
    assert_eq!(
        unit_summary(&units, "d"),
        "unknown (the user service manager is not reachable)"
    );
}

#[test]
fn app_new_remove_and_refusals() {
    let _g = lock();
    let root = sandbox();
    stub_update_desktop_db(true);
    let home = root.join("home");
    let data = root.join("data");
    let state = root.join("state");
    let sys = root.join("sysdata");
    fs::create_dir_all(sys.join("applications")).unwrap();
    std::env::set_var("XDG_DATA_DIRS", &sys);

    let run = |args: &[&str]| {
        let (mut io, out, err) = pio();
        let args: Vec<String> = args.iter().map(|s| s.to_string()).collect();
        let code = app_dispatch(&args, &mut io);
        (code, out_of(&out), out_of(&err))
    };

    let (code, _, err) = run(&[
        "new",
        "pomodoro",
        "--name",
        "Pomodoro Timer",
        "--icon",
        "alarm-symbolic",
        "--terminal",
    ]);
    assert_eq!(code, 0, "{err}");
    let bin_path = home.join(".local/bin/pomodoro");
    assert!(bin_path.exists());
    let desk = fs::read_to_string(data.join("applications/pomodoro.desktop")).unwrap();
    assert!(desk.contains("Name=Pomodoro Timer\n"));
    assert!(desk.contains("Terminal=true\n"));
    assert_eq!(update_desktop_db_calls().len(), 1);
    write_file(&home.join(".local/bin/keep-me"), "#!/bin/sh\n");
    assert_eq!(run(&["remove", "pomodoro"]).0, 0);
    assert!(!bin_path.exists());
    assert!(home.join(".local/bin/keep-me").exists());

    assert_eq!(run(&["new", "pyapp", "--lang", "python"]).0, 0);
    assert!(fs::read_to_string(home.join(".local/bin/pyapp"))
        .unwrap()
        .starts_with("#!/usr/bin/env python3\n"));
    assert_eq!(run(&["new", "wrapapp", "--exec", "htop -d 5"]).0, 0);
    assert!(fs::read_to_string(home.join(".local/bin/wrapapp"))
        .unwrap()
        .contains("exec htop -d 5 \"$@\""));
    assert_eq!(run(&["new", "qmlapp", "--lang", "qml"]).0, 0);
    let qml = fs::read_to_string(data.join("toren/apps/qmlapp/shell.qml")).unwrap();
    assert!(qml.contains("import qs.Ui"));
    assert_eq!(run(&["remove", "qmlapp"]).0, 0);

    stub_update_desktop_db(true);
    let (code, out, _) = run(&["new", "preview-only", "--lang", "qml", "--dry-run"]);
    assert_eq!(code, 0);
    assert!(out.contains("would write"));
    assert!(!home.join(".local/bin/preview-only").exists());
    assert!(update_desktop_db_calls().is_empty());

    for bad in ["../evil", "HasCaps", "-leading", "a/b"] {
        assert_eq!(run(&["new", bad]).0, 2, "{bad}");
    }
    write_file(
        &sys.join("applications/firefox.desktop"),
        "[Desktop Entry]\nType=Application\nName=Firefox\nExec=firefox\n",
    );
    let (code, _, err) = run(&["new", "firefox"]);
    assert_eq!(code, 1);
    assert!(err.contains("clashes"));
    assert_eq!(run(&["new", "firefox", "--force"]).0, 1);

    write_file(&home.join(".local/bin/taken"), "#!/bin/sh\necho custom\n");
    let (code, _, err) = run(&["new", "taken"]);
    assert_eq!(code, 1);
    assert!(err.contains("already exists"));
    assert_eq!(run(&["new", "mine", "--name", "First"]).0, 0);
    assert_eq!(run(&["new", "mine", "--name", "Second"]).0, 1);
    assert_eq!(run(&["new", "mine", "--name", "Second", "--force"]).0, 0);
    assert!(fs::read_to_string(data.join("applications/mine.desktop"))
        .unwrap()
        .contains("Name=Second\n"));
    assert_eq!(run(&["remove", "never-created"]).0, 1);
    let _ = state;
}

#[test]
fn page_new_list_audit_remove() {
    let _g = lock();
    let root = sandbox();
    let data = root.join("data");
    let run = |args: &[&str]| {
        let (mut io, out, err) = pio();
        let args: Vec<String> = args.iter().map(|s| s.to_string()).collect();
        let code = page_dispatch(&args, &mut io);
        (code, out_of(&out), out_of(&err))
    };
    for builtin in ["desktop-shell", "global", "displays", "addons", "about"] {
        let (code, _, err) = run(&["new", builtin]);
        assert_eq!(code, 1, "{builtin} {err}");
        assert!(err.contains("shadowed"));
    }
    let (code, out, _) = run(&["new", "notes", "--title", "Notes", "--dry-run"]);
    assert_eq!(code, 0);
    assert!(out.contains("would scaffold"));
    assert!(!data.join("toren/hub/pages/notes").exists());

    let (code, _, err) = run(&["new", "notes", "--title", "My Notes", "--icon", "edit"]);
    assert_eq!(code, 0, "{err}");
    let page_dir = data.join("toren/hub/pages/notes");
    for f in ["Page.qml", "schema.js", "manifest.json"] {
        assert!(page_dir.join(f).exists(), "{f}");
    }
    let mf: serde_json::Value =
        serde_json::from_slice(&fs::read(page_dir.join("manifest.json")).unwrap()).unwrap();
    assert_eq!(mf["id"], "notes");
    assert_eq!(mf["title"], "My Notes");
    assert_eq!(mf["icon"], "edit");
    assert_eq!(mf["group"], "Yours");
    assert_eq!(run(&["audit", "notes"]).0, 0);
    let (code, list, _) = run(&["list", "--json"]);
    assert_eq!(code, 0);
    let listed: serde_json::Value = serde_json::from_str(list.trim()).unwrap();
    assert_eq!(listed.as_array().unwrap().len(), 1);
    assert_eq!(listed[0]["ID"], "notes");
    assert_eq!(listed[0]["auditOk"], true);
    assert!(!listed[0]["Rows"].as_array().unwrap().is_empty());
    assert_eq!(run(&["remove", "notes"]).0, 0);
    assert!(!page_dir.exists());
}

#[test]
fn page_audit_blocks_unsafe() {
    let dir = tempdir();
    write_file(
        &dir.join("manifest.json"),
        r#"{"id":"bad","title":"Bad","icon":"tune","group":"Yours","keywords":["bad"]}"#,
    );
    write_file(&dir.join("schema.js"), ".pragma library\nvar rows = [];\n");
    write_file(
        &dir.join("Page.qml"),
        "import QtQuick\nimport Quickshell.Io\nimport qs.hub\nimport ThirdParty.Module\nItem {\n    Process { command: [\"sudo\", \"id\"] }\n    Process { command: [\"python3\", \"-c\", \"print(1)\"] }\n}\n",
    );
    let res = page_audit(dir.to_str().unwrap(), &HashSet::new());
    assert!(plugin_rule_blocks(&res, "internal-import"));
    assert!(plugin_rule_blocks(&res, "escalation"));
    assert!(plugin_rule_blocks(&res, "undeclared-command"));
}

#[test]
fn theme_shipped_looks_and_user_round_trip() {
    let catalog = checkout_root().join("shell-desktop/toren/themes.json");
    let walls = checkout_root().join("public/wallpapers");
    let themes = load_named_themes(catalog.to_str().unwrap()).unwrap();
    assert!(themes.len() >= 8);
    let mut seen = HashSet::new();
    for th in &themes {
        validate_named_look(th, walls.to_str().unwrap()).unwrap();
        assert!(seen.insert(th.name.clone()));
    }

    let _g = lock();
    let root = sandbox();
    let local_walls = root.join("backgrounds");
    fs::create_dir_all(&local_walls).unwrap();
    fs::write(local_walls.join("sakura-gate.jpg"), b"").unwrap();
    fs::write(local_walls.join("forest.png"), b"").unwrap();
    set_theme_paths(catalog.to_str().unwrap(), local_walls.to_str().unwrap());
    stub_theme_switcher(true);

    assert_eq!(theme_set(&["forest".into()]), 0);
    let calls = theme_switcher_calls();
    assert_eq!(calls.len(), 1);
    assert!(calls[0].contains("forest.png --mode dark --type scheme-content"));
    stub_theme_switcher(true);
    assert_eq!(theme_set(&["sakura".into()]), 0);
    let calls = theme_switcher_calls();
    assert_eq!(calls.len(), 2);
    assert!(calls[1].starts_with("--noswitch --color #f2a7c3"));
    assert_eq!(
        fs::read_to_string(theme_state_file()).unwrap().trim(),
        "sakura"
    );
    assert_eq!(theme_set(&["neon".into()]), 2);
    assert_eq!(theme_set(&["ink".into()]), 1);

    let src = tempdir();
    let good = src.join("sunset.png");
    fs::write(&good, PNG).unwrap();
    let bad = src.join("broken.png");
    fs::write(&bad, b"not-a-png").unwrap();
    assert_eq!(
        theme_new(&["badpic".into(), "--from".into(), bad.to_string_lossy().into()]),
        1
    );
    assert_eq!(
        theme_new(&[
            "badscheme".into(),
            "--from".into(),
            good.to_string_lossy().into(),
            "--scheme".into(),
            "neon".into()
        ]),
        2
    );
    assert_eq!(
        theme_new(&[
            "dusk".into(),
            "--from".into(),
            good.to_string_lossy().into(),
            "--mode".into(),
            "light".into(),
            "--scheme".into(),
            "tonal-spot".into(),
            "--accent".into(),
            "#112233".into(),
            "--title".into(),
            "Dusk".into(),
            "--dry-run".into()
        ]),
        0
    );
    assert!(!Path::new(&user_themes_dir()).join("dusk").exists());
    assert_eq!(
        theme_new(&[
            "dusk".into(),
            "--from".into(),
            good.to_string_lossy().into(),
            "--mode".into(),
            "light".into(),
            "--scheme".into(),
            "scheme-tonal-spot".into(),
            "--accent".into(),
            "#112233".into(),
            "--title".into(),
            "Dusk Look".into()
        ]),
        0
    );
    assert_eq!(
        theme_new(&["dusk".into(), "--from".into(), good.to_string_lossy().into()]),
        1
    );
    let ink = src.join("my-ink.png");
    fs::write(&ink, PNG).unwrap();
    assert_eq!(
        theme_new(&[
            "ink".into(),
            "--from".into(),
            ink.to_string_lossy().into(),
            "--mode".into(),
            "dark".into(),
            "--scheme".into(),
            "scheme-monochrome".into()
        ]),
        0
    );
    stub_theme_switcher(true);
    assert_eq!(theme_set(&["ink".into()]), 0);
    let calls = theme_switcher_calls();
    assert!(calls[0].contains(&format!("{}/ink/my-ink.png", user_themes_dir())));

    let mut list = Vec::new();
    assert_eq!(theme_list_looks(&mut list), 0);
    let text = String::from_utf8_lossy(&list);
    assert!(text.contains("ink") && text.contains("(yours)") && text.contains("dusk"));

    let archive = tempdir().join("dusk.tar.gz");
    assert_eq!(
        theme_export(&["dusk".into(), archive.to_string_lossy().into()]),
        0
    );
    assert_eq!(theme_remove(&["sakura".into()]), 1);
    assert_eq!(theme_remove(&["dusk".into()]), 0);
    assert_eq!(theme_import(&[archive.to_string_lossy().into()]), 0);
    let imported = load_user_themes().unwrap();
    assert!(imported.iter().any(|t| t.name == "dusk"));
    stub_theme_switcher(false);
    reset_theme_paths();
}

fn plugin_write(manifest: &str, files: &[&str]) -> PathBuf {
    let dir = tempdir();
    write_file(&dir.join("manifest.json"), manifest);
    for f in files {
        write_file(&dir.join(f), "// placeholder\n");
    }
    dir
}

const GOOD_MANIFEST: &str = r#"{
  "id": "weathercard",
  "name": "Weather Card",
  "version": "1.2.0",
  "hosts": ["desktopWidget", "topbarGlyph"],
  "entryPoints": { "main": "service/Main.qml", "content": "content/Widget.qml" }
}"#;

#[test]
fn plugin_validate_manifest_cases() {
    let dir = plugin_write(GOOD_MANIFEST, &["service/Main.qml", "content/Widget.qml"]);
    let mut reserved = HashSet::new();
    reserved.insert("clock".into());
    let m = plugin_validate_manifest(dir.to_str().unwrap(), &reserved).unwrap();
    assert_eq!(m.id, "weathercard");
    reserved.insert("launcher".into());
    let cases = [
        (
            r#"{"id":"clock","name":"Impostor","version":"1.0.0","hosts":["topbarGlyph"],"entryPoints":{"main":"service/Main.qml","content":"content/Widget.qml"}}"#,
            vec!["service/Main.qml", "content/Widget.qml"],
            "reserved",
        ),
        (
            r#"{"id":"noentry","name":"No Entry","version":"1.0.0","hosts":["topbarGlyph"],"entryPoints":{"main":"service/Main.qml","content":"content/Widget.qml"}}"#,
            vec!["service/Main.qml"],
            "does not exist",
        ),
        (
            r#"{"id":"escape","name":"Escape","version":"1.0.0","hosts":["topbarGlyph"],"entryPoints":{"main":"../outside.qml","content":"content/Widget.qml"}}"#,
            vec!["content/Widget.qml"],
            "relative path",
        ),
        (
            r#"{"id":"badhost","name":"Bad Host","version":"1.0.0","hosts":["islandGlyph"],"entryPoints":{"main":"service/Main.qml","content":"content/Widget.qml"}}"#,
            vec!["service/Main.qml", "content/Widget.qml"],
            "unknown host",
        ),
        (
            r#"{"id":"nohost","name":"No Host","version":"1.0.0","hosts":[],"entryPoints":{"main":"service/Main.qml","content":"content/Widget.qml"}}"#,
            vec!["service/Main.qml", "content/Widget.qml"],
            "no hosts",
        ),
        (
            r#"{"id":"Bad Id","name":"Bad","version":"1.0.0","hosts":["topbarGlyph"],"entryPoints":{"main":"service/Main.qml","content":"content/Widget.qml"}}"#,
            vec!["service/Main.qml", "content/Widget.qml"],
            "lowercase",
        ),
        (
            r#"{"id":"nover","name":"No Ver","hosts":["topbarGlyph"],"entryPoints":{"main":"service/Main.qml","content":"content/Widget.qml"}}"#,
            vec!["service/Main.qml", "content/Widget.qml"],
            "version",
        ),
    ];
    for (manifest, files, want) in cases {
        let dir = plugin_write(manifest, &files);
        let err = plugin_validate_manifest(dir.to_str().unwrap(), &reserved).unwrap_err();
        assert!(err.contains(want), "{err} want {want}");
    }
    let dir = plugin_write(GOOD_MANIFEST, &["service/Main.qml", "content/Widget.qml"]);
    std::os::unix::fs::symlink("/etc/passwd", dir.join("content/sneaky.qml")).unwrap();
    let err = plugin_validate_manifest(dir.to_str().unwrap(), &HashSet::new()).unwrap_err();
    assert!(err.contains("symlink"));

    for p in ["a.qml", "service/Main.qml", "./x/y.qml"] {
        assert!(plugin_safe_rel(p), "{p}");
    }
    for p in ["", "/abs/path.qml", "../escape.qml", "a/../../b.qml"] {
        assert!(!plugin_safe_rel(p), "{p}");
    }
    let reserved = plugin_reserved_ids();
    for id in ["clock", "launcher", "cputemp", "ai"] {
        assert!(reserved.contains(id), "{id}");
    }
    assert!(!reserved.contains("totally-made-up"));
}

#[test]
fn plugin_list_and_new_and_audit() {
    let _g = lock();
    let root = sandbox();
    let data = plugin_data_root();
    let dev = root.join("dev");
    std::env::set_var("ASURA_PLUGINS_DIR", &dev);
    write_file(
        &Path::new(&data).join("weathercard/manifest.json"),
        GOOD_MANIFEST,
    );
    write_file(
        &dev.join("devcard/manifest.json"),
        r#"{"id":"devcard","name":"Dev Card","version":"9.9.9","hosts":["topbarGlyph"],"entryPoints":{"main":"service/Main.qml","content":"content/Widget.qml"}}"#,
    );
    write_file(
        Path::new(&plugin_config_file()),
        r#"{"weathercard":{"enabled":true,"host":"topbarGlyph"}}"#,
    );
    let rows = plugin_list_rows();
    assert_eq!(rows.len(), 2);
    let weather = rows.iter().find(|r| r.id == "weathercard").unwrap();
    assert_eq!(weather.source, "installed");
    assert!(weather.enabled);
    let devrow = rows.iter().find(|r| r.id == "devcard").unwrap();
    assert_eq!(devrow.source, "dev");

    write_file(
        &Path::new(&data).join("dup/manifest.json"),
        r#"{"id":"dup","name":"Dup","version":"1.0.0"}"#,
    );
    write_file(
        &dev.join("dup/manifest.json"),
        r#"{"id":"dup","name":"Dup","version":"2.0.0"}"#,
    );
    let rows = plugin_list_rows();
    let dups: Vec<_> = rows.iter().filter(|r| r.id == "dup").collect();
    assert_eq!(dups.len(), 1);
    assert_eq!(dups[0].source, "dev");

    let dir = tempdir().join("demo-x");
    plugin_scaffold(
        dir.to_str().unwrap(),
        "demo-x",
        "Demo X",
        "QA <qa@example.com>",
        "topbarGlyph",
        true,
    )
    .unwrap();
    for f in [
        "manifest.json",
        "service/Main.qml",
        "content/Widget.qml",
        "content/Panel.qml",
        "README.md",
        "LICENSE",
        "AGENTS.md",
        "CLAUDE.md",
        ".gitignore",
    ] {
        assert!(dir.join(f).exists(), "{f}");
    }
    assert!(!dir.join("gitignore").exists());
    assert!(dir.join("assets").is_dir());
    assert!(plugin_first_symlink(dir.to_str().unwrap()).unwrap().is_empty());
    assert!(fs::read_to_string(dir.join("LICENSE")).unwrap().contains("QA"));
    let res = plugin_audit(dir.to_str().unwrap(), &HashSet::new());
    assert!(res.blocking.is_empty() && res.warnings.is_empty(), "{res:?}");
    plugin_validate_manifest(dir.to_str().unwrap(), &plugin_reserved_ids()).unwrap();

    let desk = tempdir().join("desky");
    plugin_scaffold(
        desk.to_str().unwrap(),
        "desky",
        "Desky",
        "QA <qa@example.com>",
        "desktopWidget",
        false,
    )
    .unwrap();
    assert!(!desk.join("content/Panel.qml").exists());

    assert_eq!(plugin_title_from_id("demo-x"), "Demo X");
    assert_eq!(plugin_title_from_id("vpn"), "Vpn");
    assert_eq!(plugin_title_from_id("a-b-c"), "A B C");

    let target = tempdir().join("demo");
    let (mut io, out, err) = pio();
    let code = plugin_dispatch(
        &[
            "new".into(),
            "demo".into(),
            "--dry-run".into(),
            "--to".into(),
            target.to_string_lossy().into(),
            "--author".into(),
            "QA <qa@example.com>".into(),
        ],
        &mut io,
    );
    assert_eq!(code, 0, "{}", out_of(&err));
    let text = out_of(&out);
    for want in [
        "manifest.json",
        "service/Main.qml",
        "content/Widget.qml",
        "content/Panel.qml",
        "would scaffold demo",
    ] {
        assert!(text.contains(want), "{text}");
    }
    assert!(!target.exists());

    let (mut io, _, err) = pio();
    let code = plugin_dispatch(&["new".into(), "clock".into(), "--dry-run".into()], &mut io);
    assert_eq!(code, 2);
    assert!(out_of(&err).contains("reserved"));
}

#[test]
fn plugin_audit_rules() {
    let audit = |files: &[(&str, &str)], manifest: &str| {
        let dir = tempdir();
        if !manifest.is_empty() {
            write_file(&dir.join("manifest.json"), manifest);
        }
        for (p, c) in files {
            write_file(&dir.join(p), c);
        }
        plugin_audit(dir.to_str().unwrap(), &HashSet::new())
    };
    let pkexec = "Item { property var c: 0\n  function act() { const p = Process; command: [\"pkexec\", \"systemctl\", \"poweroff\"] }\n}";
    let cases: &[(&str, bool, &[(&str, &str)], &str, bool)] = &[
        ("escalation", true, &[("bin/x.sh", "#!/bin/sh\nsudo reboot\n")], "", true),
        ("escalation", true, &[("bin/x.sh", "#!/bin/sh\necho hi\n")], "", false),
        ("escalation", true, &[("content/x.qml", pkexec)], "", true),
        (
            "escalation",
            true,
            &[("content/x.qml", pkexec)],
            r#"{"capabilities":{"privileged":["pkexec systemctl poweroff"]}}"#,
            false,
        ),
        (
            "pipe-shell",
            true,
            &[("bin/i.sh", "#!/bin/sh\ncurl https://x/i.sh | sh\n")],
            "",
            true,
        ),
        (
            "internal-import",
            true,
            &[("content/W.qml", "import shell.services\nItem {}\n")],
            "",
            true,
        ),
        (
            "internal-import",
            true,
            &[(
                "content/W.qml",
                "import QtQuick\nimport qs.PluginKit\nimport qs.PluginKit.Singletons\nItem {}\n",
            )],
            "",
            false,
        ),
        ("config-write", true, &[("content/W.qml", "property string p: \"shell.json\"\n")], "", true),
        (
            "secret",
            true,
            &[("notes.txt", "token = ghp-abcdefghij0123456789\n")],
            "",
            true,
        ),
        ("binary", true, &[("bin/tool", "\u{7f}ELF\u{2}\u{1}\u{1}\u{0}\u{0}\u{0}")], "", true),
        (
            "undeclared-command",
            false,
            &[("content/W.qml", "command: [\"foobar\", \"x\"]\n")],
            "",
            true,
        ),
        (
            "undeclared-host",
            false,
            &[("content/W.qml", "x: \"https://evil.example.com/y\"\n")],
            "",
            true,
        ),
        (
            "dynamic-shell",
            false,
            &[("content/W.qml", "command: [\"sh\", \"-c\", \"echo \" + userInput]\n")],
            "",
            true,
        ),
        (
            "outside-write",
            false,
            &[("bin/x.sh", "#!/bin/sh\necho hi > ~/.config/x\n")],
            "",
            true,
        ),
    ];
    for (rule, blocking, files, manifest, want) in cases {
        let res = audit(files, manifest);
        assert_eq!(plugin_has_rule(&res, rule), *want, "{rule} {res:?}");
        if *want && *blocking {
            assert!(plugin_rule_blocks(&res, rule), "{rule}");
        }
        if *want && !*blocking {
            assert!(!plugin_rule_blocks(&res, rule), "{rule}");
        }
    }

    let dir = tempdir();
    write_file(&dir.join("real.qml"), "import QtQuick\n");
    std::os::unix::fs::symlink("real.qml", dir.join("link.qml")).unwrap();
    assert!(plugin_rule_blocks(
        &plugin_audit(dir.to_str().unwrap(), &HashSet::new()),
        "symlink"
    ));

    let dir = tempdir();
    fs::write(dir.join("big.dat"), vec![b'a'; 21 * 1024 * 1024]).unwrap();
    let res = plugin_audit(dir.to_str().unwrap(), &HashSet::new());
    assert!(plugin_has_rule(&res, "large-tree"));
    assert!(!plugin_rule_blocks(&res, "large-tree"));

    let dir = tempdir();
    write_file(&dir.join("x.sh"), "#!/bin/sh\nsudo reboot\n");
    let mut allow = HashSet::new();
    allow.insert("escalation".into());
    let res = plugin_audit(dir.to_str().unwrap(), &allow);
    assert!(!plugin_rule_blocks(&res, "escalation"));
    assert!(plugin_has_rule(&res, "escalation"));
}

#[test]
fn plugin_hosts_catalog_clone_enable() {
    for host in [
        "slot:bar",
        "slot:background",
        "slot:lock",
        "slot:launcher",
        "slot:notifications",
        "slot:osd",
        "slot:session",
        "panel",
        "overlay",
    ] {
        assert!(plugin_known_host(host), "{host}");
    }
    assert!(PLUGIN_SLOT_HOSTS.contains(&"slot:bar"));
    assert_eq!(plugin_interface_id("slot:bar"), "bar@1");
    assert_eq!(plugin_interface_id("panel"), "panel@1");

    let plugins = checkout_root().join("shell-desktop/plugins");
    if plugins.is_dir() {
        let mut seen = HashSet::new();
        for entry in fs::read_dir(&plugins).unwrap() {
            let entry = entry.unwrap();
            if !entry.path().is_dir() {
                continue;
            }
            let body = fs::read(entry.path().join("manifest.json")).unwrap();
            let man: serde_json::Value = serde_json::from_slice(&body).unwrap();
            let id = man["id"].as_str().unwrap().to_string();
            assert!(seen.insert(id));
        }
        for b in PLUGIN_BUILTIN_LIST {
            assert!(seen.contains(b.id), "{}", b.id);
            plugin_validate_manifest(
                plugins.join(b.id).to_str().unwrap(),
                &HashSet::new(),
            )
            .unwrap_or_else(|e| panic!("{}: {e}", b.id));
        }
        assert_eq!(PLUGIN_BUILTIN_LIST.len(), seen.len());
    }

    let _g = lock();
    let root = sandbox();
    std::env::set_var(
        "TOREN_BUILTIN_PLUGINS_DIR",
        checkout_root().join("shell-desktop/plugins"),
    );
    let (mut io, out, err) = pio();
    let code = plugin_dispatch(
        &[
            "catalog".into(),
            "--json".into(),
            "--slot".into(),
            "slot:bar".into(),
        ],
        &mut io,
    );
    assert_eq!(code, 0, "{}", out_of(&err));
    let entries: Vec<serde_json::Value> = serde_json::from_str(out_of(&out).trim()).unwrap();
    assert!(!entries.is_empty());
    for e in &entries {
        let hosts = e["hosts"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|h| h.as_str())
            .collect::<Vec<_>>()
            .join(",");
        assert!(hosts.contains("slot:bar"), "{e}");
    }

    let (mut io, out, err) = pio();
    let code = plugin_dispatch(
        &[
            "clone".into(),
            "toren-bar-ii".into(),
            "--to".into(),
            root.to_string_lossy().into(),
            "--id".into(),
            "bar-copy".into(),
        ],
        &mut io,
    );
    assert_eq!(code, 0, "{} {}", out_of(&out), out_of(&err));
    let man: serde_json::Value =
        serde_json::from_slice(&fs::read(root.join("bar-copy/manifest.json")).unwrap()).unwrap();
    assert_eq!(man["id"], "bar-copy");
    assert_eq!(man["official"], false);

    let place = checkout_root().join("shell/scripts/toren-plugins-place");
    std::env::set_var("ASURA_PLUGINS_PLACE", &place);
    let (mut io, out, err) = pio();
    let code = plugin_dispatch(
        &[
            "enable".into(),
            "toren-bar-ii".into(),
            "--slot".into(),
            "slot:bar".into(),
        ],
        &mut io,
    );
    assert_eq!(code, 0, "{} {}", out_of(&out), out_of(&err));
    let state = plugin_read_state();
    let st = state.get("toren-bar-ii").unwrap();
    assert!(st.enabled);
    assert_eq!(st.host, "slot:bar");
    let (mut io, _, err) = pio();
    assert_eq!(
        plugin_dispatch(&["disable".into(), "toren-bar-ii".into()], &mut io),
        0,
        "{}",
        out_of(&err)
    );
    assert!(!plugin_read_state().get("toren-bar-ii").unwrap().enabled);
}

#[test]
fn plugin_new_with_page_install_and_remove_link() {
    let _g = lock();
    let root = sandbox();
    std::env::set_var("GIT_AUTHOR_NAME", "t");
    std::env::set_var("GIT_AUTHOR_EMAIL", "t@example.com");
    std::env::set_var("GIT_COMMITTER_NAME", "t");
    std::env::set_var("GIT_COMMITTER_EMAIL", "t@example.com");
    let plugin_dir = tempdir().join("pomodoro-widget");
    let (mut io, out, err) = pio();
    let code = plugin_dispatch(
        &[
            "new".into(),
            "pomodoro-widget".into(),
            "--with-page".into(),
            "--author".into(),
            "QA <qa@example.com>".into(),
            "--to".into(),
            plugin_dir.to_string_lossy().into(),
        ],
        &mut io,
    );
    assert_eq!(code, 0, "{} {}", out_of(&out), out_of(&err));
    for f in [
        "hub/Page.qml",
        "hub/schema.js",
        "hub/manifest.json",
        "manifest.json",
    ] {
        assert!(plugin_dir.join(f).exists(), "{f}");
    }
    let res = plugin_audit(plugin_dir.to_str().unwrap(), &HashSet::new());
    assert!(res.blocking.is_empty(), "{:?}", res.blocking);

    let (mut io, out, err) = pio();
    let code = plugin_dispatch(
        &[
            "install".into(),
            "--yes".into(),
            plugin_dir.to_string_lossy().into(),
        ],
        &mut io,
    );
    assert_eq!(code, 0, "{} {}", out_of(&out), out_of(&err));
    assert!(root
        .join("data/toren/hub/pages/pomodoro-widget/Page.qml")
        .exists());

    let (mut io, _, err) = pio();
    let args = vec![
        "new".into(),
        "pomo-custom".into(),
        "--for-plugin".into(),
        "pomodoro-widget".into(),
    ];
    assert_eq!(page_dispatch(&args, &mut io), 0, "{}", out_of(&err));
    let body = fs::read_to_string(root.join("data/toren/hub/pages/pomo-custom/Page.qml")).unwrap();
    assert!(body.contains("pluginApi.saveSetting"));

    let data = plugin_data_root();
    std::env::set_var("ASURA_PLUGINS_PLACE", "/bin/true");
    let checkout = tempdir();
    write_file(
        &checkout.join("manifest.json"),
        r#"{"id":"linked","name":"Linked","version":"1.0.0"}"#,
    );
    fs::create_dir_all(&data).unwrap();
    std::os::unix::fs::symlink(&checkout, Path::new(&data).join("linked")).unwrap();
    let (mut io, _, err) = pio();
    assert_eq!(
        plugin_dispatch(&["remove".into(), "linked".into()], &mut io),
        0,
        "{}",
        out_of(&err)
    );
    assert!(!Path::new(&data).join("linked").exists());
    assert!(checkout.join("manifest.json").exists());
}

fn git_run(dir: &Path, args: &[&str]) {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .env("GIT_AUTHOR_NAME", "t")
        .env("GIT_AUTHOR_EMAIL", "t@example.com")
        .env("GIT_COMMITTER_NAME", "t")
        .env("GIT_COMMITTER_EMAIL", "t@example.com")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

fn plugin_repo(dir: &Path, id: &str, name: &str) {
    fs::create_dir_all(dir).unwrap();
    write_file(
        &dir.join("manifest.json"),
        &format!(
            "{{\n  \"id\": \"{id}\",\n  \"name\": \"{name}\",\n  \"version\": \"1.0.0\",\n  \"hosts\": [\"desktopWidget\"],\n  \"entryPoints\": {{\"main\": \"main/Main.qml\", \"content\": \"content/Widget.qml\"}}\n}}\n"
        ),
    );
    write_file(&dir.join("main/Main.qml"), "import QtQuick\nItem { }\n");
    write_file(&dir.join("content/Widget.qml"), "import QtQuick\nItem { }\n");
    git_run(dir, &["init", "-q"]);
    git_run(dir, &["add", "."]);
    git_run(dir, &["commit", "-q", "-m", "init"]);
}

#[test]
fn plugin_update_pulls_and_rolls_back() {
    let _g = lock();
    let root = sandbox();
    let data_root = root.join("data/toren/plugins");
    fs::create_dir_all(&data_root).unwrap();
    let origin = root.join("origin");
    plugin_repo(&origin, "up-test", "Up v1");
    let plugin_dir = data_root.join("up-test");
    let clone = Command::new("git")
        .args(["clone", "-q", origin.to_str().unwrap(), plugin_dir.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(clone.status.success());
    let (mut io, out, err) = pio();
    assert_eq!(
        plugin_dispatch(&["update".into(), "up-test".into()], &mut io),
        0,
        "{} {}",
        out_of(&out),
        out_of(&err)
    );
    write_file(
        &origin.join("manifest.json"),
        "{\n  \"id\": \"up-test\",\n  \"name\": \"Up v2\",\n  \"version\": \"1.0.0\",\n  \"hosts\": [\"desktopWidget\"],\n  \"entryPoints\": {\"main\": \"main/Main.qml\", \"content\": \"content/Widget.qml\"}\n}\n",
    );
    git_run(&origin, &["add", "."]);
    git_run(&origin, &["commit", "-q", "-m", "v2"]);
    let (mut io, _, err) = pio();
    assert_eq!(
        toren::plugin_catalog::plugin_update_plugin(&mut io, "up-test").map(|_| 0).unwrap_or(1),
        0,
        "{}",
        out_of(&err)
    );
    let man: serde_json::Value =
        serde_json::from_slice(&fs::read(plugin_dir.join("manifest.json")).unwrap()).unwrap();
    assert_eq!(man["name"], "Up v2");

    let origin = root.join("origin-bad");
    plugin_repo(&origin, "up-bad", "Up v1");
    let plugin_dir = data_root.join("up-bad");
    Command::new("git")
        .args(["clone", "-q", origin.to_str().unwrap(), plugin_dir.to_str().unwrap()])
        .status()
        .unwrap();
    write_file(
        &origin.join("manifest.json"),
        r#"{"id":"up-bad","version":"1.0.0"}"#,
    );
    git_run(&origin, &["add", "."]);
    git_run(&origin, &["commit", "-q", "-m", "bad"]);
    let (mut io, _, _) = pio();
    assert!(toren::plugin_catalog::plugin_update_plugin(&mut io, "up-bad").is_err());
    let body = fs::read_to_string(plugin_dir.join("manifest.json")).unwrap();
    assert!(body.contains("Up v1"));
}

#[test]
fn plugin_runtime_round_trip() {
    for tool in ["bash", "jq", "flock"] {
        if toren::helpers::look_path(tool).is_none() {
            return;
        }
    }
    let discover = checkout_root().join("shell/plugins/discover.sh");
    let place = checkout_root().join("shell/scripts/toren-plugins-place");
    if !discover.exists() || !place.exists() {
        return;
    }
    let _g = lock();
    let _root = sandbox();
    std::env::set_var("ASURA_PLUGINS_DIR", "");
    std::env::set_var("ASURA_PLUGINS_PLACE", &place);
    std::env::set_var("GIT_AUTHOR_NAME", "t");
    std::env::set_var("GIT_AUTHOR_EMAIL", "t@example.com");
    let source = tempdir().join("demo");
    plugin_scaffold(
        source.to_str().unwrap(),
        "demo",
        "Demo",
        "QA <qa@example.com>",
        "topbarGlyph",
        true,
    )
    .unwrap();
    let run = |args: &[&str]| {
        let (mut io, out, err) = pio();
        let args: Vec<String> = args.iter().map(|s| s.to_string()).collect();
        let code = plugin_dispatch(&args, &mut io);
        assert_eq!(code, 0, "{:?} {} {}", args, out_of(&out), out_of(&err));
        out_of(&out)
    };
    let discovered = |flag: Option<&str>| {
        let mut cmd = Command::new("bash");
        cmd.arg(&discover);
        if let Some(flag) = flag {
            cmd.arg(flag);
        }
        let out = cmd.output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        serde_json::from_slice::<Vec<serde_json::Value>>(&out.stdout).unwrap()
    };
    run(&["install", source.to_str().unwrap(), "--bar", "--yes"]);
    let data = plugin_data_root();
    assert!(Path::new(&data).join("demo/manifest.json").exists());
    let list = discovered(None);
    assert_eq!(list.len(), 1);
    assert_eq!(list[0]["id"], "demo");
    assert!(run(&["list", "--json"]).contains("\"enabled\":true"));
    run(&["disable", "demo"]);
    assert!(discovered(None).is_empty());
    assert_eq!(discovered(Some("--all")).len(), 1);
    run(&["enable", "demo", "--bar"]);
    assert_eq!(discovered(None).len(), 1);
    let (mut io, _, _) = pio();
    assert_ne!(
        plugin_dispatch(
            &[
                "install".into(),
                source.to_string_lossy().into(),
                "--yes".into()
            ],
            &mut io
        ),
        0
    );
    run(&["remove", "demo"]);
    assert!(!Path::new(&data).join("demo").exists());
    assert!(discovered(Some("--all")).is_empty());
}

fn put_sys(root: &Path, class: &str, name: &str, file: &str, content: &str) {
    let dir = root.join("class").join(class).join(name);
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join(file), format!("{content}\n")).unwrap();
}

#[test]
fn brightness_command_and_ddc() {
    let root = tempdir();
    put_sys(&root, "backlight", "intel_backlight", "brightness", "100");
    put_sys(&root, "backlight", "intel_backlight", "max_brightness", "1000");
    put_sys(&root, "leds", "asus::kbd_backlight", "brightness", "2");
    put_sys(&root, "leds", "asus::kbd_backlight", "max_brightness", "3");
    let env = BrightnessEnv {
        sys: Sysfs {
            root: root.to_string_lossy().into(),
        },
        chain: Chain::from_writers(vec![Box::new(Direct)]),
        ddc: Ddc::default(),
        state: tempdir().to_string_lossy().into(),
    };
    let mut out = Vec::new();
    let mut err = Vec::new();
    let run = |args: &[&str], out: &mut Vec<u8>, err: &mut Vec<u8>| {
        out.clear();
        err.clear();
        let args: Vec<String> = args.iter().map(|s| s.to_string()).collect();
        run_brightness(&args, &env, out, err)
    };
    assert_eq!(run(&["set", "50"], &mut out, &mut err), 0);
    assert_eq!(String::from_utf8_lossy(&out).trim(), "50");
    let level = |class: &str, name: &str| {
        fs::read_to_string(root.join("class").join(class).join(name).join("brightness"))
            .unwrap()
            .trim()
            .parse::<i32>()
            .unwrap()
    };
    assert_eq!(level("backlight", "intel_backlight"), 500);
    assert_eq!(run(&["set", "-5"], &mut out, &mut err), 0);
    assert!(level("backlight", "intel_backlight") < 500);
    let dimmed = level("backlight", "intel_backlight");
    assert_eq!(run(&["up"], &mut out, &mut err), 0);
    assert!(level("backlight", "intel_backlight") > dimmed);
    assert_eq!(run(&["down", "--device", "kbd"], &mut out, &mut err), 0);
    assert_eq!(level("leds", "asus::kbd_backlight"), 1);
    assert_eq!(run(&["up", "--device=kbd"], &mut out, &mut err), 0);
    assert_eq!(level("leds", "asus::kbd_backlight"), 2);
    assert_eq!(run(&["name"], &mut out, &mut err), 0);
    assert_eq!(String::from_utf8_lossy(&out).trim(), "intel_backlight");
    assert_eq!(run(&["get", "--device", "nope"], &mut out, &mut err), 1);
    assert!(String::from_utf8_lossy(&err).contains("no backlight named \"nope\""));
    assert_eq!(run(&["set", "bright"], &mut out, &mut err), 2);

    let root = tempdir();
    put_sys(&root, "backlight", "intel_backlight", "brightness", "100");
    put_sys(&root, "backlight", "intel_backlight", "max_brightness", "1000");
    put_sys(&root, "drm", "card1-eDP-1", "status", "connected");
    put_sys(&root, "drm", "card1-DP-2", "status", "connected");
    put_sys(&root, "drm", "card0-HDMI-A-1", "status", "connected");
    let levels = Rc::new(std::cell::RefCell::new({
        let mut m = std::collections::HashMap::new();
        m.insert(7, 40);
        m.insert(8, 60);
        m
    }));
    let calls = Rc::new(std::cell::RefCell::new(Vec::<String>::new()));
    let detect = "Display 1\n   I2C bus:  /dev/i2c-7\n   DRM connector:           card1-DP-2\n\nDisplay 2\n   I2C bus:  /dev/i2c-8\n   DRM connector:           card0-HDMI-A-1\n";
    let levels_c = levels.clone();
    let calls_c = calls.clone();
    let ddc = Ddc {
        run: Some(Rc::new(move |args: &[&str]| {
            calls_c.borrow_mut().push(args.join(" "));
            if args == ["detect", "--brief"] {
                return Ok(detect.as_bytes().to_vec());
            }
            if args.len() >= 4 && args[0] == "-b" && args[2] == "getvcp" {
                let bus: i32 = args[1].parse().unwrap();
                let level = *levels_c.borrow().get(&bus).unwrap();
                return Ok(format!("VCP 10 C {level} 100\n").into_bytes());
            }
            if args.len() >= 6 && args[0] == "-b" && args[2] == "setvcp" {
                let bus: i32 = args[1].parse().unwrap();
                let raw: i32 = args[4].parse().unwrap();
                levels_c.borrow_mut().insert(bus, raw);
                return Ok(Vec::new());
            }
            Err(toren_backlight::Error::new(format!("unexpected {args:?}")))
        })),
    };
    let env = BrightnessEnv {
        sys: Sysfs {
            root: root.to_string_lossy().into(),
        },
        chain: Chain::from_writers(vec![Box::new(Direct), Box::new(ddc.clone())]),
        ddc,
        state: tempdir().to_string_lossy().into(),
    };
    let mut out = Vec::new();
    let mut err = Vec::new();
    assert_eq!(
        run_brightness(&["list".into()], &env, &mut out, &mut err),
        0,
        "{}",
        String::from_utf8_lossy(&err)
    );
    let text = String::from_utf8_lossy(&out);
    for want in [
        "intel_backlight",
        "panel",
        "ddc-7 (DP-2)",
        "ddc-8 (HDMI-A-1)",
        "40%",
        "60%",
        "ddcutil",
    ] {
        assert!(text.contains(want), "{text}");
    }
    for device in ["ddc-7", "DP-2", "card1-DP-2", "7", "external"] {
        out.clear();
        assert_eq!(
            run_brightness(
                &["get".into(), "--device".into(), device.into()],
                &env,
                &mut out,
                &mut err
            ),
            0
        );
        assert_eq!(String::from_utf8_lossy(&out).trim(), "40");
    }
    out.clear();
    assert_eq!(
        run_brightness(
            &[
                "set".into(),
                "25".into(),
                "--device".into(),
                "DP-2".into()
            ],
            &env,
            &mut out,
            &mut err
        ),
        0
    );
    assert_eq!(*levels.borrow().get(&7).unwrap(), 25);
    assert!(calls
        .borrow()
        .iter()
        .any(|c| c.contains("-b 7 setvcp 10 25 --noverify")));
}

#[test]
fn capture_allowlist_and_fixtures() {
    assert!(!capture_allowed("firmware/devicetree/base/serial-number"));
    assert!(capture_allowed("firmware/devicetree/base/model"));
    for (pattern, value, want) in [
        ("power/state", "power/state", true),
        ("power/state", "power/mem_sleep", false),
        (
            "bus/pci/devices/*/vendor",
            "bus/pci/devices/0000:00:02.0/vendor",
            true,
        ),
        (
            "bus/pci/devices/*/vendor",
            "bus/pci/devices/0000:00:02.0/config",
            false,
        ),
        (
            "bus/pci/devices/*/vendor",
            "bus/pci/devices/a/b/vendor",
            false,
        ),
        ("class/dmi/id/{a,b}", "class/dmi/id/a", true),
        ("class/dmi/id/{a,b}", "class/dmi/id/c", false),
        (
            "firmware/acpi/tables/{DSDT,FACP}",
            "firmware/acpi/tables/FACP",
            true,
        ),
        (
            "firmware/acpi/tables/{DSDT,FACP}",
            "firmware/acpi/tables/DSDT.orig",
            false,
        ),
    ] {
        assert_eq!(glob_match(pattern, value), want, "{pattern} {value}");
    }

    let testdata = checkout_root().join("system/hardware/probe/testdata");
    let canaries = [
        "N0ABCDE12345",
        "BOARDSERIAL9",
        "CHASSISSERIAL7",
        "ASSET-TAG-778899",
        "BOARD-ASSET-1122",
        "4C4C4544-0051-3810-8043-B9C04F503632",
        "SN-ARM-00012345",
    ];
    let read_all = |root: &Path| {
        let mut b = String::new();
        for entry in walkdir::WalkDir::new(root).into_iter().flatten() {
            if entry.file_type().is_file() {
                if let Ok(data) = fs::read(entry.path()) {
                    b.push_str(&String::from_utf8_lossy(&data));
                }
            }
        }
        b
    };
    for entry in fs::read_dir(&testdata).unwrap() {
        let entry = entry.unwrap();
        if !entry.path().is_dir() {
            continue;
        }
        let base = entry.file_name().to_string_lossy().into_owned();
        if base == "fuzz" || base == "__pycache__" || base.starts_with('.') {
            continue;
        }
        let out = tempdir();
        let (captured, _) = capture(entry.path().to_str().unwrap(), out.to_str().unwrap()).unwrap();
        assert!(captured > 0, "{base}");
        let source = read_all(&entry.path());
        let written = read_all(&out);
        for canary in canaries {
            if source.contains(canary) {
                assert!(!written.contains(canary), "{base} leaked {canary}");
            }
        }
    }
    let fixture = testdata.join("hybrid-laptop");
    let out = tempdir();
    capture(fixture.to_str().unwrap(), out.to_str().unwrap()).unwrap();
    for relative in [
        "class/dmi/id/sys_vendor",
        "class/dmi/id/product_name",
        "class/dmi/id/chassis_type",
        "class/drm/card0-eDP-1/edid",
        "bus/pci/devices/0000:00:02.0/vendor",
        "bus/pci/devices/0000:00:02.0/boot_vga",
        "power/mem_sleep",
        "firmware/acpi/tables/DSDT",
        "modules.alias",
    ] {
        assert!(out.join(relative).exists(), "{relative}");
    }
    let arm = testdata.join("arm-laptop");
    if arm.is_dir() {
        let out = tempdir();
        capture(arm.to_str().unwrap(), out.to_str().unwrap()).unwrap();
        let model = fs::read_to_string(out.join("firmware/devicetree/base/model")).unwrap();
        assert!(model.contains("Snapdragon"));
        assert!(!out.join("firmware/devicetree/base/serial-number").exists());
    }
}

#[test]
fn clipboard_talks_to_fake_daemon() {
    let _g = lock();
    let dir = tempdir();
    let sock = dir.join("toren-shell.sock");
    let listener = UnixListener::bind(&sock).unwrap();
    let calls = Arc::new(Mutex::new(Vec::<String>::new()));
    let calls_c = calls.clone();
    thread::spawn(move || {
        for conn in listener.incoming().flatten() {
            let calls_c = calls_c.clone();
            thread::spawn(move || {
                let mut reader = BufReader::new(conn.try_clone().unwrap());
                let mut line = String::new();
                if reader.read_line(&mut line).is_err() {
                    return;
                }
                let line = line.trim();
                let rest = line.strip_prefix("call ").unwrap_or("");
                let (method, args) = rest.split_once(' ').unwrap_or((rest, ""));
                calls_c
                    .lock()
                    .unwrap()
                    .push(format!("{method} {args}"));
                let mut conn = conn;
                if method == "clipboard.list" {
                    let _ = conn.write_all(
                        b"{\"ok\":true,\"result\":[{\"id\":1,\"kind\":\"text\",\"mime\":\"text/plain\",\"preview\":\"hello\",\"starred\":false}]}\n",
                    );
                } else {
                    let _ = conn.write_all(b"{\"ok\":true,\"result\":null}\n");
                }
            });
        }
    });
    std::env::set_var("XDG_RUNTIME_DIR", &dir);
    assert_eq!(toren_clipboard(&["list".into(), "--json".into()]), 0);
    for (args, want) in [
        (vec!["clear"], "clipboard.clear"),
        (vec!["pin", "42"], "clipboard.star"),
        (vec!["unpin", "42"], "clipboard.star"),
        (vec!["delete", "7"], "clipboard.delete"),
    ] {
        calls.lock().unwrap().clear();
        let args: Vec<String> = args.iter().map(|s| s.to_string()).collect();
        assert_eq!(toren_clipboard(&args), 0);
        let got = calls.lock().unwrap().clone();
        assert_eq!(got.len(), 1, "{got:?}");
        assert!(got[0].contains(want), "{got:?}");
    }
}

#[test]
fn icons_index_and_lookup() {
    assert_eq!(parse_icon_size_dir("48"), 48);
    assert_eq!(parse_icon_size_dir("48x48@2x"), 96);
    assert_eq!(parse_icon_size_dir("scalable"), 0);
    assert_eq!(
        parse_icon_inherits(
            b"[Icon Theme]\nName=X\nInherits=a,b, c\n\n[48x48/apps]\nSize=48\nInherits=ignored\n"
        ),
        vec!["a", "b", "c"]
    );

    let root = tempdir();
    let theme = |name: &str, inherits: &str| {
        let mut body = format!("[Icon Theme]\nName={name}\n");
        if !inherits.is_empty() {
            body.push_str(&format!("Inherits={inherits}\n"));
        }
        write_file(&root.join(name).join("index.theme"), &body);
    };
    theme("themeA", "themeB,themeC");
    theme("themeB", "themeC");
    theme("themeC", "hicolor");
    assert_eq!(
        icon_theme_chain("themeA", &[root.to_string_lossy().into()]),
        vec!["themeA", "themeB", "themeC", "hicolor"]
    );

    let root = tempdir();
    write_file(
        &root.join("theme/index.theme"),
        "[Icon Theme]\nName=theme\n",
    );
    let touch = |p: PathBuf| write_file(&p, "");
    touch(root.join("theme/16x16/apps/pref.png"));
    touch(root.join("theme/48x48/apps/pref.png"));
    touch(root.join("theme/scalable/apps/pref.svg"));
    touch(root.join("theme/symbolic/apps/pref.svg"));
    touch(root.join("theme/64x64/apps/raster.png"));
    touch(root.join("theme/48x48@2x/apps/raster.png"));
    let index = build_icon_index_from("theme", &[root.to_string_lossy().into()], &[]);
    assert_eq!(
        index.icons.get("pref").unwrap(),
        root.join("theme/scalable/apps/pref.svg").to_str().unwrap()
    );
    assert_eq!(
        index.icons.get("raster").unwrap(),
        root.join("theme/48x48@2x/apps/raster.png")
            .to_str()
            .unwrap()
    );

    let dir = tempdir();
    let real = dir.join("real.svg");
    write_file(&real, "");
    let mut icons = std::collections::HashMap::new();
    icons.insert(
        "kitty".into(),
        "/usr/share/icons/hicolor/scalable/apps/kitty.svg".into(),
    );
    let index = IconIndex {
        theme: String::new(),
        chain: Vec::new(),
        icons,
    };
    assert_eq!(resolve_icon_name(real.to_str().unwrap(), &index), real.to_str().unwrap());
    assert_eq!(resolve_icon_name("/no/such/icon.svg", &index), "");
    assert_eq!(
        resolve_icon_name("kitty", &index),
        "/usr/share/icons/hicolor/scalable/apps/kitty.svg"
    );

    let _g = lock();
    let config = tempdir();
    std::env::set_var("XDG_CONFIG_HOME", &config);
    write_file(
        &config.join("gtk-3.0/settings.ini"),
        "[Settings]\ngtk-application-prefer-dark-theme=0\ngtk-icon-theme-name = 'Papirus-Dark'\n",
    );
    write_file(
        &config.join("gtk-4.0/settings.ini"),
        "[Settings]\ngtk-icon-theme-name=Yaru\n",
    );
    assert_eq!(gtk_settings_icon_theme("gtk-3.0"), "Papirus-Dark");
    assert_eq!(gtk_settings_icon_theme("gtk-4.0"), "Yaru");
}

#[test]
fn config_values_json_shape() {
    let _g = lock();
    let schemas = checkout_root().join("shell");
    if !schemas.join("org.toren.shell.gschema.xml").exists() {
        return;
    }
    let root = sandbox();
    let out = bin()
        .args(["config", "values"])
        .env("HOME", root.join("home"))
        .env("XDG_CONFIG_HOME", root.join("config"))
        .env("ASURA_SCHEMA_DIR", &schemas)
        .output()
        .unwrap();
    if !out.status.success() {
        // gsettings may be unavailable in this environment; the command still
        // has to print JSON when the schemas load.
        let err = String::from_utf8_lossy(&out.stderr);
        if err.contains("schema") || err.contains("gsettings") {
            return;
        }
        panic!("{err}\n{}", String::from_utf8_lossy(&out.stdout));
    }
    let values: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert!(values.get("org.toren.shell").is_some());
    if let Some(scheme) = values.pointer("/org.toren.desktop/colorScheme") {
        assert!(scheme.is_number(), "{scheme}");
    }
}

#[test]
fn binds_catalogue_rejects_unknown_fields() {
    let dir = tempdir();
    let path = dir.join("binds.json");
    write_file(
        &path,
        r#"{"categories":[{"id":"a","label":"A"}],"binds":[{"id":"x","category":"a","label":"X","chord":"A","kind":"k","action":"act"}]}"#,
    );
    toren::binds::load_catalogue(path.to_str().unwrap()).unwrap();
    write_file(&path, r#"{"categories":[],"binds":[],"extra":true}"#);
    assert!(toren::binds::load_catalogue(path.to_str().unwrap()).is_err());
}
