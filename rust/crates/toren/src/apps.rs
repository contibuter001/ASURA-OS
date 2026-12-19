//! `toren apps` — applications on this machine, as JSON, for the launcher.

use std::collections::HashMap;
use std::env;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use serde::Serialize;

use crate::helpers::{
    home_dir, look_path, scan_desktop_files, xdg_data_dirs, xdg_data_home, DesktopFile, EXIT_FAIL,
    EXIT_OK, EXIT_USAGE,
};
use crate::icons::{build_icon_index, resolve_icon_name};

#[derive(Clone, Debug, Serialize)]
pub struct Application {
    pub id: String,
    pub name: String,
    pub icon: String,
    pub exec: String,
    pub args: Vec<String>,
    pub terminal: bool,
    #[serde(rename = "genericName", skip_serializing_if = "String::is_empty")]
    pub generic_name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub comment: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub keywords: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub categories: Vec<String>,
    #[serde(rename = "path", skip_serializing_if = "String::is_empty")]
    pub working_dir: String,
    #[serde(rename = "wmClass", skip_serializing_if = "String::is_empty")]
    pub wm_class: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub actions: Vec<AppAction>,
    pub source: String,
    pub file: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct AppAction {
    pub id: String,
    pub name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub icon: String,
    pub exec: String,
    pub args: Vec<String>,
}

pub struct AppEnv {
    pub desktops: Vec<String>,
    pub locales: Vec<String>,
    pub installed: fn(&str) -> bool,
}

pub fn current_app_env() -> AppEnv {
    let mut desktops = Vec::new();
    for name in env::var("XDG_CURRENT_DESKTOP").unwrap_or_default().split(':') {
        let name = name.trim();
        if !name.is_empty() {
            desktops.push(name.to_string());
        }
    }
    if desktops.is_empty() {
        desktops.push("Toren".into());
    }
    AppEnv {
        desktops,
        locales: desktop_locale_suffixes(),
        installed: desktop_try_exec_installed,
    }
}

fn desktop_locale_suffixes() -> Vec<String> {
    let mut names = Vec::new();
    let mut primary = String::new();
    for key in ["LC_ALL", "LC_MESSAGES", "LANG"] {
        if let Ok(value) = env::var(key) {
            if !value.is_empty() {
                primary = value;
                break;
            }
        }
    }
    if !primary.is_empty() && primary != "C" && primary != "POSIX" {
        if let Ok(language) = env::var("LANGUAGE") {
            for part in language.split(':') {
                names.push(part.to_string());
            }
        }
        names.push(primary);
    }
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for mut name in names {
        if let Some(dot) = name.find('.') {
            let mut rest = String::new();
            if let Some(at) = name.find('@') {
                if at > dot {
                    rest = name[at..].to_string();
                }
            }
            name = format!("{}{}", &name[..dot], rest);
        }
        let mut modifier = String::new();
        if let Some(at) = name.find('@') {
            modifier = name[at..].to_string();
            name = name[..at].to_string();
        }
        let (lang, country, has_country) = match name.split_once('_') {
            Some((l, c)) => (l.to_string(), c.to_string(), true),
            None => (name.clone(), String::new(), false),
        };
        if lang.is_empty() || lang == "C" || lang == "POSIX" {
            continue;
        }
        let mut tries = Vec::new();
        if has_country && !modifier.is_empty() {
            tries.push(format!("{lang}_{country}{modifier}"));
        }
        if has_country {
            tries.push(format!("{lang}_{country}"));
        }
        if !modifier.is_empty() {
            tries.push(format!("{lang}{modifier}"));
        }
        tries.push(lang);
        for try_name in tries {
            if seen.insert(try_name.clone()) {
                out.push(try_name);
            }
        }
    }
    out
}

pub fn desktop_try_exec_installed(name: &str) -> bool {
    if look_path(name).is_some() {
        return true;
    }
    if name.contains('/') {
        return false;
    }
    let mut extra = Vec::new();
    let home = home_dir();
    if !home.is_empty() {
        extra.push(Path::new(&home).join(".local/bin").to_string_lossy().into_owned());
    }
    extra.push("/snap/bin".into());
    extra.push("/var/lib/flatpak/exports/bin".into());
    let data = xdg_data_home();
    if !data.is_empty() {
        extra.push(Path::new(&data).join("flatpak/exports/bin").to_string_lossy().into_owned());
    }
    for dir in extra {
        let path = Path::new(&dir).join(name);
        if let Ok(info) = fs::metadata(&path) {
            if info.is_file() && info.permissions().mode() & 0o111 != 0 {
                return true;
            }
        }
    }
    false
}

pub fn list_applications() -> Vec<Application> {
    classify_applications(&scan_desktop_files(&xdg_data_dirs()), &current_app_env(), true)
}

pub fn classify_applications(files: &[DesktopFile], env: &AppEnv, resolve_icons: bool) -> Vec<Application> {
    let mut offered = Vec::new();
    for file in files {
        if let Some(mut app) = parse_desktop_file(&file.id, &file.body, env, resolve_icons) {
            app.source = file.source.clone();
            app.file = file.path.clone();
            offered.push(app);
        }
    }
    offered.sort_by(|a, b| {
        let na = a.name.to_lowercase();
        let nb = b.name.to_lowercase();
        na.cmp(&nb).then_with(|| a.id.cmp(&b.id))
    });
    offered
}

struct DesktopGroup {
    keys: HashMap<String, String>,
    localized: HashMap<String, HashMap<String, String>>,
}

impl DesktopGroup {
    fn new() -> Self {
        Self {
            keys: HashMap::new(),
            localized: HashMap::new(),
        }
    }

    fn get(&self, key: &str, locales: &[String]) -> String {
        if let Some(by_locale) = self.localized.get(key) {
            for locale in locales {
                if let Some(value) = by_locale.get(locale) {
                    return value.clone();
                }
            }
        }
        self.keys.get(key).cloned().unwrap_or_default()
    }
}

fn desktop_parse_groups(body: &str) -> (Option<DesktopGroup>, HashMap<String, DesktopGroup>) {
    let mut entry: Option<DesktopGroup> = None;
    let mut actions = HashMap::new();
    let mut current: Option<String> = None;
    for line in body.split('\n') {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            let name = &line[1..line.len() - 1];
            if name == "Desktop Entry" {
                if entry.is_none() {
                    entry = Some(DesktopGroup::new());
                }
                current = Some("entry".into());
            } else if let Some(id) = name.strip_prefix("Desktop Action ") {
                actions.insert(id.to_string(), DesktopGroup::new());
                current = Some(format!("action:{id}"));
            } else {
                current = None;
            }
            continue;
        }
        let Some(cur) = current.as_ref() else { continue };
        let Some((key, value)) = line.split_once('=') else { continue };
        let key = key.trim();
        let value = value.trim();
        let group = if cur == "entry" {
            entry.as_mut().unwrap()
        } else {
            let id = cur.trim_start_matches("action:");
            actions.get_mut(id).unwrap()
        };
        if let Some(open) = key.find('[') {
            if open > 0 && key.ends_with(']') {
                let base = &key[..open];
                let locale = &key[open + 1..key.len() - 1];
                group
                    .localized
                    .entry(base.to_string())
                    .or_default()
                    .insert(locale.to_string(), value.to_string());
                continue;
            }
        }
        if key.contains('[') {
            continue;
        }
        group.keys.insert(key.to_string(), value.to_string());
    }
    (entry, actions)
}

pub fn desktop_unescape(value: &str) -> String {
    if !value.contains('\\') {
        return value.to_string();
    }
    let bytes = value.as_bytes();
    let mut out = String::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] != b'\\' || i + 1 == bytes.len() {
            out.push(bytes[i] as char);
            i += 1;
            continue;
        }
        i += 1;
        match bytes[i] {
            b's' => out.push(' '),
            b'n' => out.push('\n'),
            b't' => out.push('\t'),
            b'r' => out.push('\r'),
            b'\\' => out.push('\\'),
            other => {
                out.push('\\');
                out.push(other as char);
            }
        }
        i += 1;
    }
    out
}

pub fn desktop_list(value: &str) -> Vec<String> {
    let mut items = Vec::new();
    let mut current = String::new();
    let bytes = value.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\\' && i + 1 < bytes.len() && bytes[i + 1] == b';' {
            current.push(';');
            i += 2;
            continue;
        }
        if bytes[i] == b';' {
            let item = current.trim();
            if !item.is_empty() {
                items.push(desktop_unescape(item));
            }
            current.clear();
            i += 1;
            continue;
        }
        current.push(bytes[i] as char);
        i += 1;
    }
    let item = current.trim();
    if !item.is_empty() {
        items.push(desktop_unescape(item));
    }
    items
}

pub fn parse_desktop_entry(id: &str, body: &str) -> Option<Application> {
    parse_desktop_file(id, body, &current_app_env(), true)
}

pub fn parse_desktop_file(id: &str, body: &str, env: &AppEnv, resolve_icons: bool) -> Option<Application> {
    let (entry, action_groups) = desktop_parse_groups(body);
    let entry = entry?;
    if entry.keys.get("Type").map(String::as_str) != Some("Application") {
        return None;
    }
    if entry.keys.get("NoDisplay").map(String::as_str) == Some("true")
        || entry.keys.get("Hidden").map(String::as_str) == Some("true")
    {
        return None;
    }
    if !desktop_shown_on(
        entry.keys.get("OnlyShowIn").map(String::as_str).unwrap_or(""),
        entry.keys.get("NotShowIn").map(String::as_str).unwrap_or(""),
        &env.desktops,
    ) {
        return None;
    }
    let try_exec = desktop_unescape(entry.keys.get("TryExec").map(String::as_str).unwrap_or(""));
    if !try_exec.is_empty() && !(env.installed)(&try_exec) {
        return None;
    }
    let name = desktop_unescape(&entry.get("Name", &env.locales));
    let exec_line = entry.keys.get("Exec").cloned().unwrap_or_default();
    if name.is_empty() || exec_line.is_empty() {
        return None;
    }
    let icon = desktop_unescape(&entry.get("Icon", &env.locales));
    let command = desktop_exec_argv(&desktop_unescape(&exec_line), &name, &icon, "");
    if command.is_empty() {
        return None;
    }
    let mut app = Application {
        id: id.to_string(),
        name: name.clone(),
        icon: icon_reference(&icon, resolve_icons),
        exec: command[0].clone(),
        args: command[1..].to_vec(),
        terminal: entry.keys.get("Terminal").map(String::as_str) == Some("true"),
        generic_name: desktop_unescape(&entry.get("GenericName", &env.locales)),
        comment: desktop_unescape(&entry.get("Comment", &env.locales)),
        keywords: desktop_list(&entry.get("Keywords", &env.locales)),
        categories: desktop_list(entry.keys.get("Categories").map(String::as_str).unwrap_or("")),
        working_dir: desktop_unescape(entry.keys.get("Path").map(String::as_str).unwrap_or("")),
        wm_class: desktop_unescape(entry.keys.get("StartupWMClass").map(String::as_str).unwrap_or("")),
        actions: Vec::new(),
        source: String::new(),
        file: String::new(),
    };
    for action_id in desktop_list(entry.keys.get("Actions").map(String::as_str).unwrap_or("")) {
        let Some(group) = action_groups.get(&action_id) else { continue };
        let action_name = desktop_unescape(&group.get("Name", &env.locales));
        let action_exec = desktop_exec_argv(
            &desktop_unescape(group.keys.get("Exec").map(String::as_str).unwrap_or("")),
            &action_name,
            &icon,
            "",
        );
        if action_name.is_empty() || action_exec.is_empty() {
            continue;
        }
        app.actions.push(AppAction {
            id: action_id,
            name: action_name,
            icon: icon_reference(
                &desktop_unescape(group.keys.get("Icon").map(String::as_str).unwrap_or("")),
                resolve_icons,
            ),
            exec: action_exec[0].clone(),
            args: action_exec[1..].to_vec(),
        });
    }
    Some(app)
}

fn desktop_shown_on(only_show_in: &str, not_show_in: &str, desktops: &[String]) -> bool {
    let only = desktop_list(only_show_in);
    if !only.is_empty() && !desktop_any_in(&only, desktops) {
        return false;
    }
    !desktop_any_in(&desktop_list(not_show_in), desktops)
}

fn desktop_any_in(list: &[String], desktops: &[String]) -> bool {
    list.iter().any(|item| desktops.iter().any(|d| d == item))
}

pub fn split_command(line: &str) -> (String, Vec<String>) {
    let argv = desktop_exec_argv(line, "", "", "");
    if argv.is_empty() {
        return (String::new(), Vec::new());
    }
    (argv[0].clone(), argv[1..].to_vec())
}

pub fn desktop_exec_argv(line: &str, name: &str, icon: &str, path: &str) -> Vec<String> {
    let mut args = Vec::new();
    let mut current = String::new();
    let mut started = false;
    let mut in_quote = false;
    let bytes = line.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let c = bytes[i];
        if in_quote && c == b'\\' && i + 1 < bytes.len() && b"\"`$\\".contains(&bytes[i + 1]) {
            current.push(bytes[i + 1] as char);
            i += 2;
            continue;
        }
        if c == b'"' {
            in_quote = !in_quote;
            started = true;
            i += 1;
            continue;
        }
        if !in_quote && (c == b' ' || c == b'\t') {
            if started {
                args.push(current.clone());
            }
            current.clear();
            started = false;
            i += 1;
            continue;
        }
        current.push(c as char);
        started = true;
        i += 1;
    }
    if started {
        args.push(current);
    }
    let mut out = Vec::new();
    for arg in args {
        match arg.as_str() {
            "%i" => {
                if !icon.is_empty() {
                    out.push("--icon".into());
                    out.push(icon.to_string());
                }
            }
            "%f" | "%F" | "%u" | "%U" | "%d" | "%D" | "%n" | "%N" | "%v" | "%m" => {}
            _ => out.push(desktop_field_codes(&arg, name, path)),
        }
    }
    out
}

fn desktop_field_codes(arg: &str, name: &str, path: &str) -> String {
    if !arg.contains('%') {
        return arg.to_string();
    }
    let bytes = arg.as_bytes();
    let mut out = String::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] != b'%' || i + 1 == bytes.len() {
            out.push(bytes[i] as char);
            i += 1;
            continue;
        }
        i += 1;
        match bytes[i] {
            b'%' => out.push('%'),
            b'c' => out.push_str(name),
            b'k' => out.push_str(path),
            b'f' | b'F' | b'u' | b'U' | b'd' | b'D' | b'n' | b'N' | b'v' | b'm' | b'i' => {}
            other => {
                out.push('%');
                out.push(other as char);
            }
        }
        i += 1;
    }
    out
}

fn icon_reference(icon: &str, resolve: bool) -> String {
    if icon.is_empty() || !resolve {
        return icon.to_string();
    }
    if icon.starts_with('/') {
        return format!("file://{icon}");
    }
    let index = build_icon_index();
    let found = resolve_icon_name(icon, &index);
    if !found.is_empty() {
        return format!("file://{found}");
    }
    let lower = icon.to_lowercase();
    for ext in [".png", ".svg", ".xpm"] {
        if lower.ends_with(ext) {
            let stem = &icon[..icon.len() - ext.len()];
            let found = resolve_icon_name(stem, &index);
            if !found.is_empty() {
                return format!("file://{found}");
            }
        }
    }
    icon.to_string()
}

pub fn toren_apps(args: &[String]) -> i32 {
    if !args.is_empty() && args[0] == "defaults" {
        return crate::apps_defaults::apps_defaults(&args[1..]);
    }
    if !args.is_empty() {
        eprintln!("toren apps: takes no arguments");
        return EXIT_USAGE;
    }
    match serde_json::to_string_pretty(&list_applications()) {
        Ok(encoded) => {
            println!("{encoded}");
            EXIT_OK
        }
        Err(err) => {
            eprintln!("toren apps: {err}");
            EXIT_FAIL
        }
    }
}
