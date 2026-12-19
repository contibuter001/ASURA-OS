//! `toren plugin new` — scaffold a plugin from the embedded template.

use std::collections::HashMap;
use std::env;
use std::fs;
use std::io::Write;
use std::path::Path;

use serde::Serialize;

use crate::flags::FlagSet;
use crate::helpers::{EXIT_FAIL, EXIT_OK, EXIT_USAGE};
use crate::page::{page_builtin_section, page_scaffold_files, PageSchemaRow};
use crate::plugin::{
    plugin_fail, plugin_host_flag, plugin_id_ok, plugin_parse, plugin_reserved_ids,
    plugin_sorted_files,
};
use crate::plugin_env::{
    plugin_commit_as, plugin_git, plugin_has, plugin_home, plugin_output, plugin_split_author,
    PluginIo,
};

const PLUGIN_NEW_USAGE: &str = "Usage: toren plugin new <id> [flags]\n\nScaffolds a working demo plugin into\n$(xdg-user-dir DOCUMENTS)/toren-plugins/<id> (or ~/toren-plugins/<id>),\ngit-inits it and commits it as the author. The id is lowercase letters, digits\nand dashes.\n\n  --bar | --desktop | --popout   the host to build for (default --bar, which also\n                                 adds a panel)\n  --name NAME                    display name (default: the id, title-cased)\n  --author \"Name <mail>\"         author (default: your git identity)\n  --to DIR                       scaffold into DIR instead\n  --with-page                    also scaffold a Settings page under hub/\n  --dry-run                      list what would be written; write nothing\n";

const TEMPLATE_FILES: &[(&str, &str)] = &[
    ("AGENTS.md", include_str!("../plugin_template/AGENTS.md")),
    ("CLAUDE.md", include_str!("../plugin_template/CLAUDE.md")),
    (
        "LICENSE.template",
        include_str!("../plugin_template/LICENSE.template"),
    ),
    ("README.md", include_str!("../plugin_template/README.md")),
    ("gitignore", include_str!("../plugin_template/gitignore")),
    (
        "service/Main.qml",
        include_str!("../plugin_template/service/Main.qml"),
    ),
    (
        "content/Widget.qml",
        include_str!("../plugin_template/content/Widget.qml"),
    ),
    (
        "content/Panel.qml",
        include_str!("../plugin_template/content/Panel.qml"),
    ),
];

pub fn plugin_cmd_new(args: &[String], pio: &mut PluginIo) -> i32 {
    let mut set = FlagSet::new();
    set.bool("bar", false);
    set.bool("desktop", false);
    set.bool("popout", false);
    set.string("name", "");
    set.string("author", "");
    set.string("to", "");
    set.bool("with-page", false);
    set.bool("dry-run", false);
    let positional = match plugin_parse(&mut set, args) {
        Ok(p) => p,
        Err(code) => return code,
    };
    if positional.len() != 1 {
        let _ = write!(pio.err, "{PLUGIN_NEW_USAGE}");
        return EXIT_USAGE;
    }
    let id = positional[0].clone();
    let mut host = match plugin_host_flag(
        set.get_bool("bar"),
        set.get_bool("desktop"),
        set.get_bool("popout"),
    ) {
        Ok(h) => h,
        Err(err) => {
            let _ = writeln!(pio.err, "toren plugin new: {err}");
            return EXIT_USAGE;
        }
    };
    if host.is_empty() {
        host = "topbarGlyph".into();
    }
    if !plugin_id_ok(&id) {
        let _ = writeln!(
            pio.err,
            "toren plugin new: id {id:?} must be lowercase letters, digits and dashes, not starting with a dash"
        );
        return EXIT_USAGE;
    }
    if plugin_reserved_ids().contains(&id) {
        let _ = writeln!(
            pio.err,
            "toren plugin new: {id:?} is a reserved built-in widget id; choose another"
        );
        return EXIT_USAGE;
    }
    let mut name = set.get_string("name");
    if name.is_empty() {
        name = plugin_title_from_id(&id);
    }
    let mut author = set.get_string("author");
    if author.is_empty() {
        author = plugin_default_author();
    }
    if name.contains(['\r', '\n']) || author.contains(['\r', '\n']) {
        let _ = writeln!(pio.err, "toren plugin new: the name and author are one line each");
        return EXIT_USAGE;
    }
    let mut dir = set.get_string("to");
    if dir.is_empty() {
        dir = Path::new(&plugin_author_root())
            .join(&id)
            .to_string_lossy()
            .into();
    }
    if let Ok(entries) = fs::read_dir(&dir) {
        if entries.count() > 0 {
            let _ = writeln!(
                pio.err,
                "toren plugin new: {dir} already exists and is not empty"
            );
            return EXIT_FAIL;
        }
    }
    let is_bar = host == "topbarGlyph";
    let files = match plugin_scaffold_files_with(
        &id,
        &name,
        &author,
        &host,
        is_bar,
        set.get_bool("with-page"),
    ) {
        Ok(f) => f,
        Err(err) => return plugin_fail(pio, "new", &err),
    };
    if set.get_bool("dry-run") {
        let _ = writeln!(pio.out, "would scaffold {id} at {dir} ({host})");
        for rel in plugin_sorted_files(&files) {
            let _ = writeln!(pio.out, "  {rel:<26} {:>5} bytes", files[&rel].len());
        }
        let _ = writeln!(pio.out, "  {:<26}", "assets/");
        return EXIT_OK;
    }
    if let Err(err) = plugin_write_scaffold(&dir, &files) {
        return plugin_fail(pio, "new", &err);
    }
    plugin_git_init(&dir, &author);
    plugin_print_next_steps(pio, &id, &dir, is_bar);
    EXIT_OK
}

pub fn plugin_scaffold_files(
    id: &str,
    name: &str,
    author: &str,
    host: &str,
    bar: bool,
) -> Result<HashMap<String, Vec<u8>>, String> {
    plugin_scaffold_files_with(id, name, author, host, bar, false)
}

pub fn plugin_scaffold_files_with(
    id: &str,
    name: &str,
    author: &str,
    host: &str,
    bar: bool,
    with_page: bool,
) -> Result<HashMap<String, Vec<u8>>, String> {
    let (author_name, _) = plugin_split_author(author);
    let year = current_year().to_string();
    let mut files = HashMap::new();
    for (rel, body) in TEMPLATE_FILES {
        if !bar && *rel == "content/Panel.qml" {
            continue;
        }
        let qml = rel.ends_with(".qml");
        let replaced = if qml {
            body.replace("{{ID}}", id)
                .replace("{{NAME}}", &plugin_qml_escape(name))
                .replace("{{AUTHOR}}", &plugin_qml_escape(author))
                .replace("{{AUTHORNAME}}", &plugin_qml_escape(&author_name))
                .replace("{{YEAR}}", &year)
                .replace("{{HOST}}", host)
        } else {
            body.replace("{{ID}}", id)
                .replace("{{NAME}}", name)
                .replace("{{AUTHOR}}", author)
                .replace("{{AUTHORNAME}}", &author_name)
                .replace("{{YEAR}}", &year)
                .replace("{{HOST}}", host)
        };
        let dest = match *rel {
            "gitignore" => ".gitignore",
            "LICENSE.template" => "LICENSE",
            other => other,
        };
        files.insert(dest.to_string(), replaced.into_bytes());
    }
    files.insert(
        "manifest.json".into(),
        plugin_manifest_json_with(id, name, author, host, bar, with_page)?,
    );
    if with_page {
        let mut page_id = id.to_string();
        if page_builtin_section(&page_id) {
            page_id = format!("{id}-plugin");
        }
        let page_files = page_scaffold_files(
            &page_id,
            name,
            "extension",
            id,
            &[PageSchemaRow {
                tab: "General".into(),
                group: name.to_uppercase(),
                key: "showCount".into(),
                ctl: "sw".into(),
                label: "Show the tick count".into(),
                desc: "Show the live tick counter beside the bar mark".into(),
                def: serde_json::json!(true),
                opts: Vec::new(),
                lo: None,
                hi: None,
            }],
        )?;
        for (rel, content) in page_files {
            files.insert(format!("hub/{rel}"), content);
        }
    }
    Ok(files)
}

pub fn plugin_qml_escape(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

pub fn plugin_write_scaffold(dir: &str, files: &HashMap<String, Vec<u8>>) -> Result<(), String> {
    for rel in plugin_sorted_files(files) {
        let dest = Path::new(dir).join(&rel);
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        fs::write(&dest, &files[&rel]).map_err(|e| e.to_string())?;
    }
    fs::create_dir_all(Path::new(dir).join("assets")).map_err(|e| e.to_string())?;
    Ok(())
}

pub fn plugin_scaffold(
    dir: &str,
    id: &str,
    name: &str,
    author: &str,
    host: &str,
    bar: bool,
) -> Result<(), String> {
    let files = plugin_scaffold_files(id, name, author, host, bar)?;
    plugin_write_scaffold(dir, &files)
}

#[derive(Serialize)]
struct EntryPoints {
    main: String,
    content: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    panel: String,
    #[serde(rename = "hubPage", skip_serializing_if = "String::is_empty")]
    hub_page: String,
}

#[derive(Serialize)]
struct PanelSpec {
    width: i32,
}

#[derive(Serialize)]
struct CapSpec {
    densities: Vec<String>,
}

#[derive(Serialize)]
struct DepSpec {
    commands: Vec<String>,
}

#[derive(Serialize)]
struct SettingSpec {
    key: String,
    #[serde(rename = "type")]
    kind: String,
    label: String,
    group: String,
    default: serde_json::Value,
}

#[derive(Serialize)]
struct MetaSpec {
    settings: Vec<SettingSpec>,
}

#[derive(Serialize)]
struct ManifestOut {
    id: String,
    name: String,
    version: String,
    author: String,
    description: String,
    license: String,
    official: bool,
    hosts: Vec<String>,
    #[serde(rename = "entryPoints")]
    entry_points: EntryPoints,
    #[serde(skip_serializing_if = "Option::is_none")]
    panel: Option<PanelSpec>,
    files: Vec<String>,
    capabilities: CapSpec,
    defaults: serde_json::Map<String, serde_json::Value>,
    dependencies: DepSpec,
    metadata: MetaSpec,
}

pub fn plugin_manifest_json_with(
    id: &str,
    name: &str,
    author: &str,
    host: &str,
    bar: bool,
    with_page: bool,
) -> Result<Vec<u8>, String> {
    let mut defaults = serde_json::Map::new();
    defaults.insert("host".into(), serde_json::json!(host));
    defaults.insert("label".into(), serde_json::json!(name));
    let mut manifest = ManifestOut {
        id: id.into(),
        name: name.into(),
        version: "0.1.0".into(),
        author: author.into(),
        description: format!("{name} is a Toren shell plugin."),
        license: "MIT".into(),
        official: false,
        hosts: vec![host.into()],
        entry_points: EntryPoints {
            main: "service/Main.qml".into(),
            content: "content/Widget.qml".into(),
            panel: String::new(),
            hub_page: String::new(),
        },
        panel: None,
        files: Vec::new(),
        capabilities: CapSpec {
            densities: plugin_densities_for(host),
        },
        defaults,
        dependencies: DepSpec {
            commands: Vec::new(),
        },
        metadata: MetaSpec {
            settings: vec![SettingSpec {
                key: "showCount".into(),
                kind: "toggle".into(),
                label: "Show the tick count".into(),
                group: name.into(),
                default: serde_json::json!(true),
            }],
        },
    };
    if bar {
        manifest.entry_points.panel = "content/Panel.qml".into();
        manifest.panel = Some(PanelSpec { width: 320 });
    }
    if with_page {
        manifest.entry_points.hub_page = "hub/Page.qml".into();
        manifest.files.extend([
            "hub/Page.qml".into(),
            "hub/schema.js".into(),
            "hub/manifest.json".into(),
        ]);
    }
    plugin_marshal_indent(&manifest)
}

fn plugin_densities_for(host: &str) -> Vec<String> {
    match host {
        "topbarGlyph" => vec!["glyph".into(), "compact".into()],
        "desktopWidget" => vec!["compact".into(), "full".into()],
        _ => vec!["compact".into()],
    }
}

pub fn plugin_marshal_indent<T: Serialize>(v: &T) -> Result<Vec<u8>, String> {
    let mut body = serde_json::to_vec_pretty(v).map_err(|e| e.to_string())?;
    body.push(b'\n');
    Ok(body)
}

pub fn plugin_author_root() -> String {
    if plugin_has("xdg-user-dir") {
        if let Ok(out) = plugin_output("xdg-user-dir", &["DOCUMENTS"]) {
            let dir = out.trim();
            if !dir.is_empty() && dir != plugin_home() {
                return Path::new(dir).join("toren-plugins").to_string_lossy().into();
            }
        }
    }
    Path::new(&plugin_home())
        .join("toren-plugins")
        .to_string_lossy()
        .into()
}

pub fn plugin_title_from_id(id: &str) -> String {
    id.split('-')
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

pub fn plugin_default_author() -> String {
    let mut name = String::new();
    let mut mail = String::new();
    if plugin_has("git") {
        name = plugin_git(".", &["config", "user.name"]).unwrap_or_default();
        mail = plugin_git(".", &["config", "user.email"]).unwrap_or_default();
    }
    name = name.trim().to_string();
    mail = mail.trim().to_string();
    if !name.is_empty() && !mail.is_empty() {
        return format!("{name} <{mail}>");
    }
    if !name.is_empty() {
        return name;
    }
    if let Ok(user) = env::var("USER") {
        if !user.is_empty() {
            return user;
        }
    }
    "toren".into()
}

pub fn plugin_git_init(dir: &str, author: &str) {
    if !plugin_has("git") {
        return;
    }
    if plugin_git(dir, &["init", "-q"]).is_err() {
        return;
    }
    let _ = plugin_git(dir, &["add", "-A"]);
    let _ = plugin_commit_as(dir, author, "Initial plugin scaffold");
}

fn plugin_print_next_steps(pio: &mut PluginIo, id: &str, dir: &str, bar: bool) {
    let _ = writeln!(pio.out, "{} {id} at {dir}\n", pio.green("scaffolded"));
    let _ = writeln!(pio.out, "Next steps:");
    let mut edit = "  1. edit:    service/Main.qml, content/Widget.qml".to_string();
    if bar {
        edit.push_str(", content/Panel.qml");
    }
    let _ = writeln!(pio.out, "{edit}");
    let _ = writeln!(
        pio.out,
        "  2. capture assets/preview-widget.png (see README.md), then list it in manifest files"
    );
    let _ = writeln!(pio.out, "  3. check:   toren plugin audit {dir}");
    if bar {
        let _ = writeln!(pio.out, "  4. install: toren plugin install {dir} --bar --yes");
        let _ = writeln!(
            pio.out,
            "     then find it on the bar, and on the bar's Community page"
        );
    } else {
        let _ = writeln!(pio.out, "  4. install: toren plugin install {dir} --yes");
        let _ = writeln!(
            pio.out,
            "     then turn it on: toren plugin enable {id} --desktop|--popout"
        );
    }
}

fn current_year() -> i32 {
    unsafe {
        let t = libc::time(std::ptr::null_mut());
        let mut tm: libc::tm = std::mem::zeroed();
        libc::localtime_r(&t, &mut tm);
        tm.tm_year + 1900
    }
}
