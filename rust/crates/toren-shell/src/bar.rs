//! Agent-facing bar/dock control surface: `toren-shell bar ...` and `dock ...`.
//! Layout lives in shell.json (`qsbar.layout`); mutations go through the settings store.

use crate::daemon::Daemon;
use crate::paths::{shell_root, toren_config_dir};
use crate::support::matugen_data_home;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

pub const BAR_CLI_VERBS: &[&str] = &[
    "list", "catalog", "move", "show", "hide", "set", "position", "form", "defaults", "settings",
];

pub fn is_bar_cli_verb(v: &str) -> bool {
    BAR_CLI_VERBS.contains(&v)
}

const BAR_FORMS: &[&str] = &["full", "fit", "dock", "notch", "islands"];
const DOCK_EDGES: &[&str] = &["auto", "top", "bottom", "left", "right"];

fn shipped_off(key: &str) -> bool {
    matches!(key, "claude" | "power" | "bluetooth")
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct CatalogWidget {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub gid: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub gloss: String,
    #[serde(default)]
    pub category: String,
    #[serde(default)]
    pub desc: String,
    #[serde(default, rename = "visKey")]
    pub vis_key: String,
    #[serde(default)]
    pub settings: Vec<CatalogSetting>,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct CatalogSetting {
    #[serde(default)]
    pub key: String,
    #[serde(default, rename = "type")]
    pub typ: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub options: Vec<String>,
    #[serde(default)]
    pub min: Option<i64>,
    #[serde(default)]
    pub max: Option<i64>,
    #[serde(default, rename = "visKey")]
    pub vis_key: Option<bool>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BarLayout {
    #[serde(default)]
    pub version: i32,
    #[serde(default)]
    pub left: Vec<String>,
    #[serde(default)]
    pub center: Vec<String>,
    #[serde(default)]
    pub right: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct KnownWidget {
    pub id: String,
    pub section: String,
}

#[derive(Clone, Debug, Default)]
pub struct Placement {
    pub has_index: bool,
    pub index: i32,
    pub before: String,
    pub after: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListRow {
    pub id: String,
    pub label: String,
    pub kind: String,
    pub section: String,
    pub index: i32,
    pub shown: bool,
}

#[derive(Clone, Debug)]
pub struct WidgetMeta {
    pub label: String,
    pub kind: String,
    pub shown: bool,
}

#[derive(Clone, Debug)]
pub struct PluginInfo {
    pub id: String,
    pub dir: String,
    pub manifest: Map<String, Value>,
}

#[derive(Clone, Debug, Default)]
struct PluginState {
    enabled: bool,
    host: String,
}

pub fn shipped_layout() -> BarLayout {
    BarLayout {
        version: 1,
        left: vec!["launcher".into(), "workspaces".into()],
        center: vec!["clock".into()],
        right: vec![
            "media".into(),
            "ai".into(),
            "cpu".into(),
            "cputemp".into(),
            "memory".into(),
            "storage".into(),
            "gpu".into(),
            "volume".into(),
            "brightness".into(),
            "network".into(),
            "bluetooth".into(),
            "battery".into(),
            "power".into(),
            "status".into(),
            "quick".into(),
            "layout".into(),
        ],
    }
}

pub fn layout_defaults(cat: &[CatalogWidget]) -> BarLayout {
    let ids: HashSet<&str> = cat.iter().map(|w| w.id.as_str()).collect();
    let filter = |xs: Vec<String>| xs.into_iter().filter(|id| ids.contains(id.as_str())).collect();
    let ship = shipped_layout();
    BarLayout {
        version: 1,
        left: filter(ship.left),
        center: filter(ship.center),
        right: filter(ship.right),
    }
}

pub fn visibility_defaults(cat: &[CatalogWidget]) -> HashMap<String, bool> {
    let mut out = HashMap::new();
    for w in cat {
        if !w.vis_key.is_empty() {
            out.insert(w.vis_key.clone(), !shipped_off(&w.vis_key));
        }
        for s in &w.settings {
            if s.vis_key == Some(true) {
                out.insert(s.key.clone(), !shipped_off(&s.key));
            }
        }
    }
    out
}

fn remove_id(ids: &[String], id: &str) -> Vec<String> {
    ids.iter().filter(|x| x.as_str() != id).cloned().collect()
}

fn index_of(ids: &[String], id: &str) -> i32 {
    ids.iter().position(|x| x == id).map(|i| i as i32).unwrap_or(-1)
}

fn insert_at(ids: &[String], mut idx: i32, id: &str) -> Vec<String> {
    if idx < 0 {
        idx = 0;
    }
    if idx as usize > ids.len() {
        idx = ids.len() as i32;
    }
    let idx = idx as usize;
    let mut out = Vec::with_capacity(ids.len() + 1);
    out.extend_from_slice(&ids[..idx]);
    out.push(id.to_string());
    out.extend_from_slice(&ids[idx..]);
    out
}

fn valid_section(s: &str) -> bool {
    s == "left" || s == "center" || s == "right"
}

pub fn layout_move(
    l: &BarLayout,
    id: &str,
    section: &str,
    p: &Placement,
) -> Result<BarLayout, String> {
    if !valid_section(section) {
        return Err(format!("unknown section {section:?}"));
    }
    let mut out = BarLayout {
        version: l.version,
        left: remove_id(&l.left, id),
        center: remove_id(&l.center, id),
        right: remove_id(&l.right, id),
    };
    if out.version == 0 {
        out.version = 1;
    }
    let mut target = match section {
        "left" => out.left.clone(),
        "center" => out.center.clone(),
        _ => out.right.clone(),
    };
    let mut idx = target.len() as i32;
    if !p.before.is_empty() {
        let i = index_of(&target, &p.before);
        if i < 0 {
            return Err(format!("unknown anchor {:?} in section {section}", p.before));
        }
        idx = i;
    } else if !p.after.is_empty() {
        let i = index_of(&target, &p.after);
        if i < 0 {
            return Err(format!("unknown anchor {:?} in section {section}", p.after));
        }
        idx = i + 1;
    } else if p.has_index {
        idx = p.index;
    }
    target = insert_at(&target, idx, id);
    match section {
        "left" => out.left = target,
        "center" => out.center = target,
        _ => out.right = target,
    }
    Ok(out)
}

pub fn normalize_layout(l: &BarLayout, known: &[KnownWidget]) -> BarLayout {
    let mut section_of = HashMap::new();
    let mut order = Vec::new();
    for k in known {
        if !section_of.contains_key(&k.id) {
            order.push(k.id.clone());
        }
        let sec = if valid_section(&k.section) {
            k.section.clone()
        } else {
            "right".into()
        };
        section_of.insert(k.id.clone(), sec);
    }
    let mut seen = HashSet::new();
    let mut keep = |ids: &[String]| {
        let mut out = Vec::new();
        for id in ids {
            if seen.contains(id) || !section_of.contains_key(id) {
                continue;
            }
            seen.insert(id.clone());
            out.push(id.clone());
        }
        out
    };
    let mut out = BarLayout {
        version: l.version,
        left: keep(&l.left),
        center: keep(&l.center),
        right: keep(&l.right),
    };
    if out.version == 0 {
        out.version = 1;
    }
    for id in order {
        if seen.contains(&id) {
            continue;
        }
        seen.insert(id.clone());
        match section_of.get(&id).map(|s| s.as_str()).unwrap_or("right") {
            "left" => out.left.push(id),
            "center" => out.center.push(id),
            _ => out.right.push(id),
        }
    }
    out
}

pub fn bar_list_rows(l: &BarLayout, meta: &HashMap<String, WidgetMeta>) -> Vec<ListRow> {
    let mut rows = Vec::new();
    let mut add = |section: &str, ids: &[String]| {
        for (i, id) in ids.iter().enumerate() {
            let Some(md) = meta.get(id) else {
                continue;
            };
            rows.push(ListRow {
                id: id.clone(),
                label: md.label.clone(),
                kind: md.kind.clone(),
                section: section.to_string(),
                index: i as i32,
                shown: md.shown,
            });
        }
    };
    add("left", &l.left);
    add("center", &l.center);
    add("right", &l.right);
    rows
}

fn shell_catalog_path() -> PathBuf {
    let root = PathBuf::from(shell_root());
    let p = root.join("modules/bar/barstyles/controlbar/core/widgets.json");
    if p.exists() {
        return p;
    }
    root.join("modules/bar/barstyles/qsbar/core/widgets.json")
}

pub fn load_catalog(path: &Path) -> Result<Vec<CatalogWidget>, String> {
    let b = fs::read(path).map_err(|_| format!("catalogue not found at {}", path.display()))?;
    serde_json::from_slice(&b).map_err(|e| format!("parse catalogue: {e}"))
}

fn plugins_place_tool() -> String {
    if let Ok(d) = std::env::var("ASURA_SHELL_DIR") {
        if !d.is_empty() {
            return PathBuf::from(d)
                .join("plugins")
                .join("toren-plugins-place")
                .to_string_lossy()
                .into_owned();
        }
    }
    "toren-plugins-place".into()
}

pub fn load_installed_plugins() -> Vec<PluginInfo> {
    let mut dirs = Vec::new();
    if let Ok(pd) = std::env::var("ASURA_PLUGINS_DIR") {
        for d in pd.split(':') {
            if !d.is_empty() {
                dirs.push(PathBuf::from(d));
            }
        }
    }
    dirs.push(matugen_data_home().join("toren").join("plugins"));
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for dir in dirs {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for e in entries.flatten() {
            if !e.path().is_dir() {
                continue;
            }
            let Ok(b) = fs::read(e.path().join("manifest.json")) else {
                continue;
            };
            let Ok(Value::Object(m)) = serde_json::from_slice::<Value>(&b) else {
                continue;
            };
            let id = m.get("id").and_then(|v| v.as_str()).unwrap_or("").to_string();
            if id.is_empty() || seen.contains(&id) {
                continue;
            }
            seen.insert(id.clone());
            out.push(PluginInfo {
                id,
                dir: e.path().to_string_lossy().into_owned(),
                manifest: m,
            });
        }
    }
    out
}

fn plugin_hosts(p: &PluginInfo) -> Vec<String> {
    to_string_slice(p.manifest.get("hosts"))
}

pub fn bar_capable_plugins(all: Vec<PluginInfo>) -> Vec<PluginInfo> {
    all.into_iter()
        .filter(|p| plugin_hosts(p).iter().any(|h| h == "topbarGlyph"))
        .collect()
}

fn load_plugins_state() -> HashMap<String, PluginState> {
    let mut out = HashMap::new();
    let Ok(b) = fs::read(toren_config_dir().join("plugins.json")) else {
        return out;
    };
    let Ok(Value::Object(raw)) = serde_json::from_slice::<Value>(&b) else {
        return out;
    };
    for (id, v) in raw {
        let Some(m) = v.as_object() else {
            continue;
        };
        out.insert(
            id,
            PluginState {
                enabled: m.get("enabled").and_then(|v| v.as_bool()).unwrap_or(false),
                host: m
                    .get("host")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string(),
            },
        );
    }
    out
}

impl PluginInfo {
    fn name(&self) -> String {
        self.manifest
            .get("name")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .unwrap_or(&self.id)
            .to_string()
    }
    fn desc(&self) -> String {
        self.manifest
            .get("description")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string()
    }
    fn version(&self) -> String {
        self.manifest
            .get("version")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string()
    }
    fn author(&self) -> String {
        self.manifest
            .get("author")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string()
    }
    fn official(&self) -> bool {
        self.manifest
            .get("official")
            .and_then(|v| v.as_bool())
            .unwrap_or(false)
    }
    fn default_section(&self) -> String {
        let Some(d) = self.manifest.get("defaults").and_then(|v| v.as_object()) else {
            return "right".into();
        };
        let Some(bar) = d.get("bar").and_then(|v| v.as_object()) else {
            return "right".into();
        };
        if let Some(s) = bar.get("section").and_then(|v| v.as_str()) {
            if valid_section(s) {
                return s.to_string();
            }
        }
        "right".into()
    }
    fn settings_list(&self) -> Vec<Value> {
        self.manifest
            .get("metadata")
            .and_then(|v| v.get("settings"))
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default()
    }
    fn setting(&self, key: &str) -> Option<Map<String, Value>> {
        for s in self.settings_list() {
            if let Some(m) = s.as_object() {
                if m.get("key").and_then(|v| v.as_str()) == Some(key) {
                    return Some(m.clone());
                }
            }
        }
        None
    }
}

fn known_widgets(cat: &[CatalogWidget], plugins: &[PluginInfo]) -> Vec<KnownWidget> {
    let mut out = Vec::new();
    for w in cat {
        out.push(KnownWidget {
            id: w.id.clone(),
            section: "right".into(),
        });
    }
    for p in plugins {
        out.push(KnownWidget {
            id: p.id.clone(),
            section: p.default_section(),
        });
    }
    out
}

fn find_widget<'a>(cat: &'a [CatalogWidget], id: &str) -> Option<&'a CatalogWidget> {
    cat.iter().find(|w| w.id == id)
}

fn find_setting<'a>(w: &'a CatalogWidget, key: &str) -> Option<&'a CatalogSetting> {
    w.settings.iter().find(|s| s.key == key)
}

fn find_plugin<'a>(plugins: &'a [PluginInfo], id: &str) -> Option<&'a PluginInfo> {
    plugins.iter().find(|p| p.id == id)
}

pub fn to_string_slice(v: Option<&Value>) -> Vec<String> {
    let Some(Value::Array(arr)) = v else {
        return Vec::new();
    };
    arr.iter()
        .filter_map(|e| e.as_str().map(|s| s.to_string()))
        .collect()
}

fn bar_config(d: &Daemon) -> Map<String, Value> {
    match d.settings_store() {
        Some(s) => s.raw_snapshot(),
        None => Map::new(),
    }
}

pub fn parse_layout(frame: &Map<String, Value>) -> BarLayout {
    let Some(qs) = frame.get("qsbar").and_then(|v| v.as_object()) else {
        return shipped_layout();
    };
    let Some(lm) = qs.get("layout").and_then(|v| v.as_object()) else {
        return shipped_layout();
    };
    BarLayout {
        version: lm.get("version").and_then(|v| v.as_i64()).unwrap_or(1) as i32,
        left: to_string_slice(lm.get("left")),
        center: to_string_slice(lm.get("center")),
        right: to_string_slice(lm.get("right")),
    }
}

pub fn parse_widgets(frame: &Map<String, Value>) -> HashMap<String, bool> {
    let mut out = HashMap::new();
    let Some(qs) = frame.get("qsbar").and_then(|v| v.as_object()) else {
        return out;
    };
    let Some(w) = qs.get("widgets").and_then(|v| v.as_object()) else {
        return out;
    };
    for (k, v) in w {
        if let Some(b) = v.as_bool() {
            out.insert(k.clone(), b);
        }
    }
    out
}

fn has_json_flag(args: &[String]) -> bool {
    args.iter().any(|a| a == "--json")
}

pub fn bar_cli(d: &Daemon, args: &[String]) -> String {
    if args.is_empty() {
        return "err bar: unknown verb ".into();
    }
    match args[0].as_str() {
        "list" => bar_list(d, has_json_flag(&args[1..])),
        "catalog" => bar_catalog(d, has_json_flag(&args[1..])),
        "move" => bar_move(d, &args[1..]),
        "show" => bar_show_hide(d, &args[1..], true),
        "hide" => bar_show_hide(d, &args[1..], false),
        "set" => bar_set(d, &args[1..]),
        "position" => bar_position(d, &args[1..]),
        "form" => bar_form(d, &args[1..]),
        "defaults" => bar_defaults(d),
        "settings" => bar_settings(&args[1..]),
        other => format!("err bar: unknown verb {other}"),
    }
}

fn bar_list(d: &Daemon, as_json: bool) -> String {
    let cat = match load_catalog(&shell_catalog_path()) {
        Ok(c) => c,
        Err(e) => return format!("err bar: {e}"),
    };
    let plugins = bar_capable_plugins(load_installed_plugins());
    let frame = bar_config(d);
    let known = known_widgets(&cat, &plugins);
    let layout = normalize_layout(&parse_layout(&frame), &known);
    let widgets = parse_widgets(&frame);
    let state = load_plugins_state();
    let mut meta = HashMap::new();
    for w in &cat {
        let mut shown = true;
        if !w.vis_key.is_empty() {
            shown = widgets
                .get(&w.vis_key)
                .copied()
                .unwrap_or(!shipped_off(&w.vis_key));
        }
        meta.insert(
            w.id.clone(),
            WidgetMeta {
                label: w.label.clone(),
                kind: "builtin".into(),
                shown,
            },
        );
    }
    for p in &plugins {
        let st = state.get(&p.id).cloned().unwrap_or_default();
        meta.insert(
            p.id.clone(),
            WidgetMeta {
                label: p.name(),
                kind: "plugin".into(),
                shown: st.enabled && st.host == "topbarGlyph",
            },
        );
    }
    let rows = bar_list_rows(&layout, &meta);
    if as_json {
        return serde_json::to_string(&rows).unwrap_or_else(|_| "[]".into());
    }
    let mut b = String::new();
    for r in rows {
        let shown = if r.shown { "shown" } else { "hidden" };
        b.push_str(&format!(
            "{:<6} {:>2}  {:<12} {:<8} {:<6}  {}\n",
            r.section, r.index, r.id, r.kind, shown, r.label
        ));
    }
    b.trim_end_matches('\n').to_string()
}

fn catalog_settings_view(ss: &[CatalogSetting]) -> Vec<Value> {
    let mut out = Vec::new();
    for s in ss {
        let mut m = Map::new();
        m.insert("key".into(), json!(s.key));
        m.insert("type".into(), json!(s.typ));
        if !s.label.is_empty() {
            m.insert("label".into(), json!(s.label));
        }
        if !s.options.is_empty() {
            m.insert("options".into(), json!(s.options));
        }
        if let Some(min) = s.min {
            m.insert("min".into(), json!(min));
        }
        if let Some(max) = s.max {
            m.insert("max".into(), json!(max));
        }
        out.push(Value::Object(m));
    }
    out
}

fn bar_catalog(_d: &Daemon, as_json: bool) -> String {
    let cat = match load_catalog(&shell_catalog_path()) {
        Ok(c) => c,
        Err(e) => return format!("err bar: {e}"),
    };
    let plugins = bar_capable_plugins(load_installed_plugins());
    let mut entries = Vec::new();
    for w in &cat {
        entries.push(json!({
            "id": w.id, "label": w.label, "gloss": w.gloss, "category": w.category,
            "desc": w.desc, "kind": "builtin", "official": true, "pluginDir": "",
            "settings": catalog_settings_view(&w.settings),
        }));
    }
    for p in &plugins {
        entries.push(json!({
            "id": p.id, "label": p.name(), "gloss": "", "category": "Plugin",
            "desc": p.desc(), "kind": "plugin", "official": p.official(),
            "author": p.author(), "version": p.version(), "pluginDir": p.dir,
            "hosts": plugin_hosts(p), "settings": p.settings_list(),
        }));
    }
    if as_json {
        return serde_json::to_string(&entries).unwrap_or_else(|_| "[]".into());
    }
    let mut b = String::new();
    for e in &entries {
        b.push_str(&format!(
            "{:<12} {:<8} {}\n",
            e["id"].as_str().unwrap_or(""),
            e["kind"].as_str().unwrap_or(""),
            e["label"].as_str().unwrap_or("")
        ));
    }
    b.trim_end_matches('\n').to_string()
}

fn known_contains(known: &[KnownWidget], id: &str) -> bool {
    known.iter().any(|k| k.id == id)
}

fn bar_move(d: &Daemon, args: &[String]) -> String {
    if args.is_empty() {
        return "err bar: move needs a widget id".into();
    }
    let id = &args[0];
    let mut section = String::new();
    let mut p = Placement::default();
    let rest = &args[1..];
    let mut i = 0;
    while i < rest.len() {
        match rest[i].as_str() {
            "--section" => {
                i += 1;
                if i >= rest.len() {
                    return "err bar: --section needs a value".into();
                }
                section = rest[i].clone();
            }
            "--index" => {
                i += 1;
                if i >= rest.len() {
                    return "err bar: --index needs a value".into();
                }
                match rest[i].parse::<i32>() {
                    Ok(n) => {
                        p.has_index = true;
                        p.index = n;
                    }
                    Err(_) => return "err bar: --index must be an integer".into(),
                }
            }
            "--before" => {
                i += 1;
                if i >= rest.len() {
                    return "err bar: --before needs a value".into();
                }
                p.before = rest[i].clone();
            }
            "--after" => {
                i += 1;
                if i >= rest.len() {
                    return "err bar: --after needs a value".into();
                }
                p.after = rest[i].clone();
            }
            other => return format!("err bar: unknown flag {other}"),
        }
        i += 1;
    }
    if section.is_empty() {
        return "err bar: move needs --section <left|center|right>".into();
    }
    if !valid_section(&section) {
        return format!("err bar: unknown section {section}");
    }
    let cat = match load_catalog(&shell_catalog_path()) {
        Ok(c) => c,
        Err(e) => return format!("err bar: {e}"),
    };
    let plugins = bar_capable_plugins(load_installed_plugins());
    let known = known_widgets(&cat, &plugins);
    if !known_contains(&known, id) {
        return format!("err bar: unknown widget {id}");
    }
    let frame = bar_config(d);
    let layout = normalize_layout(&parse_layout(&frame), &known);
    match layout_move(&layout, id, &section, &p) {
        Ok(moved) => patch_layout(d, moved),
        Err(e) => format!("err bar: {e}"),
    }
}

fn patch_layout(d: &Daemon, mut l: BarLayout) -> String {
    let Some(store) = d.settings_store() else {
        return "err bar: settings not ready".into();
    };
    if l.version == 0 {
        l.version = 1;
    }
    let b = serde_json::to_vec(&l).unwrap_or_else(|_| b"{}".to_vec());
    if let Err(e) = store.patch("qsbar.layout", &b) {
        return format!("err bar: {e}");
    }
    "ok".into()
}

fn bar_show_hide(d: &Daemon, args: &[String], on: bool) -> String {
    if args.is_empty() {
        return "err bar: expected a widget id".into();
    }
    let id = &args[0];
    let cat = match load_catalog(&shell_catalog_path()) {
        Ok(c) => c,
        Err(e) => return format!("err bar: {e}"),
    };
    if let Some(w) = find_widget(&cat, id) {
        if w.vis_key.is_empty() {
            return format!("err bar: {id} is always shown and has no visibility toggle");
        }
        let Some(store) = d.settings_store() else {
            return "err bar: settings not ready".into();
        };
        let v = serde_json::to_vec(&on).unwrap();
        if let Err(e) = store.patch(&format!("qsbar.widgets.{}", w.vis_key), &v) {
            return format!("err bar: {e}");
        }
        return "ok".into();
    }
    let plugins = bar_capable_plugins(load_installed_plugins());
    if find_plugin(&plugins, id).is_some() {
        return plugin_show(id, on);
    }
    format!("err bar: unknown widget {id}")
}

fn plugin_show(id: &str, on: bool) -> String {
    let tool = plugins_place_tool();
    if on {
        if let Err(e) = run_place(&tool, &[id, "enabled", "true"]) {
            return format!("err bar: {e}");
        }
        if let Err(e) = run_place(&tool, &[id, "host", "topbarGlyph"]) {
            return format!("err bar: {e}");
        }
        return "ok".into();
    }
    if let Err(e) = run_place(&tool, &[id, "enabled", "false"]) {
        return format!("err bar: {e}");
    }
    "ok".into()
}

fn run_place(tool: &str, args: &[&str]) -> Result<(), String> {
    match Command::new(tool).args(args).output() {
        Ok(out) if out.status.success() => Ok(()),
        Ok(out) => {
            let msg = String::from_utf8_lossy(&out.stdout);
            let err = String::from_utf8_lossy(&out.stderr);
            let combined = format!("{msg}{err}");
            Err(place_err(&combined, "exit"))
        }
        Err(e) => Err(place_err("", &e.to_string())),
    }
}

fn place_err(out: &str, err: &str) -> String {
    let out = out.trim();
    if !out.is_empty() {
        format!("toren-plugins-place: {out}")
    } else {
        format!("toren-plugins-place: {err}")
    }
}

fn bar_set(d: &Daemon, args: &[String]) -> String {
    if args.len() < 3 {
        return "err bar: set needs <id> <key> <value>".into();
    }
    let id = &args[0];
    let key = &args[1];
    let value = args[2..].join(" ");
    let cat = match load_catalog(&shell_catalog_path()) {
        Ok(c) => c,
        Err(e) => return format!("err bar: {e}"),
    };
    if let Some(w) = find_widget(&cat, id) {
        let Some(s) = find_setting(w, key) else {
            return format!("err bar: unknown setting {key} for {id}");
        };
        let v = match validate_builtin_setting(s, &value) {
            Ok(v) => v,
            Err(e) => return format!("err bar: {e}"),
        };
        let Some(store) = d.settings_store() else {
            return "err bar: settings not ready".into();
        };
        if let Err(e) = store.patch(&format!("qsbar.{key}"), &v) {
            return format!("err bar: {e}");
        }
        return "ok".into();
    }
    let plugins = bar_capable_plugins(load_installed_plugins());
    if let Some(p) = find_plugin(&plugins, id) {
        let Some(ms) = p.setting(key) else {
            return format!("err bar: unknown setting {key} for {id}");
        };
        let v = match validate_plugin_setting(&ms, &value) {
            Ok(v) => v,
            Err(e) => return format!("err bar: {e}"),
        };
        let parsed: Value = serde_json::from_slice(&v).unwrap_or(Value::Null);
        let obj = json!({ key: parsed });
        if let Err(e) = run_place(&plugins_place_tool(), &[id, "settings", &obj.to_string()]) {
            return format!("err bar: {e}");
        }
        return "ok".into();
    }
    format!("err bar: unknown widget {id}")
}

pub fn validate_builtin_setting(s: &CatalogSetting, raw: &str) -> Result<Vec<u8>, String> {
    match s.typ.as_str() {
        "choice" => {
            if !s.options.iter().any(|o| o == raw) {
                return Err(format!("{raw:?} is not one of: {}", s.options.join(", ")));
            }
            Ok(serde_json::to_vec(raw).unwrap())
        }
        "toggle" => {
            let Some(bv) = parse_bool_arg(raw) else {
                return Err(format!("{raw:?} is not a boolean (use on/off or true/false)"));
            };
            Ok(serde_json::to_vec(&bv).unwrap())
        }
        "multi" => {
            let parts = split_csv(raw);
            for p in &parts {
                if !s.options.iter().any(|o| o == p) {
                    return Err(format!("{p:?} is not one of: {}", s.options.join(", ")));
                }
            }
            Ok(serde_json::to_vec(&parts).unwrap())
        }
        "int" => {
            let n: i64 = raw
                .trim()
                .parse()
                .map_err(|_| format!("{raw:?} is not an integer"))?;
            if let Some(min) = s.min {
                if n < min {
                    return Err(format!("{n} is below the minimum {min}"));
                }
            }
            if let Some(max) = s.max {
                if n > max {
                    return Err(format!("{n} is above the maximum {max}"));
                }
            }
            Ok(serde_json::to_vec(&n).unwrap())
        }
        "text" => Ok(serde_json::to_vec(raw).unwrap()),
        other => Err(format!("unsupported setting type {other:?}")),
    }
}

pub fn validate_plugin_setting(ms: &Map<String, Value>, raw: &str) -> Result<Vec<u8>, String> {
    let typ = ms.get("type").and_then(|v| v.as_str()).unwrap_or("");
    match typ {
        "toggle" => {
            let Some(bv) = parse_bool_arg(raw) else {
                return Err(format!("{raw:?} is not a boolean (use on/off or true/false)"));
            };
            Ok(serde_json::to_vec(&bv).unwrap())
        }
        "choice" => {
            let opts = plugin_choice_values(ms.get("options"));
            if !opts.iter().any(|o| o == raw) {
                return Err(format!("{raw:?} is not one of: {}", opts.join(", ")));
            }
            Ok(serde_json::to_vec(raw).unwrap())
        }
        "slider" => {
            let f: f64 = raw
                .trim()
                .parse()
                .map_err(|_| format!("{raw:?} is not a number"))?;
            if let Some(mn) = ms.get("min").and_then(|v| v.as_f64()) {
                if f < mn {
                    return Err(format!("{f} is below the minimum {mn}"));
                }
            }
            if let Some(mx) = ms.get("max").and_then(|v| v.as_f64()) {
                if f > mx {
                    return Err(format!("{f} is above the maximum {mx}"));
                }
            }
            Ok(serde_json::to_vec(&f).unwrap())
        }
        "int" => {
            let n: i64 = raw
                .trim()
                .parse()
                .map_err(|_| format!("{raw:?} is not an integer"))?;
            Ok(serde_json::to_vec(&n).unwrap())
        }
        _ => Ok(serde_json::to_vec(raw).unwrap()),
    }
}

fn plugin_choice_values(v: Option<&Value>) -> Vec<String> {
    let Some(Value::Array(arr)) = v else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for e in arr {
        if let Some(s) = e.as_str() {
            out.push(s.to_string());
        } else if let Some(val) = e.get("value").and_then(|v| v.as_str()) {
            out.push(val.to_string());
        }
    }
    out
}

fn parse_bool_arg(s: &str) -> Option<bool> {
    match s.trim().to_ascii_lowercase().as_str() {
        "true" | "on" | "yes" | "1" => Some(true),
        "false" | "off" | "no" | "0" => Some(false),
        _ => None,
    }
}

fn split_csv(s: &str) -> Vec<String> {
    s.split(',')
        .map(|p| p.trim().to_string())
        .filter(|p| !p.is_empty())
        .collect()
}

fn bar_position(d: &Daemon, args: &[String]) -> String {
    if args.len() != 1 || (args[0] != "top" && args[0] != "bottom") {
        return "err bar: position expects top or bottom".into();
    }
    let Some(store) = d.settings_store() else {
        return "err bar: settings not ready".into();
    };
    let v = serde_json::to_vec(&args[0]).unwrap();
    if let Err(e) = store.patch("qsbar.barPosition", &v) {
        return format!("err bar: {e}");
    }
    "ok".into()
}

fn bar_form(d: &Daemon, args: &[String]) -> String {
    if args.len() != 1 || !BAR_FORMS.contains(&args[0].as_str()) {
        return "err bar: form expects full|fit|dock|notch|islands".into();
    }
    let Some(store) = d.settings_store() else {
        return "err bar: settings not ready".into();
    };
    let v = serde_json::to_vec(&args[0]).unwrap();
    if let Err(e) = store.patch("qsbar.barShellStyle", &v) {
        return format!("err bar: {e}");
    }
    "ok".into()
}

fn bar_defaults(d: &Daemon) -> String {
    let cat = match load_catalog(&shell_catalog_path()) {
        Ok(c) => c,
        Err(e) => return format!("err bar: {e}"),
    };
    let Some(store) = d.settings_store() else {
        return "err bar: settings not ready".into();
    };
    let lb = serde_json::to_vec(&layout_defaults(&cat)).unwrap();
    if let Err(e) = store.patch("qsbar.layout", &lb) {
        return format!("err bar: {e}");
    }
    let vis = visibility_defaults(&cat);
    let vb = serde_json::to_vec(&vis).unwrap();
    if let Err(e) = store.patch("qsbar.widgets", &vb) {
        return format!("err bar: {e}");
    }
    "ok".into()
}

fn bar_settings(_args: &[String]) -> String {
    std::thread::spawn(|| {
        let _ = Command::new("toren-shell")
            .args(["hub", "open", "desktop-shell"])
            .spawn();
    });
    "ok".into()
}

pub fn default_dock() -> Map<String, Value> {
    let mut m = Map::new();
    m.insert("enabled".into(), json!(true));
    m.insert("edge".into(), json!("auto"));
    m.insert("autohide".into(), json!(true));
    m.insert("pinned".into(), json!([]));
    m.insert("magnify".into(), json!(true));
    m.insert("frost".into(), json!(true));
    m.insert("shadow".into(), json!(true));
    m.insert("labels".into(), json!(true));
    m.insert("media".into(), json!(false));
    m
}

fn current_dock(d: &Daemon) -> Map<String, Value> {
    let mut out = Map::new();
    if let Some(dock) = bar_config(d).get("dock").and_then(|v| v.as_object()) {
        out = dock.clone();
    }
    for (k, v) in default_dock() {
        out.entry(k).or_insert(v);
    }
    out
}

pub fn dock_cli(d: &Daemon, args: &[String]) -> String {
    if args.is_empty() {
        return "err dock: expected show|hide|edge|autohide|pin|unpin|list".into();
    }
    match args[0].as_str() {
        "show" => dock_set(d, "enabled", json!(true)),
        "hide" => dock_set(d, "enabled", json!(false)),
        "edge" => {
            if args.len() != 2 || !DOCK_EDGES.contains(&args[1].as_str()) {
                return "err dock: edge expects auto|top|bottom|left|right".into();
            }
            dock_set(d, "edge", json!(args[1]))
        }
        "autohide" => {
            if args.len() != 2 || (args[1] != "on" && args[1] != "off") {
                return "err dock: autohide expects on|off".into();
            }
            dock_set(d, "autohide", json!(args[1] == "on"))
        }
        "pin" => {
            if args.len() != 2 {
                return "err dock: pin needs an app id".into();
            }
            dock_pin(d, &args[1], true)
        }
        "unpin" => {
            if args.len() != 2 {
                return "err dock: unpin needs an app id".into();
            }
            dock_pin(d, &args[1], false)
        }
        "list" => dock_list(d, has_json_flag(&args[1..])),
        other => format!("err dock: unknown verb {other}"),
    }
}

fn dock_set(d: &Daemon, key: &str, value: Value) -> String {
    let Some(store) = d.settings_store() else {
        return "err dock: settings not ready".into();
    };
    let mut dock = current_dock(d);
    dock.insert(key.to_string(), value);
    let b = serde_json::to_vec(&Value::Object(dock)).unwrap();
    if let Err(e) = store.patch("dock", &b) {
        return format!("err dock: {e}");
    }
    "ok".into()
}

fn dock_pin(d: &Daemon, app: &str, add: bool) -> String {
    let Some(store) = d.settings_store() else {
        return "err dock: settings not ready".into();
    };
    let mut dock = current_dock(d);
    let mut pinned = to_string_slice(dock.get("pinned"));
    if add {
        if pinned.iter().any(|p| p == app) {
            return "ok".into();
        }
        pinned.push(app.to_string());
    } else if !pinned.iter().any(|p| p == app) {
        return format!("err dock: {app} is not pinned");
    } else {
        pinned.retain(|p| p != app);
    }
    dock.insert("pinned".into(), json!(pinned));
    let b = serde_json::to_vec(&Value::Object(dock)).unwrap();
    if let Err(e) = store.patch("dock", &b) {
        return format!("err dock: {e}");
    }
    "ok".into()
}

fn dock_list(d: &Daemon, as_json: bool) -> String {
    let dock = current_dock(d);
    let view = json!({
        "enabled": dock.get("enabled").cloned().unwrap_or(json!(true)),
        "edge": dock.get("edge").cloned().unwrap_or(json!("auto")),
        "autohide": dock.get("autohide").cloned().unwrap_or(json!(true)),
        "pinned": to_string_slice(dock.get("pinned")),
    });
    if as_json {
        return view.to_string();
    }
    format!(
        "enabled: {}\nedge: {}\nautohide: {}\npinned: {}",
        view["enabled"],
        view["edge"].as_str().unwrap_or(""),
        view["autohide"],
        to_string_slice(view.get("pinned")).join(", ")
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings_store::SettingsStore;
    use crate::testutil::{temp_dir, test_lock};
    use std::sync::Arc;

    const CATALOGUE_FIXTURE: &str = r#"[
  { "id": "launcher",   "gid": "G1",  "label": "Launcher",        "gloss": "", "category": "Bar",
    "desc": "The mark that opens the launcher and this panel.",
    "settings": [
      { "key": "launcherLogoMode", "type": "choice", "label": "Mark", "options": ["text", "icon"] },
      { "key": "launcherLogoText", "type": "choice", "label": "Wordmark", "options": ["toren", "hyprland", "arch", "omacom"] },
      { "key": "launcherLogoIcon", "type": "choice", "label": "Glyph", "options": ["toren", "arch", "dragon"] } ] },
  { "id": "workspaces", "gid": "G2",  "label": "Workspaces",      "gloss": "",   "category": "Bar",
    "settings": [
      { "key": "workspaceMode",  "type": "choice", "label": "Shown", "options": ["active", "5", "10"] },
      { "key": "workspaceStyle", "type": "choice", "label": "Marker", "options": ["default", "numbers", "magic", "kanji", "rings", "aurora", "pacman"] } ] },
  { "id": "status",     "gid": "G3",  "label": "Status",          "visKey": "status",   "desc": "Arch update, tray, notifications" },
  { "id": "memory",     "gid": "G4",  "label": "Memory",          "visKey": "memory" },
  { "id": "cpu",        "gid": "G5",  "label": "CPU",             "visKey": "cpu" },
  { "id": "volume",     "gid": "G6",  "label": "Volume",          "visKey": "volume",
    "settings": [ { "key": "audioBoost", "type": "toggle", "label": "Allow over 100%" } ] },
  { "id": "ai",         "gid": "G7",  "label": "AI usage",        "visKey": "claude",
    "settings": [ { "key": "aiTools", "type": "multi", "label": "Tools", "options": ["claude", "codex", "opencode"] } ] },
  { "id": "clock",      "gid": "G8",  "label": "Clock",           "desc": "weather, clock, date, indicators",
    "settings": [ { "key": "clock12h", "type": "toggle", "label": "12-hour" },
                  { "key": "weatherImperial", "type": "toggle", "label": "Fahrenheit" },
                  { "key": "weather", "type": "toggle", "label": "Weather", "visKey": true } ] },
  { "id": "media",      "gid": "G9",  "label": "Now playing",     "visKey": "mpris",
    "settings": [ { "key": "mprisBarStyle", "type": "choice", "label": "Style", "options": ["default", "full"] } ] },
  { "id": "quick",      "gid": "G10", "label": "Quick",           "visKey": "quick",    "desc": "keep awake, media, theme" },
  { "id": "network",    "gid": "G11", "label": "Network",         "visKey": "network" },
  { "id": "battery",    "gid": "G12", "label": "Battery",         "visKey": "battery" },
  { "id": "brightness", "gid": "G13", "label": "Brightness",      "visKey": "brightness" },
  { "id": "power",      "gid": "G14", "label": "Power",           "visKey": "power" },
  { "id": "bluetooth",  "gid": "G15", "label": "Bluetooth",       "visKey": "bluetooth" },
  { "id": "cputemp",    "gid": "G16", "label": "CPU temperature", "visKey": "cpuTemperature",
    "settings": [ { "key": "barTemperatureSource", "type": "choice", "label": "Sensor", "options": ["cpu", "core", "gpu", "nvme", "memory"] } ] },
  { "id": "gpu",        "gid": "G17", "label": "GPU",             "visKey": "gpu" },
  { "id": "storage",    "gid": "G18", "label": "Storage",         "visKey": "storage" },
  { "id": "layout",     "gid": "G19", "label": "Keyboard layout", "visKey": "layout" }
]"#;

    fn test_catalog() -> Vec<CatalogWidget> {
        serde_json::from_str(CATALOGUE_FIXTURE).unwrap()
    }

    #[test]
    fn layout_move_cases() {
        let base = BarLayout {
            version: 1,
            left: vec!["a".into(), "b".into(), "c".into()],
            center: vec!["m".into()],
            right: vec!["x".into(), "y".into()],
        };
        struct Case {
            id: &'static str,
            section: &'static str,
            p: Placement,
            want_err: bool,
            left: Vec<&'static str>,
            center: Vec<&'static str>,
            right: Vec<&'static str>,
        }
        let cases = [
            Case {
                id: "c",
                section: "left",
                p: Placement {
                    has_index: true,
                    index: 0,
                    ..Placement::default()
                },
                want_err: false,
                left: vec!["c", "a", "b"],
                center: vec!["m"],
                right: vec!["x", "y"],
            },
            Case {
                id: "a",
                section: "left",
                p: Placement {
                    has_index: true,
                    index: 99,
                    ..Placement::default()
                },
                want_err: false,
                left: vec!["b", "c", "a"],
                center: vec!["m"],
                right: vec!["x", "y"],
            },
            Case {
                id: "y",
                section: "left",
                p: Placement {
                    before: "b".into(),
                    ..Placement::default()
                },
                want_err: false,
                left: vec!["a", "y", "b", "c"],
                center: vec!["m"],
                right: vec!["x"],
            },
            Case {
                id: "x",
                section: "left",
                p: Placement {
                    after: "a".into(),
                    ..Placement::default()
                },
                want_err: false,
                left: vec!["a", "x", "b", "c"],
                center: vec!["m"],
                right: vec!["y"],
            },
            Case {
                id: "a",
                section: "center",
                p: Placement::default(),
                want_err: false,
                left: vec!["b", "c"],
                center: vec!["m", "a"],
                right: vec!["x", "y"],
            },
            Case {
                id: "a",
                section: "right",
                p: Placement {
                    before: "nope".into(),
                    ..Placement::default()
                },
                want_err: true,
                left: vec![],
                center: vec![],
                right: vec![],
            },
            Case {
                id: "a",
                section: "middle",
                p: Placement::default(),
                want_err: true,
                left: vec![],
                center: vec![],
                right: vec![],
            },
        ];
        for c in cases {
            let got = layout_move(&base, c.id, c.section, &c.p);
            if c.want_err {
                assert!(got.is_err());
                continue;
            }
            let got = got.unwrap();
            assert_eq!(got.left, c.left);
            assert_eq!(got.center, c.center);
            assert_eq!(got.right, c.right);
            assert_eq!(base.left, vec!["a", "b", "c"]);
        }
    }

    #[test]
    fn normalize_layout_drops_and_appends() {
        let known = vec![
            KnownWidget {
                id: "a".into(),
                section: "left".into(),
            },
            KnownWidget {
                id: "b".into(),
                section: "left".into(),
            },
            KnownWidget {
                id: "m".into(),
                section: "center".into(),
            },
            KnownWidget {
                id: "x".into(),
                section: "right".into(),
            },
            KnownWidget {
                id: "plug".into(),
                section: "center".into(),
            },
        ];
        let input = BarLayout {
            version: 0,
            left: vec!["a".into(), "a".into(), "b".into()],
            center: vec!["m".into(), "stale".into()],
            right: vec!["x".into()],
        };
        let got = normalize_layout(&input, &known);
        assert_eq!(got.left, vec!["a", "b"]);
        assert_eq!(got.center, vec!["m", "plug"]);
        assert_eq!(got.right, vec!["x"]);
        assert_eq!(got.version, 1);
    }

    #[test]
    fn normalize_layout_appends_missing_to_right() {
        let known = vec![
            KnownWidget {
                id: "a".into(),
                section: "right".into(),
            },
            KnownWidget {
                id: "b".into(),
                section: "right".into(),
            },
        ];
        let got = normalize_layout(
            &BarLayout {
                right: vec!["a".into()],
                ..BarLayout::default()
            },
            &known,
        );
        assert_eq!(got.right, vec!["a", "b"]);
    }

    #[test]
    fn layout_defaults_filters_catalogue() {
        let cat = test_catalog();
        assert_eq!(layout_defaults(&cat), shipped_layout());
        let partial = vec![
            CatalogWidget {
                id: "launcher".into(),
                ..CatalogWidget::default()
            },
            CatalogWidget {
                id: "clock".into(),
                ..CatalogWidget::default()
            },
        ];
        let gp = layout_defaults(&partial);
        assert_eq!(gp.left, vec!["launcher"]);
        assert_eq!(gp.center, vec!["clock"]);
        assert!(gp.right.is_empty());
    }

    #[test]
    fn visibility_defaults_from_catalogue() {
        let vis = visibility_defaults(&test_catalog());
        for (k, v) in &vis {
            if shipped_off(k) {
                assert!(!*v, "{k} ships off");
            } else {
                assert!(*v, "{k} ships on");
            }
        }
        assert!(vis.contains_key("weather"));
        assert!(vis["weather"] && vis["status"] && !vis["claude"] && !vis["power"] && !vis["bluetooth"]);
    }

    #[test]
    fn bar_list_rows_walks_sections() {
        let l = BarLayout {
            left: vec!["launcher".into(), "clock".into()],
            right: vec!["plug".into()],
            ..BarLayout::default()
        };
        let mut meta = HashMap::new();
        meta.insert(
            "launcher".into(),
            WidgetMeta {
                label: "Launcher".into(),
                kind: "builtin".into(),
                shown: true,
            },
        );
        meta.insert(
            "clock".into(),
            WidgetMeta {
                label: "Clock".into(),
                kind: "builtin".into(),
                shown: false,
            },
        );
        meta.insert(
            "plug".into(),
            WidgetMeta {
                label: "My Plugin".into(),
                kind: "plugin".into(),
                shown: true,
            },
        );
        let rows = bar_list_rows(&l, &meta);
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0].id, "launcher");
        assert_eq!(rows[1].shown, false);
        assert_eq!(rows[2].kind, "plugin");
        assert!(bar_list_rows(
            &BarLayout {
                left: vec!["ghost".into()],
                ..BarLayout::default()
            },
            &meta
        )
        .is_empty());
    }

    #[test]
    fn validate_builtin_setting_cases() {
        let choice = CatalogSetting {
            typ: "choice".into(),
            options: vec!["text".into(), "icon".into()],
            ..CatalogSetting::default()
        };
        assert_eq!(
            String::from_utf8(validate_builtin_setting(&choice, "icon").unwrap()).unwrap(),
            "\"icon\""
        );
        assert!(validate_builtin_setting(&choice, "video").is_err());
        let toggle = CatalogSetting {
            typ: "toggle".into(),
            ..CatalogSetting::default()
        };
        assert_eq!(
            String::from_utf8(validate_builtin_setting(&toggle, "on").unwrap()).unwrap(),
            "true"
        );
        assert!(validate_builtin_setting(&toggle, "maybe").is_err());
        let multi = CatalogSetting {
            typ: "multi".into(),
            options: vec!["claude".into(), "codex".into(), "opencode".into()],
            ..CatalogSetting::default()
        };
        assert_eq!(
            String::from_utf8(validate_builtin_setting(&multi, "claude,codex").unwrap()).unwrap(),
            "[\"claude\",\"codex\"]"
        );
        let int = CatalogSetting {
            typ: "int".into(),
            min: Some(0),
            max: Some(10),
            ..CatalogSetting::default()
        };
        assert_eq!(
            String::from_utf8(validate_builtin_setting(&int, "5").unwrap()).unwrap(),
            "5"
        );
        assert!(validate_builtin_setting(&int, "99").is_err());
        let text = CatalogSetting {
            typ: "text".into(),
            ..CatalogSetting::default()
        };
        assert_eq!(
            String::from_utf8(validate_builtin_setting(&text, "hi there").unwrap()).unwrap(),
            "\"hi there\""
        );
        let bad = CatalogSetting {
            typ: "colour".into(),
            ..CatalogSetting::default()
        };
        assert!(validate_builtin_setting(&bad, "x").is_err());
    }

    #[test]
    fn validate_plugin_setting_cases() {
        let mut choice = Map::new();
        choice.insert("type".into(), json!("choice"));
        choice.insert(
            "options".into(),
            json!([{"value":"red","label":"Red"},{"value":"blue","label":"Blue"}]),
        );
        assert_eq!(
            String::from_utf8(validate_plugin_setting(&choice, "blue").unwrap()).unwrap(),
            "\"blue\""
        );
        assert!(validate_plugin_setting(&choice, "green").is_err());
        let mut toggle = Map::new();
        toggle.insert("type".into(), json!("toggle"));
        assert_eq!(
            String::from_utf8(validate_plugin_setting(&toggle, "on").unwrap()).unwrap(),
            "true"
        );
        let mut slider = Map::new();
        slider.insert("type".into(), json!("slider"));
        slider.insert("min".into(), json!(0.0));
        slider.insert("max".into(), json!(1.0));
        assert_eq!(
            String::from_utf8(validate_plugin_setting(&slider, "0.5").unwrap()).unwrap(),
            "0.5"
        );
        assert!(validate_plugin_setting(&slider, "2").is_err());
        let mut text = Map::new();
        text.insert("type".into(), json!("text"));
        assert_eq!(
            String::from_utf8(validate_plugin_setting(&text, "hello").unwrap()).unwrap(),
            "\"hello\""
        );
    }

    struct EnvGuard {
        saved: Vec<(&'static str, Option<std::ffi::OsString>)>,
    }
    impl EnvGuard {
        fn new() -> Self {
            Self { saved: Vec::new() }
        }
        fn set(&mut self, key: &'static str, val: impl AsRef<std::ffi::OsStr>) {
            if !self.saved.iter().any(|(k, _)| *k == key) {
                self.saved.push((key, std::env::var_os(key)));
            }
            std::env::set_var(key, val);
        }
    }
    impl Drop for EnvGuard {
        fn drop(&mut self) {
            for (key, val) in self.saved.drain(..) {
                match val {
                    Some(v) => std::env::set_var(key, v),
                    None => std::env::remove_var(key),
                }
            }
        }
    }

    fn bar_test_daemon() -> (Daemon, EnvGuard, PathBuf) {
        let root = temp_dir();
        let mut env = EnvGuard::new();
        env.set("ASURA_SHELL_DIR", &root);
        env.set("XDG_CONFIG_HOME", root.join("config"));
        env.set("XDG_DATA_HOME", root.join("data"));
        env.set("ASURA_PLUGINS_DIR", "");
        let cat = root.join("modules/bar/barstyles/qsbar/core/widgets.json");
        fs::create_dir_all(cat.parent().unwrap()).unwrap();
        fs::write(&cat, CATALOGUE_FIXTURE).unwrap();
        let d = Daemon::new_for_test();
        d.set_settings_store(Arc::new(SettingsStore::new(&root.join("shell.json"))));
        (d, env, root)
    }

    #[test]
    fn bar_verbs_through_store() {
        let _g = test_lock();
        let (d, _env, _) = bar_test_daemon();
        let out = d.dispatch("bar list --json");
        let rows: Vec<ListRow> = serde_json::from_str(&out).unwrap_or_else(|e| panic!("{e}: {out}"));
        assert_eq!(rows[0].id, "launcher");
        assert_eq!(rows[0].section, "left");
        assert_eq!(rows[0].index, 0);
        assert!(rows.iter().any(|r| r.id == "ai" && !r.shown));
        assert_eq!(d.dispatch("bar move clock --section left --index 0"), "ok");
        let layout = parse_layout(&d.settings_store().unwrap().raw_snapshot());
        assert_eq!(layout.left[0], "clock");
        assert!(!layout.center.iter().any(|id| id == "clock"));
        assert_eq!(d.dispatch("bar show power"), "ok");
        assert!(parse_widgets(&d.settings_store().unwrap().raw_snapshot())["power"]);
        assert_eq!(d.dispatch("bar hide status"), "ok");
        assert!(!parse_widgets(&d.settings_store().unwrap().raw_snapshot())["status"]);
        assert!(d.dispatch("bar hide launcher").starts_with("err bar"));
        assert_eq!(d.dispatch("bar set launcher launcherLogoText arch"), "ok");
        let qs = d.settings_store().unwrap().raw_snapshot()["qsbar"]
            .as_object()
            .unwrap()
            .clone();
        assert_eq!(qs["launcherLogoText"], "arch");
        assert!(d
            .dispatch("bar set launcher launcherLogoText nope")
            .starts_with("err bar"));
        assert_eq!(d.dispatch("bar set volume audioBoost on"), "ok");
        assert_eq!(d.dispatch("bar position bottom"), "ok");
        assert_eq!(d.dispatch("bar form islands"), "ok");
        assert!(d.dispatch("bar form sideways").starts_with("err bar"));
        assert_eq!(d.dispatch("bar defaults"), "ok");
        let frame = d.settings_store().unwrap().raw_snapshot();
        assert_eq!(parse_layout(&frame).center[0], "clock");
        let w = parse_widgets(&frame);
        assert!(!w["claude"] && !w["power"] && !w["bluetooth"]);
        assert!(w["status"] && w["weather"]);
    }

    #[test]
    fn dock_verbs_through_store() {
        let _g = test_lock();
        let (d, _env, _) = bar_test_daemon();
        assert_eq!(d.dispatch("dock show"), "ok");
        assert_eq!(d.dispatch("dock edge left"), "ok");
        assert_eq!(d.dispatch("dock autohide off"), "ok");
        assert_eq!(d.dispatch("dock pin org.kitty"), "ok");
        assert_eq!(d.dispatch("dock pin org.kitty"), "ok");
        let out = d.dispatch("dock list --json");
        let view: Value = serde_json::from_str(&out).unwrap();
        assert_eq!(view["enabled"], true);
        assert_eq!(view["edge"], "left");
        assert_eq!(view["autohide"], false);
        assert_eq!(to_string_slice(view.get("pinned")), vec!["org.kitty"]);
        let dock = d.settings_store().unwrap().raw_snapshot()["dock"]
            .as_object()
            .unwrap()
            .clone();
        assert_eq!(dock["magnify"], true);
        assert_eq!(dock["frost"], true);
        assert_eq!(d.dispatch("dock unpin org.kitty"), "ok");
        assert!(d.dispatch("dock unpin org.kitty").starts_with("err dock"));
        assert!(d.dispatch("dock edge sideways").starts_with("err dock"));
    }

    #[test]
    fn bar_catalog_with_plugin() {
        let _g = test_lock();
        let (d, mut env, root) = bar_test_daemon();
        let plugins_dir = root.join("extra-plugins");
        let man_dir = plugins_dir.join("myplug");
        fs::create_dir_all(&man_dir).unwrap();
        fs::write(
            man_dir.join("manifest.json"),
            r#"{"id":"myplug","name":"My Plugin","version":"2.1.0",
		"hosts":["topbarGlyph","desktopWidget"],
		"defaults":{"bar":{"section":"center"}},
		"metadata":{"settings":[{"key":"accent","type":"choice","label":"Accent",
			"options":[{"value":"red","label":"Red"},{"value":"blue","label":"Blue"}],"default":"red"}]}}"#,
        )
        .unwrap();
        env.set("ASURA_PLUGINS_DIR", &plugins_dir);
        let pj = root.join("config").join("toren");
        fs::create_dir_all(&pj).unwrap();
        fs::write(
            pj.join("plugins.json"),
            r#"{"myplug":{"enabled":true,"host":"topbarGlyph"}}"#,
        )
        .unwrap();
        let out = d.dispatch("bar catalog --json");
        let entries: Vec<Value> = serde_json::from_str(&out).unwrap();
        let found = entries.iter().find(|e| e["id"] == "myplug").unwrap();
        assert_eq!(found["kind"], "plugin");
        assert!(to_string_slice(found.get("hosts"))
            .iter()
            .any(|h| h == "topbarGlyph"));
        assert_eq!(found["pluginDir"], man_dir.to_string_lossy().as_ref());
        let rows: Vec<ListRow> = serde_json::from_str(&d.dispatch("bar list --json")).unwrap();
        let pr = rows.iter().find(|r| r.id == "myplug").unwrap();
        assert_eq!(pr.section, "center");
        assert!(pr.shown);
        assert_eq!(pr.kind, "plugin");
    }

    #[test]
    fn default_dock_matches_shell_config() {
        let path = PathBuf::from("../../../shell/Services/Config.qml");
        let Ok(src) = fs::read_to_string(&path) else {
            return;
        };
        let Some(i) = src.find("property var dock: ({") else {
            panic!("Config.qml has no dock block");
        };
        let rest = &src[i..];
        let end = rest.find("})").unwrap_or(rest.len());
        let block = &rest[..end];
        for (k, v) in default_dock() {
            if v.is_array() {
                continue;
            }
            let want = match &v {
                Value::Bool(b) => format!("\"{k}\": {b}"),
                Value::String(s) => format!("\"{k}\": \"{s}\""),
                other => format!("\"{k}\": {other}"),
            };
            assert!(block.contains(&want), "Config.qml dock block lacks {want}");
        }
    }
}
