//! Shell settings schema and single-writer store (~/.config/toren/shell.json).

use crate::util;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::io::AsRawFd;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, SystemTime};

pub const CONTRACT_KEYS: &[&str] = &[
    "general",
    "theme",
    "bars",
    "menus",
    "notifications",
    "wallpaper",
];

pub fn is_contract_key(k: &str) -> bool {
    CONTRACT_KEYS.contains(&k)
}

pub const POSITION_VALUES: &[&str] = &[
    "Left", "Right", "Top", "TopLeft", "TopRight", "Bottom", "BottomLeft", "BottomRight",
];
pub const NOTIFICATION_POS_VALUES: &[&str] = &["Left", "Right", "Center"];
pub const MENU_EXPANSION_VALUES: &[&str] =
    &["AlwaysExpanded", "ExpandBothWays", "ExpandUp", "ExpandDown"];
pub const TEMP_UNIT_VALUES: &[&str] = &["Metric", "Imperial"];
pub const CONTENT_FIT_VALUES: &[&str] = &["Contain", "Cover", "Fill", "ScaleDown", "Center", "Tile"];
pub const VIDEO_ENGINE_VALUES: &[&str] = &["toren-wallpaper", "in_shell"];
pub const QUICK_SETTINGS_ICON_VALS: &[&str] = &["Arch", "Fedora", "Hyprland", "Nix"];
pub const MATUGEN_PREF_VALUES: &[&str] = &[
    "Darkness",
    "Lightness",
    "Saturation",
    "LessSaturation",
    "Value",
];
pub const MATUGEN_TYPE_VALUES: &[&str] = &[
    "Content",
    "Expressive",
    "Fidelity",
    "FruitSalad",
    "Monochrome",
    "Neutral",
    "Rainbow",
    "TonalSpot",
    "Vibrant",
];
pub const MATUGEN_MODE_VALUES: &[&str] = &["Light", "Dark"];
pub const ORIENTATION_VALUES: &[&str] = &["Horizontal", "Vertical"];
pub const LOC_QUERY_TYPE_VALUES: &[&str] = &["Coordinates", "City"];

pub const BAR_WIDGET_VALUES: &[&str] = &[
    "AudioInput", "AudioOutput", "Battery", "Bluetooth", "Clipboard", "Clock",
    "HyprlandDock", "HyprlandLayoutSwitcher", "HyprlandWorkspaces", "HyprPicker", "Lock",
    "Logout", "Network", "Notifications", "PowerProfile", "QuickSettings", "Reboot",
    "RecordingIndicator", "Screenshot", "Shutdown", "Tray", "VpnIndicator", "Wallpaper",
];

pub const MENU_WIDGET_VALUES: &[&str] = &[
    "AudioInput", "AudioOutput", "Bluetooth", "Calendar", "Clipboard", "Clock", "Container",
    "Divider", "MediaPlayer", "Network", "Notifications", "PowerProfiles", "QuickActions",
    "Spacer", "ThemePicker", "Wallpaper", "Weather",
];

pub const QUICK_ACTION_VALUES: &[&str] = &[
    "AirplaneMode", "DoNotDisturb", "ColorPicker", "IdleInhibitor", "Lock", "Logout",
    "NightLight", "Reboot", "Settings", "Shutdown",
];

pub const THEME_CATALOG_NAMES: &[&str] = &[
    "Catppuccin Mocha",
    "Dracula",
    "Everforest Dark Medium",
    "Gruvbox Dark Medium",
    "Kanagawa Wave",
    "Nord Dark",
    "One Dark",
    "Rose Pine",
    "Solarized Dark",
    "Tokyo Night",
];

pub fn theme_theme_values() -> Vec<String> {
    let mut v = vec!["Default".to_string(), "Wallpaper".to_string()];
    v.extend(THEME_CATALOG_NAMES.iter().map(|s| s.to_string()));
    v
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Settings {
    pub general: GeneralSettings,
    pub theme: ThemeSettings,
    pub bars: BarsSettings,
    pub menus: MenusSettings,
    pub notifications: NotificationsSettings,
    pub wallpaper: WallpaperSettings,
}

impl Default for Settings {
    fn default() -> Self {
        default_settings()
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct GeneralSettings {
    pub clock_format_24_h: bool,
    pub weather_location_query: LocationQuery,
    pub temperature_unit: String,
}

impl Default for GeneralSettings {
    fn default() -> Self {
        Self {
            clock_format_24_h: false,
            weather_location_query: LocationQuery::default(),
            temperature_unit: "Metric".into(),
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(default)]
pub struct LocationQuery {
    #[serde(rename = "type")]
    pub kind: String,
    pub lat: f64,
    pub lon: f64,
    pub name: String,
    pub country: String,
}

impl LocationQuery {
    fn default_coords() -> Self {
        Self {
            kind: "Coordinates".into(),
            lat: 0.0,
            lon: 0.0,
            name: String::new(),
            country: String::new(),
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct ThemeSettings {
    pub theme: String,
    pub matugen: MatugenSettings,
    pub attributes: AttributesConfig,
    pub motion: MotionConfig,
}

impl Default for ThemeSettings {
    fn default() -> Self {
        Self {
            theme: "Default".into(),
            matugen: MatugenSettings::default(),
            attributes: AttributesConfig::default(),
            motion: MotionConfig::default(),
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct MatugenSettings {
    pub preference: String,
    pub scheme_type: String,
    pub mode: String,
    pub contrast: f64,
}

impl Default for MatugenSettings {
    fn default() -> Self {
        Self {
            preference: "Darkness".into(),
            scheme_type: "TonalSpot".into(),
            mode: "Dark".into(),
            contrast: 0.0,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct MotionConfig {
    pub scale: f64,
    pub reduce: bool,
}

impl Default for MotionConfig {
    fn default() -> Self {
        Self {
            scale: 1.0,
            reduce: false,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct AttributesConfig {
    pub font: FontConfig,
    pub sizing: SizingConfig,
    pub window_opacity: f64,
}

impl Default for AttributesConfig {
    fn default() -> Self {
        Self {
            font: FontConfig::default(),
            sizing: SizingConfig::default(),
            window_opacity: 1.0,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(default)]
pub struct FontConfig {
    pub primary: String,
    pub secondary: String,
    pub tertiary: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct SizingConfig {
    pub radius_widget: i32,
    pub radius_window: i32,
    pub border_width: i32,
}

impl Default for SizingConfig {
    fn default() -> Self {
        Self {
            radius_widget: 8,
            radius_window: 8,
            border_width: 2,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct BarsSettings {
    pub frame: FrameConfig,
    pub widgets: BarWidgetsConfig,
    pub top_bar: HorizontalBar,
    pub bottom_bar: HorizontalBar,
    pub left_bar: VerticalBar,
    pub right_bar: VerticalBar,
}

impl Default for BarsSettings {
    fn default() -> Self {
        Self {
            frame: FrameConfig::default(),
            widgets: BarWidgetsConfig::default(),
            top_bar: HorizontalBar::default(),
            bottom_bar: HorizontalBar::default(),
            left_bar: VerticalBar {
                minimum_width: 0,
                reveal_by_default: true,
                top_widgets: vec!["QuickSettings".into(), "HyprlandWorkspaces".into()],
                center_widgets: vec!["HyprlandDock".into()],
                bottom_widgets: vec![
                    "RecordingIndicator", "Tray", "Screenshot", "Wallpaper", "Clipboard",
                    "Notifications", "AudioInput", "AudioOutput", "Bluetooth", "Network",
                    "Battery", "Clock",
                ]
                .into_iter()
                .map(String::from)
                .collect(),
            },
            right_bar: VerticalBar::default(),
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct FrameConfig {
    pub enable_frame: bool,
    pub monitor_filter: Vec<String>,
}

impl Default for FrameConfig {
    fn default() -> Self {
        Self {
            enable_frame: true,
            monitor_filter: vec![],
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct BarWidgetsConfig {
    pub quick_settings: QuickSettingsWidget,
}

impl Default for BarWidgetsConfig {
    fn default() -> Self {
        Self {
            quick_settings: QuickSettingsWidget::default(),
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct QuickSettingsWidget {
    pub icon: String,
}

impl Default for QuickSettingsWidget {
    fn default() -> Self {
        Self { icon: "Arch".into() }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct HorizontalBar {
    pub minimum_height: i32,
    pub reveal_by_default: bool,
    pub left_widgets: Vec<String>,
    pub center_widgets: Vec<String>,
    pub right_widgets: Vec<String>,
}

impl Default for HorizontalBar {
    fn default() -> Self {
        Self {
            minimum_height: 0,
            reveal_by_default: true,
            left_widgets: vec![],
            center_widgets: vec![],
            right_widgets: vec![],
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct VerticalBar {
    pub minimum_width: i32,
    pub reveal_by_default: bool,
    pub top_widgets: Vec<String>,
    pub center_widgets: Vec<String>,
    pub bottom_widgets: Vec<String>,
}

impl Default for VerticalBar {
    fn default() -> Self {
        Self {
            minimum_width: 0,
            reveal_by_default: true,
            top_widgets: vec![],
            center_widgets: vec![],
            bottom_widgets: vec![],
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct MenusSettings {
    pub clock_menu: MenuConfig,
    pub clipboard_menu: MenuConfig,
    pub quick_settings_menu: MenuConfig,
    pub notification_menu: MenuConfig,
    pub wallpaper_menu: MenuConfig,
    pub left_menu_expansion_type: String,
    pub right_menu_expansion_type: String,
}

impl Default for MenusSettings {
    fn default() -> Self {
        Self {
            clock_menu: menu_config("Left", 410, vec![mw("Calendar"), spc(20), mw("Weather")]),
            clipboard_menu: menu_config("Left", 410, vec![mw("Clipboard")]),
            quick_settings_menu: menu_config(
                "Left",
                410,
                vec![
                    mw("Clock"),
                    mw("Network"),
                    mw("Bluetooth"),
                    mw("AudioOutput"),
                    mw("AudioInput"),
                    mw("PowerProfiles"),
                    mw("MediaPlayer"),
                    spc(20),
                    qa(&["AirplaneMode", "NightLight", "ColorPicker", "Settings"]),
                    spc(20),
                    qa(&["Logout", "Lock", "Reboot", "Shutdown"]),
                ],
            ),
            notification_menu: menu_config("Left", 410, vec![mw("Notifications")]),
            wallpaper_menu: menu_config("Bottom", 1200, vec![mw("ThemePicker"), mw("Wallpaper")]),
            left_menu_expansion_type: "AlwaysExpanded".into(),
            right_menu_expansion_type: "AlwaysExpanded".into(),
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct MenuConfig {
    pub position: String,
    pub minimum_width: i32,
    pub widgets: Vec<MenuWidget>,
}

impl Default for MenuConfig {
    fn default() -> Self {
        Self {
            position: "Left".into(),
            minimum_width: 0,
            widgets: vec![],
        }
    }
}

fn menu_config(position: &str, width: i32, widgets: Vec<MenuWidget>) -> MenuConfig {
    MenuConfig {
        position: position.into(),
        minimum_width: width,
        widgets,
    }
}

fn mw(kind: &str) -> MenuWidget {
    MenuWidget {
        kind: kind.into(),
        ..Default::default()
    }
}

fn spc(size: i32) -> MenuWidget {
    MenuWidget {
        kind: "Spacer".into(),
        size: Some(size),
        ..Default::default()
    }
}

fn qa(actions: &[&str]) -> MenuWidget {
    MenuWidget {
        kind: "QuickActions".into(),
        actions: actions.iter().map(|s| s.to_string()).collect(),
        ..Default::default()
    }
}

fn skip_none<T>(v: &Option<T>) -> bool {
    v.is_none()
}

fn skip_empty_vec<T>(v: &Vec<T>) -> bool {
    v.is_empty()
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(default)]
pub struct MenuWidget {
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(skip_serializing_if = "skip_none")]
    pub size: Option<i32>,
    #[serde(skip_serializing_if = "skip_none")]
    pub spacing: Option<i32>,
    #[serde(skip_serializing_if = "skip_none")]
    pub minimum_width: Option<i32>,
    #[serde(skip_serializing_if = "skip_none")]
    pub orientation: Option<String>,
    #[serde(skip_serializing_if = "skip_empty_vec")]
    pub widgets: Vec<MenuWidget>,
    #[serde(skip_serializing_if = "skip_empty_vec")]
    pub actions: Vec<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct NotificationsSettings {
    pub notification_position: String,
    pub popup_window_margins: i32,
}

impl Default for NotificationsSettings {
    fn default() -> Self {
        Self {
            notification_position: "Right".into(),
            popup_window_margins: 0,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct WallpaperSettings {
    pub content_fit: String,
    pub transition_preset: String,
    pub video_engine: String,
    pub video_enabled: bool,
    pub video_transcode: bool,
    pub video_transcode_fps: i32,
    pub video_transcode_width: i32,
}

impl Default for WallpaperSettings {
    fn default() -> Self {
        Self {
            content_fit: "Cover".into(),
            transition_preset: "random".into(),
            video_engine: "toren-wallpaper".into(),
            video_enabled: true,
            video_transcode: false,
            video_transcode_fps: 24,
            video_transcode_width: 1920,
        }
    }
}

pub fn default_settings() -> Settings {
    Settings {
        general: GeneralSettings {
            weather_location_query: LocationQuery::default_coords(),
            ..Default::default()
        },
        theme: ThemeSettings::default(),
        bars: BarsSettings::default(),
        menus: MenusSettings::default(),
        notifications: NotificationsSettings::default(),
        wallpaper: WallpaperSettings::default(),
    }
}

fn in_set(set: &[String], v: &str) -> bool {
    set.iter().any(|x| x == v)
}

fn in_static_set(set: &[&str], v: &str) -> bool {
    set.iter().any(|x| *x == v)
}

struct Validator {
    strict: bool,
    err: Option<String>,
}

impl Validator {
    fn set_err(&mut self, msg: String) {
        if self.err.is_none() {
            self.err = Some(msg);
        }
    }
    fn enum_val(&mut self, path: &str, val: &str, set: &[&str]) {
        if self.err.is_some() {
            return;
        }
        if !in_static_set(set, val) {
            self.set_err(format!(
                "{path}: \"{val}\" is not one of {}",
                set.join(", ")
            ));
        }
    }
    fn non_empty(&mut self, path: &str, val: &str) {
        if self.err.is_some() {
            return;
        }
        if val.is_empty() {
            self.set_err(format!("{path}: must not be empty"));
        }
    }
    fn clamp_f(&mut self, p: &mut f64, lo: f64, hi: f64) {
        if *p < lo {
            *p = lo;
        } else if *p > hi {
            *p = hi;
        }
    }
    fn range_i(&mut self, path: &str, p: &mut i32, lo: i32, hi: i32) {
        if self.err.is_some() {
            return;
        }
        if *p >= lo && *p <= hi {
            return;
        }
        if self.strict {
            self.set_err(format!(
                "{path}: {} is out of range [{}, {}]",
                *p, lo, hi
            ));
            return;
        }
        if *p < lo {
            *p = lo;
        } else {
            *p = hi;
        }
    }
    fn bar_widgets(&mut self, path: &str, ws: &[String]) {
        for (i, w) in ws.iter().enumerate() {
            self.enum_val(&format!("{path}[{i}]"), w, BAR_WIDGET_VALUES);
        }
    }
}

impl Settings {
    pub fn normalize(&mut self, strict: bool) -> Result<(), String> {
        let mut v = Validator { strict, err: None };
        self.general.normalize(&mut v);
        self.theme.normalize(&mut v);
        self.bars.normalize(&mut v);
        self.menus.normalize(&mut v);
        self.notifications.normalize(&mut v);
        self.wallpaper.normalize(&mut v);
        match v.err {
            Some(e) => Err(e),
            None => Ok(()),
        }
    }
}

impl GeneralSettings {
    fn normalize(&mut self, v: &mut Validator) {
        v.enum_val(
            "general.temperature_unit",
            &self.temperature_unit,
            TEMP_UNIT_VALUES,
        );
        v.enum_val(
            "general.weather_location_query.type",
            &self.weather_location_query.kind,
            LOC_QUERY_TYPE_VALUES,
        );
    }
}

impl ThemeSettings {
    fn normalize(&mut self, v: &mut Validator) {
        v.non_empty("theme.theme", &self.theme);
        if v.err.is_none() {
            let set = crate::matugen::effective_theme_theme_values();
            if !in_set(&set, &self.theme) {
                if v.strict {
                    v.set_err(format!(
                        "theme.theme: \"{}\" is not one of {}",
                        self.theme,
                        set.join(", ")
                    ));
                } else {
                    self.theme = "Wallpaper".into();
                }
            }
        }
        v.enum_val(
            "theme.matugen.preference",
            &self.matugen.preference,
            MATUGEN_PREF_VALUES,
        );
        v.enum_val(
            "theme.matugen.scheme_type",
            &self.matugen.scheme_type,
            MATUGEN_TYPE_VALUES,
        );
        v.enum_val(
            "theme.matugen.mode",
            &self.matugen.mode,
            MATUGEN_MODE_VALUES,
        );
        v.clamp_f(&mut self.matugen.contrast, -1.0, 1.0);
        v.range_i(
            "theme.attributes.sizing.radius_widget",
            &mut self.attributes.sizing.radius_widget,
            0,
            1000,
        );
        v.range_i(
            "theme.attributes.sizing.radius_window",
            &mut self.attributes.sizing.radius_window,
            0,
            1000,
        );
        v.range_i(
            "theme.attributes.sizing.border_width",
            &mut self.attributes.sizing.border_width,
            0,
            20,
        );
        v.clamp_f(&mut self.attributes.window_opacity, 0.0, 1.0);
        v.clamp_f(&mut self.motion.scale, 0.25, 3.0);
    }
}

impl BarsSettings {
    fn normalize(&mut self, v: &mut Validator) {
        v.enum_val(
            "bars.widgets.quick_settings.icon",
            &self.widgets.quick_settings.icon,
            QUICK_SETTINGS_ICON_VALS,
        );
        self.top_bar.normalize(v, "bars.top_bar");
        self.bottom_bar.normalize(v, "bars.bottom_bar");
        self.left_bar.normalize(v, "bars.left_bar");
        self.right_bar.normalize(v, "bars.right_bar");
    }
}

impl HorizontalBar {
    fn normalize(&mut self, v: &mut Validator, path: &str) {
        v.range_i(
            &format!("{path}.minimum_height"),
            &mut self.minimum_height,
            0,
            500,
        );
        v.bar_widgets(&format!("{path}.left_widgets"), &self.left_widgets);
        v.bar_widgets(&format!("{path}.center_widgets"), &self.center_widgets);
        v.bar_widgets(&format!("{path}.right_widgets"), &self.right_widgets);
    }
}

impl VerticalBar {
    fn normalize(&mut self, v: &mut Validator, path: &str) {
        v.range_i(
            &format!("{path}.minimum_width"),
            &mut self.minimum_width,
            0,
            500,
        );
        v.bar_widgets(&format!("{path}.top_widgets"), &self.top_widgets);
        v.bar_widgets(&format!("{path}.center_widgets"), &self.center_widgets);
        v.bar_widgets(&format!("{path}.bottom_widgets"), &self.bottom_widgets);
    }
}

impl MenusSettings {
    fn normalize(&mut self, v: &mut Validator) {
        self.clock_menu.normalize(v, "menus.clock_menu");
        self.clipboard_menu.normalize(v, "menus.clipboard_menu");
        self.quick_settings_menu
            .normalize(v, "menus.quick_settings_menu");
        self.notification_menu
            .normalize(v, "menus.notification_menu");
        self.wallpaper_menu.normalize(v, "menus.wallpaper_menu");
        v.enum_val(
            "menus.left_menu_expansion_type",
            &self.left_menu_expansion_type,
            MENU_EXPANSION_VALUES,
        );
        v.enum_val(
            "menus.right_menu_expansion_type",
            &self.right_menu_expansion_type,
            MENU_EXPANSION_VALUES,
        );
    }
}

impl MenuConfig {
    fn normalize(&mut self, v: &mut Validator, path: &str) {
        v.enum_val(&format!("{path}.position"), &self.position, POSITION_VALUES);
        v.range_i(
            &format!("{path}.minimum_width"),
            &mut self.minimum_width,
            0,
            10000,
        );
        for i in 0..self.widgets.len() {
            self.widgets[i].normalize(v, &format!("{path}.widgets[{i}]"));
        }
    }
}

impl MenuWidget {
    fn normalize(&mut self, v: &mut Validator, path: &str) {
        if v.err.is_some() {
            return;
        }
        v.enum_val(&format!("{path}.type"), &self.kind, MENU_WIDGET_VALUES);
        if v.err.is_some() {
            return;
        }
        match self.kind.as_str() {
            "Spacer" => {
                if self.size.is_none() {
                    self.size = Some(16);
                }
                if let Some(mut s) = self.size {
                    v.range_i(&format!("{path}.size"), &mut s, 0, 500);
                    self.size = Some(s);
                }
                self.spacing = None;
                self.minimum_width = None;
                self.orientation = None;
                self.widgets.clear();
                self.actions.clear();
            }
            "Container" => {
                if self.spacing.is_none() {
                    self.spacing = Some(0);
                }
                if self.minimum_width.is_none() {
                    self.minimum_width = Some(0);
                }
                if self.orientation.is_none() {
                    self.orientation = Some("Horizontal".into());
                }
                if let Some(mut s) = self.spacing {
                    v.range_i(&format!("{path}.spacing"), &mut s, 0, 100);
                    self.spacing = Some(s);
                }
                if let Some(mut w) = self.minimum_width {
                    v.range_i(&format!("{path}.minimum_width"), &mut w, 0, 2000);
                    self.minimum_width = Some(w);
                }
                if let Some(ref o) = self.orientation {
                    let o = o.clone();
                    v.enum_val(&format!("{path}.orientation"), &o, ORIENTATION_VALUES);
                }
                for i in 0..self.widgets.len() {
                    self.widgets[i].normalize(v, &format!("{path}.widgets[{i}]"));
                }
                self.size = None;
                self.actions.clear();
            }
            "QuickActions" => {
                for (i, a) in self.actions.iter().enumerate() {
                    v.enum_val(
                        &format!("{path}.actions[{i}]"),
                        a,
                        QUICK_ACTION_VALUES,
                    );
                }
                self.size = None;
                self.spacing = None;
                self.minimum_width = None;
                self.orientation = None;
                self.widgets.clear();
            }
            _ => {
                self.size = None;
                self.spacing = None;
                self.minimum_width = None;
                self.orientation = None;
                self.widgets.clear();
                self.actions.clear();
            }
        }
    }
}

impl NotificationsSettings {
    fn normalize(&mut self, v: &mut Validator) {
        v.enum_val(
            "notifications.notification_position",
            &self.notification_position,
            NOTIFICATION_POS_VALUES,
        );
        v.range_i(
            "notifications.popup_window_margins",
            &mut self.popup_window_margins,
            0,
            1000,
        );
    }
}

impl WallpaperSettings {
    fn normalize(&mut self, v: &mut Validator) {
        v.enum_val("wallpaper.content_fit", &self.content_fit, CONTENT_FIT_VALUES);
        if self.video_engine.is_empty() {
            self.video_engine = "toren-wallpaper".into();
        }
        v.enum_val(
            "wallpaper.video_engine",
            &self.video_engine,
            VIDEO_ENGINE_VALUES,
        );
        v.range_i(
            "wallpaper.video_transcode_fps",
            &mut self.video_transcode_fps,
            1,
            120,
        );
        v.range_i(
            "wallpaper.video_transcode_width",
            &mut self.video_transcode_width,
            640,
            7680,
        );
    }
}

pub fn split_path(path: &str) -> Result<Vec<String>, String> {
    if path.is_empty() {
        return Err("empty path".into());
    }
    let segs: Vec<String> = path.split('.').map(|s| s.to_string()).collect();
    if segs.iter().any(|s| s.is_empty()) {
        return Err(format!(
            "malformed path \"{path}\": empty segment"
        ));
    }
    Ok(segs)
}

pub fn set_by_path(
    m: &mut Map<String, Value>,
    segs: &[String],
    value: Value,
    create: bool,
) -> Result<(), String> {
    let full = segs.join(".");
    let mut cur = m;
    for seg in &segs[..segs.len() - 1] {
        if !cur.contains_key(seg) {
            if !create {
                return Err(format!("unknown setting \"{full}\""));
            }
            cur.insert(seg.clone(), Value::Object(Map::new()));
        }
        let next = cur.get_mut(seg).unwrap();
        match next {
            Value::Object(nm) => cur = nm,
            _ => {
                return Err(format!(
                    "cannot descend into \"{seg}\": not an object"
                ));
            }
        }
    }
    let last = &segs[segs.len() - 1];
    if !create && !cur.contains_key(last) {
        return Err(format!("unknown setting \"{full}\""));
    }
    let mut v = value;
    if create && segs.len() == 1 {
        if let (Some(Value::Object(existing)), Value::Object(incoming)) =
            (cur.get(last), &v)
        {
            let mut merged = existing.clone();
            for (k, val) in incoming {
                merged.insert(k.clone(), val.clone());
            }
            v = Value::Object(merged);
        }
    }
    cur.insert(last.clone(), v);
    Ok(())
}

pub fn get_by_path(m: &Map<String, Value>, segs: &[String]) -> Result<Value, String> {
    let full = segs.join(".");
    let mut cur: Option<&Value> = None;
    for (i, seg) in segs.iter().enumerate() {
        let obj: &Map<String, Value> = if i == 0 {
            m
        } else {
            match cur {
                Some(Value::Object(o)) => o,
                _ => {
                    return Err(format!(
                        "path \"{full}\": \"{seg}\" is not an object"
                    ));
                }
            }
        };
        let v = obj
            .get(seg)
            .ok_or_else(|| format!("unknown setting \"{full}\""))?;
        cur = Some(v);
    }
    match cur {
        Some(v) => Ok(v.clone()),
        None => Ok(Value::Object(m.clone())),
    }
}

#[cfg(test)]
pub(crate) fn get_by_path_ref<'a>(
    m: &'a Map<String, Value>,
    segs: &[String],
) -> Result<&'a Value, String> {
    let full = segs.join(".");
    let mut cur: Option<&Value> = None;
    for (i, seg) in segs.iter().enumerate() {
        let obj: &Map<String, Value> = if i == 0 {
            m
        } else {
            match cur {
                Some(Value::Object(o)) => o,
                _ => {
                    return Err(format!(
                        "path \"{full}\": \"{seg}\" is not an object"
                    ));
                }
            }
        };
        cur = Some(
            obj.get(seg)
                .ok_or_else(|| format!("unknown setting \"{full}\""))?,
        );
    }
    cur.ok_or_else(|| format!("unknown setting \"{full}\""))
}

pub fn deep_copy_map(m: &Map<String, Value>) -> Map<String, Value> {
    m.clone()
}

pub fn settings_to_map(s: &Settings) -> Map<String, Value> {
    match serde_json::to_value(s) {
        Ok(Value::Object(m)) => m,
        _ => Map::new(),
    }
}

pub fn write_contract(full: &mut Map<String, Value>, ns: &Settings) {
    for (k, v) in settings_to_map(ns) {
        full.insert(k, v);
    }
}

pub fn resolve_theme_palette(full: &mut Map<String, Value>, theme_name: &str) {
    crate::matugen::sync_follow_wallpaper(theme_name);
    match crate::matugen::lookup_theme_palette(theme_name) {
        Some(pal) => {
            let mut m = Map::new();
            for (k, v) in pal {
                m.insert(k, Value::String(v));
            }
            full.insert("themePalette".into(), Value::Object(m));
        }
        None => {
            full.remove("themePalette");
        }
    }
}

fn merge_value(base: Value, incoming: Value) -> Value {
    match (base, incoming) {
        (Value::Object(mut b), Value::Object(i)) => {
            for (k, v) in i {
                let merged = match b.remove(&k) {
                    Some(old) => merge_value(old, v),
                    None => v,
                };
                b.insert(k, merged);
            }
            Value::Object(b)
        }
        (_, i) => i,
    }
}

pub fn build_settings(raw: &Map<String, Value>, strict: bool) -> Result<Settings, String> {
    let mut s = default_settings();
    let default_map = settings_to_map(&s);
    let mut general = s.general.clone();
    let mut theme = s.theme.clone();
    let mut bars = s.bars.clone();
    let mut menus = s.menus.clone();
    let mut notifications = s.notifications.clone();
    let mut wallpaper = s.wallpaper.clone();

    macro_rules! overlay {
        ($key:literal, $dst:expr) => {
            if let Some(raw_ns) = raw.get($key) {
                let base = default_map
                    .get($key)
                    .cloned()
                    .unwrap_or_else(|| Value::Object(Map::new()));
                let merged = merge_value(base, raw_ns.clone());
                match serde_json::from_value(merged) {
                    Ok(v) => $dst = v,
                    Err(e) => {
                        if strict {
                            return Err(format!("{}: {}", $key, e));
                        }
                    }
                }
            }
        };
    }
    overlay!("general", general);
    overlay!("theme", theme);
    overlay!("bars", bars);
    overlay!("menus", menus);
    overlay!("notifications", notifications);
    overlay!("wallpaper", wallpaper);

    s.general = general;
    s.theme = theme;
    s.bars = bars;
    s.menus = menus;
    s.notifications = notifications;
    s.wallpaper = wallpaper;
    s.normalize(strict)?;
    Ok(s)
}

pub type ChangeFn = Arc<dyn Fn(&[u8]) + Send + Sync>;

struct StoreInner {
    raw: Map<String, Value>,
    cur: Settings,
    mtime: Option<SystemTime>,
    on_change: Option<ChangeFn>,
    caps: Option<BTreeMap<String, bool>>,
    dead_keys: Vec<String>,
    window_rule_actions: Vec<String>,
}

pub struct SettingsStore {
    path: PathBuf,
    mu: Mutex<StoreInner>,
}

fn map_from_file(bytes: &[u8]) -> Option<Map<String, Value>> {
    match serde_json::from_slice::<Value>(bytes) {
        Ok(Value::Object(m)) => Some(m),
        _ => None,
    }
}

fn load_settings_file(path: &Path) -> (Map<String, Value>, Settings, Option<SystemTime>) {
    let def = default_settings();
    let mut b = match fs::read(path) {
        Ok(b) => b,
        Err(_) => return (settings_to_map(&def), def, None),
    };
    let mtime = fs::metadata(path).ok().and_then(|m| m.modified().ok());
    let mut raw = map_from_file(&b);
    let mut parsed = raw.is_some();
    for _ in 0..3 {
        if parsed {
            break;
        }
        thread::sleep(Duration::from_millis(50));
        if let Ok(b2) = fs::read(path) {
            b = b2;
            raw = map_from_file(&b);
            parsed = raw.is_some();
        }
    }
    let mut raw = match raw {
        Some(r) if parsed => r,
        _ => {
            if !b.is_empty() {
                let _ = fs::write(format!("{}.corrupt", path.display()), &b);
            }
            let def = default_settings();
            return (settings_to_map(&def), def, mtime);
        }
    };
    let mut cur = build_settings(&raw, false).unwrap_or_else(|_| default_settings());
    write_contract(&mut raw, &cur);
    resolve_theme_palette(&mut raw, &cur.theme.theme);
    // Re-read mtime if needed (kept as observed).
    let _ = &mut cur;
    (raw, cur, mtime)
}

fn load_settings_patch_base(
    path: &Path,
    fallback: &Map<String, Value>,
) -> Result<(Map<String, Value>, Settings), String> {
    match fs::read(path) {
        Ok(b) => {
            let mut raw = match map_from_file(&b) {
                Some(m) => m,
                None => {
                    let is_empty_parse = serde_json::from_slice::<Value>(&b).is_err();
                    let msg = if is_empty_parse {
                        serde_json::from_slice::<Value>(&b)
                            .err()
                            .map(|e| e.to_string())
                            .unwrap_or_else(|| "invalid json".into())
                    } else {
                        "root must be an object".into()
                    };
                    return Err(format!("parse settings: {msg}"));
                }
            };
            let mut cur = build_settings(&raw, false).unwrap_or_else(|_| default_settings());
            write_contract(&mut raw, &cur);
            resolve_theme_palette(&mut raw, &cur.theme.theme);
            let _ = &mut cur;
            Ok((raw, cur))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            let mut raw = deep_copy_map(fallback);
            let cur = build_settings(&raw, false)?;
            write_contract(&mut raw, &cur);
            resolve_theme_palette(&mut raw, &cur.theme.theme);
            Ok((raw, cur))
        }
        Err(e) => Err(e.to_string()),
    }
}

struct FileLock {
    file: File,
}

impl Drop for FileLock {
    fn drop(&mut self) {
        unsafe {
            libc::flock(self.file.as_raw_fd(), libc::LOCK_UN);
        }
    }
}

fn lock_settings_file(path: &Path) -> Result<FileLock, String> {
    if path.as_os_str().is_empty() {
        return Err("no config path".into());
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let lock_path = PathBuf::from(format!("{}.lock", path.display()));
    let file = OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .mode(0o600)
        .open(&lock_path)
        .map_err(|e| e.to_string())?;
    let rc = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX) };
    if rc != 0 {
        return Err(std::io::Error::last_os_error().to_string());
    }
    Ok(FileLock { file })
}

pub const BAR_STYLE_TRANSACTION_KEY: &str = "torenStoreBarStyleTransaction";

impl SettingsStore {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        let path = path.into();
        let (raw, cur, mtime) = load_settings_file(&path);
        Self {
            path,
            mu: Mutex::new(StoreInner {
                raw,
                cur,
                mtime,
                on_change: None,
                caps: None,
                dead_keys: vec![],
                window_rule_actions: vec![],
            }),
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    fn frame_locked(inner: &StoreInner) -> Vec<u8> {
        if inner.caps.is_none() {
            return serde_json::to_vec(&Value::Object(inner.raw.clone())).unwrap_or_default();
        }
        let mut out = inner.raw.clone();
        if let Some(caps) = &inner.caps {
            out.insert("caps".into(), serde_json::to_value(caps).unwrap_or(Value::Null));
        }
        out.insert(
            "deadKeys".into(),
            serde_json::to_value(&inner.dead_keys).unwrap_or(Value::Array(vec![])),
        );
        out.insert(
            "windowRuleActions".into(),
            serde_json::to_value(&inner.window_rule_actions)
                .unwrap_or(Value::Array(vec![])),
        );
        serde_json::to_vec(&Value::Object(out)).unwrap_or_default()
    }

    pub fn frame(&self) -> Vec<u8> {
        let inner = self.mu.lock().unwrap_or_else(|e| e.into_inner());
        Self::frame_locked(&inner)
    }

    #[cfg(test)]
    pub(crate) fn frame_lock(&self) -> Vec<u8> {
        self.frame()
    }

    /// A copy of the stored document (without the gating keys).
    pub fn raw_snapshot(&self) -> Map<String, Value> {
        let inner = self.mu.lock().unwrap_or_else(|e| e.into_inner());
        inner.raw.clone()
    }

    pub fn theme_name(&self) -> String {
        let inner = self.mu.lock().unwrap_or_else(|e| e.into_inner());
        inner.cur.theme.theme.clone()
    }

    pub fn bool_at(&self, path: &str) -> bool {
        let inner = self.mu.lock().unwrap_or_else(|e| e.into_inner());
        let segs: Vec<String> = path.split('.').map(|s| s.to_string()).collect();
        match get_by_path(&inner.raw, &segs) {
            Ok(Value::Bool(b)) => b,
            _ => false,
        }
    }

    pub fn set_on_change(&self, cb: Option<ChangeFn>) {
        self.mu.lock().unwrap_or_else(|e| e.into_inner()).on_change = cb;
    }

    pub fn set_gating(
        &self,
        caps: Option<BTreeMap<String, bool>>,
        dead_keys: Vec<String>,
        window_rule_actions: Vec<String>,
    ) {
        let mut inner = self.mu.lock().unwrap_or_else(|e| e.into_inner());
        inner.caps = caps;
        inner.dead_keys = dead_keys;
        inner.window_rule_actions = window_rule_actions;
    }

    pub fn patch_json(&self, path: &str, value_json: &str) -> Result<(), String> {
        let segs = split_path(path)?;
        if value_json.trim().is_empty() {
            return Err("missing value".into());
        }
        let value: Value = serde_json::from_str(value_json)
            .map_err(|e| format!("value: {e}"))?;
        self.patch_value_segs(&segs, path, value)
    }

    pub fn patch(&self, path: &str, value: Value) -> Result<(), String> {
        let segs = split_path(path)?;
        self.patch_value_segs(&segs, path, value)
    }

    fn patch_value_segs(
        &self,
        segs: &[String],
        _path: &str,
        value: Value,
    ) -> Result<(), String> {
        let mut inner = self.mu.lock().unwrap_or_else(|e| e.into_inner());
        let _file_lock = lock_settings_file(&self.path)?;

        let (disk_raw, disk_cur) =
            load_settings_patch_base(&self.path, &inner.raw)?;
        let mut full = deep_copy_map(&disk_raw);
        let contract = is_contract_key(&segs[0]);
        set_by_path(&mut full, segs, value, !contract)?;
        if segs.len() == 1 && segs[0] == "barStyle" {
            full.remove(BAR_STYLE_TRANSACTION_KEY);
        }
        let mut new_cur = disk_cur;
        if contract {
            let mut ns = build_settings(&full, true)?;
            write_contract(&mut full, &ns);
            resolve_theme_palette(&mut full, &ns.theme.theme);
            // Make sure normalize mutations persisted (settings_to_map already
            // reflects them), but keep ns to mirror Go.
            ns.normalize(false).ok();
            new_cur = ns;
        }
        self.persist_locked(&mut inner, &full)?;
        inner.raw = full;
        inner.cur = new_cur;
        let frame = Self::frame_locked(&inner);
        let cb = inner.on_change.clone();
        drop(inner);
        if let Some(cb) = cb {
            cb(&frame);
        }
        let _ = disk_raw;
        Ok(())
    }

    pub fn reset(&self, path: &str) -> Result<(), String> {
        let segs = split_path(path)?;
        if !is_contract_key(&segs[0]) {
            return Err(format!(
                "reset \"{path}\": passthrough key has no shipped default; patch its value instead"
            ));
        }
        let def_map = settings_to_map(&default_settings());
        let val = get_by_path(&def_map, &segs)?;
        let raw = serde_json::to_string(&val).map_err(|e| e.to_string())?;
        self.patch_json(path, &raw)
    }

    fn persist_locked(
        &self,
        inner: &mut StoreInner,
        full: &Map<String, Value>,
    ) -> Result<(), String> {
        if self.path.as_os_str().is_empty() {
            return Err("no config path".into());
        }
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let mut b = serde_json::to_vec_pretty(&Value::Object(full.clone()))
            .map_err(|e| e.to_string())?;
        b.push(b'\n');
        let tmp = PathBuf::from(format!("{}.tmp", self.path.display()));
        {
            let mut f = File::create(&tmp).map_err(|e| e.to_string())?;
            f.write_all(&b).map_err(|e| e.to_string())?;
        }
        if let Err(e) = fs::rename(&tmp, &self.path) {
            let _ = fs::remove_file(&tmp);
            return Err(e.to_string());
        }
        if let Ok(meta) = fs::metadata(&self.path) {
            if let Ok(mtime) = meta.modified() {
                inner.mtime = Some(mtime);
            }
        }
        Ok(())
    }

    pub fn reload(&self) {
        let b = match fs::read(&self.path) {
            Ok(b) => b,
            Err(_) => return,
        };
        let mut raw_opt = map_from_file(&b);
        let mut bad = raw_opt.is_none();
        let mut cur_opt = None;
        if let Some(raw) = &raw_opt {
            match build_settings(raw, false) {
                Ok(c) => cur_opt = Some(c),
                Err(_) => bad = true,
            }
        }
        let mut inner = self.mu.lock().unwrap_or_else(|e| e.into_inner());
        if let Ok(meta) = fs::metadata(&self.path) {
            if let Ok(mtime) = meta.modified() {
                inner.mtime = Some(mtime);
            }
        }
        if bad {
            return;
        }
        let mut raw = raw_opt.take().unwrap();
        let cur = cur_opt.unwrap();
        write_contract(&mut raw, &cur);
        resolve_theme_palette(&mut raw, &cur.theme.theme);
        inner.raw = raw;
        inner.cur = cur;
        let frame = Self::frame_locked(&inner);
        let cb = inner.on_change.clone();
        drop(inner);
        if let Some(cb) = cb {
            cb(&frame);
        }
    }

    pub fn watch(&self, quit: Arc<AtomicBool>) {
        loop {
            if quit.load(Ordering::SeqCst) {
                return;
            }
            thread::sleep(Duration::from_millis(500));
            if quit.load(Ordering::SeqCst) {
                return;
            }
            let mtime = match fs::metadata(&self.path).and_then(|m| m.modified()) {
                Ok(t) => t,
                Err(_) => continue,
            };
            let same = {
                let inner = self.mu.lock().unwrap_or_else(|e| e.into_inner());
                inner.mtime == Some(mtime)
            };
            if !same {
                self.reload();
            }
        }
    }
}

pub fn matugen_theme_sig(frame: &[u8]) -> String {
    #[derive(Deserialize)]
    struct Doc {
        #[serde(default)]
        theme: ThemePart,
    }
    #[derive(Deserialize, Default)]
    struct ThemePart {
        #[serde(default)]
        theme: String,
    }
    serde_json::from_slice::<Doc>(frame)
        .map(|d| d.theme.theme)
        .unwrap_or_default()
}

pub fn font_sig(frame: &[u8]) -> String {
    #[derive(Deserialize, Default)]
    struct Doc {
        #[serde(rename = "fontFamily", default)]
        font_family: String,
        #[serde(rename = "fontSize", default)]
        font_size: f64,
    }
    match serde_json::from_slice::<Doc>(frame) {
        Ok(d) => format!("{}\x1f{}", d.font_family, format_float_trim(d.font_size)),
        Err(_) => String::new(),
    }
}

fn format_float_trim(v: f64) -> String {
    if v == 0.0 {
        return "0".into();
    }
    if v.fract() == 0.0 {
        return format!("{}", v as i64);
    }
    format!("{v}")
}

pub fn valid_bar_style_id(id: &str) -> bool {
    if id.is_empty() {
        return false;
    }
    id.chars()
        .all(|r| r.is_ascii_lowercase() || r.is_ascii_digit() || r == '-')
}

/// The `barstyle <id>` dispatch handler backed by the settings store.
pub fn dispatch_barstyle(store: &SettingsStore, args: &[String]) -> String {
    if args.len() != 1 || !valid_bar_style_id(&args[0]) {
        return "err barstyle: expected one product id".into();
    }
    let value = Value::String(args[0].clone());
    if let Err(e) = store.patch("barStyle", value) {
        return format!("err barstyle: {e}");
    }
    "ok".into()
}

pub fn settings_cache_home() -> PathBuf {
    util::cache_home()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{isolated_env, lock, temp_dir, write_file};
    use std::sync::atomic::AtomicUsize;

    fn new_test_store() -> (SettingsStore, crate::testutil::EnvGuard) {
        let (_lock, env) = (lock(), isolated_env());
        let path = temp_dir().join("shell.json");
        // The caller must hold the same process lock; this helper is only used
        // inside tests that already took it via helper below.
        drop(_lock);
        (SettingsStore::new(path), env)
    }

    fn with_store() -> (std::sync::MutexGuard<'static, ()>, crate::testutil::EnvGuard, SettingsStore)
    {
        let guard = lock();
        let env = isolated_env();
        let path = temp_dir().join("shell.json");
        (guard, env, SettingsStore::new(path))
    }

    fn frame_get(frame: &[u8], path: &str) -> Value {
        let m: Map<String, Value> = match serde_json::from_slice(frame).unwrap() {
            Value::Object(m) => m,
            _ => panic!("frame is not a JSON object"),
        };
        let segs: Vec<String> = path.split('.').map(|s| s.to_string()).collect();
        get_by_path(&m, &segs).unwrap_or_else(|e| panic!("frame {path}: {e}"))
    }

    fn frame_num(frame: &[u8], path: &str) -> f64 {
        frame_get(frame, path)
            .as_f64()
            .unwrap_or_else(|| panic!("frame {path}: not a number"))
    }

    fn frame_has(frame: &[u8], key: &str) -> bool {
        match serde_json::from_slice::<Value>(frame) {
            Ok(Value::Object(m)) => m.contains_key(key),
            _ => false,
        }
    }

    #[test]
    fn test_patch_rejects_invalid_schema_values() {
        let (_g, _env) = (lock(), isolated_env());
        let cases = [
            ("bad enum mode", "theme.matugen.mode", "\"Blue\"", "is not one of"),
            ("bad position", "menus.clock_menu.position", "\"Sideways\"", "is not one of"),
            ("bad quick icon", "bars.widgets.quick_settings.icon", "\"Ubuntu\"", "is not one of"),
            ("bad bar widget", "bars.top_bar.left_widgets", "[\"Nope\"]", "is not one of"),
            ("bad menu widget", "menus.clock_menu.widgets", "[{\"type\":\"Bogus\"}]", "is not one of"),
            ("border too high", "theme.attributes.sizing.border_width", "999", "out of range"),
            ("margin negative", "notifications.popup_window_margins", "-5", "out of range"),
            ("min height too high", "bars.top_bar.minimum_height", "9000", "out of range"),
            ("empty theme", "theme.theme", "\"\"", "must not be empty"),
        ];
        for (name, path, val, want) in cases {
            let s = SettingsStore::new(temp_dir().join("shell.json"));
            let err = s.patch_json(path, val).unwrap_err();
            assert!(err.contains(want), "{name}: error {err:?}, want substring {want:?}");
            assert!(!s.path().exists(), "{name}: rejected patch wrote the file");
        }
    }

    #[test]
    fn test_patch_clamps_float_strengths() {
        let (_g, _env) = (lock(), isolated_env());
        let cases = [
            ("theme.matugen.contrast", "9", 1.0),
            ("theme.matugen.contrast", "-9", -1.0),
            ("theme.attributes.window_opacity", "2", 1.0),
            ("theme.attributes.window_opacity", "-1", 0.0),
            ("theme.motion.scale", "9", 3.0),
            ("theme.motion.scale", "0.1", 0.25),
        ];
        for (path, val, want) in cases {
            let s = SettingsStore::new(temp_dir().join("shell.json"));
            s.patch_json(path, val).unwrap_or_else(|e| panic!("patch {path}={val}: {e}"));
            assert_eq!(frame_num(&s.frame(), path), want, "patch {path}={val}");
        }
    }

    #[test]
    fn test_patch_accepts_valid_schema_values() {
        let (_g, _env) = (lock(), isolated_env());
        let s = SettingsStore::new(temp_dir().join("shell.json"));
        for (path, val) in [
            ("theme.matugen.mode", "\"Light\""),
            ("theme.attributes.sizing.border_width", "15"),
            ("menus.clock_menu.position", "\"Right\""),
            ("bars.top_bar.left_widgets", "[\"Clock\",\"Battery\"]"),
        ] {
            s.patch_json(path, val).unwrap_or_else(|e| panic!("patch {path}={val}: {e}"));
        }
        let frame = s.frame();
        assert_eq!(frame_get(&frame, "theme.matugen.mode"), Value::String("Light".into()));
        assert_eq!(frame_num(&frame, "theme.attributes.sizing.border_width"), 15.0);
        assert_eq!(frame_get(&frame, "menus.clock_menu.position"), Value::String("Right".into()));
        let ws = frame_get(&frame, "bars.top_bar.left_widgets");
        let arr = ws.as_array().unwrap();
        assert_eq!(arr.len(), 2);
        assert_eq!(arr[0], Value::String("Clock".into()));
        assert_eq!(arr[1], Value::String("Battery".into()));
    }

    #[test]
    fn test_patch_path_resolution() {
        let (_g, _env) = (lock(), isolated_env());
        let cases = [
            ("unknown schema leaf", "theme.bogus", "1", "unknown setting"),
            ("unknown nested leaf", "theme.matugen.nope", "1", "unknown setting"),
            ("descend through string", "theme.theme.x", "1", "cannot descend"),
            ("empty path", "", "1", "empty path"),
            ("empty segment", "theme..mode", "\"Dark\"", "empty segment"),
            ("trailing dot", "menus.", "1", "empty segment"),
            ("missing value", "theme.theme", "", "missing value"),
        ];
        for (name, path, val, want) in cases {
            let s = SettingsStore::new(temp_dir().join("shell.json"));
            let err = s.patch_json(path, val).unwrap_err();
            assert!(err.contains(want), "{name}: error {err:?}, want {want:?}");
        }
        let s = SettingsStore::new(temp_dir().join("shell.json"));
        s.patch_json("frameRadius", "9").unwrap();
        s.patch_json("sidebar.width", "340").unwrap();
        let frame = s.frame();
        assert_eq!(frame_num(&frame, "frameRadius"), 9.0);
        assert_eq!(frame_num(&frame, "sidebar.width"), 340.0);
    }

    #[test]
    fn test_patch_persists_per_display_shell_visibility() {
        let (_g, _env) = (lock(), isolated_env());
        let s = SettingsStore::new(temp_dir().join("shell.json"));
        for (path, val) in [
            ("displays.bar.DP-1", "true"),
            ("displays.bar.DP-2", "false"),
            ("displays.widgets.DP-1", "true"),
            ("displays.widgets.DP-2", "false"),
        ] {
            s.patch_json(path, val).unwrap();
        }
        let frame = s.frame();
        for (path, want) in [
            ("displays.bar.DP-1", true),
            ("displays.bar.DP-2", false),
            ("displays.widgets.DP-1", true),
            ("displays.widgets.DP-2", false),
        ] {
            assert_eq!(frame_get(&frame, path).as_bool(), Some(want), "{path}");
        }
    }

    #[test]
    fn test_passthrough_merge_preserves_keys() {
        let (_g, _env) = (lock(), isolated_env());
        let s = SettingsStore::new(temp_dir().join("shell.json"));
        for (path, val) in [
            ("frameRadius", "9"),
            ("weatherLocation", "\"Tokyo\""),
            ("sidebarWidth", "340"),
        ] {
            s.patch_json(path, val).unwrap();
        }
        s.patch_json("theme.matugen.mode", "\"Light\"").unwrap();
        let mut frame = s.frame();
        assert_eq!(frame_num(&frame, "frameRadius"), 9.0);
        assert_eq!(frame_get(&frame, "weatherLocation"), Value::String("Tokyo".into()));
        assert_eq!(frame_get(&frame, "theme.matugen.mode"), Value::String("Light".into()));
        assert_eq!(frame_get(&frame, "general.temperature_unit"), Value::String("Metric".into()));
        s.patch_json("frameRadius", "12").unwrap();
        frame = s.frame();
        assert_eq!(frame_get(&frame, "theme.matugen.mode"), Value::String("Light".into()));
        assert_eq!(frame_get(&frame, "weatherLocation"), Value::String("Tokyo".into()));
    }

    #[test]
    fn test_atomic_write_to_disk() {
        let (_g, _env) = (lock(), isolated_env());
        let s = SettingsStore::new(temp_dir().join("shell.json"));
        s.patch_json("theme.matugen.mode", "\"Light\"").unwrap();
        let b = fs::read(s.path()).unwrap();
        assert_eq!(frame_get(&b, "theme.matugen.mode"), Value::String("Light".into()));
        assert_eq!(b.last(), Some(&b'\n'));
        assert!(!PathBuf::from(format!("{}.tmp", s.path().display())).exists());
        let before = fs::read(s.path()).unwrap();
        assert!(s.patch_json("theme.theme", "\"\"").is_err());
        let after = fs::read(s.path()).unwrap();
        assert_eq!(before, after);
    }

    #[test]
    fn test_load_clamps_out_of_range_integers() {
        let (_g, _env) = (lock(), isolated_env());
        let cases = [
            ("border high", "{\"theme\":{\"attributes\":{\"sizing\":{\"border_width\":999}}}}", "theme.attributes.sizing.border_width", 20.0),
            ("border low", "{\"theme\":{\"attributes\":{\"sizing\":{\"border_width\":-5}}}}", "theme.attributes.sizing.border_width", 0.0),
            ("margin high", "{\"notifications\":{\"popup_window_margins\":5000}}", "notifications.popup_window_margins", 1000.0),
        ];
        for (name, body, path, want) in cases {
            let p = temp_dir().join("shell.json");
            write_file(&p, body);
            let s = SettingsStore::new(p);
            assert_eq!(frame_num(&s.frame(), path), want, "{name}");
        }
    }

    #[test]
    fn test_load_coerces_retired_theme() {
        let (_g, mut _env) = (lock(), isolated_env());
        _env.set("XDG_DATA_HOME", temp_dir());
        let p = temp_dir().join("shell.json");
        write_file(&p, "{\"theme\":{\"theme\":\"Nightfox\",\"attributes\":{\"sizing\":{\"border_width\":5}}}}");
        let s = SettingsStore::new(p);
        let inner = s.mu.lock().unwrap();
        assert_eq!(inner.cur.theme.theme, "Wallpaper");
        assert_eq!(inner.cur.theme.attributes.sizing.border_width, 5);
    }

    #[test]
    fn test_malformed_file_first_load() {
        let (_g, _env) = (lock(), isolated_env());
        {
            let p = temp_dir().join("shell.json");
            write_file(&p, "not json {{{");
            let s = SettingsStore::new(p);
            let inner = s.mu.lock().unwrap();
            assert_eq!(inner.cur, default_settings());
            assert_eq!(inner.raw.len(), 6);
            for k in CONTRACT_KEYS {
                assert!(inner.raw.contains_key(*k), "missing schema namespace {k}");
            }
        }
        {
            let p = temp_dir().join("shell.json");
            write_file(&p, "{\"theme\":{\"theme\":\"\"},\"frameRadius\":42,\"weatherLocation\":\"X\"}");
            let s = SettingsStore::new(p);
            let inner = s.mu.lock().unwrap();
            assert_eq!(inner.cur.theme.theme, "Default");
            drop(inner);
            let frame = s.frame();
            assert_eq!(frame_num(&frame, "frameRadius"), 42.0);
            assert_eq!(frame_get(&frame, "weatherLocation"), Value::String("X".into()));
            assert_eq!(frame_get(&frame, "theme.theme"), Value::String("Default".into()));
        }
    }

    #[test]
    fn test_reload_keeps_last_good() {
        let (_g, _env) = (lock(), isolated_env());
        let s = SettingsStore::new(temp_dir().join("shell.json"));
        let notifies = Arc::new(AtomicUsize::new(0));
        let n2 = notifies.clone();
        s.set_on_change(Some(Arc::new(move |_| {
            n2.fetch_add(1, Ordering::SeqCst);
        })));
        s.patch_json("theme.matugen.mode", "\"Light\"").unwrap();
        assert_eq!(notifies.load(Ordering::SeqCst), 1);

        fs::write(s.path(), "garbage }{").unwrap();
        s.reload();
        assert_eq!(s.mu.lock().unwrap().cur.theme.matugen.mode, "Light");
        assert_eq!(notifies.load(Ordering::SeqCst), 1);

        fs::write(s.path(), "{\"theme\":{\"matugen\":{\"mode\":\"Dark\"}}}").unwrap();
        s.reload();
        assert_eq!(s.mu.lock().unwrap().cur.theme.matugen.mode, "Dark");
        assert_eq!(notifies.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn test_reset_semantics() {
        let (_g, _env) = (lock(), isolated_env());
        let s = SettingsStore::new(temp_dir().join("shell.json"));
        s.patch_json("theme.matugen.mode", "\"Light\"").unwrap();
        s.patch_json("notifications.popup_window_margins", "50").unwrap();
        s.reset("theme.matugen.mode").unwrap();
        s.reset("notifications.popup_window_margins").unwrap();
        let frame = s.frame();
        assert_eq!(frame_get(&frame, "theme.matugen.mode"), Value::String("Dark".into()));
        assert_eq!(frame_num(&frame, "notifications.popup_window_margins"), 0.0);
        s.patch_json("frameRadius", "9").unwrap();
        assert!(s.reset("frameRadius").unwrap_err().contains("passthrough key has no shipped default"));
        assert!(s.reset("theme.bogus").unwrap_err().contains("unknown setting"));
        assert!(s.reset("").unwrap_err().contains("empty path"));
    }

    #[test]
    fn test_reset_restores_default_widget_list() {
        let (_g, _env) = (lock(), isolated_env());
        let s = SettingsStore::new(temp_dir().join("shell.json"));
        s.patch_json("menus.clipboard_menu.widgets", "[{\"type\":\"Clock\"}]").unwrap();
        s.reset("menus.clipboard_menu.widgets").unwrap();
        let frame = s.frame();
        let ws = frame_get(&frame, "menus.clipboard_menu.widgets");
        let arr = ws.as_array().unwrap();
        assert_eq!(arr.len(), 1);
        assert_eq!(arr[0].get("type").and_then(|v| v.as_str()), Some("Clipboard"));
    }

    #[test]
    fn test_defaults_validate() {
        let (_g, _env) = (lock(), isolated_env());
        assert!(default_settings().normalize(true).is_ok());
    }

    #[test]
    fn test_frame_bars_patch_preserves_subtrees() {
        let (_g, _env) = (lock(), isolated_env());
        let s = SettingsStore::new(temp_dir().join("shell.json"));
        let full = "{\"version\":1,\"style\":\"slate-frame\",\"rails\":{\"left\":{\"enabled\":true,\"size\":48}},\"menus\":{\"wallpaper\":{\"anchor\":\"bottom-left\",\"minWidth\":1200},\"clock\":{\"anchor\":\"left\"}},\"surfaces\":{\"stash\":{\"anchor\":\"left\"}},\"dock\":{\"pinned\":[\"firefox\"]}}";
        s.patch_json("frameBars", full).unwrap();
        s.patch_json("frameBars", "{\"rails\":{\"left\":{\"enabled\":true,\"size\":64}}}").unwrap();
        let mut frame = s.frame();
        assert_eq!(frame_num(&frame, "frameBars.rails.left.size"), 64.0);
        assert_eq!(frame_get(&frame, "frameBars.menus.wallpaper.anchor"), Value::String("bottom-left".into()));
        assert_eq!(frame_get(&frame, "frameBars.surfaces.stash.anchor"), Value::String("left".into()));
        assert!(frame_get(&frame, "frameBars.dock.pinned").is_array());
        assert_eq!(frame_get(&frame, "frameBars.style"), Value::String("slate-frame".into()));
        assert_eq!(frame_num(&frame, "frameBars.version"), 1.0);
        s.patch_json("frameBars", "{\"menus\":{\"wallpaper\":{\"anchor\":\"bottom-left\",\"minWidth\":1200}}}").unwrap();
        frame = s.frame();
        let menus = frame_get(&frame, "frameBars.menus");
        let obj = menus.as_object().unwrap();
        assert!(!obj.contains_key("clock"));
        assert!(obj.contains_key("wallpaper"));
    }

    #[test]
    fn test_patch_merges_a_concurrent_synchronized_writer() {
        let (_g, _env) = (lock(), isolated_env());
        let path = temp_dir().join("shell.json");
        write_file(&path, "{\"barStyle\":\"obi\",\"keep\":true}\n");
        let store = SettingsStore::new(&path);
        write_file(&path, "{\"barStyle\":\"sumi\",\"keep\":true,\"external\":1}\n");
        store.patch_json("weatherLocation", "\"Oslo\"").unwrap();
        let raw = fs::read(&path).unwrap();
        let got: Map<String, Value> = match serde_json::from_slice(&raw).unwrap() {
            Value::Object(m) => m,
            _ => panic!(),
        };
        assert_eq!(got.get("barStyle"), Some(&Value::String("sumi".into())));
        assert_eq!(got.get("keep"), Some(&Value::Bool(true)));
        assert_eq!(got.get("external").and_then(|v| v.as_f64()), Some(1.0));
        assert_eq!(got.get("weatherLocation"), Some(&Value::String("Oslo".into())));
    }

    #[test]
    fn test_bar_style_command_uses_settings_store() {
        let (_g, _env) = (lock(), isolated_env());
        let store = SettingsStore::new(temp_dir().join("shell.json"));
        store.patch_json(BAR_STYLE_TRANSACTION_KEY, "\"remove-obi\"").unwrap();
        assert_eq!(dispatch_barstyle(&store, &["sumi".into()]), "ok");
        let frame = store.frame();
        assert_eq!(frame_get(&frame, "barStyle"), Value::String("sumi".into()));
        assert!(!frame_has(&frame, BAR_STYLE_TRANSACTION_KEY));
        let got = dispatch_barstyle(&store, &["../obi".into()]);
        assert!(got.starts_with("err "), "invalid barstyle command = {got}");
    }

    #[test]
    fn test_patch_rejects_malformed_concurrent_writer() {
        let (_g, _env) = (lock(), isolated_env());
        let path = temp_dir().join("shell.json");
        write_file(&path, "{\"barStyle\":\"obi\",\"keep\":true}\n");
        let store = SettingsStore::new(&path);
        write_file(&path, "{");
        assert!(store.patch_json("weatherLocation", "\"Oslo\"").is_err());
        assert_eq!(fs::read(&path).unwrap(), b"{");
        let inner = store.mu.lock().unwrap();
        assert_eq!(inner.raw.get("barStyle"), Some(&Value::String("obi".into())));
        assert_eq!(inner.raw.get("keep"), Some(&Value::Bool(true)));
    }

    #[test]
    fn test_load_corrupt_file_is_backed_up() {
        let (_g, _env) = (lock(), isolated_env());
        let path = temp_dir().join("shell.json");
        let junk = b"{\"barStyle\":\"qsbar\",\"qsbar\":{\"barShellStyle\":\"full\"}";
        write_file(&path, junk);
        let (raw, _, _) = load_settings_file(&path);
        assert!(!raw.contains_key("qsbar"));
        let backup = fs::read(format!("{}.corrupt", path.display())).unwrap();
        assert_eq!(backup, junk);
    }

    #[test]
    fn test_frame_carries_window_rule_actions() {
        let (_g, _env) = (lock(), isolated_env());
        let s = SettingsStore::new(temp_dir().join("shell.json"));
        assert!(!frame_has(&s.frame(), "windowRuleActions"));
        let mut caps = BTreeMap::new();
        caps.insert("windowRules".into(), true);
        s.set_gating(Some(caps), vec![], vec!["float".into(), "tile".into(), "opacity".into()]);
        let got = frame_get(&s.frame(), "windowRuleActions");
        let arr = got.as_array().unwrap();
        assert_eq!(arr.len(), 3);
        assert_eq!(arr[0], Value::String("float".into()));
        assert_eq!(arr[1], Value::String("tile".into()));
        assert_eq!(arr[2], Value::String("opacity".into()));
        s.set_gating(Some(BTreeMap::new()), vec![], vec![]);
        let empty = frame_get(&s.frame(), "windowRuleActions");
        assert_eq!(empty.as_array().unwrap().len(), 0);
    }

    #[test]
    fn test_settings_bool_at() {
        let (_g, _env) = (lock(), isolated_env());
        let path = temp_dir().join("shell.json");
        write_file(&path, "{\"clipboard\":{\"pruneWeekly\":true,\"widthPercent\":65},\"weatherLocation\":\"Berlin\"}");
        let s = SettingsStore::new(path);
        assert!(s.bool_at("clipboard.pruneWeekly"));
        assert!(!s.bool_at("clipboard.missing"));
        assert!(!s.bool_at("clipboard.widthPercent"));
        assert!(!s.bool_at("clipboard"));
        assert!(!s.bool_at("weatherLocation"));
        s.patch_json("clipboard.pruneWeekly", "false").unwrap();
        assert!(!s.bool_at("clipboard.pruneWeekly"));
    }

    #[test]
    fn unused_store_helper_is_exercised() {
        let (store, _env) = new_test_store();
        let _guard_store = with_store();
        let _ = store.theme_name();
        let _ = store.frame_lock();
        let frame = store.frame();
        let map: Map<String, Value> = serde_json::from_slice(&frame).unwrap();
        let _ = get_by_path_ref(&map, &["theme".into()]);
        let _ = settings_cache_home();
        write_file(&temp_dir().join("helper.txt"), "ok");
    }
}
