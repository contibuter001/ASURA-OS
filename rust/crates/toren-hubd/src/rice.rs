//! Named, versioned look documents: capture, apply, restore, export, and import.

use crate::desktop::{
    desktop_client, desktop_store_path, effective_cursor, overlay_hypr_sections, read_hypr_sections,
    reload_desktop, set_hypr_sections, set_live_cursor, static_theme_active,
};
use crate::error::{err, Result};
use crate::fastfetch::{
    apply_fastfetch_emblem, fastfetch_config_path, fastfetch_on_shipped_emblem, ff_expand_tilde,
    load_fastfetch,
};
use crate::lock::{qylock_theme_pref, qylock_themes_dir, read_lock_pref, set_lock_skin_in};
use crate::profile::{profile_config_path, profile_hero_dir};
use crate::ricecompat::rice_compat;
use crate::schemes::{
    kitty_theme_path, load_theme_state, save_theme_state, select_shell_theme, theme_apps_on,
    theme_state_path, toren_cache_dir, write_palette, ThemeState,
};
use crate::util::{
    atomic_write, child_map, config_home, is_video, must_json, print_json, read_json_map,
    read_palette, rices_dir, set_active_rice, shell_store_path, state_home, toren_config_dir,
    write_stdout,
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;

const RICE_SCHEMA: i32 = 1;

const RICE_HYPR_LOOK: &[&str] = &["appearance", "cursor", "anim", "plugins", "dwindle", "master"];
const RICE_HYPR_LAYERS: &[&str] = &[
    "input",
    "windowRules",
    "layerRules",
    "appOverrides",
    "keybinds",
    "autostart",
    "env",
    "apps",
];
const RICE_EXTRA_LAYERS: &[&str] = &["brand"];
const RICE_SHELL_OMIT: &[&str] = &[
    "weatherLocation",
    "weatherUnit",
    "formatLocale",
    "language",
    "general",
    "displays",
];
const RICE_LAUNCHER_OMIT: &[&str] = &["weatherUnit", "heroImage"];
const BACKUP_STORES: &[&str] = &[
    "desktop.json",
    "shell.json",
    "launcher.json",
    "theme.json",
    "toren-wallpaper.json",
    "widgets.json",
    "visualizer.json",
    "decor.json",
    "brand.json",
    "profile.json",
];

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct RiceColor {
    #[serde(default)]
    pub mode: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub palette: String,
    #[serde(default, rename = "themeApps", skip_serializing_if = "Option::is_none")]
    pub theme_apps: Option<bool>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct RiceAssets {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub wallpaper: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub hero: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub cursor: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fonts: Vec<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub fastfetch: String,
    #[serde(
        default,
        rename = "fastfetchStyle",
        skip_serializing_if = "String::is_empty"
    )]
    pub fastfetch_style: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub lock: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Rice {
    #[serde(default)]
    pub schema: i32,
    #[serde(default)]
    pub slug: String,
    #[serde(default)]
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub author: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub blurb: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    #[serde(
        default,
        rename = "createdWith",
        skip_serializing_if = "String::is_empty"
    )]
    pub created_with: String,
    #[serde(default)]
    pub color: RiceColor,
    #[serde(default)]
    pub assets: RiceAssets,
    #[serde(default)]
    pub look: BTreeMap<String, Map<String, Value>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layers: Option<BTreeMap<String, Value>>,
}

#[derive(Clone, Debug, Serialize)]
struct RiceListEntry {
    #[serde(flatten)]
    rice: Rice,
    compat: String,
    active: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    preview: String,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    live: bool,
}

#[derive(Clone, Debug, Serialize)]
struct RiceTouch {
    path: String,
    kind: String,
    icon: String,
    label: String,
    provided: bool,
}

type RiceRunFn = Box<dyn Fn(&str, &[&str]) -> std::result::Result<(), String> + Send>;
type RiceReloadFn = Box<dyn Fn() + Send>;

static RICE_RUN: Mutex<Option<RiceRunFn>> = Mutex::new(None);
static RICE_RELOAD: Mutex<Option<RiceReloadFn>> = Mutex::new(None);

#[cfg(test)]
pub fn set_rice_run(f: Option<RiceRunFn>) {
    *RICE_RUN.lock().unwrap_or_else(|e| e.into_inner()) = f;
}

#[cfg(test)]
pub fn set_rice_reload(f: Option<RiceReloadFn>) {
    *RICE_RELOAD.lock().unwrap_or_else(|e| e.into_inner()) = f;
}

fn rice_run(name: &str, args: &[&str]) -> std::result::Result<(), String> {
    let hook = RICE_RUN.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(f) = hook.as_ref() {
        return f(name, args);
    }
    drop(hook);
    Command::new(name)
        .args(args)
        .status()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

fn rice_reload() {
    let hook = RICE_RELOAD.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(f) = hook.as_ref() {
        f();
        return;
    }
    drop(hook);
    reload_desktop();
}

fn launcher_store_path() -> PathBuf {
    toren_config_dir().join("launcher.json")
}
fn widgets_store_path() -> PathBuf {
    toren_config_dir().join("widgets.json")
}
fn visualizer_store_path() -> PathBuf {
    toren_config_dir().join("visualizer.json")
}
fn decor_store_path() -> PathBuf {
    toren_config_dir().join("decor.json")
}
fn brand_store_path() -> PathBuf {
    toren_config_dir().join("brand.json")
}
fn wallpaper_store_path() -> PathBuf {
    toren_config_dir().join("toren-wallpaper.json")
}
fn rice_path(slug: &str) -> PathBuf {
    rices_dir().join(slug).join("rice.json")
}

fn look_of<'a>(r: &'a Rice, key: &str) -> Map<String, Value> {
    r.look.get(key).cloned().unwrap_or_default()
}

fn pick(src: &Map<String, Value>, allow: Option<&[&str]>) -> Map<String, Value> {
    let mut out = Map::new();
    match allow {
        None => {
            for (k, v) in src {
                out.insert(k.clone(), v.clone());
            }
        }
        Some(keys) => {
            for k in keys {
                if let Some(v) = src.get(*k) {
                    out.insert((*k).to_string(), v.clone());
                }
            }
        }
    }
    out
}

fn omit(src: &Map<String, Value>, deny: &[&str]) -> Map<String, Value> {
    let mut out = src.clone();
    for k in deny {
        out.remove(*k);
    }
    out
}

fn overlay_store(path: impl AsRef<Path>, src: &Map<String, Value>, allow: Option<&[&str]>) -> Result<()> {
    let mut cur = read_json_map(path.as_ref());
    match allow {
        None => {
            for (k, v) in src {
                cur.insert(k.clone(), v.clone());
            }
        }
        Some(keys) => {
            for k in keys {
                if let Some(v) = src.get(*k) {
                    cur.insert((*k).to_string(), v.clone());
                }
            }
        }
    }
    atomic_write(path, &must_json(&Value::Object(cur)), 0o644)
}

fn apply_shell_look(src: &Map<String, Value>) -> Result<()> {
    let mut keys: Vec<String> = src.keys().cloned().collect();
    keys.sort();
    for (i, k) in keys.iter().enumerate() {
        let args = serde_json::json!({"path": k, "value": src.get(k).cloned().unwrap_or(Value::Null)});
        let res = crate::daemonclient::daemon_call::<Value>("settings.patch", Some(&args), None);
        if i == 0 {
            if let Err(e) = &res {
                if e.to_string()
                    .contains("the shell daemon is not answering")
                {
                    return overlay_store(shell_store_path(), src, None);
                }
            }
        }
        res?;
    }
    Ok(())
}

fn extract_store(path: impl AsRef<Path>, allow: Option<&[&str]>) -> Map<String, Value> {
    pick(&read_json_map(path), allow)
}

fn load_rice(slug: &str) -> Result<(Rice, PathBuf)> {
    let dir = rices_dir().join(slug);
    let b = fs::read(dir.join("rice.json"))?;
    let r: Rice = serde_json::from_slice(&b)?;
    Ok((r, dir))
}

fn save_rice(r: &Rice) -> Result<()> {
    atomic_write(rice_path(&r.slug), &must_json(r), 0o644)
}

fn list_rices() -> Vec<Rice> {
    let mut out = Vec::new();
    let Ok(entries) = fs::read_dir(rices_dir()) else {
        return out;
    };
    for e in entries.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if !e.path().is_dir() || name.starts_with('.') {
            continue;
        }
        if let Ok((r, _)) = load_rice(&name) {
            out.push(r);
        }
    }
    out.sort_by(|a, b| a.slug.cmp(&b.slug));
    out
}

fn slugify(s: &str) -> String {
    let mut b = String::new();
    let mut prev_dash = false;
    for r in s.trim().to_lowercase().chars() {
        if r.is_ascii_alphanumeric() {
            b.push(r);
            prev_dash = false;
        } else if !b.is_empty() && !prev_dash {
            b.push('-');
            prev_dash = true;
        }
    }
    b.trim_matches('-').to_string()
}

fn current_user() -> String {
    unsafe {
        let pw = libc::getpwuid(libc::getuid());
        if pw.is_null() || (*pw).pw_name.is_null() {
            return String::new();
        }
        std::ffi::CStr::from_ptr((*pw).pw_name)
            .to_string_lossy()
            .into_owned()
    }
}

fn toren_version() -> String {
    let Ok(out) = Command::new("toren").arg("version").output() else {
        return String::new();
    };
    if !out.status.success() {
        return String::new();
    }
    String::from_utf8_lossy(&out.stdout)
        .trim()
        .trim_start_matches('v')
        .to_string()
}

fn allowed(k: &str, allow: &[&str]) -> bool {
    allow.iter().any(|a| *a == k)
}

fn is_file(p: impl AsRef<Path>) -> bool {
    let p = p.as_ref();
    !p.as_os_str().is_empty() && p.is_file()
}

fn copy_file(src: impl AsRef<Path>, dst: impl AsRef<Path>) -> Result<()> {
    let b = fs::read(src)?;
    atomic_write(dst, &b, 0o644)
}

fn current_wallpaper() -> String {
    fs::read_to_string(state_home().join("toren-wallpaper"))
        .map(|s| s.trim().to_string())
        .unwrap_or_default()
}

fn launcher_hero() -> String {
    read_json_map(launcher_store_path())
        .get("heroImage")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string()
}

fn live_wall_dir() -> PathBuf {
    PathBuf::from(std::env::var("HOME").unwrap_or_default())
        .join("Pictures")
        .join("livewalls")
}

fn preview_frame_offset(video: &str) -> String {
    let Ok(b) = fs::read(state_home().join("toren-walls.json")) else {
        return "1".into();
    };
    #[derive(Deserialize)]
    struct T {
        #[serde(default)]
        image: String,
        #[serde(default)]
        frame: f64,
    }
    if let Ok(t) = serde_json::from_slice::<T>(&b) {
        if t.image == video && t.frame > 0.0 {
            return format!("{:.2}", t.frame);
        }
    }
    "1".into()
}

fn write_rice_preview(dir: &Path, wall: &str) {
    let out = dir.join("preview.png");
    if is_video(wall) {
        let _ = Command::new("ffmpeg")
            .args([
                "-y",
                "-ss",
                &preview_frame_offset(wall),
                "-i",
                wall,
                "-frames:v",
                "1",
                "-vf",
                "scale=1280:-2",
            ])
            .arg(&out)
            .status();
        return;
    }
    let ok = Command::new("ffmpeg")
        .args(["-y", "-i", wall, "-frames:v", "1", "-vf", "scale=1280:-2"])
        .arg(&out)
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    if !ok {
        let _ = copy_file(wall, &out);
    }
}

fn valid_asset_name(n: &str) -> bool {
    !n.is_empty() && !n.starts_with('.') && !n.contains('/') && !n.contains('\\')
}

fn safe_asset_path(p: &str) -> bool {
    if p.is_empty() {
        return true;
    }
    let path = Path::new(p);
    if path.is_absolute() {
        return false;
    }
    let clean = path
        .components()
        .fold(PathBuf::new(), |mut acc, c| {
            acc.push(c);
            acc
        });
    let clean_s = clean.to_string_lossy();
    if clean_s == ".." || clean_s.starts_with("../") {
        return false;
    }
    !p.contains('\\')
}

fn bundle_decor_assets(dir: &Path, decor: &mut Map<String, Value>) {
    let keys: Vec<String> = decor.keys().cloned().collect();
    for key in keys {
        let Some(Value::Object(ent)) = decor.get_mut(&key) else {
            continue;
        };
        let src = ent
            .get("src")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let p = src.strip_prefix("file://").unwrap_or(&src);
        if p.is_empty() || !is_file(p) {
            continue;
        }
        let ext = Path::new(p)
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| format!(".{e}"))
            .unwrap_or_default();
        let asset = format!("decor-{}{ext}", slugify(&key));
        if copy_file(p, dir.join(&asset)).is_ok() {
            ent.insert("src".into(), Value::String(format!("rice://{asset}")));
        }
    }
}

fn rehydrate_decor_assets(rice_dir: &Path, slug: &str, decor: &mut Map<String, Value>) {
    let out = toren_config_dir().join("rice-assets").join(slug);
    let keys: Vec<String> = decor.keys().cloned().collect();
    for key in keys {
        let Some(Value::Object(ent)) = decor.get_mut(&key) else {
            continue;
        };
        let src = ent
            .get("src")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        if !src.starts_with("rice://") {
            continue;
        }
        let name = src.trim_start_matches("rice://");
        let dst = out.join(name);
        if valid_asset_name(name)
            && is_file(rice_dir.join(name))
            && copy_file(rice_dir.join(name), &dst).is_ok()
        {
            ent.insert(
                "src".into(),
                Value::String(format!("file://{}", dst.display())),
            );
        } else {
            ent.insert("src".into(), Value::String(String::new()));
        }
    }
}

fn rehydrate_rice_asset(rice_dir: &Path, slug: &str, reference: &str) -> Option<PathBuf> {
    if !reference.starts_with("rice://") {
        return None;
    }
    let name = reference.trim_start_matches("rice://");
    let dst = toren_config_dir().join("rice-assets").join(slug).join(name);
    if valid_asset_name(name)
        && is_file(rice_dir.join(name))
        && copy_file(rice_dir.join(name), &dst).is_ok()
    {
        Some(dst)
    } else {
        None
    }
}

fn rehydrate_brand_assets(rice_dir: &Path, slug: &str, brand: &mut Map<String, Value>) {
    if let Some(src) = brand.get("markImage").and_then(|v| v.as_str()).map(|s| s.to_string()) {
        if src.starts_with("rice://") {
            if let Some(dst) = rehydrate_rice_asset(rice_dir, slug, &src) {
                brand.insert("markImage".into(), Value::String(dst.display().to_string()));
            } else {
                brand.remove("markImage");
            }
        }
    }
    if let Some(Value::Object(mut rc)) = brand.get("reloadCover").cloned() {
        let src = rc
            .get("path")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        if src.starts_with("rice://") {
            if let Some(dst) = rehydrate_rice_asset(rice_dir, slug, &src) {
                rc.insert("path".into(), Value::String(dst.display().to_string()));
                brand.insert("reloadCover".into(), Value::Object(rc));
            } else {
                brand.remove("reloadCover");
            }
        } else if !src.is_empty() && !is_file(&src) {
            brand.remove("reloadCover");
        }
    }
}

fn is_empty_layer(v: &Value) -> bool {
    match v {
        Value::Null => true,
        Value::Array(a) => a.is_empty(),
        Value::Object(m) => m.is_empty(),
        _ => false,
    }
}

fn capture_rice(name: &str, layers: &[String]) -> Result<Rice> {
    let slug = slugify(name);
    if slug.is_empty() {
        return Err(err("a rice needs a name"));
    }
    let hy = read_hypr_sections();
    let mut r = Rice {
        schema: RICE_SCHEMA,
        slug: slug.clone(),
        name: name.trim().to_string(),
        author: current_user(),
        created_with: toren_version(),
        look: BTreeMap::from([
            ("hypr".into(), pick(&hy, Some(RICE_HYPR_LOOK))),
            (
                "shell".into(),
                omit(&read_json_map(shell_store_path()), RICE_SHELL_OMIT),
            ),
            (
                "launcher".into(),
                omit(&read_json_map(launcher_store_path()), RICE_LAUNCHER_OMIT),
            ),
            ("widgets".into(), extract_store(widgets_store_path(), None)),
            (
                "visualizer".into(),
                extract_store(visualizer_store_path(), None),
            ),
            ("decor".into(), extract_store(decor_store_path(), None)),
            ("theme".into(), read_json_map(theme_state_path())),
            (
                "toren-wallpaper".into(),
                pick(&read_json_map(wallpaper_store_path()), Some(&["matugen"])),
            ),
        ]),
        ..Rice::default()
    };
    let mut layers = layers.to_vec();
    if layers.len() == 1 && layers[0] == "all" {
        layers = RICE_HYPR_LAYERS
            .iter()
            .chain(RICE_EXTRA_LAYERS.iter())
            .map(|s| (*s).to_string())
            .collect();
    }
    if !layers.is_empty() {
        let mut captured = BTreeMap::new();
        for l in &layers {
            if allowed(l, RICE_HYPR_LAYERS) {
                if let Some(v) = hy.get(l) {
                    if !is_empty_layer(v) {
                        captured.insert(l.clone(), v.clone());
                    }
                }
                continue;
            }
            if l == "brand" {
                let bm = read_json_map(brand_store_path());
                if !bm.is_empty() {
                    captured.insert(l.clone(), Value::Object(bm));
                }
            }
        }
        if !captured.is_empty() {
            r.layers = Some(captured);
        }
    }
    if let Some(Value::Object(cur)) = hy.get("cursor") {
        if let Some(Value::String(t)) = cur.get("theme") {
            r.assets.cursor = t.clone();
        }
    }
    let st = load_theme_state();
    if st.follow_wallpaper {
        r.color = RiceColor {
            mode: "wallpaper".into(),
            ..RiceColor::default()
        };
    } else {
        r.color = RiceColor {
            mode: "fixed".into(),
            palette: "palette.json".into(),
            ..RiceColor::default()
        };
    }
    r.color.theme_apps = Some(theme_apps_on(&st));
    save_rice(&r)?;
    let dir = rices_dir().join(&slug);
    let wp = current_wallpaper();
    if is_file(&wp) {
        let ext = Path::new(&wp)
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| format!(".{e}"))
            .unwrap_or_default();
        let asset = format!("wall{ext}");
        if copy_file(&wp, dir.join(&asset)).is_ok() {
            r.assets.wallpaper = asset;
        }
        write_rice_preview(&dir, &wp);
    }
    let hero = launcher_hero();
    if is_file(&hero) {
        let ext = Path::new(&hero)
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| format!(".{e}"))
            .unwrap_or_default();
        let asset = format!("hero{ext}");
        if copy_file(&hero, dir.join(&asset)).is_ok() {
            r.assets.hero = asset;
        }
    }
    if r.color.mode == "fixed"
        && copy_file(toren_cache_dir().join("colors.json"), dir.join("palette.json")).is_err()
    {
        r.color.mode = "wallpaper".into();
        r.color.palette.clear();
    }
    if let Some(decor) = r.look.get_mut("decor") {
        bundle_decor_assets(&dir, decor);
    }
    if let Some(layers) = r.layers.as_mut() {
        if let Some(Value::Object(bm)) = layers.get_mut("brand") {
            let mut changed = false;
            if let Some(mi) = bm.get("markImage").and_then(|v| v.as_str()).map(|s| s.to_string()) {
                if !mi.is_empty() && is_file(&mi) {
                    let ext = Path::new(&mi)
                        .extension()
                        .and_then(|e| e.to_str())
                        .map(|e| format!(".{e}"))
                        .unwrap_or_default();
                    let asset = format!("brandmark{ext}");
                    if copy_file(&mi, dir.join(&asset)).is_ok() {
                        bm.insert("markImage".into(), Value::String(format!("rice://{asset}")));
                        changed = true;
                    }
                }
            }
            if let Some(Value::Object(rc)) = bm.get_mut("reloadCover") {
                if let Some(p) = rc.get("path").and_then(|v| v.as_str()).map(|s| s.to_string()) {
                    if !p.is_empty() && is_file(&p) {
                        let ext = Path::new(&p)
                            .extension()
                            .and_then(|e| e.to_str())
                            .map(|e| format!(".{e}"))
                            .unwrap_or_default();
                        let asset = format!("reloadcover{ext}");
                        if copy_file(&p, dir.join(&asset)).is_ok() {
                            rc.insert("path".into(), Value::String(format!("rice://{asset}")));
                            changed = true;
                        }
                    }
                }
            }
            let _ = changed;
        }
    }
    if copy_file(fastfetch_config_path(), dir.join("fastfetch.jsonc")).is_ok() {
        r.assets.fastfetch_style = "fastfetch.jsonc".into();
    }
    if let Ok(m) = load_fastfetch() {
        if m.logo.kind == "image" {
            let src = ff_expand_tilde(&m.logo.source);
            let base = Path::new(&src)
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("");
            if base != "fastfetch-emblem.png" && is_file(&src) {
                let ext = Path::new(&src)
                    .extension()
                    .and_then(|e| e.to_str())
                    .map(|e| format!(".{e}"))
                    .unwrap_or_default();
                let asset = format!("emblem{ext}");
                if copy_file(&src, dir.join(&asset)).is_ok() {
                    r.assets.fastfetch = asset;
                }
            }
        }
    }
    let lock = read_lock_pref(&qylock_theme_pref());
    if !lock.is_empty() {
        r.assets.lock = lock;
    }
    save_rice(&r)?;
    Ok(r)
}

fn wallpaper_dir() -> PathBuf {
    PathBuf::from(std::env::var("HOME").unwrap_or_default())
        .join("Pictures")
        .join("Wallpapers")
}

fn set_launcher_hero(abs: &str) {
    let mut m = read_json_map(launcher_store_path());
    m.insert("heroImage".into(), Value::String(abs.to_string()));
    let _ = atomic_write(launcher_store_path(), &must_json(&Value::Object(m)), 0o644);
}

fn snapshot_stores(slot: &str) -> Result<()> {
    let dir = rices_dir().join(slot);
    for f in BACKUP_STORES {
        let src = toren_config_dir().join(f);
        if !is_file(&src) {
            continue;
        }
        copy_file(&src, dir.join(f))?;
    }
    let wp = current_wallpaper();
    if !wp.is_empty() {
        let _ = atomic_write(dir.join("wallpaper.path"), wp.as_bytes(), 0o644);
    }
    if is_file(fastfetch_config_path()) {
        let _ = copy_file(fastfetch_config_path(), dir.join("fastfetch.jsonc"));
    }
    let slug = read_lock_pref(&qylock_theme_pref());
    if !slug.is_empty() {
        let _ = atomic_write(dir.join("lock.slug"), slug.as_bytes(), 0o644);
    }
    Ok(())
}

fn ensure_baseline() {
    if !is_file(rices_dir().join(".baseline").join("desktop.json")) {
        let _ = snapshot_stores(".baseline");
    }
}

fn restore_rice(slot: &str) -> Result<()> {
    let dir = rices_dir().join(slot);
    let mut restored = false;
    for f in BACKUP_STORES {
        let src = dir.join(f);
        if !is_file(&src) {
            continue;
        }
        copy_file(&src, toren_config_dir().join(f))?;
        restored = true;
    }
    if !restored {
        return Err(err(format!("no backup to restore at {slot:?}")));
    }
    if let Ok(b) = fs::read_to_string(dir.join("wallpaper.path")) {
        let p = b.trim();
        if is_file(p) {
            let _ = rice_run("toren-wallpaper", &["wallpaper", "set", p]);
        } else {
            let _ = rice_run("toren-wallpaper", &["wallpaper", "repaint"]);
        }
    } else {
        let _ = rice_run("toren-wallpaper", &["wallpaper", "repaint"]);
    }
    let ff = dir.join("fastfetch.jsonc");
    if is_file(&ff) {
        let _ = copy_file(&ff, fastfetch_config_path());
    }
    if let Ok(b) = fs::read_to_string(dir.join("lock.slug")) {
        let slug = b.trim();
        if !slug.is_empty() {
            let _ = set_lock_skin_in(&qylock_themes_dir(), &qylock_theme_pref(), slug);
        }
    }
    desktop_client()
        .apply(desktop_store_path().to_str().unwrap_or(""))
        .map_err(|e| err(format!("apply desktop store: {e}")))?;
    rice_reload();
    Ok(())
}

fn apply_rice(slug: &str, layers: &[String]) -> Result<()> {
    let (r, dir) = load_rice(slug)?;
    if !safe_asset_path(&r.assets.wallpaper)
        || !safe_asset_path(&r.assets.hero)
        || !safe_asset_path(&r.assets.fastfetch)
        || !safe_asset_path(&r.assets.fastfetch_style)
        || !safe_asset_path(&r.assets.lock)
        || !safe_asset_path(&r.color.palette)
    {
        return Err(err(format!("rice {slug:?} contains an unsafe asset path")));
    }
    for fp in &r.assets.fonts {
        if !safe_asset_path(fp) {
            return Err(err(format!("rice {slug:?} contains an unsafe font path")));
        }
    }
    let _ = snapshot_stores(".previous");
    ensure_baseline();

    overlay_hypr_sections(&look_of(&r, "hypr"), Some(RICE_HYPR_LOOK))
        .map_err(|e| err(format!("apply hypr look: {e}")))?;

    let mut layers = layers.to_vec();
    if layers.len() == 1 && layers[0] == "all" {
        if let Some(ls) = &r.layers {
            layers = ls.keys().cloned().collect();
        }
    }
    if !layers.is_empty() {
        if let Some(rice_layers) = r.layers.clone() {
            let mut sections = Map::new();
            for l in &layers {
                let Some(raw) = rice_layers.get(l) else {
                    continue;
                };
                if l == "brand" {
                    if let Value::Object(mut bm) = raw.clone() {
                        if !bm.is_empty() {
                            rehydrate_brand_assets(&dir, &r.slug, &mut bm);
                            overlay_store(brand_store_path(), &bm, None)
                                .map_err(|e| err(format!("apply brand: {e}")))?;
                        }
                    }
                    continue;
                }
                sections.insert(l.clone(), raw.clone());
            }
            if !sections.is_empty() {
                set_hypr_sections(sections).map_err(|e| err(format!("apply hypr look: {e}")))?;
            }
        }
    }
    apply_shell_look(&look_of(&r, "shell")).map_err(|e| err(format!("apply shell look: {e}")))?;
    overlay_store(launcher_store_path(), &look_of(&r, "launcher"), None)
        .map_err(|e| err(format!("apply launcher look: {e}")))?;
    let widgets = look_of(&r, "widgets");
    if !widgets.is_empty() {
        overlay_store(widgets_store_path(), &widgets, None)
            .map_err(|e| err(format!("apply widgets look: {e}")))?;
    }
    let visualizer = look_of(&r, "visualizer");
    if !visualizer.is_empty() {
        overlay_store(visualizer_store_path(), &visualizer, None)
            .map_err(|e| err(format!("apply visualizer look: {e}")))?;
    }
    let mut decor = look_of(&r, "decor");
    if !decor.is_empty() {
        rehydrate_decor_assets(&dir, &r.slug, &mut decor);
        overlay_store(decor_store_path(), &decor, None)
            .map_err(|e| err(format!("apply decor look: {e}")))?;
    }
    let wall_look = look_of(&r, "toren-wallpaper");
    if !wall_look.is_empty() {
        overlay_store(wallpaper_store_path(), &wall_look, None)
            .map_err(|e| err(format!("apply toren-wallpaper look: {e}")))?;
    }

    let theme_apps = r.color.theme_apps;
    if !r.assets.wallpaper.is_empty() {
        let dest_dir = if is_video(&r.assets.wallpaper) {
            live_wall_dir()
        } else {
            wallpaper_dir()
        };
        let _ = fs::create_dir_all(&dest_dir);
        let ext = Path::new(&r.assets.wallpaper)
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| format!(".{e}"))
            .unwrap_or_default();
        let dst = dest_dir.join(format!("{}{ext}", r.slug));
        if copy_file(dir.join(&r.assets.wallpaper), &dst).is_ok() {
            let _ = rice_run(
                "toren-wallpaper",
                &["wallpaper", "set", dst.to_str().unwrap_or("")],
            );
        }
    }
    let rice_theme_state = || {
        let mut st = load_theme_state();
        let tj = look_of(&r, "theme");
        if !tj.is_empty() {
            if let Ok(parsed) = serde_json::from_value::<ThemeState>(Value::Object(tj)) {
                st = parsed;
            }
        }
        if let Some(ta) = theme_apps {
            st.theme_apps = Some(ta);
        }
        st
    };
    if r.color.mode == "fixed" {
        if !static_theme_active() {
            select_shell_theme("Default");
        }
        let mut st = rice_theme_state();
        st.follow_wallpaper = false;
        if look_of(&r, "theme").is_empty() {
            st.scheme.clear();
        }
        save_theme_state(&st);
        if let Some(pal) = read_palette(dir.join(&r.color.palette)) {
            write_palette(&pal);
        }
        let _ = rice_run("toren-wallpaper", &["wallpaper", "repaint"]);
    } else {
        select_shell_theme("Wallpaper");
        let mut st = rice_theme_state();
        st.follow_wallpaper = true;
        save_theme_state(&st);
    }
    if !r.assets.hero.is_empty() {
        let ext = Path::new(&r.assets.hero)
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| format!(".{e}"))
            .unwrap_or_default();
        let dst = toren_config_dir().join(format!("rice-hero{ext}"));
        if copy_file(dir.join(&r.assets.hero), &dst).is_ok() {
            set_launcher_hero(dst.to_str().unwrap_or(""));
        }
    }
    if !r.assets.cursor.is_empty() {
        let mut ns = read_json_map(desktop_store_path());
        child_map(child_map(&mut ns, "desktop"), "cursor").insert(
            "theme".into(),
            Value::String(r.assets.cursor.clone()),
        );
        let _ = atomic_write(desktop_store_path(), &must_json(&Value::Object(ns)), 0o644);
        let (theme, size) = effective_cursor();
        set_live_cursor(&theme, size);
    }
    if !r.assets.fastfetch_style.is_empty() {
        let _ = copy_file(dir.join(&r.assets.fastfetch_style), fastfetch_config_path());
    }
    if !r.assets.fastfetch.is_empty() {
        let _ = apply_fastfetch_emblem(dir.join(&r.assets.fastfetch).to_str().unwrap_or(""));
    }
    if !r.assets.lock.is_empty() {
        let _ = set_lock_skin_in(&qylock_themes_dir(), &qylock_theme_pref(), &r.assets.lock);
    }
    let mut prof = look_of(&r, "profile");
    if !prof.is_empty() {
        if let Some(Value::Object(mut hero)) = prof.get("hero").cloned() {
            if let Some(src) = hero.get("source").and_then(|v| v.as_str()).map(|s| s.to_string()) {
                if !src.is_empty() {
                    let hero_dir = profile_hero_dir();
                    let _ = fs::create_dir_all(&hero_dir);
                    let ext = Path::new(&src)
                        .extension()
                        .and_then(|e| e.to_str())
                        .map(|e| format!(".{e}"))
                        .unwrap_or_default();
                    let name = format!("rice-{}{ext}", r.slug);
                    if copy_file(dir.join(&src), hero_dir.join(&name)).is_ok() {
                        hero.insert("source".into(), Value::String(name));
                        prof.insert("hero".into(), Value::Object(hero));
                    }
                }
            }
        }
        overlay_store(profile_config_path(), &prof, None)
            .map_err(|e| err(format!("apply profile: {e}")))?;
    }

    desktop_client()
        .apply(desktop_store_path().to_str().unwrap_or(""))
        .map_err(|e| err(format!("apply desktop store: {e}")))?;
    rice_reload();
    Ok(())
}

fn active_path() -> PathBuf {
    rices_dir().join(".active")
}

fn active_rice() -> String {
    fs::read_to_string(active_path())
        .map(|s| s.trim().to_string())
        .unwrap_or_default()
}

fn reapply_rice_emblem() -> Result<String> {
    let slug = active_rice();
    if slug.is_empty() {
        return Ok(String::new());
    }
    let Ok((r, dir)) = load_rice(&slug) else {
        return Ok(String::new());
    };
    if r.assets.fastfetch.is_empty() || !fastfetch_on_shipped_emblem() {
        return Ok(String::new());
    }
    apply_fastfetch_emblem(dir.join(&r.assets.fastfetch).to_str().unwrap_or(""))
}

fn list_rice_entries() -> Vec<RiceListEntry> {
    let active = active_rice();
    let mut out = Vec::new();
    for r in list_rices() {
        let live = is_video(&r.assets.wallpaper);
        let dir = rices_dir().join(&r.slug);
        let mut preview = String::new();
        let preview_png = dir.join("preview.png");
        if is_file(&preview_png) {
            preview = format!("file://{}", preview_png.display());
        } else if !r.assets.wallpaper.is_empty() && !live && is_file(dir.join(&r.assets.wallpaper)) {
            preview = format!("file://{}", dir.join(&r.assets.wallpaper).display());
        }
        out.push(RiceListEntry {
            compat: rice_compat(&r.created_with, &toren_version()).to_string(),
            active: r.slug == active,
            preview,
            live,
            rice: r,
        });
    }
    out
}

fn valid_rice_slug(slug: &str) -> bool {
    !slug.is_empty() && !slug.starts_with('.') && !slug.contains('/') && !slug.contains('\\')
}

fn set_rice_wallpaper(slug: &str, src: &str) -> Result<()> {
    if !valid_rice_slug(slug) {
        return Err(err(format!("bad rice slug {slug:?}")));
    }
    if !is_file(src) {
        return Err(err(format!("no such file: {src}")));
    }
    let (mut r, dir) = load_rice(slug)?;
    let ext = Path::new(src)
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| format!(".{e}"))
        .unwrap_or_default();
    let asset = format!("wall{ext}");
    copy_file(src, dir.join(&asset))?;
    if !r.assets.wallpaper.is_empty() && r.assets.wallpaper != asset {
        let _ = fs::remove_file(dir.join(&r.assets.wallpaper));
    }
    r.assets.wallpaper = asset;
    write_rice_preview(&dir, src);
    save_rice(&r)
}

fn home_rel(p: &str) -> String {
    if let Ok(h) = std::env::var("HOME") {
        if !h.is_empty() && p.starts_with(&h) {
            return format!("~{}", &p[h.len()..]);
        }
    }
    p.to_string()
}

fn rice_touches(r: &Rice, dir: &Path) -> Vec<RiceTouch> {
    let cfg = toren_config_dir();
    let mut touches = vec![
        RiceTouch {
            path: home_rel(&cfg.join("hypr.json").display().to_string()),
            kind: "config".into(),
            icon: "window".into(),
            label: "Windows: decoration and motion".into(),
            provided: !look_of(r, "hypr").is_empty(),
        },
        RiceTouch {
            path: home_rel(&cfg.join("shell.json").display().to_string()),
            kind: "config".into(),
            icon: "widgets".into(),
            label: "Shell: bar skin and modules".into(),
            provided: !look_of(r, "shell").is_empty(),
        },
        RiceTouch {
            path: home_rel(&cfg.join("theme.json").display().to_string()),
            kind: "config".into(),
            icon: "palette".into(),
            label: "Colours: palette master".into(),
            provided: !r.color.mode.is_empty() || !look_of(r, "theme").is_empty(),
        },
        RiceTouch {
            path: home_rel(&cfg.join("launcher.json").display().to_string()),
            kind: "config".into(),
            icon: "rocket".into(),
            label: "Launcher: hero and card".into(),
            provided: !look_of(r, "launcher").is_empty() || !r.assets.hero.is_empty(),
        },
        RiceTouch {
            path: home_rel(&cfg.join("widgets.json").display().to_string()),
            kind: "config".into(),
            icon: "widgets".into(),
            label: "Desktop widgets: clock and calendar".into(),
            provided: !look_of(r, "widgets").is_empty(),
        },
        RiceTouch {
            path: home_rel(&cfg.join("visualizer.json").display().to_string()),
            kind: "config".into(),
            icon: "widgets".into(),
            label: "Audio visualiser".into(),
            provided: !look_of(r, "visualizer").is_empty(),
        },
        RiceTouch {
            path: home_rel(&cfg.join("decor.json").display().to_string()),
            kind: "config".into(),
            icon: "image".into(),
            label: "Desktop decors (pictures bundled)".into(),
            provided: !look_of(r, "decor").is_empty(),
        },
        RiceTouch {
            path: home_rel(
                &toren_hubd_wm::hypr_config_dir()
                    .join("settings.conf")
                    .display()
                    .to_string(),
            ),
            kind: "output".into(),
            icon: "refresh".into(),
            label: "Hyprland settings (regenerated)".into(),
            provided: true,
        },
    ];
    if r.color.mode == "fixed" {
        touches.push(RiceTouch {
            path: home_rel(&toren_cache_dir().join("colors.json").display().to_string()),
            kind: "output".into(),
            icon: "refresh".into(),
            label: "Colour palette (toren cache)".into(),
            provided: true,
        });
        touches.push(RiceTouch {
            path: home_rel(&kitty_theme_path().display().to_string()),
            kind: "output".into(),
            icon: "terminal".into(),
            label: "kitty colours".into(),
            provided: true,
        });
    }
    if r.color.theme_apps.is_none() || r.color.theme_apps == Some(true) {
        touches.push(RiceTouch {
            path: home_rel(
                &config_home()
                    .join("gtk-3.0")
                    .join("gtk.css")
                    .display()
                    .to_string(),
            ),
            kind: "output".into(),
            icon: "widgets".into(),
            label: "GTK / GUI apps (Files, editors)".into(),
            provided: true,
        });
    }
    if !r.assets.wallpaper.is_empty() {
        let label = if is_video(&r.assets.wallpaper) {
            "Desktop wallpaper (live video)"
        } else {
            "Desktop wallpaper"
        };
        touches.push(RiceTouch {
            path: home_rel(&dir.join(&r.assets.wallpaper).display().to_string()),
            kind: "asset".into(),
            icon: "wallpaper".into(),
            label: label.into(),
            provided: true,
        });
    }
    if !r.assets.hero.is_empty() {
        touches.push(RiceTouch {
            path: home_rel(&dir.join(&r.assets.hero).display().to_string()),
            kind: "asset".into(),
            icon: "image".into(),
            label: "Launcher hero".into(),
            provided: true,
        });
    }
    if !r.color.palette.is_empty() {
        touches.push(RiceTouch {
            path: home_rel(&dir.join(&r.color.palette).display().to_string()),
            kind: "asset".into(),
            icon: "palette".into(),
            label: "Fixed 16-colour palette".into(),
            provided: is_file(dir.join(&r.color.palette)),
        });
    }
    if !r.assets.cursor.is_empty() {
        touches.push(RiceTouch {
            path: r.assets.cursor.clone(),
            kind: "asset".into(),
            icon: "mouse".into(),
            label: "Cursor theme".into(),
            provided: true,
        });
    }
    let layer_rows = [
        ("keybinds", "keyboard", "Keybinds"),
        ("input", "mouse", "Input (pointer, keyboard)"),
        ("windowRules", "window", "Window rules"),
        ("layerRules", "widgets", "Layer rules"),
        ("appOverrides", "window", "Per-app overrides"),
        ("autostart", "rocket", "Autostart"),
        ("env", "variable", "Environment"),
        ("brand", "image", "Brand mark and name"),
    ];
    if let Some(layers) = &r.layers {
        for (key, icon, label) in layer_rows {
            if layers.contains_key(key) {
                let store = if key == "brand" { "brand.json" } else { "hypr.json" };
                touches.push(RiceTouch {
                    path: home_rel(&cfg.join(store).display().to_string()),
                    kind: "config".into(),
                    icon: icon.into(),
                    label: label.into(),
                    provided: true,
                });
            }
        }
    }
    touches
}

fn rice_files(slug: &str) -> Result<()> {
    let (r, dir) = load_rice(slug)?;
    print_json(&serde_json::json!({
        "touches": rice_touches(&r, &dir),
        "config": String::from_utf8_lossy(&must_json(&r)),
    }))
}

fn export_readme(r: &Rice) -> String {
    let name = if r.name.is_empty() { &r.slug } else { &r.name };
    let mut b = format!("Toren rice: {name}\n");
    if !r.author.is_empty() {
        b.push_str(&format!("By {}\n", r.author));
    }
    if !r.blurb.is_empty() {
        b.push_str(&format!("\n{}\n", r.blurb));
    }
    b.push_str("\nContents\n");
    b.push_str("  rice.json    the manifest: the look values and asset names\n");
    b.push_str("  configs/     the same look broken out per config file, to read\n");
    if !r.color.palette.is_empty() {
        b.push_str("  palette.json the fixed 16-colour palette\n");
    }
    if !r.assets.wallpaper.is_empty() {
        let kind = if is_video(&r.assets.wallpaper) {
            "the live desktop wallpaper (video)"
        } else {
            "the desktop wallpaper"
        };
        b.push_str(&format!("  {}   {kind}\n", r.assets.wallpaper));
    }
    if !r.assets.hero.is_empty() {
        b.push_str(&format!("  {}   the launcher hero image\n", r.assets.hero));
    }
    if !look_of(r, "decor").is_empty() {
        b.push_str("  decor-*      the desktop decors' pictures\n");
    }
    b.push_str(&format!(
        "\nDrop this folder into ~/.config/toren/rices/ and apply it from\nToren Settings > Appearance > Rices, or `toren-hubd rice apply {}`.\n",
        r.slug
    ));
    b
}

fn export_rice(slug: &str, dest: &str) -> Result<String> {
    if !valid_rice_slug(slug) {
        return Err(err(format!("bad rice slug {slug:?}")));
    }
    let (r, dir) = load_rice(slug)?;
    if !Path::new(dest).is_dir() {
        return Err(err(format!("not a folder: {dest}")));
    }
    let out = Path::new(dest).join(slug);
    fs::create_dir_all(&out)?;
    for e in fs::read_dir(&dir)? {
        let e = e?;
        if e.path().is_dir() {
            continue;
        }
        copy_file(e.path(), out.join(e.file_name()))?;
    }
    let cfg_dir = out.join("configs");
    fs::create_dir_all(&cfg_dir)?;
    for (store, vals) in &r.look {
        if vals.is_empty() {
            continue;
        }
        atomic_write(
            cfg_dir.join(format!("{store}.json")),
            &must_json(&Value::Object(vals.clone())),
            0o644,
        )?;
    }
    atomic_write(out.join("README.txt"), export_readme(&r).as_bytes(), 0o644)?;
    Ok(out.display().to_string())
}

fn delete_rice(slug: &str) -> Result<()> {
    if !valid_rice_slug(slug) {
        return Err(err(format!("bad rice slug {slug:?}")));
    }
    if slug == active_rice() {
        set_active_rice("");
    }
    fs::remove_dir_all(rices_dir().join(slug))?;
    Ok(())
}

fn save_rice_json(s: &str) -> Result<()> {
    let mut r: Rice = serde_json::from_str(s).map_err(|e| err(format!("parse rice JSON: {e}")))?;
    if !valid_rice_slug(&r.slug) {
        return Err(err("rice needs a valid slug"));
    }
    if r.schema == 0 {
        r.schema = RICE_SCHEMA;
    }
    save_rice(&r)
}

fn import_rice(src: &str) -> Result<Rice> {
    let b = fs::read(Path::new(src).join("rice.json"))
        .map_err(|_| err(format!("not a rice folder (no rice.json): {src}")))?;
    let mut r: Rice = serde_json::from_slice(&b).map_err(|e| err(format!("bad rice.json: {e}")))?;
    let mut slug = slugify(&r.name);
    if slug.is_empty() {
        slug = slugify(&r.slug);
    }
    if slug.is_empty() {
        return Err(err("rice.json names no rice"));
    }
    let base = slug.clone();
    let mut i = 2;
    while is_file(rice_path(&slug)) {
        slug = format!("{base}-{i}");
        i += 1;
    }
    r.slug = slug.clone();
    let dir = rices_dir().join(&slug);
    for e in fs::read_dir(src)? {
        let e = e?;
        let n = e.file_name().to_string_lossy().into_owned();
        if e.path().is_dir() || n == "rice.json" || n == "README.txt" || n.starts_with('.') {
            continue;
        }
        copy_file(e.path(), dir.join(&n))?;
    }
    save_rice(&r)?;
    Ok(r)
}

fn fork_rice(slug: &str) -> Result<Rice> {
    let (mut r, dir) = load_rice(slug)?;
    let mut new_slug = format!("{slug}-copy");
    let mut i = 2;
    while is_file(rice_path(&new_slug)) {
        new_slug = format!("{slug}-copy-{i}");
        i += 1;
    }
    let new_dir = rices_dir().join(&new_slug);
    if let Ok(entries) = fs::read_dir(&dir) {
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if e.path().is_dir() || name == "rice.json" {
                continue;
            }
            let _ = copy_file(e.path(), new_dir.join(name));
        }
    }
    r.slug = new_slug;
    r.name = format!("{} copy", r.name.trim());
    save_rice(&r)?;
    Ok(r)
}

fn preflight_data() -> Value {
    let hy = read_hypr_sections();
    let mut layers = Vec::new();
    for l in RICE_HYPR_LAYERS {
        if let Some(v) = hy.get(*l) {
            if !is_empty_layer(v) {
                layers.push((*l).to_string());
            }
        }
    }
    if !read_json_map(brand_store_path()).is_empty() {
        layers.push("brand".into());
    }
    let mut decors = 0;
    for v in read_json_map(decor_store_path()).values() {
        if let Value::Object(ent) = v {
            if !ent.is_empty() {
                decors += 1;
            }
        }
    }
    let wall = current_wallpaper();
    serde_json::json!({
        "wallpaper": !wall.is_empty() && is_file(&wall),
        "live": is_video(&wall),
        "decors": decors,
        "widgets": !read_json_map(widgets_store_path()).is_empty(),
        "visualizer": !read_json_map(visualizer_store_path()).is_empty(),
        "fastfetch": is_file(fastfetch_config_path()),
        "lock": !read_lock_pref(&qylock_theme_pref()).is_empty(),
        "layers": layers,
        "fixed": !load_theme_state().follow_wallpaper,
        "themeApps": theme_apps_on(&load_theme_state()),
    })
}

pub fn run_rice(args: &[String]) -> Result<()> {
    if args.is_empty() {
        return Err(err(
            "rice needs list|preflight|capture|apply|restore|save|fork|delete|import|setwall|files|export|emblem",
        ));
    }
    match args[0].as_str() {
        "preflight" => print_json(&preflight_data()),
        "list" => print_json(&list_rice_entries()),
        "capture" => {
            if args.len() < 2 {
                return Err(err("rice capture needs a name"));
            }
            let r = capture_rice(&args[1], &args[2..])?;
            print_json(&r)
        }
        "apply" => {
            if args.len() < 2 {
                return Err(err("rice apply needs a slug"));
            }
            apply_rice(&args[1], &args[2..])?;
            set_active_rice(&args[1]);
            Ok(())
        }
        "emblem" => {
            let p = reapply_rice_emblem()?;
            if !p.is_empty() {
                write_stdout(format!("{p}\n").as_bytes());
            }
            Ok(())
        }
        "restore" => {
            let slot = if args.len() >= 2 && args[1] == "previous" {
                ".previous"
            } else {
                ".baseline"
            };
            restore_rice(slot)?;
            set_active_rice("");
            Ok(())
        }
        "save" => {
            if args.len() < 2 {
                return Err(err("rice save needs a JSON argument"));
            }
            save_rice_json(&args[1])
        }
        "fork" => {
            if args.len() < 2 {
                return Err(err("rice fork needs a slug"));
            }
            print_json(&fork_rice(&args[1])?)
        }
        "delete" => {
            if args.len() < 2 {
                return Err(err("rice delete needs a slug"));
            }
            delete_rice(&args[1])
        }
        "import" => {
            if args.len() < 2 {
                return Err(err("rice import needs a folder"));
            }
            print_json(&import_rice(&args[1])?)
        }
        "setwall" => {
            if args.len() < 3 {
                return Err(err("rice setwall needs a slug and an image path"));
            }
            set_rice_wallpaper(&args[1], &args[2])
        }
        "files" => {
            if args.len() < 2 {
                return Err(err("rice files needs a slug"));
            }
            rice_files(&args[1])
        }
        "export" => {
            if args.len() < 3 {
                return Err(err("rice export needs a slug and a destination folder"));
            }
            let out = export_rice(&args[1], &args[2])?;
            print_json(&serde_json::json!({"path": out}))
        }
        other => Err(err(format!("unknown rice subcommand: {other}"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop::set_hypr_sections;
    use crate::fastfetch::load_fastfetch;
    use crate::lock::{qylock_theme_pref, qylock_themes_dir, read_lock_pref};
    use crate::schemes::{gtk_theme_choice, load_theme_state, theme_apps_on, theme_state_path};
    use crate::testutil::TestEnv;
    use crate::util::{read_json_map, rices_dir, shell_store_path};
    use std::fs;
    use std::path::PathBuf;
    use std::sync::{Arc, Mutex};

    fn write_desktop_store(flat: &str) {
        let m: Map<String, Value> = serde_json::from_str(flat).unwrap();
        set_hypr_sections(m).unwrap();
    }

    fn write(p: impl AsRef<Path>, body: &str) {
        let p = p.as_ref();
        if let Some(dir) = p.parent() {
            fs::create_dir_all(dir).unwrap();
        }
        fs::write(p, body).unwrap();
    }

    fn json_num(v: &Value) -> f64 {
        v.as_f64()
            .or_else(|| v.as_i64().map(|i| i as f64))
            .unwrap_or(f64::NAN)
    }

    fn mock_rice_io() {
        set_rice_run(Some(Box::new(|_, _| Ok(()))));
        set_rice_reload(Some(Box::new(|| {})));
    }

    fn unmock_rice_io() {
        set_rice_run(None);
        set_rice_reload(None);
    }

    #[test]
    fn test_shell_capture_omits_personal_and_overlays_whole() {
        let env = TestEnv::new();
        let p = shell_store_path();
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        write(
            &p,
            r#"{"barStyle":"noctalia","frameBars":{"style":"slate-frame"},"weatherLocation":"Oslo","fontScale":1.3}"#,
        );
        let look = omit(&read_json_map(&p), RICE_SHELL_OMIT);
        assert_eq!(look.get("barStyle").and_then(|v| v.as_str()), Some("noctalia"));
        assert!(look.get("fontScale").is_some());
        assert!(look.get("weatherLocation").is_none());

        let recipient = env.config.join("recipient.json");
        write(
            &recipient,
            r#"{"barStyle":"caelestia","weatherLocation":"Berlin"}"#,
        );
        overlay_store(&recipient, &look, None).unwrap();
        let got = read_json_map(&recipient);
        assert_eq!(got.get("barStyle").and_then(|v| v.as_str()), Some("noctalia"));
        assert_eq!(
            got.get("frameBars")
                .and_then(|v| v.get("style"))
                .and_then(|v| v.as_str()),
            Some("slate-frame")
        );
        assert_eq!(
            got.get("weatherLocation").and_then(|v| v.as_str()),
            Some("Berlin")
        );
    }

    #[test]
    fn test_save_load_list_rice() {
        let _env = TestEnv::new();
        let mut look = BTreeMap::new();
        let mut shell = Map::new();
        shell.insert(
            "frameBars".into(),
            serde_json::json!({"style": "toren-frame"}),
        );
        look.insert("shell".into(), shell);
        let r = Rice {
            schema: RICE_SCHEMA,
            slug: "demo".into(),
            name: "Demo".into(),
            created_with: "0.6.8".into(),
            color: RiceColor {
                mode: "wallpaper".into(),
                ..RiceColor::default()
            },
            look,
            ..Rice::default()
        };
        save_rice(&r).unwrap();
        let (got, _) = load_rice("demo").unwrap();
        assert_eq!(
            got.look
                .get("shell")
                .and_then(|m| m.get("frameBars"))
                .and_then(|v| v.get("style"))
                .and_then(|v| v.as_str()),
            Some("toren-frame")
        );
        fs::create_dir_all(rices_dir().join(".baseline")).unwrap();
        let ls = list_rices();
        assert_eq!(ls.len(), 1);
        assert_eq!(ls[0].slug, "demo");
    }

    #[test]
    fn test_rice_capture() {
        let env = TestEnv::new();
        fs::create_dir_all(env.config.join("toren")).unwrap();
        write_desktop_store(
            r#"{"appearance":{"rounding":10},"cursor":{"theme":"Bibata-Modern-Ice","size":24},"input":{"sensitivity":0.2}}"#,
        );
        write(
            shell_store_path(),
            r#"{"frameBars":{"style":"toren-frame"},"weatherLocation":"Oslo","sidebarWidth":360}"#,
        );
        write(
            launcher_store_path(),
            r#"{"heroStrength":0.5,"showWeather":true}"#,
        );
        write(theme_state_path(), r#"{"followWallpaper":true}"#);

        let r = capture_rice("My Rice", &[]).unwrap();
        assert_eq!(r.slug, "my-rice");
        assert!(r.look.get("hypr").and_then(|m| m.get("appearance")).is_some());
        assert!(r.look.get("hypr").and_then(|m| m.get("input")).is_none());
        assert_eq!(
            r.look
                .get("shell")
                .and_then(|m| m.get("frameBars"))
                .and_then(|v| v.get("style"))
                .and_then(|v| v.as_str()),
            Some("toren-frame")
        );
        assert!(r.look.get("shell").and_then(|m| m.get("weatherLocation")).is_none());
        assert!(r.look.get("shell").and_then(|m| m.get("sidebarWidth")).is_some());
        assert_eq!(r.assets.cursor, "Bibata-Modern-Ice");
        assert_eq!(r.color.mode, "wallpaper");
        assert!(r.layers.is_none());

        let r2 = capture_rice("With Layer", &["input".into()]).unwrap();
        assert!(r2.layers.as_ref().and_then(|l| l.get("input")).is_some());
    }

    #[test]
    fn test_rice_apply_merges_and_restore_reverts() {
        let env = TestEnv::new();
        fs::create_dir_all(env.config.join("toren")).unwrap();
        let calls = Arc::new(Mutex::new(Vec::<String>::new()));
        let calls2 = calls.clone();
        set_rice_run(Some(Box::new(move |name, _| {
            calls2.lock().unwrap().push(name.to_string());
            Ok(())
        })));
        let calls3 = calls.clone();
        set_rice_reload(Some(Box::new(move || {
            calls3.lock().unwrap().push("reload".into());
        })));

        write_desktop_store(
            r#"{"appearance":{"rounding":2},"cursor":{"theme":"Bibata-Modern-Ice","size":24}}"#,
        );
        write(
            shell_store_path(),
            r#"{"frameBars":{"style":"slate-frame","rails":{"top":{"size":44}}},"weatherLocation":"Oslo","sidebarWidth":360}"#,
        );
        write(launcher_store_path(), r#"{"heroStrength":0.6}"#);
        write(theme_state_path(), r#"{"followWallpaper":true}"#);

        fs::create_dir_all(rices_dir().join("cool")).unwrap();
        write(
            rices_dir().join("cool").join("palette.json"),
            r##"{"background":"#101010","color4":"#ff8800","foreground":"#eeeeee"}"##,
        );
        write(
            rice_path("cool"),
            r#"{"schema":1,"slug":"cool","name":"Cool","color":{"mode":"fixed","palette":"palette.json"},"look":{"hypr":{"appearance":{"rounding":18}},"shell":{"frameBars":{"style":"toren-frame","rails":{"top":{"size":38}}}},"launcher":{}}}"#,
        );
        apply_rice("cool", &[]).unwrap();
        let shell = read_json_map(shell_store_path());
        assert_eq!(
            shell
                .get("frameBars")
                .and_then(|v| v.get("style"))
                .and_then(|v| v.as_str()),
            Some("toren-frame")
        );
        assert_eq!(json_num(shell.get("sidebarWidth").unwrap()), 360.0);
        let hy = read_hypr_sections();
        assert_eq!(
            json_num(hy.get("appearance").unwrap().get("rounding").unwrap()),
            18.0
        );
        assert!(!load_theme_state().follow_wallpaper);
        assert!(is_file(env.cache.join("toren").join("colors.json")));
        assert!(calls.lock().unwrap().iter().any(|c| c == "reload"));

        restore_rice(".baseline").unwrap();
        let shell2 = read_json_map(shell_store_path());
        assert_eq!(
            shell2
                .get("frameBars")
                .and_then(|v| v.get("style"))
                .and_then(|v| v.as_str()),
            Some("slate-frame")
        );
        assert!(load_theme_state().follow_wallpaper);
        unmock_rice_io();
    }

    #[test]
    fn test_theme_apps_round_trip() {
        let env = TestEnv::new();
        fs::create_dir_all(env.config.join("toren")).unwrap();
        mock_rice_io();
        assert!(theme_apps_on(&load_theme_state()));

        write_desktop_store(r#"{"appearance":{"rounding":2}}"#);
        write(shell_store_path(), r#"{"frameBars":{"style":"slate-frame"}}"#);
        write(launcher_store_path(), r#"{}"#);
        write(
            theme_state_path(),
            r#"{"followWallpaper":true,"themeApps":false}"#,
        );
        let r = capture_rice("Bare", &[]).unwrap();
        assert_eq!(r.color.theme_apps, Some(false));

        write(
            theme_state_path(),
            r#"{"followWallpaper":true,"themeApps":true}"#,
        );
        apply_rice("bare", &[]).unwrap();
        assert!(!theme_apps_on(&load_theme_state()));

        write(
            theme_state_path(),
            r#"{"followWallpaper":true,"themeApps":true}"#,
        );
        fs::create_dir_all(rices_dir().join("legacy")).unwrap();
        write(
            rice_path("legacy"),
            r#"{"schema":1,"slug":"legacy","name":"Legacy","color":{"mode":"wallpaper"},"look":{"hypr":{},"shell":{},"launcher":{}}}"#,
        );
        apply_rice("legacy", &[]).unwrap();
        assert!(theme_apps_on(&load_theme_state()));
        unmock_rice_io();
    }

    #[test]
    fn test_rice_touches_and_export() {
        let env = TestEnv::new();
        let mut look = BTreeMap::new();
        look.insert(
            "hypr".into(),
            serde_json::from_value(serde_json::json!({"rounding": 3.0})).unwrap(),
        );
        look.insert(
            "shell".into(),
            serde_json::from_value(serde_json::json!({"frameBars":{"style":"toren-frame"}})).unwrap(),
        );
        let r = Rice {
            schema: RICE_SCHEMA,
            slug: "demo".into(),
            name: "Demo".into(),
            author: "Toren Team".into(),
            created_with: "0.6.8".into(),
            color: RiceColor {
                mode: "fixed".into(),
                palette: "palette.json".into(),
                ..RiceColor::default()
            },
            assets: RiceAssets {
                wallpaper: "wall.png".into(),
                ..RiceAssets::default()
            },
            look,
            ..Rice::default()
        };
        let rdir = rices_dir().join("demo");
        fs::create_dir_all(&rdir).unwrap();
        save_rice(&r).unwrap();
        write(rdir.join("palette.json"), r##"{"color0":"#000"}"##);
        write(rdir.join("wall.png"), "img");

        let touches = rice_touches(&r, &rdir);
        let find = |sub: &str| {
            touches
                .iter()
                .find(|t| t.path.contains(sub) || t.label.contains(sub))
        };
        let h = find("hypr.json").expect("hypr.json");
        assert!(h.provided);
        let l = find("launcher.json").expect("launcher.json");
        assert!(!l.provided);
        assert!(find("colors.json").is_some());
        assert!(find("Desktop wallpaper").is_some());

        let dest = env.root.join("export");
        fs::create_dir_all(&dest).unwrap();
        let out = export_rice("demo", dest.to_str().unwrap()).unwrap();
        for f in [
            "rice.json",
            "palette.json",
            "wall.png",
            "README.txt",
            "configs/hypr.json",
            "configs/shell.json",
        ] {
            assert!(is_file(PathBuf::from(&out).join(f)), "export missing {f}");
        }
    }

    #[test]
    fn test_capture_all_layers_and_touches() {
        let env = TestEnv::new();
        fs::create_dir_all(env.config.join("toren")).unwrap();
        write_desktop_store(
            r#"{"appearance":{"rounding":0},"keybinds":[{"keys":"SUPER + T","action":"exec","value":"kitty"}],"windowRules":[{"class":"Spotify","action":"float"}],"input":[]}"#,
        );
        write(theme_state_path(), r#"{"followWallpaper":true}"#);
        let r = capture_rice("Full", &["all".into()]).unwrap();
        assert!(r.layers.as_ref().and_then(|l| l.get("keybinds")).is_some());
        assert!(r.layers.as_ref().and_then(|l| l.get("windowRules")).is_some());
        assert!(r.layers.as_ref().and_then(|l| l.get("input")).is_none());
        let touches = rice_touches(&r, &rices_dir().join(&r.slug));
        assert!(touches.iter().any(|t| t.label == "Keybinds"));
    }

    #[test]
    fn test_square_shell_and_keybind_round_trip() {
        let env = TestEnv::new();
        fs::create_dir_all(env.config.join("toren")).unwrap();
        mock_rice_io();
        write_desktop_store(r#"{"appearance":{"rounding":12},"keybinds":[]}"#);
        write(
            shell_store_path(),
            r#"{"frameBars":{"style":"slate-frame"},"frameRadius":9,"roundness":10,"osdRadius":12}"#,
        );
        write(launcher_store_path(), r#"{}"#);
        write(theme_state_path(), r#"{"followWallpaper":true}"#);
        fs::create_dir_all(rices_dir().join("sq")).unwrap();
        write(
            rice_path("sq"),
            r#"{"schema":1,"slug":"sq","name":"Square","color":{"mode":"wallpaper"},"look":{"hypr":{"appearance":{"rounding":0}},"shell":{"frameRadius":0,"roundness":0,"osdRadius":0},"launcher":{}},"layers":{"keybinds":[{"keys":"SUPER + T","action":"exec","value":"kitty"}]}}"#,
        );
        apply_rice("sq", &["keybinds".into()]).unwrap();
        let shell = read_json_map(shell_store_path());
        for k in ["frameRadius", "roundness", "osdRadius"] {
            assert_eq!(json_num(shell.get(k).unwrap()), 0.0, "{k}");
        }
        let hy = read_hypr_sections();
        assert_eq!(
            json_num(hy.get("appearance").unwrap().get("rounding").unwrap()),
            0.0
        );
        assert_eq!(hy.get("keybinds").and_then(|v| v.as_array()).map(|a| a.len()), Some(1));
        restore_rice(".baseline").unwrap();
        let shell2 = read_json_map(shell_store_path());
        assert_eq!(json_num(shell2.get("frameRadius").unwrap()), 9.0);
        let hy2 = read_hypr_sections();
        assert_eq!(
            hy2.get("keybinds").and_then(|v| v.as_array()).map(|a| a.len()),
            Some(0)
        );
        unmock_rice_io();
    }

    #[test]
    fn test_capture_new_stores_decors_and_live_wall() {
        let env = TestEnv::new();
        fs::create_dir_all(env.config.join("toren")).unwrap();
        fs::create_dir_all(&env.state).unwrap();
        fs::create_dir_all(env.root.join("pics")).unwrap();
        let decor_pic = env.root.join("pics").join("cat.png");
        let mark = env.root.join("pics").join("mark.png");
        let clip = env.root.join("pics").join("wave.mp4");
        write(&decor_pic, "PNG");
        write(&mark, "PNG");
        write(&clip, "MP4");
        write_desktop_store(r#"{"appearance":{"rounding":8}}"#);
        write(shell_store_path(), r#"{"frameBars":{"style":"toren-frame"}}"#);
        write(launcher_store_path(), r#"{"bgBlur":0.4,"radius":22}"#);
        write(theme_state_path(), r#"{"followWallpaper":true}"#);
        write(widgets_store_path(), r#"{"clock24h":true,"clockScale":1.2}"#);
        write(visualizer_store_path(), r#"{"bars":116,"style":"bars"}"#);
        write(
            decor_store_path(),
            &format!(
                r#"{{"input.touchpad":{{"shot":6,"zoom":1,"src":"file://{}"}},"input.map":{{"shot":10,"src":""}}}}"#,
                decor_pic.display()
            ),
        );
        write(
            brand_store_path(),
            &format!(
                r#"{{"name":"Berserk","markText":"A","markImage":"{}"}}"#,
                mark.display()
            ),
        );
        write(env.state.join("toren-wallpaper"), &format!("{}\n", clip.display()));

        let r = capture_rice("Wave", &["all".into()]).unwrap();
        assert_eq!(
            r.look.get("widgets").and_then(|m| m.get("clock24h")),
            Some(&Value::Bool(true))
        );
        assert_eq!(
            r.look
                .get("visualizer")
                .and_then(|m| m.get("style"))
                .and_then(|v| v.as_str()),
            Some("bars")
        );
        assert_eq!(
            json_num(r.look.get("launcher").unwrap().get("bgBlur").unwrap()),
            0.4
        );
        let src = r
            .look
            .get("decor")
            .and_then(|m| m.get("input.touchpad"))
            .and_then(|v| v.get("src"))
            .and_then(|v| v.as_str())
            .unwrap_or("");
        assert!(src.starts_with("rice://decor-"), "{src}");
        assert!(is_file(
            rices_dir()
                .join("wave")
                .join(src.trim_start_matches("rice://"))
        ));
        let raw = r.layers.as_ref().and_then(|l| l.get("brand")).unwrap();
        assert!(raw.to_string().contains("rice://brandmark"));
        assert!(is_file(rices_dir().join("wave").join("brandmark.png")));
        assert_eq!(r.assets.wallpaper, "wall.mp4");
        let es = list_rice_entries();
        assert_eq!(es.len(), 1);
        assert!(es[0].live);
        assert!(!es[0].preview.ends_with(".mp4"));

        let pf = preflight_data();
        assert_eq!(pf.get("live"), Some(&Value::Bool(true)));
        assert_eq!(pf.get("decors").and_then(|v| v.as_i64()), Some(2));
        assert_eq!(pf.get("widgets"), Some(&Value::Bool(true)));
    }

    #[test]
    fn test_apply_new_stores_brand_and_video_wall() {
        let env = TestEnv::new();
        fs::create_dir_all(env.config.join("toren")).unwrap();
        let calls = Arc::new(Mutex::new(Vec::<String>::new()));
        let calls2 = calls.clone();
        set_rice_run(Some(Box::new(move |name, args| {
            calls2
                .lock()
                .unwrap()
                .push(format!("{name} {}", args.join(" ")));
            Ok(())
        })));
        set_rice_reload(Some(Box::new(|| {})));

        write_desktop_store(r#"{"appearance":{"rounding":2}}"#);
        write(shell_store_path(), r#"{"frameBars":{"style":"slate-frame"}}"#);
        write(launcher_store_path(), r#"{}"#);
        write(theme_state_path(), r#"{"followWallpaper":true}"#);
        write(widgets_store_path(), r#"{"clock24h":false}"#);
        write(visualizer_store_path(), r#"{"bars":32}"#);
        write(decor_store_path(), r#"{}"#);
        write(brand_store_path(), r#"{"name":"Old"}"#);

        let rdir = rices_dir().join("wave");
        fs::create_dir_all(&rdir).unwrap();
        write(rdir.join("wall.mp4"), "MP4");
        write(rdir.join("decor-input-touchpad.png"), "PNG");
        write(rdir.join("brandmark.png"), "PNG");
        write(
            rice_path("wave"),
            r#"{"schema":1,"slug":"wave","name":"Wave",
	  "color":{"mode":"wallpaper"},
	  "assets":{"wallpaper":"wall.mp4"},
	  "look":{"hypr":{"appearance":{"rounding":18}},"shell":{"frameBars":{"style":"toren-frame"}},"launcher":{},
	          "widgets":{"clock24h":true},"visualizer":{"bars":116},
	          "decor":{"input.touchpad":{"shot":6,"src":"rice://decor-input-touchpad.png"}}},
	  "layers":{"brand":{"name":"Berserk","markImage":"rice://brandmark.png"}}}"#,
        );

        apply_rice("wave", &["brand".into()]).unwrap();
        assert_eq!(
            read_json_map(widgets_store_path()).get("clock24h"),
            Some(&Value::Bool(true))
        );
        assert_eq!(
            json_num(read_json_map(visualizer_store_path()).get("bars").unwrap()),
            116.0
        );
        let src = read_json_map(decor_store_path())
            .get("input.touchpad")
            .and_then(|v| v.get("src"))
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let want_prefix = format!(
            "file://{}",
            env.config.join("toren").join("rice-assets").join("wave").display()
        );
        assert!(src.starts_with(&want_prefix), "{src}");
        assert!(is_file(src.trim_start_matches("file://")));
        let br = read_json_map(brand_store_path());
        assert_eq!(br.get("name").and_then(|v| v.as_str()), Some("Berserk"));
        let mi = br.get("markImage").and_then(|v| v.as_str()).unwrap_or("");
        assert!(mi.starts_with(
            &env.config
                .join("toren")
                .join("rice-assets")
                .join("wave")
                .display()
                .to_string()
        ));
        assert!(is_file(mi));
        let want_wall = env.root.join("Pictures").join("livewalls").join("wave.mp4");
        let found = calls
            .lock()
            .unwrap()
            .iter()
            .any(|c| c == &format!("toren-wallpaper wallpaper set {}", want_wall.display()));
        assert!(found, "calls={:?}", calls.lock().unwrap());
        assert!(is_file(&want_wall));
        assert!(is_file(rices_dir().join(".previous").join("widgets.json")));

        restore_rice(".previous").unwrap();
        assert_eq!(
            read_json_map(widgets_store_path()).get("clock24h"),
            Some(&Value::Bool(false))
        );
        assert_eq!(
            read_json_map(brand_store_path()).get("name").and_then(|v| v.as_str()),
            Some("Old")
        );
        unmock_rice_io();
    }

    #[test]
    fn test_set_wall_video_and_import() {
        let env = TestEnv::new();
        fs::create_dir_all(env.config.join("toren")).unwrap();
        fs::create_dir_all(rices_dir().join("demo")).unwrap();
        write(
            rice_path("demo"),
            r#"{"schema":1,"slug":"demo","name":"Demo","color":{"mode":"wallpaper"},"assets":{"wallpaper":"wall.png"},"look":{}}"#,
        );
        write(rices_dir().join("demo").join("wall.png"), "PNG");
        let clip = env.root.join("clip.mp4");
        write(&clip, "MP4");
        set_rice_wallpaper("demo", clip.to_str().unwrap()).unwrap();
        let (r, _) = load_rice("demo").unwrap();
        assert_eq!(r.assets.wallpaper, "wall.mp4");
        assert!(!is_file(rices_dir().join("demo").join("wall.png")));

        let exp = env.root.join("shared");
        fs::create_dir_all(exp.join("configs")).unwrap();
        write(
            exp.join("rice.json"),
            r#"{"schema":1,"slug":"demo","name":"Demo","color":{"mode":"wallpaper"},"look":{"shell":{"frameBars":{"style":"toren-frame"}}}}"#,
        );
        write(exp.join("wall.png"), "PNG");
        write(exp.join("README.txt"), "hi");
        write(exp.join("configs").join("shell.json"), r#"{}"#);
        let nr = import_rice(exp.to_str().unwrap()).unwrap();
        assert_eq!(nr.slug, "demo-2");
        let idir = rices_dir().join("demo-2");
        assert!(is_file(idir.join("wall.png")));
        assert!(!is_file(idir.join("README.txt")));
        assert!(!is_file(idir.join("configs").join("shell.json")));
        load_rice("demo-2").unwrap();
    }

    #[test]
    fn test_run_rice_rejects_store_commands() {
        for command in ["catalog", "install"] {
            let e = run_rice(&[command.into()]).unwrap_err();
            assert!(
                e.to_string().contains("unknown rice subcommand"),
                "{command}: {e}"
            );
        }
    }

    #[test]
    fn test_capture_applies_theme_fastfetch_and_lock() {
        let env = TestEnv::new();
        mock_rice_io();
        let slug = "clockwork/orbital";
        write(
            qylock_themes_dir().join(slug).join("Main.qml"),
            "import QtQuick",
        );
        write(qylock_theme_pref(), &format!("{slug}\n"));
        write_desktop_store(r#"{"appearance":{"rounding":6},"dwindle":{"mfact":0.6}}"#);
        write(shell_store_path(), r#"{"barStyle":"qsbar"}"#);
        write(launcher_store_path(), r#"{}"#);
        write(
            theme_state_path(),
            r#"{"followWallpaper":false,"scheme":"mono","gtkTheme":"adwaita","themeApps":true}"#,
        );
        write(
            wallpaper_store_path(),
            r#"{"matugen":{"mode":"dark","schemeType":"scheme-fidelity"},"resource_tier":"high"}"#,
        );
        let emblem = env.root.join("logo.png");
        write(&emblem, "PNG");
        write(
            fastfetch_config_path(),
            &format!(
                r#"{{"logo":{{"type":"kitty-direct","source":"{}"}},"display":{{"key":{{"width":9}}}}}}"#,
                emblem.display()
            ),
        );
        write(env.cache.join("toren").join("colors.json"), r##"{"background":"#101010"}"##);

        let r = capture_rice("Identity", &["all".into()]).unwrap();
        assert_eq!(
            r.look
                .get("theme")
                .and_then(|m| m.get("scheme"))
                .and_then(|v| v.as_str()),
            Some("mono")
        );
        assert_eq!(
            r.look
                .get("theme")
                .and_then(|m| m.get("gtkTheme"))
                .and_then(|v| v.as_str()),
            Some("adwaita")
        );
        assert_eq!(
            r.look
                .get("toren-wallpaper")
                .and_then(|m| m.get("matugen"))
                .and_then(|v| v.get("schemeType"))
                .and_then(|v| v.as_str()),
            Some("scheme-fidelity")
        );
        assert!(r
            .look
            .get("toren-wallpaper")
            .and_then(|m| m.get("resource_tier"))
            .is_none());
        let rdir = rices_dir().join(&r.slug);
        assert_eq!(r.assets.fastfetch_style, "fastfetch.jsonc");
        assert!(is_file(rdir.join("fastfetch.jsonc")));
        assert!(!r.assets.fastfetch.is_empty());
        assert!(is_file(rdir.join(&r.assets.fastfetch)));
        assert_eq!(r.assets.lock, slug);

        write(
            theme_state_path(),
            r#"{"followWallpaper":true,"scheme":"light","gtkTheme":"adw"}"#,
        );
        write(
            wallpaper_store_path(),
            r#"{"matugen":{"mode":"light","schemeType":"scheme-tonal-spot"},"resource_tier":"low"}"#,
        );
        write(fastfetch_config_path(), r#"{"logo":{"type":"builtin"}}"#);
        write(qylock_theme_pref(), "other/skin\n");

        apply_rice(&r.slug, &[]).unwrap();
        let st = load_theme_state();
        assert_eq!(st.scheme, "mono");
        assert_eq!(gtk_theme_choice(&st), "adwaita");
        assert_eq!(
            read_json_map(wallpaper_store_path())
                .get("matugen")
                .and_then(|v| v.get("schemeType"))
                .and_then(|v| v.as_str()),
            Some("scheme-fidelity")
        );
        assert_eq!(
            read_json_map(wallpaper_store_path())
                .get("resource_tier")
                .and_then(|v| v.as_str()),
            Some("low")
        );
        let ff = load_fastfetch().unwrap();
        assert_eq!(ff.logo.kind, "image");
        assert_eq!(read_lock_pref(&qylock_theme_pref()), slug);
        unmock_rice_io();
    }

    #[test]
    fn test_capture_bundles_reload_cover() {
        let env = TestEnv::new();
        fs::create_dir_all(env.config.join("toren")).unwrap();
        let cover = env.root.join("cover.gif");
        write(&cover, "GIF89a");
        write(
            brand_store_path(),
            &format!(
                r#"{{"name":"Berserk","reloadCover":{{"path":"{}","name":"cover.gif","kind":"animated","bytes":6,"enabled":true}}}}"#,
                cover.display()
            ),
        );
        let r = capture_rice("Cov", &["brand".into()]).unwrap();
        let raw = r.layers.as_ref().and_then(|l| l.get("brand")).unwrap();
        let rc = raw.get("reloadCover").unwrap();
        assert_eq!(rc.get("path").and_then(|v| v.as_str()), Some("rice://reloadcover.gif"));
        assert_eq!(rc.get("kind").and_then(|v| v.as_str()), Some("animated"));
        assert_eq!(rc.get("enabled"), Some(&Value::Bool(true)));
        assert!(is_file(rices_dir().join("cov").join("reloadcover.gif")));
    }

    #[test]
    fn test_rehydrate_reload_cover_asset() {
        let env = TestEnv::new();
        fs::create_dir_all(env.config.join("toren")).unwrap();
        let rice_dir = env.root.join("rice");
        fs::create_dir_all(&rice_dir).unwrap();
        write(rice_dir.join("reloadcover.gif"), "GIF89a");
        let present = env.root.join("present.gif");
        write(&present, "GIF89a");

        let mut bm: Map<String, Value> = serde_json::from_value(serde_json::json!({
            "reloadCover": {"path": "rice://reloadcover.gif", "kind": "animated"}
        }))
        .unwrap();
        rehydrate_brand_assets(&rice_dir, "cov", &mut bm);
        let got = bm
            .get("reloadCover")
            .and_then(|v| v.get("path"))
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let want_prefix = env.config.join("toren").join("rice-assets").join("cov");
        assert!(got.starts_with(&want_prefix.display().to_string()), "{got}");
        assert!(is_file(got));

        let mut bm: Map<String, Value> = serde_json::from_value(serde_json::json!({
            "reloadCover": {"path": "rice://missing.gif", "kind": "animated"}
        }))
        .unwrap();
        rehydrate_brand_assets(&rice_dir, "cov", &mut bm);
        assert!(bm.get("reloadCover").is_none());

        let mut bm: Map<String, Value> = serde_json::from_value(serde_json::json!({
            "reloadCover": {"path": "/home/someone-else/.local/share/toren/reload-cover/x.gif", "kind": "animated"}
        }))
        .unwrap();
        rehydrate_brand_assets(&rice_dir, "cov", &mut bm);
        assert!(bm.get("reloadCover").is_none());

        let mut bm: Map<String, Value> = serde_json::from_value(serde_json::json!({
            "reloadCover": {"path": present.display().to_string(), "kind": "animated"}
        }))
        .unwrap();
        rehydrate_brand_assets(&rice_dir, "cov", &mut bm);
        assert_eq!(
            bm.get("reloadCover")
                .and_then(|v| v.get("path"))
                .and_then(|v| v.as_str()),
            Some(present.to_str().unwrap())
        );
    }
}
