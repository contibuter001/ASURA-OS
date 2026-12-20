//! `toren app` — scaffold and remove user desktop apps.

use std::fs;
use std::path::Path;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

use crate::flags::{new_flags, parse_flags};
use crate::helpers::{
    scan_desktop_files, write_file, xdg_data_dirs, EXIT_FAIL, EXIT_OK, EXIT_USAGE,
};
use crate::plugin_env::{plugin_home, plugin_xdg, PluginIo};
use crate::usage::APP_USAGE;

const APP_NEW_USAGE: &str = "Usage: toren app new <id> [flags]\n\nScaffolds ~/.local/bin/<id> and ~/.local/share/applications/<id>.desktop,\nrecording created files under ~/.local/state/toren/apps/<id>.json.\n\n  --name N       display name shown in the launcher (default: title-cased <id>)\n  --icon I       freedesktop icon name or file path\n  --terminal     mark Terminal=true in the .desktop entry\n  --exec CMD     wrap CMD in ~/.local/bin/<id> instead of a starter script\n  --lang LANG    starter language: sh (default), python, or qml\n  --force        overwrite existing user files created for this id\n  --dry-run      print what would be created without writing anything\n";

const APP_REMOVE_USAGE: &str = "Usage: toren app remove <id>\n\nRemoves only the files recorded by 'toren app new <id>'.\n";

static UPDATE_DB_STUB: Mutex<bool> = Mutex::new(false);
static UPDATE_DB_CALLS: Mutex<Vec<String>> = Mutex::new(Vec::new());

pub fn stub_update_desktop_db(on: bool) {
    *UPDATE_DB_STUB.lock().unwrap_or_else(|e| e.into_inner()) = on;
    UPDATE_DB_CALLS.lock().unwrap_or_else(|e| e.into_inner()).clear();
}

pub fn update_desktop_db_calls() -> Vec<String> {
    UPDATE_DB_CALLS.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

fn app_run_update_desktop_db(apps_dir: &str) -> Result<(), String> {
    if *UPDATE_DB_STUB.lock().unwrap_or_else(|e| e.into_inner()) {
        UPDATE_DB_CALLS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(apps_dir.to_string());
        return Ok(());
    }
    let Some(bin) = crate::helpers::look_path("update-desktop-database") else {
        return Ok(());
    };
    let status = std::process::Command::new(bin)
        .arg(apps_dir)
        .status()
        .map_err(|e| e.to_string())?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("exit {}", status.code().unwrap_or(1)))
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AppRecord {
    pub id: String,
    pub name: String,
    pub lang: String,
    pub files: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dirs: Vec<String>,
    #[serde(rename = "appsDir")]
    pub apps_dir: String,
}

pub fn toren_app(args: &[String]) -> i32 {
    app_dispatch(args, &mut PluginIo::stdio())
}

pub fn app_dispatch(args: &[String], pio: &mut PluginIo) -> i32 {
    if args.is_empty() {
        let _ = write!(pio.err, "{APP_USAGE}");
        return EXIT_USAGE;
    }
    match args[0].as_str() {
        "-h" | "--help" | "help" => {
            let _ = write!(pio.out, "{APP_USAGE}");
            EXIT_OK
        }
        "new" => app_cmd_new(&args[1..], pio),
        "remove" => app_cmd_remove(&args[1..], pio),
        other => {
            let _ = writeln!(pio.err, "toren app: unknown subcommand {other:?}\n\n{APP_USAGE}");
            EXIT_USAGE
        }
    }
}

fn app_state_dir() -> String {
    Path::new(&plugin_xdg("XDG_STATE_HOME", ".local/state"))
        .join("toren/apps")
        .to_string_lossy()
        .into()
}

fn app_record_path(id: &str) -> String {
    Path::new(&app_state_dir())
        .join(format!("{id}.json"))
        .to_string_lossy()
        .into()
}

pub fn app_title_from_id(id: &str) -> String {
    id.split('-')
        .filter(|p| !p.is_empty())
        .map(|part| {
            let mut chars = part.chars();
            match chars.next() {
                Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn app_id_ok(id: &str) -> bool {
    let mut chars = id.chars();
    match chars.next() {
        Some(c) if c.is_ascii_lowercase() || c.is_ascii_digit() => {
            chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        }
        _ => false,
    }
}

fn app_cmd_new(args: &[String], pio: &mut PluginIo) -> i32 {
    if args.len() == 1 && (args[0] == "-h" || args[0] == "--help") {
        let _ = write!(pio.out, "{APP_NEW_USAGE}");
        return EXIT_OK;
    }
    let mut set = new_flags();
    set.string("name", "");
    set.string("icon", "");
    set.bool("terminal", false);
    set.string("exec", "");
    set.string("lang", "");
    set.bool("force", false);
    set.bool("dry-run", false);
    let positional = match parse_flags(&mut set, args) {
        Ok(p) => p,
        Err(_) => {
            let _ = write!(pio.err, "{APP_NEW_USAGE}");
            return EXIT_USAGE;
        }
    };
    if positional.len() != 1 {
        let _ = write!(pio.err, "{APP_NEW_USAGE}");
        return EXIT_USAGE;
    }
    let id = &positional[0];
    if !app_id_ok(id) {
        let _ = writeln!(
            pio.err,
            "toren app new: invalid id {id:?} (use lowercase letters, digits, hyphens, starting with a letter or digit)"
        );
        return EXIT_USAGE;
    }
    let chosen_exec = set.get_string("exec").trim().to_string();
    let mut chosen_lang = set.get_string("lang").trim().to_string();
    if !chosen_exec.is_empty() && !chosen_lang.is_empty() {
        let _ = writeln!(pio.err, "toren app new: --exec and --lang cannot both be set");
        return EXIT_USAGE;
    }
    if chosen_exec.is_empty() && chosen_lang.is_empty() {
        chosen_lang = "sh".into();
    }
    if chosen_exec.is_empty() {
        if !matches!(chosen_lang.as_str(), "sh" | "python" | "qml") {
            let _ = writeln!(
                pio.err,
                "toren app new: unknown --lang {chosen_lang:?} (expected sh, python, or qml)"
            );
            return EXIT_USAGE;
        }
    } else {
        chosen_lang = "exec".into();
    }
    let mut display_name = set.get_string("name").trim().to_string();
    if display_name.is_empty() {
        display_name = app_title_from_id(id);
    }
    let mut chosen_icon = set.get_string("icon").trim().to_string();
    if chosen_icon.is_empty() {
        chosen_icon = if set.get_bool("terminal") {
            "utilities-terminal".into()
        } else {
            "application-x-executable".into()
        };
    }
    if let Err(err) = app_check_clash(id, set.get_bool("force")) {
        let _ = writeln!(pio.err, "toren app new: {err}");
        return EXIT_FAIL;
    }

    let home = plugin_home();
    let bin_path = Path::new(&home).join(".local/bin").join(id);
    let apps_dir = Path::new(&plugin_xdg("XDG_DATA_HOME", ".local/share")).join("applications");
    let desktop_path = apps_dir.join(format!("{id}.desktop"));
    let record_path = app_record_path(id);

    let mut extra_dirs = Vec::new();
    let mut planned: Vec<(String, String, u32)> = Vec::new();
    let bin_body = if chosen_lang == "qml" {
        let qml_dir = Path::new(&plugin_xdg("XDG_DATA_HOME", ".local/share"))
            .join("toren/apps")
            .join(id);
        extra_dirs.push(qml_dir.to_string_lossy().into_owned());
        planned.push((
            qml_dir.join("shell.qml").to_string_lossy().into(),
            app_qml_template(id, &display_name),
            0o644,
        ));
        app_qml_launcher_script(id)
    } else if chosen_lang == "exec" {
        format!("#!/bin/sh\nset -eu\nexec {chosen_exec} \"$@\"\n")
    } else if chosen_lang == "python" {
        app_python_template(id, &display_name)
    } else {
        app_shell_template(id, &display_name)
    };

    let mut desktop_exec = bin_path.to_string_lossy().into_owned();
    if desktop_exec.contains([' ', '\t', '"']) {
        desktop_exec = format!("\"{}\"", desktop_exec.replace('"', "\\\""));
    }
    let desktop_body = format!(
        "[Desktop Entry]\nType=Application\nName={display_name}\nExec={desktop_exec}\nIcon={chosen_icon}\nTerminal={}\nCategories=Utility;\n",
        set.get_bool("terminal")
    );
    planned.push((bin_path.to_string_lossy().into(), bin_body, 0o755));
    planned.push((desktop_path.to_string_lossy().into(), desktop_body, 0o644));

    if !set.get_bool("force") {
        for (path, _, _) in &planned {
            if Path::new(path).exists() {
                let _ = writeln!(
                    pio.err,
                    "toren app new: {path} already exists (pass --force to overwrite)"
                );
                return EXIT_FAIL;
            }
        }
    }

    let rec = AppRecord {
        id: id.clone(),
        name: display_name.clone(),
        lang: chosen_lang,
        files: planned.iter().map(|(p, _, _)| p.clone()).collect(),
        dirs: extra_dirs,
        apps_dir: apps_dir.to_string_lossy().into(),
    };
    let mut rec_bytes = serde_json::to_vec_pretty(&rec).unwrap_or_default();
    rec_bytes.push(b'\n');

    if set.get_bool("dry-run") {
        let _ = writeln!(pio.out, "dry-run: would create app {id:?} ({display_name})");
        for (path, _, mode) in &planned {
            let _ = writeln!(pio.out, "  would write {path} (mode {mode:04o})");
        }
        let _ = writeln!(pio.out, "  would write {record_path} (mode 0644)");
        let _ = writeln!(
            pio.out,
            "  would run update-desktop-database {}",
            apps_dir.display()
        );
        return EXIT_OK;
    }

    for (path, body, mode) in &planned {
        if let Err(err) = write_file(Path::new(path), body.as_bytes(), *mode) {
            let _ = writeln!(pio.err, "toren app new: {err}");
            return EXIT_FAIL;
        }
    }
    if let Err(err) = write_file(Path::new(&record_path), &rec_bytes, 0o644) {
        let _ = writeln!(pio.err, "toren app new: {err}");
        return EXIT_FAIL;
    }
    if let Err(err) = app_run_update_desktop_db(&apps_dir.to_string_lossy()) {
        let _ = writeln!(pio.err, "toren app new: update-desktop-database: {err}");
    }
    let _ = writeln!(pio.out, "created app {id} ({display_name})");
    for (path, _, _) in &planned {
        let _ = writeln!(pio.out, "  {path}");
    }
    EXIT_OK
}

fn app_check_clash(id: &str, force: bool) -> Result<(), String> {
    for f in scan_desktop_files(&xdg_data_dirs()) {
        if f.id != id {
            continue;
        }
        if f.source != "user" {
            return Err(format!(
                "id {id:?} clashes with an installed {} app ({})",
                f.source, f.path
            ));
        }
        if !force {
            return Err(format!(
                "id {id:?} clashes with an existing user app ({}); pass --force to overwrite",
                f.path
            ));
        }
        if !Path::new(&app_record_path(id)).exists() {
            return Err(format!(
                "id {id:?} belongs to an existing user app ({}) not created by 'toren app new'",
                f.path
            ));
        }
    }
    Ok(())
}

fn app_shell_template(id: &str, name: &str) -> String {
    format!("#!/bin/sh\nset -eu\necho \"{name} ({id})\"\n")
}

fn app_python_template(id: &str, name: &str) -> String {
    format!(
        "#!/usr/bin/env python3\n\"\"\"Starter app for {name} ({id}).\"\"\"\n\n\ndef main() -> int:\n    print(\"{name} ({id})\")\n    return 0\n\n\nif __name__ == \"__main__\":\n    raise SystemExit(main())\n"
    )
}

fn app_qml_launcher_script(id: &str) -> String {
    format!(
        "#!/bin/sh\nset -eu\nSHELL_DIR=${{ASURA_SHELL_DIR:-/usr/share/toren/shell}}\nDATA_HOME=${{XDG_DATA_HOME:-\"$HOME/.local/share\"}}\nAPPS_ROOT=\"$DATA_HOME/toren/apps\"\nAPP_QML=\"$APPS_ROOT/{id}/shell.qml\"\n\n# Expose Toren's qs.Ui and qs.Ui.Singletons (Tokens) without touching /usr/share/toren.\nif [ -d \"$SHELL_DIR\" ]; then\n    mkdir -p \"$APPS_ROOT\"\n    ln -sfn \"$SHELL_DIR\" \"$APPS_ROOT/qs\"\n    export QML_IMPORT_PATH=\"$APPS_ROOT${{QML_IMPORT_PATH:+:$QML_IMPORT_PATH}}\"\nfi\n\nexec \"${{ASURA_QUICKSHELL:-quickshell}}\" -p \"$APP_QML\" \"$@\"\n"
    )
}

fn app_qml_template(id: &str, name: &str) -> String {
    format!(
        "import QtQuick\nimport Quickshell\nimport qs.Ui\nimport qs.Ui.Singletons\n\n// {name} ({id}): starter Quickshell application styled with the same Tokens as Toren Settings.\nShellRoot {{\n    FloatingWindow {{\n        id: win\n        title: {name:?}\n        implicitWidth: 640\n        implicitHeight: 420\n        minimumSize: Qt.size(420, 280)\n        color: Tokens.paper\n\n        Binding {{ target: Tokens; property: \"cards\"; value: true }}\n        Binding {{ target: Tokens; property: \"ui\"; value: Tokens.mono }}\n        Binding {{ target: Tokens; property: \"display\"; value: Tokens.mono }}\n        Binding {{ target: Tokens; property: \"radiusOverride\"; value: 0 }}\n        Binding {{ target: Tokens; property: \"radiusCardOverride\"; value: 0 }}\n\n        Column {{\n            anchors {{ fill: parent; margins: Tokens.s5 }}\n            spacing: Tokens.s4\n\n            Text {{\n                text: {name:?}\n                color: Tokens.ink\n                font.family: Tokens.display\n                font.pixelSize: Tokens.fTitle\n                font.weight: Font.Bold\n            }}\n\n            Text {{\n                width: parent.width\n                text: \"Edit ~/.local/share/toren/apps/{id}/shell.qml to build your app.\"\n                color: Tokens.inkMuted\n                font.family: Tokens.ui\n                font.pixelSize: Tokens.fBody\n                wrapMode: Text.WordWrap\n            }}\n\n            Btn {{\n                text: \"Close\"\n                primary: true\n                onAct: Qt.quit()\n            }}\n        }}\n    }}\n}}\n"
    )
}

fn app_cmd_remove(args: &[String], pio: &mut PluginIo) -> i32 {
    if args.len() == 1 && (args[0] == "-h" || args[0] == "--help") {
        let _ = write!(pio.out, "{APP_REMOVE_USAGE}");
        return EXIT_OK;
    }
    let mut set = new_flags();
    let positional = match parse_flags(&mut set, args) {
        Ok(p) => p,
        Err(_) => {
            let _ = write!(pio.err, "{APP_REMOVE_USAGE}");
            return EXIT_USAGE;
        }
    };
    if positional.len() != 1 {
        let _ = write!(pio.err, "{APP_REMOVE_USAGE}");
        return EXIT_USAGE;
    }
    let id = &positional[0];
    if !app_id_ok(id) {
        let _ = writeln!(pio.err, "toren app remove: invalid id {id:?}");
        return EXIT_USAGE;
    }
    let rec_path = app_record_path(id);
    let raw = match fs::read(&rec_path) {
        Ok(b) => b,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            let _ = writeln!(
                pio.err,
                "toren app remove: no record for {id:?} under {}",
                app_state_dir()
            );
            return EXIT_FAIL;
        }
        Err(err) => {
            let _ = writeln!(pio.err, "toren app remove: {err}");
            return EXIT_FAIL;
        }
    };
    let rec: AppRecord = match serde_json::from_slice(&raw) {
        Ok(r) => r,
        Err(err) => {
            let _ = writeln!(pio.err, "toren app remove: corrupt record {rec_path}: {err}");
            return EXIT_FAIL;
        }
    };
    for f in &rec.files {
        if f.is_empty() {
            continue;
        }
        if let Err(err) = fs::remove_file(f) {
            if err.kind() != std::io::ErrorKind::NotFound {
                let _ = writeln!(pio.err, "toren app remove: {err}");
                return EXIT_FAIL;
            }
        }
    }
    for d in &rec.dirs {
        if !d.is_empty() {
            let _ = fs::remove_dir(d);
        }
    }
    if let Err(err) = fs::remove_file(&rec_path) {
        if err.kind() != std::io::ErrorKind::NotFound {
            let _ = writeln!(pio.err, "toren app remove: {err}");
            return EXIT_FAIL;
        }
    }
    if !rec.apps_dir.is_empty() {
        let _ = app_run_update_desktop_db(&rec.apps_dir);
    }
    let _ = writeln!(pio.out, "removed app {id}");
    EXIT_OK
}

use std::io::Write;
