use crate::error::{err, Result};
use crate::schemes::{run_matugen, toren_cache_dir};
use crate::util::{atomic_write, cache_home, config_home, must_json, print_json, read_palette};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MatugenConfig {
    #[serde(default = "default_mode")]
    pub mode: String,
    #[serde(default)]
    pub contrast: f64,
    #[serde(default, rename = "lightnessDark")]
    pub lightness_dark: f64,
    #[serde(default, rename = "lightnessLight")]
    pub lightness_light: f64,
    #[serde(default = "default_prefer")]
    pub prefer: String,
    #[serde(default = "default_scheme", rename = "schemeType")]
    pub scheme_type: String,
    #[serde(default, rename = "sourceColorIndex")]
    pub source_color_index: i32,
    #[serde(default = "default_true", rename = "themeTorenApps")]
    pub theme_toren_apps: bool,
    #[serde(default)]
    pub templates: BTreeMap<String, bool>,
}

fn default_mode() -> String {
    "smart".into()
}
fn default_prefer() -> String {
    "saturation".into()
}
fn default_scheme() -> String {
    "scheme-tonal-spot".into()
}
fn default_true() -> bool {
    true
}

pub fn hex_to_rgb(hex: &str) -> (i32, i32, i32) {
    let hex = hex.trim_start_matches('#');
    if hex.len() == 6 {
        let r = i32::from_str_radix(&hex[0..2], 16).unwrap_or(0);
        let g = i32::from_str_radix(&hex[2..4], 16).unwrap_or(0);
        let b = i32::from_str_radix(&hex[4..6], 16).unwrap_or(0);
        return (r, g, b);
    }
    (0, 0, 0)
}

pub fn palette_carrier(pal: &BTreeMap<String, String>) -> Map<String, Value> {
    let mut c = Map::new();
    fn put(c: &mut Map<String, Value>, name: &str, hex: &str) {
        if hex.is_empty() {
            return;
        }
        let stripped = hex.trim_start_matches('#');
        let (r, g, b) = hex_to_rgb(hex);
        let color_obj = json!({
            "hex": hex,
            "hex_stripped": stripped,
            "red": r.to_string(),
            "green": g.to_string(),
            "blue": b.to_string(),
            "rgb": format!("{r}, {g}, {b}"),
        });
        c.insert(
            name.to_string(),
            json!({
                "default": color_obj,
                "dark": color_obj,
                "light": color_obj,
                "hex": hex,
                "hex_stripped": stripped,
                "red": r.to_string(),
                "green": g.to_string(),
                "blue": b.to_string(),
                "rgb": format!("{r}, {g}, {b}"),
            }),
        );
    }
    for (k, v) in pal {
        put(&mut c, k, v);
        put(
            &mut c,
            &format!("{k}_argb"),
            &format!("#ff{}", v.trim_start_matches('#')),
        );
    }
    let pick = |keys: &[&str]| -> String {
        for k in keys {
            if let Some(v) = pal.get(*k) {
                if !v.is_empty() {
                    return v.clone();
                }
            }
        }
        String::new()
    };
    let accent = pick(&["color4", "foreground"]);
    let bg = pick(&["background", "color0"]);
    let fg = pick(&["foreground", "color15", "color7"]);
    let dim = pick(&["color0", "background"]);
    let muted = pick(&["color8", "color0"]);
    let subtle = pick(&["color7", "foreground"]);
    let roles = [
        ("primary", accent.clone()),
        ("on_primary", bg.clone()),
        ("primary_container", accent.clone()),
        ("on_primary_container", fg.clone()),
        ("primary_fixed", accent.clone()),
        ("primary_fixed_dim", accent.clone()),
        ("inverse_primary", accent.clone()),
        ("secondary", pick(&["color6", "color4"])),
        ("on_secondary", bg.clone()),
        ("secondary_container", dim.clone()),
        ("on_secondary_container", fg.clone()),
        ("secondary_fixed", pick(&["color6", "color4"])),
        ("secondary_fixed_dim", pick(&["color6", "color4"])),
        ("tertiary", pick(&["color5", "color2"])),
        ("on_tertiary", bg.clone()),
        ("tertiary_container", dim.clone()),
        ("on_tertiary_container", fg.clone()),
        ("on_primary_fixed", bg.clone()),
        ("on_primary_fixed_variant", bg.clone()),
        ("on_secondary_fixed", bg.clone()),
        ("on_secondary_fixed_variant", bg.clone()),
        ("tertiary_fixed", pick(&["color5", "color2"])),
        ("tertiary_fixed_dim", pick(&["color5", "color2"])),
        ("on_tertiary_fixed", bg.clone()),
        ("on_tertiary_fixed_variant", bg.clone()),
        ("surface_tint", accent.clone()),
        ("surface", bg.clone()),
        ("on_surface", fg.clone()),
        ("on_surface_variant", subtle.clone()),
        ("on_background", fg.clone()),
        ("surface_dim", dim.clone()),
        ("surface_bright", muted.clone()),
        ("surface_variant", dim.clone()),
        ("surface_container", dim.clone()),
        ("surface_container_lowest", bg.clone()),
        ("surface_container_low", dim.clone()),
        ("surface_container_high", muted.clone()),
        ("surface_container_highest", muted.clone()),
        ("error", pick(&["color1", "color9"])),
        ("on_error", bg.clone()),
        ("error_container", pick(&["color1", "color9"])),
        ("on_error_container", fg.clone()),
        ("outline", muted.clone()),
        ("outline_variant", dim.clone()),
        ("inverse_surface", fg.clone()),
        ("inverse_on_surface", bg.clone()),
        ("scrim", "#000000".into()),
        ("shadow", "#000000".into()),
    ];
    for (name, hex) in roles {
        if c.contains_key(name) || hex.is_empty() {
            continue;
        }
        put(&mut c, name, &hex);
        put(
            &mut c,
            &format!("{name}_argb"),
            &format!("#ff{}", hex.trim_start_matches('#')),
        );
    }
    if let Some(fg) = pal.get("foreground") {
        put(&mut c, "cursor", fg);
    } else if let Some(on_surf) = pal.get("on_surface") {
        put(&mut c, "cursor", on_surf);
    }
    c
}

pub fn default_matugen_config() -> MatugenConfig {
    let mut templates = BTreeMap::new();
    for k in [
        "btop", "qt", "gtk", "discord", "obs", "zed", "heroic", "hyprland", "telegram", "steam",
        "kitty", "cava", "fish", "yazi", "ghostty", "micro", "papirus", "obsidian", "zathura",
        "alacritty", "tmux", "sidra", "toren-tunes",
    ] {
        templates.insert(k.into(), true);
    }
    MatugenConfig {
        mode: "smart".into(),
        contrast: 0.0,
        lightness_dark: 0.0,
        lightness_light: 0.0,
        prefer: "saturation".into(),
        scheme_type: "scheme-tonal-spot".into(),
        source_color_index: 0,
        theme_toren_apps: true,
        templates,
    }
}

pub fn matugen_config_path() -> PathBuf {
    config_home().join("toren").join("matugen.json")
}

fn steam_theme_ready() -> bool {
    let home = std::env::var("HOME").unwrap_or_default();
    if home.is_empty() {
        return false;
    }
    PathBuf::from(home)
        .join(".steam/steam/steamui")
        .is_dir()
}

pub fn load_matugen_config() -> MatugenConfig {
    let mut cfg = default_matugen_config();
    if let Ok(b) = fs::read(matugen_config_path()) {
        let _ = serde_json::from_slice::<MatugenConfig>(&b).map(|parsed| cfg = parsed);
    }
    if cfg.templates.is_empty() {
        cfg.templates = default_matugen_config().templates;
    }
    cfg
}

pub fn save_matugen_config(cfg: &MatugenConfig) -> Result<()> {
    atomic_write(matugen_config_path(), &must_json(cfg), 0o644)
}

pub fn run_matugen_cmd(args: &[String]) -> Result<()> {
    if args.is_empty() {
        return print_json(&load_matugen_config());
    }
    match args[0].as_str() {
        "get" => print_json(&load_matugen_config()),
        "set" => {
            if args.len() < 2 {
                return Err(err("matugen set requires JSON argument"));
            }
            let mut cfg = load_matugen_config();
            let incoming: Value = serde_json::from_str(&args[1])?;
            let mut base = serde_json::to_value(&cfg)?;
            merge_json(&mut base, &incoming);
            cfg = serde_json::from_value(base)?;
            save_matugen_config(&cfg)
        }
        "render-apps" => {
            if let Some(pal) = read_palette(toren_cache_dir().join("colors.json")) {
                let cfg = load_matugen_config();
                render_active_templates(&cfg, &pal);
            }
            Ok(())
        }
        other => Err(err(format!("unknown matugen subcommand {other:?}"))),
    }
}

fn merge_json(base: &mut Value, over: &Value) {
    match (base, over) {
        (Value::Object(b), Value::Object(o)) => {
            for (k, v) in o {
                if let Some(bv) = b.get_mut(k) {
                    merge_json(bv, v);
                } else {
                    b.insert(k.clone(), v.clone());
                }
            }
        }
        (b, o) => *b = o.clone(),
    }
}

pub fn render_active_templates(cfg: &MatugenConfig, pal: &BTreeMap<String, String>) {
    let matugen_dir = config_home().join("matugen");
    let cache_dir = cache_home().join("toren");
    let _ = fs::create_dir_all(&cache_dir);
    let home = std::env::var("HOME").unwrap_or_default();
    let data_home = match std::env::var("XDG_DATA_HOME") {
        Ok(b) if !b.is_empty() => PathBuf::from(b),
        _ => PathBuf::from(&home).join(".local/share"),
    };
    let target_dirs = [
        config_home().join("kitty"),
        config_home().join("qt6ct/colors"),
        config_home().join("qt5ct/colors"),
        config_home().join("gtk-3.0"),
        config_home().join("vesktop/themes"),
        config_home().join("equibop/themes"),
        config_home().join("obs-studio/themes"),
        config_home().join("zed/themes"),
        config_home().join("heroic/store/styles"),
        data_home.join("TelegramDesktop/tdata"),
        config_home().join("cava"),
        config_home().join("fish/conf.d"),
        config_home().join("yazi"),
        config_home().join("ghostty"),
        config_home().join("micro/colorschemes"),
        cache_home().join("matugen"),
    ];
    for d in target_dirs {
        let _ = fs::create_dir_all(d);
    }
    if steam_theme_ready() {
        let _ = fs::create_dir_all(
            PathBuf::from(&home).join(".steam/steam/steamui/skins/Material-Theme/css/main/colors"),
        );
    }
    let carrier_path = cache_dir.join("matugen-carrier.json");
    let carrier = json!({"colors": palette_carrier(pal)});
    if atomic_write(&carrier_path, &must_json(&carrier), 0o644).is_err() {
        return;
    }
    run_matugen(
        matugen_dir.join("config.toml").to_str().unwrap_or(""),
        carrier_path.to_str().unwrap_or(""),
    );
    let apps_toml_path = matugen_dir.join("apps.toml");
    let Ok(b) = fs::read_to_string(&apps_toml_path) else {
        return;
    };
    let sections: Vec<&str> = b.split("\n[").collect();
    let mut active = Vec::new();
    for (i, sec) in sections.iter().enumerate() {
        let sec_str = if i > 0 {
            format!("[{sec}")
        } else {
            (*sec).to_string()
        };
        let trimmed = sec_str.trim();
        if trimmed.starts_with("[config]") || trimmed.starts_with("[config\n") {
            active.push(sec_str);
            continue;
        }
        if trimmed.starts_with("[templates.") {
            if let Some(header_end) = trimmed.find(']') {
                if header_end > 11 {
                    let app_name = &trimmed[11..header_end];
                    let mut group = app_name;
                    if app_name == "gtk3" || app_name == "gtk4" {
                        group = "gtk";
                    } else if app_name == "vesktop" || app_name == "equibop" {
                        group = "discord";
                    }
                    if app_name == "steam" && !steam_theme_ready() {
                        continue;
                    }
                    let enabled = cfg.templates.get(group).copied().unwrap_or(true);
                    if enabled {
                        active.push(sec_str);
                    }
                }
            }
        }
    }
    let active_apps = cache_dir.join("active-apps.toml");
    let _ = fs::write(active_apps.clone(), active.join("\n"));
    run_matugen(
        active_apps.to_str().unwrap_or(""),
        carrier_path.to_str().unwrap_or(""),
    );
}
