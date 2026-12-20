use crate::cursor::{resolve_cursor_theme, CURSOR_THEME_DEFAULT};
use crate::paths::{static_theme_active, theme_state_path};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::HashMap;
use std::fs;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct Appearance {
    pub gaps_in: i32,
    pub gaps_out: i32,
    pub border_size: i32,
    pub rounding: i32,
    pub rounding_power: f64,
    pub active_opacity: f64,
    pub inactive_opacity: f64,
    pub dim_inactive: bool,
    pub dim_strength: f64,
    pub blur_enabled: bool,
    pub blur_size: i32,
    pub blur_passes: i32,
    pub blur_xray: bool,
    pub blur_vibrancy: f64,
    pub blur_noise: f64,
    pub shadow_enabled: bool,
    pub shadow_range: i32,
    pub shadow_power: i32,
    pub glow_enabled: bool,
    pub glow_range: i32,
    pub glow_color: String,
    pub animations: bool,
    pub layout: String,
    pub active_border: String,
    pub inactive_border: String,
    pub border_follows_palette: bool,
    pub resize_on_border: bool,
    pub snap_enabled: bool,
    pub wobbly_windows: bool,
    pub window_style: String,
    pub animated_border: bool,
    pub border_angle_speed: f64,
    pub fullscreen_opacity: f64,
    pub dim_special: f64,
    pub dim_around: f64,
    pub dim_modal: bool,
    pub border_part_of_window: bool,
    pub blur_contrast: f64,
    pub blur_brightness: f64,
    pub blur_special: bool,
    pub blur_popups: bool,
    pub blur_ignore_opacity: bool,
    pub blur_new_optimizations: bool,
    pub blur_vibrancy_darkness: f64,
    pub shadow_sharp: bool,
    pub shadow_scale: f64,
    pub shadow_color: String,
    pub extend_border_grab: i32,
    pub hover_icon_on_border: bool,
    pub no_focus_fallback: bool,
    pub resize_corner: i32,
    pub gaps_workspaces: i32,
}

impl Default for Appearance {
    fn default() -> Self {
        default_overrides().appearance
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct Dwindle {
    pub preserve_split: bool,
    pub smart_split: bool,
    pub smart_resizing: bool,
    pub default_split_ratio: f64,
    pub force_split: String,
    pub use_active_for_splits: bool,
}

impl Default for Dwindle {
    fn default() -> Self {
        default_overrides().dwindle
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct Master {
    pub mfact: f64,
    pub new_status: String,
    pub new_on_top: bool,
    pub orientation: String,
    pub smart_resizing: bool,
}

impl Default for Master {
    fn default() -> Self {
        default_overrides().master
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct Input {
    pub kb_layout: String,
    pub kb_variant: String,
    pub kb_options: String,
    pub numlock_by_default: bool,
    pub follow_mouse: i32,
    pub sensitivity: f64,
    pub accel_profile: String,
    pub left_handed: bool,
    pub mouse_natural_scroll: bool,
    pub mouse_scroll_factor: f64,
    pub middle_click_paste: bool,
    pub natural_scroll: bool,
    pub tap_to_click: bool,
    pub tap_and_drag: bool,
    pub clickfinger: bool,
    pub middle_emulation: bool,
    pub touch_scroll_factor: f64,
    pub disable_while_typing: bool,
    pub repeat_rate: i32,
    pub repeat_delay: i32,
    pub workspace_swipe: bool,
    pub swipe_fingers: i32,
    pub swipe_invert: bool,
    pub swipe_create_new: bool,
    pub swipe_distance: i32,
}

impl Default for Input {
    fn default() -> Self {
        default_overrides().input
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct Cursor {
    pub theme: String,
    pub size: i32,
    pub inactive_timeout: i32,
    pub hide_on_key_press: bool,
}

impl Default for Cursor {
    fn default() -> Self {
        default_overrides().cursor
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct EnvVar {
    pub key: String,
    pub value: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct Windows {
    pub tame_maximize_on_open: bool,
}

impl Default for Windows {
    fn default() -> Self {
        default_overrides().windows
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct WindowRule {
    pub class: String,
    pub title: String,
    pub action: String,
    pub value: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct LayerRule {
    pub namespace: String,
    pub action: String,
    pub value: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct AppOverride {
    pub class: String,
    pub title: String,
    pub opacity: f64,
    pub rounding: i32,
    pub border_size: i32,
    pub blur: String,
    pub shadow: String,
    pub dim: String,
    pub anim: String,
    pub opaque: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct Autostart {
    pub command: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct Keybind {
    pub keys: String,
    pub action: String,
    pub value: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub release: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct AnimCurve {
    pub name: String,
    pub x0: f64,
    pub y0: f64,
    pub x1: f64,
    pub y1: f64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct AnimItem {
    pub leaf: String,
    pub enabled: bool,
    pub speed: f64,
    pub bezier: String,
    pub style: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct Anim {
    pub items: Vec<AnimItem>,
    pub curves: Vec<AnimCurve>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct DynamicCursors {
    pub enabled: bool,
    pub mode: String,
    pub shake: bool,
    pub magnify: f64,
}

impl Default for DynamicCursors {
    fn default() -> Self {
        default_overrides().plugins.dynamic_cursors
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct Hyprbars {
    pub enabled: bool,
    pub height: i32,
    pub text_size: i32,
    pub blur: bool,
    pub buttons: bool,
}

impl Default for Hyprbars {
    fn default() -> Self {
        default_overrides().plugins.hyprbars
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct Imgborders {
    pub enabled: bool,
    pub image: String,
    pub sizes: String,
    pub insets: String,
    pub scale: f64,
    pub smooth: bool,
    pub blur: bool,
}

impl Default for Imgborders {
    fn default() -> Self {
        default_overrides().plugins.imgborders
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct Hyprglass {
    pub enabled: bool,
    pub preset: String,
    pub blur_strength: f64,
    pub opacity: f64,
    pub tint: String,
    pub brightness: f64,
    pub theme: String,
}

impl Default for Hyprglass {
    fn default() -> Self {
        default_overrides().plugins.hyprglass
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct Hyprfocus {
    pub enabled: bool,
    pub mode: String,
    pub opacity: f64,
    pub bounce: f64,
    pub slide: f64,
}

impl Default for Hyprfocus {
    fn default() -> Self {
        default_overrides().plugins.hyprfocus
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct Hyprscrolling {
    pub column_width: f64,
    pub follow_focus: bool,
}

impl Default for Hyprscrolling {
    fn default() -> Self {
        default_overrides().plugins.hyprscrolling
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct Keysounds {
    pub enabled: bool,
    pub profile: String,
    pub volume: f64,
    pub release: bool,
}

impl Default for Keysounds {
    fn default() -> Self {
        default_overrides().plugins.keysounds
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct ExtraPlugin {
    pub enabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub config: Option<HashMap<String, Value>>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct Plugins {
    pub dynamic_cursors: DynamicCursors,
    pub hyprbars: Hyprbars,
    pub imgborders: Imgborders,
    pub hyprglass: Hyprglass,
    pub hyprfocus: Hyprfocus,
    pub keysounds: Keysounds,
    pub hyprscrolling: Hyprscrolling,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extra: Option<HashMap<String, ExtraPlugin>>,
}

impl Default for Plugins {
    fn default() -> Self {
        default_overrides().plugins
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct Overrides {
    pub appearance: Appearance,
    pub dwindle: Dwindle,
    pub master: Master,
    pub input: Input,
    pub cursor: Cursor,
    pub windows: Windows,
    pub env: Vec<EnvVar>,
    pub window_rules: Vec<WindowRule>,
    pub autostart: Vec<Autostart>,
    pub keybinds: Vec<Keybind>,
    pub anim: Anim,
    pub layer_rules: Vec<LayerRule>,
    pub app_overrides: Vec<AppOverride>,
    pub plugins: Plugins,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub apps: Option<HashMap<String, String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keybind_rebinds: Option<HashMap<String, String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unbinds: Option<Vec<String>>,
    #[serde(skip)]
    pub input_saved: bool,
}

impl Default for Overrides {
    fn default() -> Self {
        default_overrides()
    }
}

impl Overrides {
    pub fn apps_map(&self) -> HashMap<String, String> {
        self.apps.clone().unwrap_or_default()
    }
    pub fn rebinds(&self) -> HashMap<String, String> {
        self.keybind_rebinds.clone().unwrap_or_default()
    }
    pub fn unbind_list(&self) -> Vec<String> {
        self.unbinds.clone().unwrap_or_default()
    }
}

/// Mirrors the packaged hyprland configuration so a diff against it writes only
/// real divergences.
pub fn default_overrides() -> Overrides {
    Overrides {
        appearance: Appearance {
            gaps_in: 12,
            gaps_out: 18,
            border_size: 2,
            rounding: 0,
            rounding_power: 4.0,
            active_opacity: 1.0,
            inactive_opacity: 0.94,
            dim_inactive: false,
            dim_strength: 0.5,
            blur_enabled: true,
            blur_size: 4,
            blur_passes: 1,
            blur_xray: false,
            blur_vibrancy: 0.17,
            blur_noise: 0.01,
            shadow_enabled: true,
            shadow_range: 45,
            shadow_power: 4,
            glow_enabled: false,
            glow_range: 10,
            glow_color: "#ffffff".into(),
            animations: true,
            layout: "dwindle".into(),
            active_border: "#e6e6e6".into(),
            inactive_border: "#3a3a3a".into(),
            border_follows_palette: true,
            resize_on_border: true,
            snap_enabled: false,
            wobbly_windows: false,
            window_style: "pop".into(),
            animated_border: false,
            border_angle_speed: 3.0,
            fullscreen_opacity: 1.0,
            dim_special: 0.2,
            dim_around: 0.4,
            dim_modal: true,
            border_part_of_window: true,
            blur_contrast: 0.8916,
            blur_brightness: 1.0,
            blur_special: false,
            blur_popups: false,
            blur_ignore_opacity: true,
            blur_new_optimizations: true,
            blur_vibrancy_darkness: 0.0,
            shadow_sharp: false,
            shadow_scale: 1.0,
            shadow_color: "#000000".into(),
            extend_border_grab: 15,
            hover_icon_on_border: true,
            no_focus_fallback: false,
            resize_corner: 0,
            gaps_workspaces: 0,
        },
        dwindle: Dwindle {
            preserve_split: false,
            smart_split: false,
            smart_resizing: true,
            default_split_ratio: 1.0,
            force_split: "follow".into(),
            use_active_for_splits: true,
        },
        master: Master {
            mfact: 0.55,
            new_status: "slave".into(),
            new_on_top: false,
            orientation: "left".into(),
            smart_resizing: true,
        },
        input: Input {
            kb_layout: "us".into(),
            kb_variant: String::new(),
            kb_options: String::new(),
            numlock_by_default: false,
            follow_mouse: 1,
            sensitivity: 0.0,
            accel_profile: String::new(),
            left_handed: false,
            mouse_natural_scroll: false,
            mouse_scroll_factor: 1.0,
            middle_click_paste: true,
            natural_scroll: false,
            tap_to_click: true,
            tap_and_drag: true,
            clickfinger: false,
            middle_emulation: false,
            touch_scroll_factor: 1.0,
            disable_while_typing: true,
            repeat_rate: 25,
            repeat_delay: 600,
            workspace_swipe: true,
            swipe_fingers: 3,
            swipe_invert: true,
            swipe_create_new: true,
            swipe_distance: 300,
        },
        cursor: Cursor {
            theme: CURSOR_THEME_DEFAULT.into(),
            size: 24,
            inactive_timeout: 0,
            hide_on_key_press: false,
        },
        windows: Windows {
            tame_maximize_on_open: true,
        },
        env: Vec::new(),
        window_rules: Vec::new(),
        autostart: Vec::new(),
        keybinds: Vec::new(),
        anim: Anim {
            items: Vec::new(),
            curves: Vec::new(),
        },
        layer_rules: Vec::new(),
        app_overrides: Vec::new(),
        plugins: Plugins {
            dynamic_cursors: DynamicCursors {
                enabled: false,
                mode: "tilt".into(),
                shake: true,
                magnify: 4.0,
            },
            hyprbars: Hyprbars {
                enabled: false,
                height: 26,
                text_size: 11,
                blur: true,
                buttons: true,
            },
            imgborders: Imgborders {
                enabled: false,
                image: String::new(),
                sizes: "8,8,8,8".into(),
                insets: "0,0,0,0".into(),
                scale: 1.0,
                smooth: true,
                blur: false,
            },
            hyprglass: Hyprglass {
                enabled: false,
                preset: "clear".into(),
                blur_strength: 2.0,
                opacity: 1.0,
                tint: "8899aa22".into(),
                brightness: 1.0,
                theme: "dark".into(),
            },
            hyprfocus: Hyprfocus {
                enabled: false,
                mode: "flash".into(),
                opacity: 0.8,
                bounce: 0.95,
                slide: 20.0,
            },
            keysounds: Keysounds {
                enabled: false,
                profile: "cherry-mx-brown".into(),
                volume: 0.6,
                release: true,
            },
            hyprscrolling: Hyprscrolling {
                column_width: 0.5,
                follow_focus: true,
            },
            extra: None,
        },
        apps: None,
        keybind_rebinds: None,
        unbinds: None,
        input_saved: false,
    }
}

fn wm_hyprland_field(k: &str) -> bool {
    matches!(k, "dwindle" | "master" | "anim" | "layerRules" | "plugins")
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct NeutralStore {
    #[serde(default)]
    pub desktop: Map<String, Value>,
    #[serde(default)]
    pub wm: NeutralWm,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct NeutralWm {
    #[serde(default)]
    pub hyprland: Map<String, Value>,
}

fn merge_value(base: &mut Value, over: &Value) {
    match (base, over) {
        (Value::Object(b), Value::Object(o)) => {
            for (k, v) in o {
                if let Some(existing) = b.get_mut(k) {
                    merge_value(existing, v);
                } else {
                    b.insert(k.clone(), v.clone());
                }
            }
        }
        (b, o) => *b = o.clone(),
    }
}

/// Reads desktop.json into the override model with defaults filled.
pub fn load_store(path: impl AsRef<std::path::Path>) -> Overrides {
    let mut o = default_overrides();
    let Some(ns) = read_neutral_store(path.as_ref()) else {
        return normalize_overrides(o);
    };
    let mut flat = Map::new();
    for (k, v) in ns.desktop {
        flat.insert(k, v);
    }
    for (k, v) in ns.wm.hyprland {
        flat.insert(k, v);
    }
    if let Some(v) = flat.get("input") {
        if !v.is_null() && v.as_object().map(|m| !m.is_empty()).unwrap_or(true) {
            // Go: len(v) > 0 && string(v) != "null". Raw JSON of empty object is "{}".
            if v.to_string() != "null" {
                o.input_saved = true;
            }
        } else if !v.is_null() {
            o.input_saved = true;
        }
    }
    if let Ok(mut base) = serde_json::to_value(&o) {
        merge_value(&mut base, &Value::Object(flat));
        if let Ok(merged) = serde_json::from_value::<Overrides>(base) {
            let saved = o.input_saved;
            o = merged;
            o.input_saved = saved;
        }
    }
    o.cursor.theme = resolve_cursor_theme(&o.cursor.theme);
    normalize_overrides(o)
}

pub fn read_neutral_store(path: &std::path::Path) -> Option<NeutralStore> {
    let b = fs::read(path).ok()?;
    serde_json::from_slice(&b).ok()
}

fn normalize_overrides(mut o: Overrides) -> Overrides {
    o.cursor.theme = resolve_cursor_theme(&o.cursor.theme);
    o
}

/// Renders an Overrides as the namespaced desktop.json tree.
pub fn split_store(o: &Overrides) -> Result<NeutralStore, serde_json::Error> {
    let flat = serde_json::to_value(o)?;
    let mut ns = NeutralStore::default();
    if let Value::Object(map) = flat {
        for (k, v) in map {
            if wm_hyprland_field(&k) {
                ns.wm.hyprland.insert(k, v);
            } else {
                ns.desktop.insert(k, v);
            }
        }
    }
    Ok(ns)
}

/// Reports whether the window colours come from a live palette.
pub fn palette_driven() -> bool {
    load_follow_wallpaper() || static_theme_active()
}

/// Reports whether the window border should track the live palette.
pub fn border_follows_palette(o: &Overrides) -> bool {
    palette_driven() && o.appearance.border_follows_palette
}

fn load_follow_wallpaper() -> bool {
    #[derive(Deserialize)]
    struct ThemeState {
        #[serde(default = "default_true", rename = "followWallpaper")]
        follow_wallpaper: bool,
    }
    fn default_true() -> bool {
        true
    }
    let mut follow = true;
    if let Ok(b) = fs::read(theme_state_path()) {
        if let Ok(s) = serde_json::from_slice::<ThemeState>(&b) {
            follow = s.follow_wallpaper;
        }
    }
    follow
}
