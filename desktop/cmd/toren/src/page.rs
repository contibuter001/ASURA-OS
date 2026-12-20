//! `toren page` — scaffold and manage user Settings pages.

use std::collections::HashSet;
use std::fs;
use std::io::Write;
use std::path::Path;

use regex::Regex;
use serde::{Deserialize, Serialize};

use crate::app::app_title_from_id;
use crate::flags::new_flags;
use crate::helpers::{EXIT_FAIL, EXIT_OK, EXIT_USAGE};
use crate::plugin::{plugin_fail, plugin_find_row, plugin_id_ok, plugin_parse, plugin_sorted_files};
use crate::plugin_audit::{page_audit, plugin_print_audit};
use crate::plugin_env::{plugin_copy_tree, plugin_xdg, PluginIo};
use crate::plugin_new::{plugin_marshal_indent, plugin_qml_escape};
use crate::usage::PAGE_USAGE;

const PAGE_NEW_USAGE: &str = "Usage: toren page new <id> [flags]\n\nScaffolds ~/.local/share/toren/hub/pages/<id>/ (Page.qml, schema.js,\nmanifest.json). Page ids may not shadow built-in Settings sections.\n\n  --title T              page title shown in the Yours rail group (default: title-cased <id>)\n  --icon I               material icon name in the rail (default: tune or extension)\n  --for-plugin PLUGIN    bind page controls to a plugin via pluginApi.saveSetting\n  --force                overwrite an existing user page with this id\n  --dry-run              print what would be created without writing anything\n";

pub const PAGE_BUILTIN_SECTIONS: &[&str] = &[
    "desktop-shell",
    "desktop",
    "global",
    "updates",
    "displays",
    "connections",
    "input",
    "cursor",
    "gpu",
    "lockscreen",
    "toren",
    "windowmanager",
    "windows",
    "windowrules",
    "appoverrides",
    "keybinds",
    "performance",
    "session",
    "autostart",
    "environment",
    "fastfetch",
    "addons",
    "agent",
    "ai",
    "about",
    "bar",
    "frame",
    "bar-studio",
    "widgets",
    "launcher",
    "profile",
    "recording",
];

pub fn page_builtin_section(id: &str) -> bool {
    PAGE_BUILTIN_SECTIONS.contains(&id)
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct PageManifest {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub icon: String,
    #[serde(default)]
    pub group: String,
    #[serde(default)]
    pub keywords: Vec<String>,
    #[serde(default, rename = "forPlugin", skip_serializing_if = "String::is_empty")]
    pub for_plugin: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dependencies: Option<PageDependenciesSpec>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct PageDependenciesSpec {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub commands: Vec<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct PageSchemaRow {
    #[serde(rename = "tab")]
    pub tab: String,
    #[serde(rename = "group")]
    pub group: String,
    #[serde(rename = "key")]
    pub key: String,
    #[serde(rename = "ctl")]
    pub ctl: String,
    #[serde(rename = "label")]
    pub label: String,
    #[serde(rename = "desc")]
    pub desc: String,
    #[serde(rename = "def")]
    pub def: serde_json::Value,
    #[serde(rename = "opts", skip_serializing_if = "Vec::is_empty")]
    pub opts: Vec<String>,
    #[serde(rename = "lo", skip_serializing_if = "Option::is_none")]
    pub lo: Option<f64>,
    #[serde(rename = "hi", skip_serializing_if = "Option::is_none")]
    pub hi: Option<f64>,
}

#[derive(Clone, Debug, Serialize)]
pub struct PageListEntry {
    #[serde(rename = "ID")]
    pub id: String,
    #[serde(rename = "Title")]
    pub title: String,
    #[serde(rename = "Icon")]
    pub icon: String,
    #[serde(rename = "Group")]
    pub group: String,
    #[serde(rename = "Keywords")]
    pub keywords: Vec<String>,
    #[serde(rename = "forPlugin", skip_serializing_if = "String::is_empty")]
    pub for_plugin: String,
    #[serde(rename = "Dir")]
    pub dir: String,
    #[serde(rename = "PageFile")]
    pub page_file: String,
    #[serde(rename = "pageUrl")]
    pub page_url: String,
    #[serde(rename = "Rows")]
    pub rows: Vec<serde_json::Value>,
    #[serde(rename = "auditOk")]
    pub audit_ok: bool,
    #[serde(rename = "auditError", skip_serializing_if = "String::is_empty")]
    pub audit_err: String,
}

pub fn user_hub_pages_root() -> String {
    Path::new(&plugin_xdg("XDG_DATA_HOME", ".local/share"))
        .join("toren/hub/pages")
        .to_string_lossy()
        .into()
}

pub fn toren_page(args: &[String]) -> i32 {
    page_dispatch(args, &mut PluginIo::stdio())
}

pub fn page_dispatch(args: &[String], pio: &mut PluginIo) -> i32 {
    if args.is_empty() {
        let _ = write!(pio.err, "{PAGE_USAGE}");
        return EXIT_USAGE;
    }
    match args[0].as_str() {
        "-h" | "--help" | "help" => {
            let _ = write!(pio.out, "{PAGE_USAGE}");
            EXIT_OK
        }
        "new" => page_cmd_new(&args[1..], pio),
        "list" => page_cmd_list(&args[1..], pio),
        "remove" => page_cmd_remove(&args[1..], pio),
        "audit" => page_cmd_audit(&args[1..], pio),
        other => {
            let _ = writeln!(
                pio.err,
                "toren page: unknown subcommand {other:?}\n\n{PAGE_USAGE}"
            );
            EXIT_USAGE
        }
    }
}

fn page_cmd_new(args: &[String], pio: &mut PluginIo) -> i32 {
    if args.len() == 1 && (args[0] == "-h" || args[0] == "--help") {
        let _ = write!(pio.out, "{PAGE_NEW_USAGE}");
        return EXIT_OK;
    }
    let mut set = new_flags();
    set.string("title", "");
    set.string("icon", "");
    set.string("for-plugin", "");
    set.bool("force", false);
    set.bool("dry-run", false);
    let positional = match plugin_parse(&mut set, args) {
        Ok(p) => p,
        Err(code) => {
            if code == EXIT_OK {
                let _ = write!(pio.out, "{PAGE_NEW_USAGE}");
            } else {
                let _ = write!(pio.err, "{PAGE_NEW_USAGE}");
            }
            return code;
        }
    };
    if positional.len() != 1 {
        let _ = write!(pio.err, "{PAGE_NEW_USAGE}");
        return EXIT_USAGE;
    }
    let id = &positional[0];
    if !plugin_id_ok(id) {
        let _ = writeln!(
            pio.err,
            "toren page new: invalid id {id:?} (lowercase letters, digits and dashes, starting with letter or digit)"
        );
        return EXIT_USAGE;
    }
    if page_builtin_section(id) {
        let _ = writeln!(
            pio.err,
            "toren page new: {id:?} is a built-in Settings section and cannot be shadowed"
        );
        return EXIT_FAIL;
    }
    let plugin_id = set.get_string("for-plugin").trim().to_string();
    if !plugin_id.is_empty() && !plugin_id_ok(&plugin_id) {
        let _ = writeln!(pio.err, "toren page new: invalid --for-plugin id {plugin_id:?}");
        return EXIT_USAGE;
    }
    let mut page_title = set.get_string("title").trim().to_string();
    if page_title.is_empty() {
        page_title = app_title_from_id(id);
    }
    let mut page_icon = set.get_string("icon").trim().to_string();
    if page_icon.is_empty() {
        page_icon = if plugin_id.is_empty() {
            "tune".into()
        } else {
            "extension".into()
        };
    }
    let schema_rows = if plugin_id.is_empty() {
        Vec::new()
    } else {
        page_rows_from_plugin(&plugin_id, &page_title)
    };
    let files = match page_scaffold_files(id, &page_title, &page_icon, &plugin_id, &schema_rows) {
        Ok(f) => f,
        Err(err) => {
            let _ = writeln!(pio.err, "toren page new: {err}");
            return EXIT_FAIL;
        }
    };
    let dest_dir = Path::new(&user_hub_pages_root()).join(id);
    if !set.get_bool("force") {
        if let Ok(entries) = fs::read_dir(&dest_dir) {
            if entries.count() > 0 {
                let _ = writeln!(
                    pio.err,
                    "toren page new: {} already exists (pass --force to overwrite)",
                    dest_dir.display()
                );
                return EXIT_FAIL;
            }
        }
    }
    if set.get_bool("dry-run") {
        let _ = writeln!(
            pio.out,
            "dry-run: would scaffold Settings page {id:?} ({page_title}) at {}",
            dest_dir.display()
        );
        for rel in plugin_sorted_files(&files) {
            let path = dest_dir.join(&rel);
            let _ = writeln!(
                pio.out,
                "  would write {} ({} bytes)",
                path.display(),
                files[&rel].len()
            );
        }
        return EXIT_OK;
    }
    for rel in plugin_sorted_files(&files) {
        let path = dest_dir.join(&rel);
        if let Some(parent) = path.parent() {
            if let Err(err) = fs::create_dir_all(parent) {
                let _ = writeln!(pio.err, "toren page new: {err}");
                return EXIT_FAIL;
            }
        }
        if let Err(err) = fs::write(&path, &files[&rel]) {
            let _ = writeln!(pio.err, "toren page new: {err}");
            return EXIT_FAIL;
        }
    }
    let _ = writeln!(
        pio.out,
        "created page {id} ({page_title}) in {}",
        dest_dir.display()
    );
    EXIT_OK
}

#[derive(Deserialize)]
struct PluginRawSetting {
    #[serde(default)]
    key: String,
    #[serde(default, rename = "type")]
    kind: String,
    #[serde(default)]
    label: String,
    #[serde(default)]
    desc: String,
    #[serde(default)]
    group: String,
    #[serde(default)]
    default: serde_json::Value,
    min: Option<f64>,
    max: Option<f64>,
    #[serde(default)]
    options: Vec<serde_json::Value>,
}

fn page_rows_from_plugin(plugin_id: &str, fallback_group: &str) -> Vec<PageSchemaRow> {
    let Some(row) = plugin_find_row(plugin_id) else {
        return Vec::new();
    };
    if row.dir.is_empty() {
        return Vec::new();
    }
    let Ok(raw) = fs::read(Path::new(&row.dir).join("manifest.json")) else {
        return Vec::new();
    };
    let Ok(doc) = serde_json::from_slice::<serde_json::Value>(&raw) else {
        return Vec::new();
    };
    let Some(settings) = doc.pointer("/metadata/settings").and_then(|v| v.as_array()) else {
        return Vec::new();
    };
    if settings.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    for item in settings {
        let Ok(s) = serde_json::from_value::<PluginRawSetting>(item.clone()) else {
            continue;
        };
        if s.key.is_empty() {
            continue;
        }
        let grp = if s.group.is_empty() {
            fallback_group.to_string()
        } else {
            s.group
        };
        let lbl = if s.label.is_empty() {
            s.key.clone()
        } else {
            s.label
        };
        let ctl = match s.kind.as_str() {
            "toggle" => "sw",
            "choice" => "seg",
            "multi" => "multi",
            "int" => "step",
            _ => "text",
        };
        let mut opts = Vec::new();
        for o in s.options {
            match o {
                serde_json::Value::String(v) => opts.push(v),
                serde_json::Value::Object(map) => {
                    if let Some(v) = map.get("value").and_then(|x| x.as_str()) {
                        if !v.is_empty() {
                            opts.push(v.to_string());
                            continue;
                        }
                    }
                    if let Some(v) = map.get("label").and_then(|x| x.as_str()) {
                        if !v.is_empty() {
                            opts.push(v.to_string());
                        }
                    }
                }
                _ => {}
            }
        }
        out.push(PageSchemaRow {
            tab: "General".into(),
            group: grp.to_uppercase(),
            key: s.key,
            ctl: ctl.into(),
            label: lbl,
            desc: s.desc,
            def: s.default,
            opts,
            lo: s.min,
            hi: s.max,
        });
    }
    out
}

pub fn page_scaffold_files(
    id: &str,
    title: &str,
    icon: &str,
    for_plugin: &str,
    rows: &[PageSchemaRow],
) -> Result<std::collections::HashMap<String, Vec<u8>>, String> {
    let mut rows = rows.to_vec();
    if rows.is_empty() {
        if !for_plugin.is_empty() {
            rows.push(PageSchemaRow {
                tab: "General".into(),
                group: title.to_uppercase(),
                key: "showCount".into(),
                ctl: "sw".into(),
                label: "Show counter".into(),
                desc: format!("Persist plugin setting for {for_plugin} via pluginApi.saveSetting"),
                def: serde_json::json!(true),
                opts: Vec::new(),
                lo: None,
                hi: None,
            });
        } else {
            rows.push(PageSchemaRow {
                tab: "General".into(),
                group: title.to_uppercase(),
                key: "enabled".into(),
                ctl: "sw".into(),
                label: "Enable feature".into(),
                desc: format!("Toggle sample setting on {title}"),
                def: serde_json::json!(true),
                opts: Vec::new(),
                lo: None,
                hi: None,
            });
            rows.push(PageSchemaRow {
                tab: "General".into(),
                group: title.to_uppercase(),
                key: "mode".into(),
                ctl: "seg".into(),
                label: "Preset".into(),
                desc: "Pick an option using the Settings segmented control".into(),
                def: serde_json::json!("Balanced"),
                opts: vec!["Minimal".into(), "Balanced".into(), "Full".into()],
                lo: None,
                hi: None,
            });
        }
    }
    let mut keywords = vec![id.to_string(), title.to_lowercase(), "yours".into()];
    if !for_plugin.is_empty() {
        keywords.push(for_plugin.to_string());
        keywords.push("plugin".into());
    }
    let manifest = PageManifest {
        id: id.to_string(),
        title: title.to_string(),
        icon: icon.to_string(),
        group: "Yours".into(),
        keywords,
        for_plugin: for_plugin.to_string(),
        dependencies: None,
    };
    let manifest_bytes = plugin_marshal_indent(&manifest)?;
    let rows_json = serde_json::to_string_pretty(&rows).map_err(|e| e.to_string())?;
    let schema_body = format!(".pragma library\n\nvar rows = {rows_json};\n");
    let page_qml = if for_plugin.is_empty() {
        page_standalone_qml_template(id, title)
    } else {
        page_plugin_qml_template(id, title, for_plugin)
    };
    let mut files = std::collections::HashMap::new();
    files.insert("manifest.json".into(), manifest_bytes);
    files.insert("schema.js".into(), schema_body.into_bytes());
    files.insert("Page.qml".into(), page_qml.into_bytes());
    Ok(files)
}

fn page_standalone_qml_template(id: &str, title: &str) -> String {
    let esc_title = plugin_qml_escape(title);
    let esc_id = plugin_qml_escape(id);
    format!(
        r#"import QtQuick
import Quickshell
import qs.Ui
import qs.Ui.Singletons
import "schema.js" as Schema

// User Settings page ({esc_id}): receives only qs.Ui controls + Tokens via ui.
Item {{
    id: pg

    property var ui
    property var controls
    property string query: ""

    property var draft: {{
        var init = {{}};
        for (var i = 0; i < Schema.rows.length; i++)
            init[Schema.rows[i].key] = Schema.rows[i].def;
        return init;
    }}

    function valueFor(r) {{
        return pg.draft[r.key] !== undefined ? pg.draft[r.key] : r.def;
    }}

    function updateKey(key, value) {{
        var next = Object.assign({{}}, pg.draft);
        next[key] = value;
        pg.draft = next;
    }}

    Flickable {{
        anchors.fill: parent
        contentWidth: width
        contentHeight: bodyCol.implicitHeight + Tokens.s6
        clip: true

        Column {{
            id: bodyCol
            anchors.horizontalCenter: parent.horizontalCenter
            width: Math.min(parent.width, Tokens.px(860))
            spacing: Tokens.s4

            Text {{
                text: "{esc_title}"
                color: Tokens.ink
                font.family: Tokens.display
                font.pixelSize: Tokens.px(22)
                font.weight: Font.Bold
            }}

            SettingCard {{
                width: parent.width
                title: "{}"
                collapsible: false

                Repeater {{
                    model: Schema.rows
                    SettingRow {{
                        required property var modelData
                        required property int index
                        width: parent.width
                        divider: index > 0
                        label: modelData.label
                        desc: modelData.desc || ""
                        visible: pg.query === "" || (modelData.label + " " + (modelData.desc || "") + " " + modelData.key).toLowerCase().indexOf(pg.query.toLowerCase()) >= 0

                        Sw {{
                            visible: modelData.ctl === "sw"
                            anchors.verticalCenter: parent.verticalCenter
                            checked: pg.valueFor(modelData) === true
                            onToggled: v => pg.updateKey(modelData.key, v)
                        }}

                        Seg {{
                            visible: modelData.ctl === "seg"
                            anchors.verticalCenter: parent.verticalCenter
                            options: modelData.opts || []
                            current: String(pg.valueFor(modelData) || "")
                            onChose: v => pg.updateKey(modelData.key, v)
                        }}
                    }}
                }}
            }}
        }}
    }}
}}
"#,
        esc_title.to_uppercase()
    )
}

fn page_plugin_qml_template(id: &str, title: &str, plugin_id: &str) -> String {
    let esc_title = plugin_qml_escape(title);
    let esc_id = plugin_qml_escape(id);
    let esc_plugin = plugin_qml_escape(plugin_id);
    format!(
        r#"import QtQuick
import Quickshell
import qs.Ui
import qs.Ui.Singletons
import "schema.js" as Schema

// Settings page ({esc_id}) bound to plugin "{esc_plugin}" via pluginApi.
Item {{
    id: pg

    property var ui
    property var controls
    property var pluginApi
    property string query: ""

    readonly property var settings: pg.pluginApi ? (pg.pluginApi.pluginSettings || ({{}})) : ({{}})

    function valueFor(r) {{
        if (pg.settings && pg.settings[r.key] !== undefined)
            return pg.settings[r.key];
        return r.def;
    }}

    function saveValue(key, value) {{
        if (pg.pluginApi && typeof pg.pluginApi.saveSetting === "function")
            pg.pluginApi.saveSetting(key, value);
    }}

    Flickable {{
        anchors.fill: parent
        contentWidth: width
        contentHeight: bodyCol.implicitHeight + Tokens.s6
        clip: true

        Column {{
            id: bodyCol
            anchors.horizontalCenter: parent.horizontalCenter
            width: Math.min(parent.width, Tokens.px(860))
            spacing: Tokens.s4

            Text {{
                text: "{esc_title}"
                color: Tokens.ink
                font.family: Tokens.display
                font.pixelSize: Tokens.px(22)
                font.weight: Font.Bold
            }}

            SettingCard {{
                width: parent.width
                title: "{}"
                collapsible: false

                Repeater {{
                    model: Schema.rows
                    SettingRow {{
                        required property var modelData
                        required property int index
                        width: parent.width
                        divider: index > 0
                        label: modelData.label
                        desc: modelData.desc || ""
                        visible: pg.query === "" || (modelData.label + " " + (modelData.desc || "") + " " + modelData.key).toLowerCase().indexOf(pg.query.toLowerCase()) >= 0

                        Sw {{
                            visible: modelData.ctl === "sw"
                            anchors.verticalCenter: parent.verticalCenter
                            checked: pg.valueFor(modelData) === true
                            onToggled: v => pg.saveValue(modelData.key, v)
                        }}

                        Seg {{
                            visible: modelData.ctl === "seg"
                            anchors.verticalCenter: parent.verticalCenter
                            options: modelData.opts || []
                            current: String(pg.valueFor(modelData) || "")
                            onChose: v => pg.saveValue(modelData.key, v)
                        }}

                        Step {{
                            visible: modelData.ctl === "step"
                            anchors.verticalCenter: parent.verticalCenter
                            value: Number(pg.valueFor(modelData) || 0)
                            from: modelData.lo !== undefined ? Number(modelData.lo) : 0
                            to: modelData.hi !== undefined ? Number(modelData.hi) : 100
                            onModified: v => pg.saveValue(modelData.key, v)
                        }}

                        Field {{
                            visible: modelData.ctl !== "sw" && modelData.ctl !== "seg" && modelData.ctl !== "step"
                            width: Tokens.px(200)
                            anchors.verticalCenter: parent.verticalCenter
                            text: String(pg.valueFor(modelData) !== undefined ? pg.valueFor(modelData) : "")
                            onCommitted: v => pg.saveValue(modelData.key, v)
                        }}
                    }}
                }}
            }}
        }}
    }}
}}
"#,
        esc_title.to_uppercase()
    )
}

fn page_read_schema_rows(dir: &str) -> Vec<serde_json::Value> {
    let Ok(raw) = fs::read(Path::new(dir).join("schema.js")) else {
        return Vec::new();
    };
    let re = Regex::new(r"(?s)var\s+rows\s*=\s*(\[.*\])").unwrap();
    let text = String::from_utf8_lossy(&raw);
    let Some(caps) = re.captures(&text) else {
        return Vec::new();
    };
    serde_json::from_str(&caps[1]).unwrap_or_default()
}

pub fn page_collect_entries() -> Result<Vec<PageListEntry>, String> {
    let root = user_hub_pages_root();
    let pattern = format!("{root}/*/manifest.json");
    let mut matches: Vec<_> = glob::glob(&pattern)
        .map_err(|e| e.to_string())?
        .filter_map(|p| p.ok())
        .collect();
    matches.sort();
    let mut entries = Vec::new();
    for m_path in matches {
        let dir = m_path.parent().unwrap_or(Path::new(".")).to_path_buf();
        let dir_id = dir
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        let Ok(raw) = fs::read(&m_path) else {
            continue;
        };
        let mut m: PageManifest = match serde_json::from_slice(&raw) {
            Ok(m) => m,
            Err(_) => {
                entries.push(PageListEntry {
                    id: dir_id.clone(),
                    title: app_title_from_id(&dir_id),
                    icon: "error".into(),
                    group: "Yours".into(),
                    keywords: Vec::new(),
                    for_plugin: String::new(),
                    dir: dir.to_string_lossy().into(),
                    page_file: dir.join("Page.qml").to_string_lossy().into(),
                    page_url: format!("file://{}", dir.join("Page.qml").display()),
                    rows: Vec::new(),
                    audit_ok: false,
                    audit_err: "invalid manifest.json".into(),
                });
                continue;
            }
        };
        if m.id.is_empty() {
            m.id = dir_id;
        }
        if page_builtin_section(&m.id) {
            continue;
        }
        if m.title.is_empty() {
            m.title = app_title_from_id(&m.id);
        }
        if m.icon.is_empty() {
            m.icon = "tune".into();
        }
        if m.group.is_empty() {
            m.group = "Yours".into();
        }
        let page_file = dir.join("Page.qml");
        let audit_res = page_audit(&dir.to_string_lossy(), &HashSet::new());
        let mut audit_ok = audit_res.blocking.is_empty();
        let mut audit_err = String::new();
        if !audit_ok {
            audit_err = audit_res.blocking[0].message.clone();
        } else if fs::metadata(&page_file).is_err() {
            audit_ok = false;
            audit_err = "missing Page.qml".into();
        }
        entries.push(PageListEntry {
            id: m.id,
            title: m.title,
            icon: m.icon,
            group: "Yours".into(),
            keywords: m.keywords,
            for_plugin: m.for_plugin,
            dir: dir.to_string_lossy().into(),
            page_file: page_file.to_string_lossy().into(),
            page_url: format!("file://{}", page_file.display()),
            rows: page_read_schema_rows(&dir.to_string_lossy()),
            audit_ok,
            audit_err,
        });
    }
    Ok(entries)
}

fn page_cmd_list(args: &[String], pio: &mut PluginIo) -> i32 {
    let mut set = new_flags();
    set.bool("json", false);
    if let Err(code) = plugin_parse(&mut set, args) {
        return code;
    }
    let entries = match page_collect_entries() {
        Ok(e) => e,
        Err(err) => {
            let _ = writeln!(pio.err, "toren page list: {err}");
            return EXIT_FAIL;
        }
    };
    if set.get_bool("json") {
        if let Ok(body) = serde_json::to_string(&entries) {
            let _ = writeln!(pio.out, "{body}");
        }
        return EXIT_OK;
    }
    if entries.is_empty() {
        let _ = writeln!(pio.out, "no user Settings pages installed");
        return EXIT_OK;
    }
    for e in entries {
        let status = if e.audit_ok {
            "ok".into()
        } else {
            format!("blocked: {}", e.audit_err)
        };
        let plugin_note = if e.for_plugin.is_empty() {
            String::new()
        } else {
            format!("  plugin:{}", e.for_plugin)
        };
        let _ = writeln!(
            pio.out,
            "{:<20} {:<22} {:<8}{}  {}",
            e.id, e.title, status, plugin_note, e.dir
        );
    }
    EXIT_OK
}

fn page_cmd_remove(args: &[String], pio: &mut PluginIo) -> i32 {
    let mut set = new_flags();
    let positional = match plugin_parse(&mut set, args) {
        Ok(p) => p,
        Err(code) => return code,
    };
    if positional.len() != 1 {
        let _ = writeln!(pio.err, "usage: toren page remove <id>");
        return EXIT_USAGE;
    }
    let id = &positional[0];
    if !plugin_id_ok(id) {
        let _ = writeln!(pio.err, "toren page remove: invalid id {id:?}");
        return EXIT_USAGE;
    }
    let dir = Path::new(&user_hub_pages_root()).join(id);
    if fs::metadata(dir.join("manifest.json")).is_err() {
        let _ = writeln!(
            pio.err,
            "toren page remove: user page {id:?} not found under {}",
            user_hub_pages_root()
        );
        return EXIT_FAIL;
    }
    if let Err(err) = fs::remove_dir_all(&dir) {
        let _ = writeln!(pio.err, "toren page remove: {err}");
        return EXIT_FAIL;
    }
    let _ = writeln!(pio.out, "removed page {id}");
    EXIT_OK
}

fn page_cmd_audit(args: &[String], pio: &mut PluginIo) -> i32 {
    let mut set = new_flags();
    set.bool("json", false);
    set.string("allow", "");
    let positional = match plugin_parse(&mut set, args) {
        Ok(p) => p,
        Err(code) => return code,
    };
    if positional.len() != 1 {
        let _ = writeln!(
            pio.err,
            "usage: toren page audit <dir-or-id> [--json] [--allow RULE,...]"
        );
        return EXIT_USAGE;
    }
    let target = &positional[0];
    let mut dir = target.clone();
    if fs::metadata(target).map(|m| m.is_dir()).unwrap_or(false) {
        // keep
    } else {
        let cand = Path::new(&user_hub_pages_root()).join(target);
        if cand.is_dir() {
            dir = cand.to_string_lossy().into();
        }
    }
    let mut allow = HashSet::new();
    for rule in set.get_string("allow").split(',') {
        let rule = rule.trim();
        if !rule.is_empty() {
            allow.insert(rule.to_string());
        }
    }
    let res = page_audit(&dir, &allow);
    plugin_print_audit(&mut pio.out, &res, set.get_bool("json"));
    if !res.blocking.is_empty() {
        return plugin_fail(
            pio,
            "page audit",
            &format!("{} blocking finding(s)", res.blocking.len()),
        );
    }
    EXIT_OK
}

pub fn plugin_sync_bundled_page(
    plugin_dir: &str,
    plugin_id: &str,
    allow_findings: bool,
) -> Result<(), String> {
    let hub_dir = Path::new(plugin_dir).join("hub");
    let m_path = hub_dir.join("manifest.json");
    let Ok(raw) = fs::read(&m_path) else {
        return Ok(());
    };
    let mut m: PageManifest =
        serde_json::from_slice(&raw).map_err(|e| format!("invalid hub/manifest.json: {e}"))?;
    if m.id.is_empty() {
        m.id = plugin_id.to_string();
    }
    if !plugin_id_ok(&m.id) || page_builtin_section(&m.id) {
        return Err(format!(
            "page id {:?} is invalid or shadows a built-in section",
            m.id
        ));
    }
    let res = page_audit(&hub_dir.to_string_lossy(), &HashSet::new());
    if !res.blocking.is_empty() && !allow_findings {
        return Err(format!(
            "{} blocking audit finding(s) in hub/",
            res.blocking.len()
        ));
    }
    if m.for_plugin.is_empty() {
        m.for_plugin = plugin_id.to_string();
    }
    let dest_dir = Path::new(&user_hub_pages_root()).join(&m.id);
    fs::create_dir_all(&dest_dir).map_err(|e| e.to_string())?;
    if let Err(err) = plugin_copy_tree(&hub_dir.to_string_lossy(), &dest_dir.to_string_lossy()) {
        let _ = fs::remove_dir_all(&dest_dir);
        return Err(err);
    }
    Ok(())
}

pub fn plugin_remove_bundled_pages(plugin_id: &str) {
    let pattern = format!("{}/*/manifest.json", user_hub_pages_root());
    let Ok(paths) = glob::glob(&pattern) else {
        return;
    };
    for m_path in paths.flatten() {
        let Ok(raw) = fs::read(&m_path) else {
            continue;
        };
        if let Ok(m) = serde_json::from_slice::<PageManifest>(&raw) {
            if m.for_plugin == plugin_id {
                if let Some(dir) = m_path.parent() {
                    let _ = fs::remove_dir_all(dir);
                }
            }
        }
    }
}
