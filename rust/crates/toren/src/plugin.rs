//! `toren plugin` — scaffold, audit, install, list, enable, remove.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::Command;

use regex::Regex;
use serde::Serialize;

use crate::flags::FlagSet;
use crate::helpers::{EXIT_FAIL, EXIT_OK, EXIT_USAGE};
use crate::page::{plugin_remove_bundled_pages, plugin_sync_bundled_page};
use crate::plugin_audit::{plugin_audit, plugin_print_audit};
use crate::plugin_builtin::{plugin_builtin_by_id, plugin_builtin_root, PLUGIN_BUILTIN_LIST};
use crate::plugin_catalog::{plugin_cmd_catalog, plugin_cmd_clone, plugin_cmd_update};
use crate::plugin_env::{
    plugin_config_file, plugin_copy_tree, plugin_data_root, plugin_dev_dirs, plugin_exists,
    plugin_first_symlink, plugin_has, plugin_mkdir_temp, plugin_place, plugin_tail, PluginIo,
};
use crate::plugin_hosts::{plugin_host_kinds, plugin_known_host};
use crate::plugin_new::plugin_cmd_new;
use crate::usage::PLUGIN_USAGE;

const PLUGIN_BUILTIN_IDS: &[&str] = &[
    "launcher",
    "workspaces",
    "status",
    "memory",
    "cpu",
    "volume",
    "ai",
    "clock",
    "media",
    "quick",
    "network",
    "battery",
    "brightness",
    "power",
    "bluetooth",
    "cputemp",
    "gpu",
    "storage",
    "layout",
];

const PLUGIN_CATALOGUE_REL: &str = "modules/bar/barstyles/controlbar/core/widgets.json";

#[derive(Clone, Debug)]
pub struct PluginManifest {
    pub id: String,
    pub name: String,
    pub version: String,
    pub hosts: Vec<String>,
}

#[derive(Clone, Debug, Default)]
pub struct PluginState {
    pub enabled: bool,
    pub host: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct PluginRow {
    pub id: String,
    pub name: String,
    pub version: String,
    pub hosts: Vec<String>,
    pub dir: String,
    pub enabled: bool,
    pub host: String,
    pub source: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub capabilities: Option<serde_json::Value>,
}

pub fn plugin_id_ok(id: &str) -> bool {
    Regex::new(r"^[a-z0-9][a-z0-9-]*$")
        .unwrap()
        .is_match(id)
}

pub fn plugin_sorted_files(files: &HashMap<String, Vec<u8>>) -> Vec<String> {
    let mut names: Vec<String> = files.keys().cloned().collect();
    names.sort();
    names
}

pub fn plugin_parse(set: &mut FlagSet, args: &[String]) -> Result<Vec<String>, i32> {
    if args.iter().any(|a| a == "-h" || a == "--help") {
        return Err(EXIT_OK);
    }
    crate::flags::parse_flags(set, args).map_err(|_| EXIT_USAGE)
}

pub fn plugin_fail(pio: &mut PluginIo, verb: &str, err: &str) -> i32 {
    let _ = writeln!(pio.err, "toren plugin {verb}: {err}");
    EXIT_FAIL
}

pub fn toren_plugin(args: &[String]) -> i32 {
    plugin_dispatch(args, &mut PluginIo::stdio())
}

pub fn plugin_dispatch(args: &[String], pio: &mut PluginIo) -> i32 {
    if args.is_empty() {
        let _ = write!(pio.err, "{PLUGIN_USAGE}");
        return EXIT_USAGE;
    }
    match args[0].as_str() {
        "-h" | "--help" | "help" => {
            let _ = write!(pio.out, "{PLUGIN_USAGE}");
            EXIT_OK
        }
        "new" => plugin_cmd_new(&args[1..], pio),
        "audit" | "validate" => plugin_cmd_audit(&args[1..], pio),
        "install" | "add" => plugin_cmd_install(&args[1..], pio),
        "enable" => plugin_cmd_enable(&args[1..], pio),
        "disable" => plugin_cmd_disable(&args[1..], pio),
        "remove" => plugin_cmd_remove(&args[1..], pio),
        "list" => plugin_cmd_list(&args[1..], pio),
        "catalog" => plugin_cmd_catalog(&args[1..], pio),
        "clone" => plugin_cmd_clone(&args[1..], pio),
        "update" => plugin_cmd_update(&args[1..], pio),
        other => {
            let _ = write!(
                pio.err,
                "toren plugin: unknown command {other:?}\n\n{PLUGIN_USAGE}"
            );
            EXIT_USAGE
        }
    }
}

fn plugin_catalogue_path() -> String {
    let installed = Path::new("/usr/share/toren/shell")
        .join(PLUGIN_CATALOGUE_REL)
        .to_string_lossy()
        .into_owned();
    if plugin_exists(&installed) {
        return installed;
    }
    let legacy = "/usr/share/toren/shell/modules/bar/barstyles/qsbar/core/widgets.json";
    if plugin_exists(legacy) {
        return legacy.into();
    }
    if let Ok(mut dir) = std::env::current_dir() {
        for _ in 0..6 {
            let path = dir.join("shell").join(PLUGIN_CATALOGUE_REL);
            if plugin_exists(&path.to_string_lossy()) {
                return path.to_string_lossy().into();
            }
            if !dir.pop() {
                break;
            }
        }
    }
    installed
}

pub fn plugin_reserved_ids() -> HashSet<String> {
    let mut reserved = HashSet::new();
    for builtin in PLUGIN_BUILTIN_LIST {
        reserved.insert(builtin.id.to_string());
    }
    if let Ok(body) = fs::read(plugin_catalogue_path()) {
        if let Ok(catalogue) = serde_json::from_slice::<Vec<serde_json::Value>>(&body) {
            for widget in catalogue {
                if let Some(id) = widget.get("id").and_then(|v| v.as_str()) {
                    if !id.is_empty() {
                        reserved.insert(id.to_string());
                    }
                }
            }
        }
    }
    for id in PLUGIN_BUILTIN_IDS {
        reserved.insert((*id).to_string());
    }
    reserved
}

pub fn plugin_safe_rel(p: &str) -> bool {
    if p.is_empty() || Path::new(p).is_absolute() {
        return false;
    }
    let mut parts: Vec<&str> = Vec::new();
    for part in p.split('/') {
        if part.is_empty() || part == "." {
            continue;
        }
        if part == ".." {
            if parts.pop().is_none() {
                return false;
            }
        } else {
            parts.push(part);
        }
    }
    !parts.is_empty()
}

fn plugin_same_path(a: &str, b: &str) -> bool {
    let Ok(abs_a) = fs::canonicalize(a).or_else(|_| std::path::absolute(a)) else {
        return false;
    };
    let Ok(abs_b) = fs::canonicalize(b).or_else(|_| std::path::absolute(b)) else {
        return false;
    };
    abs_a == abs_b
}

pub fn plugin_validate_manifest(
    dir: &str,
    reserved: &HashSet<String>,
) -> Result<PluginManifest, String> {
    let body = fs::read(Path::new(dir).join("manifest.json"))
        .map_err(|_| format!("no manifest.json in {dir}"))?;
    let raw: serde_json::Value = serde_json::from_slice(&body)
        .map_err(|e| format!("manifest.json is not valid JSON: {e}"))?;
    let id = raw.get("id").and_then(|v| v.as_str()).unwrap_or("").to_string();
    let name = raw
        .get("name")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let version = raw
        .get("version")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let hosts: Vec<String> = raw
        .get("hosts")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|h| h.as_str().map(|s| s.to_string()))
                .collect()
        })
        .unwrap_or_default();
    let main = raw
        .pointer("/entryPoints/main")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let content = raw
        .pointer("/entryPoints/content")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let interfaces = raw.get("interfaces").cloned().unwrap_or(serde_json::json!({}));
    if !plugin_id_ok(&id) {
        return Err(format!(
            "manifest id {id:?} must be lowercase letters, digits and dashes"
        ));
    }
    if reserved.contains(&id) {
        let builtin_dir = Path::new(&plugin_builtin_root()).join(&id);
        let is_builtin = plugin_builtin_by_id(&id).is_some()
            && plugin_same_path(dir, &builtin_dir.to_string_lossy());
        if !is_builtin {
            return Err(format!("{id:?} is a reserved built-in widget id"));
        }
    }
    if name.trim().is_empty() {
        return Err("manifest is missing a name".into());
    }
    if version.trim().is_empty() {
        return Err("manifest is missing a version".into());
    }
    if hosts.is_empty() {
        return Err("manifest declares no hosts".into());
    }
    for host in &hosts {
        if !plugin_known_host(host) {
            return Err(format!(
                "unknown host {host:?} (allowed: framePopout, desktopWidget, topbarGlyph, slot:bar, slot:background, slot:lock, slot:launcher, slot:notifications, slot:osd, slot:session, panel, overlay)"
            ));
        }
        if plugin_host_kinds(host) != "legacy"
            && interfaces
                .get(host)
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .is_empty()
        {
            return Err(format!("host {host} needs an interfaces entry with a version"));
        }
    }
    for (label, p) in [("entryPoints.main", main.as_str()), ("entryPoints.content", content.as_str())]
    {
        if !plugin_safe_rel(p) {
            return Err(format!("{label} {p:?} must be a relative path with no .."));
        }
        if !plugin_exists(&Path::new(dir).join(p).to_string_lossy()) {
            return Err(format!("{label} {p:?} does not exist in the plugin"));
        }
    }
    let link = plugin_first_symlink(dir)?;
    if !link.is_empty() {
        return Err(format!(
            "plugin contains a symlink ({link}); symlinks are not allowed"
        ));
    }
    Ok(PluginManifest {
        id,
        name,
        version,
        hosts,
    })
}

pub fn plugin_contains(list: &[String], want: &str) -> bool {
    list.iter().any(|item| item == want)
}

pub fn plugin_read_manifest_map(path: &str) -> serde_json::Map<String, serde_json::Value> {
    let Ok(body) = fs::read(path) else {
        return serde_json::Map::new();
    };
    match serde_json::from_slice::<serde_json::Value>(&body) {
        Ok(serde_json::Value::Object(map)) => map,
        _ => serde_json::Map::new(),
    }
}

pub fn plugin_string(m: &serde_json::Map<String, serde_json::Value>, key: &str) -> String {
    m.get(key)
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string()
}

pub fn plugin_strings(m: &serde_json::Map<String, serde_json::Value>, key: &str) -> Vec<String> {
    m.get(key)
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|i| i.as_str().map(|s| s.to_string()))
                .collect()
        })
        .unwrap_or_default()
}

pub fn plugin_read_state() -> HashMap<String, PluginState> {
    let mut out = HashMap::new();
    let Ok(body) = fs::read(plugin_config_file()) else {
        return out;
    };
    let Ok(raw) = serde_json::from_slice::<serde_json::Value>(&body) else {
        return out;
    };
    let Some(map) = raw.as_object() else {
        return out;
    };
    for (id, value) in map {
        let Some(entry) = value.as_object() else {
            continue;
        };
        out.insert(
            id.clone(),
            PluginState {
                enabled: entry
                    .get("enabled")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false),
                host: entry
                    .get("host")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string(),
            },
        );
    }
    out
}

pub fn plugin_list_rows() -> Vec<PluginRow> {
    let state = plugin_read_state();
    let mut rows = Vec::new();
    let mut seen = HashSet::new();
    let mut scan = |root: &str, source: &str| {
        let Ok(entries) = fs::read_dir(root) else {
            return;
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') {
                continue;
            }
            let dir = Path::new(root).join(&name);
            let manifest = plugin_read_manifest_map(&dir.join("manifest.json").to_string_lossy());
            let id = plugin_string(&manifest, "id");
            if id.is_empty() || !seen.insert(id.clone()) {
                continue;
            }
            let mut display = plugin_string(&manifest, "name");
            if display.is_empty() {
                display = id.clone();
            }
            let st = state.get(&id).cloned().unwrap_or_default();
            rows.push(PluginRow {
                id,
                name: display,
                version: plugin_string(&manifest, "version"),
                hosts: plugin_strings(&manifest, "hosts"),
                dir: dir.to_string_lossy().into(),
                enabled: st.enabled,
                host: st.host,
                source: source.to_string(),
                capabilities: manifest.get("capabilities").cloned(),
            });
        }
    };
    for dir in plugin_dev_dirs() {
        scan(&dir, "dev");
    }
    scan(&plugin_data_root(), "installed");
    rows
}

pub fn plugin_find_row(id: &str) -> Option<PluginRow> {
    plugin_list_rows().into_iter().find(|row| row.id == id)
}

const PLUGIN_LIST_USAGE: &str = "Usage: toren plugin list [flags]\n\nLists the plugins on this machine: the ones installed under\n~/.local/share/toren/plugins and any in ASURA_PLUGINS_DIR, with whether each\nis on and where.\n\n  --json   machine-readable, with each plugin's declared capabilities\n";

fn plugin_cmd_list(args: &[String], pio: &mut PluginIo) -> i32 {
    let mut set = FlagSet::new();
    set.bool("json", false);
    if let Err(code) = plugin_parse(&mut set, args) {
        if code == EXIT_OK {
            let _ = write!(pio.out, "{PLUGIN_LIST_USAGE}");
        }
        return code;
    }
    let rows = plugin_list_rows();
    if set.get_bool("json") {
        if let Ok(body) = serde_json::to_string(&rows) {
            let _ = writeln!(pio.out, "{body}");
        }
        return EXIT_OK;
    }
    if rows.is_empty() {
        let _ = writeln!(pio.out, "no plugins installed");
        return EXIT_OK;
    }
    for row in rows {
        let state = if row.enabled {
            format!("on:{}", row.host)
        } else {
            "off".into()
        };
        let _ = writeln!(
            pio.out,
            "{:<20} {:<10} {:<9} {:<16} {}",
            row.id,
            row.version,
            row.source,
            state,
            row.hosts.join(",")
        );
    }
    EXIT_OK
}

const PLUGIN_AUDIT_USAGE: &str = "Usage: toren plugin audit <dir> [flags]\n\nChecks a plugin's manifest and runs the static security audit over its tree.\nEach finding prints as \"rule  path:line  message\". A blocking finding makes the\ncommand exit 1 and makes \"install\" refuse; a warning never does.\n\n  --json            the findings as JSON\n  --allow RULE,...  treat the named blocking rules as warnings for this run\n";

fn plugin_cmd_audit(args: &[String], pio: &mut PluginIo) -> i32 {
    let mut set = FlagSet::new();
    set.bool("json", false);
    set.string("allow", "");
    let positional = match plugin_parse(&mut set, args) {
        Ok(p) => p,
        Err(code) => {
            if code == EXIT_OK {
                let _ = write!(pio.out, "{PLUGIN_AUDIT_USAGE}");
            }
            return code;
        }
    };
    if positional.len() != 1 {
        let _ = write!(pio.err, "{PLUGIN_AUDIT_USAGE}");
        return EXIT_USAGE;
    }
    let mut allow = HashSet::new();
    for rule in set.get_string("allow").split(',') {
        let rule = rule.trim();
        if !rule.is_empty() {
            allow.insert(rule.to_string());
        }
    }
    let manifest_err = plugin_validate_manifest(&positional[0], &plugin_reserved_ids()).err();
    let result = plugin_audit(&positional[0], &allow);
    plugin_print_audit(&mut pio.out, &result, set.get_bool("json"));
    if let Some(err) = manifest_err {
        return plugin_fail(pio, "audit", &err);
    }
    if !result.blocking.is_empty() {
        return plugin_fail(
            pio,
            "audit",
            &format!(
                "{} blocking finding(s); fix them or re-run with --allow",
                result.blocking.len()
            ),
        );
    }
    EXIT_OK
}

const PLUGIN_INSTALL_USAGE: &str = "Usage: toren plugin install <git-url|dir> [flags]\n\nFetches a plugin (clones a git URL, or copies a folder), checks its manifest,\naudits it, and installs it into ~/.local/share/toren/plugins/<id>. Nothing from\nthe plugin is executed.\n\nA plugin runs unsandboxed inside your shell with your permissions: install only\nplugins you trust. Install does not turn a plugin on unless you pass --bar.\n\n  --bar              turn it on, as a bar glyph\n  --yes, -y          do not ask for confirmation\n  --allow-findings   install despite blocking audit findings\n";

fn plugin_cmd_install(args: &[String], pio: &mut PluginIo) -> i32 {
    let mut set = FlagSet::new();
    set.bool("bar", false);
    set.bool("yes", false);
    set.bool("y", false);
    set.bool("allow-findings", false);
    let positional = match plugin_parse(&mut set, args) {
        Ok(p) => p,
        Err(code) => {
            if code == EXIT_OK {
                let _ = write!(pio.out, "{PLUGIN_INSTALL_USAGE}");
            }
            return code;
        }
    };
    if positional.len() != 1 {
        let _ = write!(pio.err, "{PLUGIN_INSTALL_USAGE}");
        return EXIT_USAGE;
    }
    match plugin_install(
        pio,
        &positional[0],
        set.get_bool("bar"),
        set.get_bool("yes") || set.get_bool("y"),
        set.get_bool("allow-findings"),
    ) {
        Ok(()) => EXIT_OK,
        Err(err) => plugin_fail(pio, "install", &err),
    }
}

pub fn plugin_install(
    pio: &mut PluginIo,
    source: &str,
    bar: bool,
    yes: bool,
    allow_findings: bool,
) -> Result<(), String> {
    let local = plugin_exists(&Path::new(source).join("manifest.json").to_string_lossy());
    if !local && !plugin_has("git") {
        return Err("git is required to install a plugin from a URL".into());
    }
    let _ = writeln!(
        pio.out,
        "{}",
        pio.amber("Warning: a plugin runs unsandboxed inside your shell, with your")
    );
    let _ = writeln!(
        pio.out,
        "{}",
        pio.amber("permissions. Only install plugins you trust.")
    );
    let verb = if local { "Copy" } else { "Clone" };
    if !yes && !pio.confirm(&format!("{verb} and install {source}?")) {
        return Err("aborted".into());
    }
    let staging = plugin_mkdir_temp("toren-plugin-staging-")?;
    let src = Path::new(&staging).join("src");
    let result = (|| {
        if local {
            plugin_copy_tree(source, &src.to_string_lossy())
                .map_err(|e| format!("copy failed: {e}"))?;
        } else {
            let output = Command::new("git")
                .args(["clone", "--depth", "1", "--", source, &src.to_string_lossy()])
                .env("GIT_TERMINAL_PROMPT", "0")
                .output()
                .map_err(|e| e.to_string())?;
            if !output.status.success() {
                let combined = format!(
                    "{}{}",
                    String::from_utf8_lossy(&output.stdout),
                    String::from_utf8_lossy(&output.stderr)
                );
                return Err(format!(
                    "clone failed: {}",
                    plugin_tail(&combined, "clone failed")
                ));
            }
            let _ = fs::remove_dir_all(src.join(".git"));
        }
        let manifest = plugin_validate_manifest(&src.to_string_lossy(), &plugin_reserved_ids())?;
        let audit = plugin_audit(&src.to_string_lossy(), &HashSet::new());
        if !audit.blocking.is_empty() || !audit.warnings.is_empty() {
            plugin_print_audit(&mut pio.out, &audit, false);
        }
        if !audit.blocking.is_empty() && !allow_findings {
            return Err(format!(
                "{} blocking audit finding(s); fix them or re-run with --allow-findings",
                audit.blocking.len()
            ));
        }
        let dest = Path::new(&plugin_data_root()).join(&manifest.id);
        if plugin_exists(&dest.to_string_lossy()) {
            return Err(format!(
                "plugin {:?} is already installed (remove it first)",
                manifest.id
            ));
        }
        if let Err(err) = plugin_copy_tree(&src.to_string_lossy(), &dest.to_string_lossy()) {
            let _ = fs::remove_dir_all(&dest);
            return Err(err);
        }
        if let Err(err) =
            plugin_sync_bundled_page(&dest.to_string_lossy(), &manifest.id, allow_findings)
        {
            let _ = writeln!(
                pio.err,
                "toren plugin install: bundled Settings page skipped: {err}"
            );
        }
        let _ = writeln!(
            pio.out,
            "{} {} ({}) -> {}",
            pio.green("installed"),
            manifest.name,
            manifest.version,
            dest.display()
        );
        if bar {
            if !plugin_contains(&manifest.hosts, "topbarGlyph") {
                return Err(format!(
                    "{} does not declare the topbarGlyph host, so it cannot go on the bar",
                    manifest.id
                ));
            }
            plugin_turn_on(&manifest.id, "topbarGlyph")?;
            let _ = writeln!(pio.out, "{} on the bar", pio.green("enabled"));
        }
        Ok(())
    })();
    let _ = fs::remove_dir_all(&staging);
    result
}

pub fn plugin_turn_on(id: &str, host: &str) -> Result<(), String> {
    plugin_place(&[id, "enabled", "true"])?;
    plugin_place(&[id, "host", host])
}

pub fn plugin_host_flag(bar: bool, desktop: bool, popout: bool) -> Result<String, String> {
    let mut host = String::new();
    let mut count = 0;
    for (on, name) in [
        (bar, "topbarGlyph"),
        (desktop, "desktopWidget"),
        (popout, "framePopout"),
    ] {
        if on {
            host = name.into();
            count += 1;
        }
    }
    if count > 1 {
        return Err("choose one of --bar, --desktop, --popout".into());
    }
    Ok(host)
}

const PLUGIN_ENABLE_USAGE: &str = "Usage: toren plugin enable <id> [flags]\n\nTurns an installed plugin on. Without a host flag it goes where its manifest\ndefaults say.\n\n  --bar | --desktop | --popout   where to put it (a host the plugin declares)\n  --slot S                     put it on a desktop-piece slot\n  --panel                      put it on the panel host\n  --overlay                    put it on the overlay host\n";

fn plugin_cmd_enable(args: &[String], pio: &mut PluginIo) -> i32 {
    let mut set = FlagSet::new();
    set.bool("bar", false);
    set.bool("desktop", false);
    set.bool("popout", false);
    set.string("slot", "");
    set.bool("panel", false);
    set.bool("overlay", false);
    let positional = match plugin_parse(&mut set, args) {
        Ok(p) => p,
        Err(code) => {
            if code == EXIT_OK {
                let _ = write!(pio.out, "{PLUGIN_ENABLE_USAGE}");
            }
            return code;
        }
    };
    if positional.len() != 1 {
        let _ = write!(pio.err, "{PLUGIN_ENABLE_USAGE}");
        return EXIT_USAGE;
    }
    let mut host = match plugin_host_flag(
        set.get_bool("bar"),
        set.get_bool("desktop"),
        set.get_bool("popout"),
    ) {
        Ok(h) => h,
        Err(err) => {
            let _ = writeln!(pio.err, "toren plugin enable: {err}");
            return EXIT_USAGE;
        }
    };
    if !set.get_string("slot").is_empty() {
        host = set.get_string("slot");
    } else if set.get_bool("panel") {
        host = "panel".into();
    } else if set.get_bool("overlay") {
        host = "overlay".into();
    }
    let Some((row, _)) = crate::plugin_catalog::plugin_find_plugin(&positional[0]) else {
        return plugin_fail(
            pio,
            "enable",
            &format!(
                "plugin {:?} is not installed (toren plugin list)",
                positional[0]
            ),
        );
    };
    if !host.is_empty() && !plugin_contains(&row.hosts, &host) {
        return plugin_fail(
            pio,
            "enable",
            &format!(
                "{} does not declare the {host} host (it declares: {})",
                row.id,
                row.hosts.join(", ")
            ),
        );
    }
    if row.source != "builtin" && !row.dir.is_empty() {
        if let Err(err) = plugin_validate_manifest(&row.dir, &plugin_reserved_ids()) {
            return plugin_fail(pio, "enable", &err);
        }
        let audit = plugin_audit(&row.dir, &HashSet::new());
        if !audit.blocking.is_empty() {
            return plugin_fail(
                pio,
                "enable",
                &format!(
                    "{} blocking audit finding(s); fix them or re-run with --allow-findings",
                    audit.blocking.len()
                ),
            );
        }
    }
    let placed = if !host.is_empty() && plugin_host_kinds(&host) == "slot" {
        crate::plugin_catalog::plugin_swap_slot(&row.id, &host)
    } else {
        plugin_turn_on(&row.id, &host)
    };
    if let Err(err) = placed {
        return plugin_fail(pio, "enable", &err);
    }
    let _ = writeln!(pio.out, "{} {}", pio.green("enabled"), row.id);
    EXIT_OK
}

const PLUGIN_DISABLE_USAGE: &str = "Usage: toren plugin disable <id>\n\nTurns a plugin off. Its placement and settings are kept, so enabling it again\nputs it back where it was.\n";

fn plugin_cmd_disable(args: &[String], pio: &mut PluginIo) -> i32 {
    let mut set = FlagSet::new();
    let positional = match plugin_parse(&mut set, args) {
        Ok(p) => p,
        Err(code) => {
            if code == EXIT_OK {
                let _ = write!(pio.out, "{PLUGIN_DISABLE_USAGE}");
            }
            return code;
        }
    };
    if positional.len() != 1 {
        let _ = write!(pio.err, "{PLUGIN_DISABLE_USAGE}");
        return EXIT_USAGE;
    }
    let id = &positional[0];
    if crate::plugin_catalog::plugin_find_plugin(id).is_none() {
        return plugin_fail(
            pio,
            "disable",
            &format!("plugin {id:?} is not installed or placed (toren plugin list)"),
        );
    }
    if let Err(err) = plugin_place(&[id, "enabled", "false"]) {
        return plugin_fail(pio, "disable", &err);
    }
    let _ = writeln!(pio.out, "{} {id}", pio.green("disabled"));
    EXIT_OK
}

const PLUGIN_REMOVE_USAGE: &str = "Usage: toren plugin remove <id>\n\nUninstalls a plugin from ~/.local/share/toren/plugins and drops its placement,\nso the shell stops loading it. Its state and cache directories are left alone.\n";

fn plugin_cmd_remove(args: &[String], pio: &mut PluginIo) -> i32 {
    let mut set = FlagSet::new();
    let positional = match plugin_parse(&mut set, args) {
        Ok(p) => p,
        Err(code) => {
            if code == EXIT_OK {
                let _ = write!(pio.out, "{PLUGIN_REMOVE_USAGE}");
            }
            return code;
        }
    };
    if positional.len() != 1 {
        let _ = write!(pio.err, "{PLUGIN_REMOVE_USAGE}");
        return EXIT_USAGE;
    }
    let id = &positional[0];
    if !plugin_id_ok(id) {
        return plugin_fail(pio, "remove", &format!("{id:?} is not a plugin id"));
    }
    let dest = Path::new(&plugin_data_root()).join(id);
    let info = match fs::symlink_metadata(&dest) {
        Ok(info) => info,
        Err(_) => {
            return plugin_fail(pio, "remove", &format!("plugin {id:?} is not installed"));
        }
    };
    let removed = if info.file_type().is_symlink() {
        fs::remove_file(&dest)
    } else {
        fs::remove_dir_all(&dest)
    };
    if let Err(err) = removed {
        return plugin_fail(pio, "remove", &err.to_string());
    }
    plugin_remove_bundled_pages(id);
    if let Err(err) = plugin_place(&[id, "forget"]) {
        let _ = writeln!(
            pio.err,
            "toren plugin remove: its placement was not cleared: {err}"
        );
    }
    let _ = writeln!(pio.out, "{} {id}", pio.green("removed"));
    EXIT_OK
}
