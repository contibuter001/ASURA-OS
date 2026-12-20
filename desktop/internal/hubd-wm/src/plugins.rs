use crate::live::{ctl, live};
use crate::settings::{hl_num, sorted_keys, HlOpt, HlOpts};
use crate::store::{load_store, Overrides};
use serde::Serialize;
use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::Mutex;

#[derive(Clone)]
struct BundledPlugin {
    id: &'static str,
    name: &'static str,
    loaded: &'static str,
    package: &'static str,
    docs: &'static str,
    desc: &'static str,
}

const BUNDLED_PLUGINS: &[BundledPlugin] = &[
    BundledPlugin {
        id: "hyprbars",
        name: "Title bars",
        loaded: "hyprbars",
        package: "hyprland-plugin-hyprbars",
        docs: "https://github.com/hyprwm/hyprland-plugins/tree/main/hyprbars",
        desc: "Title bars with close and maximise buttons on every window.",
    },
    BundledPlugin {
        id: "hyprfocus",
        name: "Focus flash",
        loaded: "hyprfocus",
        package: "hyprland-plugin-hyprfocus",
        docs: "https://github.com/hyprwm/hyprland-plugins/tree/main/hyprfocus",
        desc: "A brief flash or shrink on the window that takes focus.",
    },
    BundledPlugin {
        id: "hyprscrolling",
        name: "Scrolling layout",
        loaded: "hyprscrolling",
        package: "hyprland-plugin-hyprscrolling",
        docs: "https://github.com/hyprwm/hyprland-plugins/tree/main/hyprscrolling",
        desc: "A horizontally scrolling tiling layout (core in Hyprland 0.54).",
    },
];

fn unpackaged_reason(id: &str) -> &'static str {
    match id {
        "dynamicCursors" => "The dynamic cursors plugin has no Ubuntu package.",
        "imgborders" => "The image borders plugin has no Ubuntu package.",
        "hyprglass" => "The glass plugin has no Ubuntu package.",
        "keysounds" => "The key sounds plugin is upstream's own and Toren does not build it.",
        _ => "",
    }
}

fn bundled_by_id(id: &str) -> Option<&'static BundledPlugin> {
    BUNDLED_PLUGINS.iter().find(|d| d.id == id)
}

fn plugin_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Ok(entries) = fs::read_dir("/usr/lib") {
        for e in entries.flatten() {
            let p = e.path().join("hyprland").join("plugins");
            if p.is_dir() {
                dirs.push(p);
            }
        }
    }
    dirs.push(PathBuf::from("/usr/lib/hyprland/plugins"));
    dirs.push(PathBuf::from("/usr/local/lib/hyprland/plugins"));
    dirs
}

static PLUGIN_ROOT: Mutex<String> = Mutex::new(String::new());

#[cfg(test)]
#[allow(dead_code)]
pub fn set_plugin_root(p: &str) {
    *PLUGIN_ROOT.lock().unwrap_or_else(|e| e.into_inner()) = p.to_string();
}

pub fn plugin_so_path(id: &str) -> String {
    let root = PLUGIN_ROOT.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let dirs = if root.is_empty() {
        plugin_dirs()
    } else {
        vec![PathBuf::from(root)]
    };
    for dir in dirs {
        for name in [format!("lib{id}.so"), format!("{id}.so")] {
            let p = dir.join(name);
            if p.is_file() {
                return p.to_string_lossy().into_owned();
            }
        }
    }
    String::new()
}

pub fn scrolling_available() -> bool {
    !plugin_so_path("hyprscrolling").is_empty()
}

pub fn plugin_enabled(o: &Overrides, id: &str) -> bool {
    match id {
        "hyprbars" => o.plugins.hyprbars.enabled,
        "hyprfocus" => o.plugins.hyprfocus.enabled,
        "hyprscrolling" => o.appearance.layout == "scrolling",
        _ => false,
    }
}

fn loaded_plugins() -> HashMap<String, bool> {
    let Ok(out) = ctl(&["plugin", "list"]) else {
        return HashMap::new();
    };
    let mut set = HashMap::new();
    for line in String::from_utf8_lossy(&out).split('\n') {
        let line = line.trim();
        let Some(rest) = line.strip_prefix("Plugin ") else {
            continue;
        };
        if let Some((name, _)) = rest.split_once(" by ") {
            set.insert(name.trim().to_string(), true);
        }
    }
    set
}

fn pkg_version(pkg: &str) -> String {
    if which("dpkg-query").is_none() {
        return String::new();
    }
    let Ok(out) = Command::new("dpkg-query")
        .args(["-W", "-f=${Version}", pkg])
        .output()
    else {
        return String::new();
    };
    if !out.status.success() {
        return String::new();
    }
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

fn which(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path) {
        let p = dir.join(name);
        if p.is_file() {
            return Some(p);
        }
    }
    None
}

#[derive(Serialize)]
struct PluginInfo {
    id: String,
    name: String,
    bundled: bool,
    installed: bool,
    loaded: bool,
    enabled: bool,
    status: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    source: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    package: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    version: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    path: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    docs: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    desc: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    detail: String,
    rebuildable: bool,
    removable: bool,
}

#[derive(Serialize)]
struct PluginRoster {
    available: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    reason: String,
    compositor: CompositorInfo,
    toolchain: ToolchainInfo,
    plugins: Vec<PluginInfo>,
}

#[derive(Serialize, Default)]
struct CompositorInfo {
    #[serde(skip_serializing_if = "String::is_empty")]
    version: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    commit: String,
}

#[derive(Serialize)]
struct ToolchainInfo {
    ok: bool,
    missing: Vec<String>,
}

pub fn compositor_version() -> (String, String) {
    let Ok(out) = ctl(&["version", "-j"]) else {
        return (String::new(), String::new());
    };
    #[derive(serde::Deserialize)]
    struct V {
        #[serde(default)]
        tag: String,
        #[serde(default)]
        commit: String,
    }
    let Ok(v) = serde_json::from_slice::<V>(&out) else {
        return (String::new(), String::new());
    };
    (
        v.tag.trim().trim_start_matches('v').to_string(),
        v.commit.trim().to_string(),
    )
}

fn build_plugin_roster(o: &Overrides) -> PluginRoster {
    let (version, commit) = compositor_version();
    let mut loaded = HashMap::new();
    if live() {
        loaded = loaded_plugins();
    }
    let mut plugins = Vec::new();
    for d in BUNDLED_PLUGINS {
        let so = plugin_so_path(d.id);
        let mut p = PluginInfo {
            id: d.id.into(),
            name: d.name.into(),
            bundled: true,
            installed: !so.is_empty(),
            loaded: loaded.get(d.loaded).copied().unwrap_or(false),
            enabled: plugin_enabled(o, d.id),
            status: String::new(),
            source: String::new(),
            package: d.package.into(),
            version: String::new(),
            path: so.clone(),
            docs: d.docs.into(),
            desc: d.desc.into(),
            detail: String::new(),
            rebuildable: false,
            removable: false,
        };
        if so.is_empty() {
            p.status = "missing".into();
            p.detail = format!("Install {} to use this.", d.package);
        } else if p.loaded {
            p.status = "running".into();
        } else {
            p.status = "ready".into();
        }
        if !so.is_empty() {
            p.source = "package".into();
            p.version = pkg_version(d.package);
        }
        plugins.push(p);
    }
    PluginRoster {
        available: true,
        reason: String::new(),
        compositor: CompositorInfo { version, commit },
        toolchain: ToolchainInfo {
            ok: false,
            missing: vec![
                "building plugins from source is not supported on Toren; install the packaged ones with apt"
                    .into(),
            ],
        },
        plugins,
    }
}

pub fn run_plugins(args: &[String]) -> crate::error::WmResult<Vec<u8>> {
    match args[0].as_str() {
        "list" => Ok(serde_json::to_vec(&build_plugin_roster(&load_store(
            crate::paths::desktop_store_path(),
        )))?),
        "sync" => {
            sync_plugins(&load_store(crate::paths::desktop_store_path()));
            Ok(serde_json::to_vec(&serde_json::json!({"synced": true}))?)
        }
        "rebuild" | "add" | "remove" => Err(crate::error::WmError::msg(format!(
            "plugins {}: not available on Toren: plugins are the packaged hyprland-plugin-* ones, pinned to the installed Hyprland; install or remove them with apt",
            args[0]
        ))),
        other => Err(crate::error::WmError::msg(format!(
            "unknown plugins subcommand: {other}"
        ))),
    }
}

pub fn sync_plugins(o: &Overrides) {
    if !live() {
        return;
    }
    let loaded = loaded_plugins();
    for d in BUNDLED_PLUGINS {
        let so = plugin_so_path(d.id);
        if so.is_empty() {
            continue;
        }
        let on = loaded.get(d.loaded).copied().unwrap_or(false);
        match (plugin_enabled(o, d.id), on) {
            (true, false) => {
                let _ = ctl(&["plugin", "load", &so]);
            }
            (false, true) => {
                let _ = ctl(&["plugin", "unload", &so]);
            }
            _ => {}
        }
    }
    crate::apply::push_keywords(&crate::settings::keyword_lines(&gen_plugin_config(o)));
}

#[derive(Clone, Debug, Default)]
pub struct PluginBlock {
    pub id: String,
    pub so: String,
    pub opts: HlOpts,
    pub adds: HlOpts,
}

pub fn plugin_blocks(o: &Overrides) -> Vec<PluginBlock> {
    let mut out = Vec::new();
    let hb = &o.plugins.hyprbars;
    if hb.enabled {
        let mut b = PluginBlock {
            id: "hyprbars".into(),
            so: plugin_so_path("hyprbars"),
            opts: HlOpts::default(),
            adds: HlOpts::default(),
        };
        b.opts.set_int("plugin:hyprbars:bar_height", hb.height);
        b.opts.set_int("plugin:hyprbars:bar_text_size", hb.text_size);
        b.opts.set_bool("plugin:hyprbars:bar_blur", hb.blur);
        if hb.buttons {
            b.adds.0.push(HlOpt {
                path: "plugin:hyprbars:hyprbars-button".into(),
                val: "rgb(ff5f57), 12, \u{00d7}, hyprctl dispatch 'hl.dsp.window.close()'".into(),
            });
            b.adds.0.push(HlOpt {
                path: "plugin:hyprbars:hyprbars-button".into(),
                val: "rgb(28c840), 12, +, hyprctl dispatch 'hl.dsp.window.fullscreen({ mode = \"1\" })'"
                    .into(),
            });
        }
        out.push(b);
    }
    let hf = &o.plugins.hyprfocus;
    if hf.enabled {
        let mut b = PluginBlock {
            id: "hyprfocus".into(),
            so: plugin_so_path("hyprfocus"),
            opts: HlOpts::default(),
            adds: HlOpts::default(),
        };
        let anim = if hf.mode == "bounce" { "shrink" } else { "flash" };
        b.opts.set_bool("plugin:hyprfocus:enabled", true);
        b.opts.set_raw("plugin:hyprfocus:focus_animation", anim);
        b.opts
            .set_raw("plugin:hyprfocus:flash:flash_opacity", hl_num(hf.opacity));
        b.opts.set_raw(
            "plugin:hyprfocus:shrink:shrink_percentage",
            hl_num(hf.bounce),
        );
        out.push(b);
    }
    out
}

pub fn gen_plugins(o: &Overrides) -> String {
    let mut b = String::new();
    let mut opts = HlOpts::default();
    for pb in plugin_blocks(o) {
        let d = bundled_by_id(&pb.id);
        if pb.so.is_empty() {
            let pkg = d.map(|d| d.package).unwrap_or("");
            b.push_str(&format!("# {}: not installed (apt install {pkg})\n", pb.id));
            continue;
        }
        b.push_str(&format!("plugin = {}\n", pb.so));
        opts.extend(pb.opts);
        opts.extend(pb.adds);
    }
    if o.appearance.layout == "scrolling" {
        let so = plugin_so_path("hyprscrolling");
        if !so.is_empty() {
            b.push_str(&format!("plugin = {so}\n"));
        } else {
            b.push_str("# hyprscrolling: not installed (apt install hyprland-plugin-hyprscrolling)\n");
        }
    }
    if !opts.is_empty() {
        b.push_str(&opts.blocks());
    }
    b
}

pub fn gen_plugin_config(o: &Overrides) -> String {
    let mut b = String::new();
    for pb in plugin_blocks(o) {
        if pb.so.is_empty() {
            continue;
        }
        for opt in pb.opts.0 {
            b.push_str(&format!("{} = {}\n", opt.path, opt.val));
        }
    }
    b
}

pub fn plugin_unhonored(o: &Overrides) -> Vec<crate::apply::Unhonored> {
    let mut out = Vec::new();
    for d in BUNDLED_PLUGINS {
        if plugin_enabled(o, d.id) && plugin_so_path(d.id).is_empty() {
            out.push(crate::apply::Unhonored {
                key: format!("wm.hyprland.plugins.{}", d.id),
                reason: format!("Not installed: {}.", d.package),
            });
        }
    }
    let p = &o.plugins;
    for (id, on) in [
        ("dynamicCursors", p.dynamic_cursors.enabled),
        ("imgborders", p.imgborders.enabled),
        ("hyprglass", p.hyprglass.enabled),
        ("keysounds", p.keysounds.enabled),
    ] {
        if on {
            out.push(crate::apply::Unhonored {
                key: format!("wm.hyprland.plugins.{id}"),
                reason: unpackaged_reason(id).into(),
            });
        }
    }
    if let Some(extra) = &p.extra {
        for id in sorted_keys(extra) {
            if extra.get(&id).map(|e| e.enabled).unwrap_or(false) {
                out.push(crate::apply::Unhonored {
                    key: format!("wm.hyprland.plugins.extra.{id}"),
                    reason: "Plugins added from git are not supported on Toren.".into(),
                });
            }
        }
    }
    out.sort_by(|a, b| a.key.cmp(&b.key));
    out
}
