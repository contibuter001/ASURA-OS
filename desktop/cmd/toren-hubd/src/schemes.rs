use crate::desktop::{
    apply_desktop, desktop_client, desktop_store_path, reload_desktop, with_desktop_lock,
};
use crate::error::{err, Result};
use crate::matugen::{load_matugen_config, render_active_templates};
use crate::util::{
    atomic_write, cache_home, child_map, config_home, must_json, read_json_map, read_palette,
    run_cmd_ok, set_active_rice,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fs;
use std::path::PathBuf;

const LIGHT_JSON: &str = include_str!("../schemes/light.json");
const DARK_JSON: &str = include_str!("../schemes/dark.json");
const MONO_JSON: &str = include_str!("../schemes/mono.json");

pub fn load_scheme(mode: &str) -> Result<std::collections::BTreeMap<String, String>> {
    let raw = match mode {
        "light" => LIGHT_JSON,
        "dark" => DARK_JSON,
        "mono" => MONO_JSON,
        _ => return Err(err(format!("unknown scheme {mode}"))),
    };
    Ok(serde_json::from_str(raw)?)
}

pub fn write_palette(pal: &std::collections::BTreeMap<String, String>) {
    let _ = fs::create_dir_all(toren_cache_dir());
    let _ = atomic_write(
        toren_cache_dir().join("colors.json"),
        &must_json(pal),
        0o644,
    );
    render_apps(pal);
}

pub fn render_apps(pal: &std::collections::BTreeMap<String, String>) {
    let cfg = load_matugen_config();
    render_active_templates(&cfg, pal);
}

pub fn run_matugen(cfg: &str, carrier: &str) {
    match std::process::Command::new("matugen")
        .args(["-c", cfg, "json", carrier])
        .output()
    {
        Ok(out) if !out.status.success() => {
            eprintln!(
                "matugen: {}: {}",
                out.status,
                String::from_utf8_lossy(&out.stdout).to_string()
                    + &String::from_utf8_lossy(&out.stderr)
            );
        }
        Err(e) => eprintln!("matugen: {e}"),
        _ => {}
    }
}

pub fn theme_apps_on(s: &ThemeState) -> bool {
    s.theme_apps.unwrap_or(true)
}

pub fn gtk_theme_choice(s: &ThemeState) -> String {
    if s.gtk_theme.is_empty() {
        "adw".into()
    } else {
        s.gtk_theme.clone()
    }
}

pub fn gnome_accent_on(s: &ThemeState) -> bool {
    s.gnome_accent.unwrap_or(true)
}

const GTK_OFF: &str =
    "@import url(\"toren-corners.css\");\n/* Toren: app theming is off; apps use their own colours. */\n";

pub fn blank_gtk() {
    for rel in ["gtk-3.0/gtk.css", "gtk-4.0/gtk.css"] {
        let p = config_home().join(rel);
        if let Some(dir) = p.parent() {
            let _ = fs::create_dir_all(dir);
        }
        let _ = atomic_write(p, GTK_OFF.as_bytes(), 0o644);
    }
}

pub fn current_scheme() -> String {
    let st = load_theme_state();
    if st.follow_wallpaper {
        return "follow".into();
    }
    if st.scheme == "light" || st.scheme == "dark" || st.scheme == "mono" {
        return st.scheme;
    }
    "custom".into()
}

pub fn select_shell_theme(name: &str) {
    run_cmd_ok("toren-shell", &["theme", name]);
}

pub fn kitty_theme_path() -> PathBuf {
    config_home().join("kitty").join("current-theme.conf")
}

pub fn apply_scheme(mode: &str) -> Result<()> {
    let mut mode = mode.to_string();
    if mode == "mono" {
        mode = "follow".into();
    }
    match mode.as_str() {
        "follow" => {
            select_shell_theme("Wallpaper");
            let mut st = load_theme_state();
            st.scheme.clear();
            st.follow_wallpaper = true;
            save_theme_state(&st);
            let path = desktop_store_path();
            let _ = desktop_client().apply(path.to_str().unwrap_or(""));
            run_cmd_ok("toren-wallpaper", &["wallpaper", "repaint"]);
        }
        "light" | "dark" => {
            let pal = load_scheme(&mode)?;
            select_shell_theme("Default");
            let mut st = load_theme_state();
            st.scheme = mode.clone();
            st.follow_wallpaper = false;
            save_theme_state(&st);
            let path = desktop_store_path();
            let _ = desktop_client().apply(path.to_str().unwrap_or(""));
            write_palette(&pal);
            let gtk_mode = if mode == "light" { "light" } else { "dark" };
            run_cmd_ok("toren-shell", &["gtk", "apply", gtk_mode]);
        }
        _ => {
            return Err(err(format!(
                "unknown scheme {mode:?} (want follow|light|dark)"
            )))
        }
    }
    reload_desktop();
    run_cmd_ok("pkill", &["-USR1", "-x", "kitty"]);
    Ok(())
}

pub fn current_theme_apps() -> bool {
    theme_apps_on(&load_theme_state())
}
pub fn current_gtk_theme() -> String {
    gtk_theme_choice(&load_theme_state())
}
pub fn current_gnome_accent() -> bool {
    gnome_accent_on(&load_theme_state())
}

pub fn apply_theme_apps(on: bool) -> Result<()> {
    let mut st = load_theme_state();
    st.theme_apps = Some(on);
    save_theme_state(&st);
    if let Some(pal) = read_palette(toren_cache_dir().join("colors.json")) {
        render_apps(&pal);
    } else if !on {
        blank_gtk();
    }
    repaint_palette();
    Ok(())
}

pub fn apply_gtk_theme(mode: &str) -> Result<()> {
    match mode {
        "adw" | "adwaita" | "system" => {}
        _ => {
            return Err(err(format!(
                "unknown gtk theme {mode:?} (want adw|adwaita|system)"
            )))
        }
    }
    let mut st = load_theme_state();
    st.gtk_theme = mode.to_string();
    save_theme_state(&st);
    repaint_palette();
    Ok(())
}

pub fn apply_gnome_accent(on: bool) -> Result<()> {
    let mut st = load_theme_state();
    st.gnome_accent = Some(on);
    save_theme_state(&st);
    repaint_palette();
    Ok(())
}

fn repaint_palette() {
    run_cmd_ok("toren-wallpaper", &["wallpaper", "repaint"]);
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ThemeState {
    #[serde(default = "default_true", rename = "followWallpaper")]
    pub follow_wallpaper: bool,
    #[serde(default)]
    pub scheme: String,
    #[serde(default, rename = "themeApps", skip_serializing_if = "Option::is_none")]
    pub theme_apps: Option<bool>,
    #[serde(default, rename = "gtkTheme", skip_serializing_if = "String::is_empty")]
    pub gtk_theme: String,
    #[serde(default, rename = "gnomeAccent", skip_serializing_if = "Option::is_none")]
    pub gnome_accent: Option<bool>,
}

fn default_true() -> bool {
    true
}

impl Default for ThemeState {
    fn default() -> Self {
        Self {
            follow_wallpaper: true,
            scheme: "mono".into(),
            theme_apps: None,
            gtk_theme: String::new(),
            gnome_accent: None,
        }
    }
}

pub fn theme_state_path() -> PathBuf {
    config_home().join("toren").join("theme.json")
}

pub fn load_theme_state() -> ThemeState {
    let mut s = ThemeState::default();
    if let Ok(b) = fs::read(theme_state_path()) {
        let _ = serde_json::from_slice::<ThemeState>(&b).map(|parsed| s = parsed);
    }
    s
}

pub fn save_theme_state(s: &ThemeState) {
    let _ = atomic_write(theme_state_path(), &must_json(s), 0o644);
}

pub fn toren_cache_dir() -> PathBuf {
    cache_home().join("toren")
}

pub fn apply_toren_theme() -> Result<()> {
    let shell = read_json_map(crate::util::shell_store_path());
    let mut frame_bars = match shell.get("frameBars") {
        Some(Value::Object(m)) => m.clone(),
        _ => serde_json::Map::new(),
    };
    frame_bars.insert("style".into(), Value::String("toren-frame".into()));
    merge_shell_json(&[
        ("frameBars", Value::Object(frame_bars)),
        ("roundness", Value::from(0)),
        ("frameRadius", Value::from(0)),
        ("osdRadius", Value::from(0)),
        ("fontFamily", Value::String("Space Grotesk".into())),
    ]);
    let _ = with_desktop_lock(|| {
        let mut ns = read_json_map(desktop_store_path());
        child_map(child_map(&mut ns, "desktop"), "appearance")
            .insert("rounding".into(), Value::from(0));
        atomic_write(desktop_store_path(), &must_json(&Value::Object(ns)), 0o644)
    });
    run_cmd_ok(
        "gsettings",
        &[
            "set",
            "org.gnome.desktop.interface",
            "font-name",
            "Space Grotesk 11",
        ],
    );
    set_active_rice("");
    merge_brand_json(&[
        ("markText", Value::String("A".into())),
        ("markImage", Value::String(String::new())),
        ("markTint", Value::Bool(true)),
    ]);
    apply_scheme("follow")
}

fn merge_shell_json(keys: &[(&str, Value)]) {
    merge_store("shell.json", keys);
}
fn merge_brand_json(keys: &[(&str, Value)]) {
    merge_store("brand.json", keys);
}
fn merge_store(name: &str, keys: &[(&str, Value)]) {
    let p = config_home().join("toren").join(name);
    let mut m = serde_json::Map::new();
    if let Ok(b) = fs::read(&p) {
        if let Ok(Value::Object(obj)) = serde_json::from_slice::<Value>(&b) {
            m = obj;
        }
    }
    for (k, v) in keys {
        m.insert((*k).to_string(), v.clone());
    }
    let _ = atomic_write(p, &must_json(&Value::Object(m)), 0o644);
}

#[allow(dead_code)]
fn _apply_desktop() {
    let _ = apply_desktop();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::TestEnv;
    use crate::util::read_json_map;
    use std::fs;

    #[test]
    fn test_current_scheme_reports_follow() {
        let env = TestEnv::new();
        let tp = env.config.join("toren").join("theme.json");
        fs::create_dir_all(tp.parent().unwrap()).unwrap();
        let cases = [
            ("follow, scheme key omitted", r#"{"followWallpaper":true}"#, "follow"),
            (
                "follow, empty scheme",
                r#"{"followWallpaper":true,"scheme":""}"#,
                "follow",
            ),
            (
                "locked mono",
                r#"{"followWallpaper":false,"scheme":"mono"}"#,
                "mono",
            ),
            (
                "locked light",
                r#"{"followWallpaper":false,"scheme":"light"}"#,
                "light",
            ),
            (
                "locked dark",
                r#"{"followWallpaper":false,"scheme":"dark"}"#,
                "dark",
            ),
        ];
        for (name, file, want) in cases {
            fs::write(&tp, file).unwrap();
            assert_eq!(current_scheme(), want, "{name}");
        }
        fs::remove_file(&tp).unwrap();
        assert_eq!(current_scheme(), "follow");
    }

    #[test]
    fn test_scheme_follow_round_trips() {
        let _env = TestEnv::new();
        save_theme_state(&ThemeState {
            follow_wallpaper: true,
            scheme: String::new(),
            ..Default::default()
        });
        assert_eq!(current_scheme(), "follow");
    }

    #[test]
    fn test_apply_toren_theme_uses_toren_frame_bar_look() {
        let mut env = TestEnv::new();
        env.set("PATH", "");
        let shell_path = env.config.join("toren").join("shell.json");
        fs::create_dir_all(shell_path.parent().unwrap()).unwrap();
        fs::write(
            &shell_path,
            r#"{"barStyle":"stele","frameBars":{"style":"slate-frame","rails":{"top":{"size":44}}},"sidebarWidth":420}"#,
        )
        .unwrap();
        apply_toren_theme().unwrap();
        let got = read_json_map(&shell_path);
        let frame = got["frameBars"].as_object().unwrap();
        assert_eq!(frame["style"], "toren-frame");
        assert_eq!(frame["rails"]["top"]["size"], 44);
        assert_eq!(got["sidebarWidth"], 420);
    }
}
