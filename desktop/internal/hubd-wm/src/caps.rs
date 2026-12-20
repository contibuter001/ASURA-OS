// Package wm is the Hub backend's view of the compositor: what it can do (caps),
// the neutral settings store it is configured from, and the hyprlang that store
// is rendered into.

use serde::{Deserialize, Serialize};

pub type Capability = &'static str;

pub const CAP_WORKSPACES: Capability = "workspaces";
pub const CAP_SPECIAL_WORKSPACE: Capability = "specialWorkspace";
pub const CAP_WORKSPACE_MOVE_TO_OUTPUT: Capability = "workspaceMoveToOutput";
pub const CAP_WINDOW_WORKSPACE_MAP: Capability = "windowWorkspaceMap";
pub const CAP_WINDOW_GEOMETRY: Capability = "windowGeometry";
pub const CAP_FOCUS_HISTORY: Capability = "focusHistory";
pub const CAP_WINDOW_RULES: Capability = "windowRules";
pub const CAP_LAYER_RULES: Capability = "layerRules";
pub const CAP_SUBMAP: Capability = "submap";
pub const CAP_GLOBAL_SHORTCUTS: Capability = "globalShortcuts";
pub const CAP_FOCUS_GRAB: Capability = "focusGrab";
pub const CAP_SCREEN_SHADER: Capability = "screenShader";
pub const CAP_PLUGINS: Capability = "plugins";
pub const CAP_LIVE_CONFIG_EVAL: Capability = "liveConfigEval";
pub const CAP_CONFIG_RELOAD: Capability = "configReload";
pub const CAP_ANIMATIONS: Capability = "animations";
pub const CAP_CURSOR_SET: Capability = "cursorSet";
pub const CAP_NATIVE_OVERVIEW: Capability = "nativeOverview";
pub const CAP_OVERVIEW_BACKDROP: Capability = "overviewBackdrop";
pub const CAP_OUTPUT_POWER: Capability = "outputPower";
pub const CAP_KEYBOARD_LAYOUT_SWITCH: Capability = "keyboardLayoutSwitch";
pub const CAP_MONITOR_CONFIG: Capability = "monitorConfig";
pub const CAP_OUTPUT_MIRROR: Capability = "outputMirror";
pub const CAP_OUTPUT_HDR: Capability = "outputHdr";
pub const CAP_WINDOW_FLOAT: Capability = "windowFloat";
pub const CAP_TILED_LAYOUT: Capability = "tiledLayout";
pub const CAP_SESSION_EXIT: Capability = "sessionExit";
pub const CAP_NIGHT_LIGHT: Capability = "nightLight";
pub const CAP_TOUCHPAD_TOGGLE: Capability = "touchpadToggle";
pub const CAP_PALETTE_BORDER: Capability = "paletteBorder";

/// Every capability, so a caps payload can carry an explicit boolean for each one.
pub fn all() -> Vec<Capability> {
    vec![
        CAP_WORKSPACES,
        CAP_SPECIAL_WORKSPACE,
        CAP_WORKSPACE_MOVE_TO_OUTPUT,
        CAP_WINDOW_WORKSPACE_MAP,
        CAP_WINDOW_GEOMETRY,
        CAP_FOCUS_HISTORY,
        CAP_WINDOW_RULES,
        CAP_LAYER_RULES,
        CAP_SUBMAP,
        CAP_GLOBAL_SHORTCUTS,
        CAP_FOCUS_GRAB,
        CAP_SCREEN_SHADER,
        CAP_PLUGINS,
        CAP_LIVE_CONFIG_EVAL,
        CAP_CONFIG_RELOAD,
        CAP_ANIMATIONS,
        CAP_CURSOR_SET,
        CAP_NATIVE_OVERVIEW,
        CAP_OVERVIEW_BACKDROP,
        CAP_OUTPUT_POWER,
        CAP_KEYBOARD_LAYOUT_SWITCH,
        CAP_MONITOR_CONFIG,
        CAP_OUTPUT_MIRROR,
        CAP_OUTPUT_HDR,
        CAP_WINDOW_FLOAT,
        CAP_TILED_LAYOUT,
        CAP_SESSION_EXIT,
        CAP_NIGHT_LIGHT,
        CAP_TOUCHPAD_TOGGLE,
        CAP_PALETTE_BORDER,
    ]
}

pub const WORKSPACE_MODEL_FIXED: &str = "fixed";
pub const WORKSPACE_MODEL_DYNAMIC: &str = "dynamic";

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Caps {
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub version: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub instance: String,
    pub supports: Vec<String>,
    pub workspace_model: String,
    pub setting_domains: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub config_files: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub generated_files: Vec<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub portal_backend: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub night_light_process: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub window_rule_actions: Vec<String>,
}

impl Caps {
    /// Reports whether the provider can honour `want`. A zero Caps supports nothing.
    pub fn has(&self, want: &str) -> bool {
        self.supports.iter().any(|got| got == want)
    }

    /// Matches on the dotted prefix, so "wm.hyprland" owns "wm.hyprland.plugins.enabled".
    pub fn owns_domain(&self, key: &str) -> bool {
        for d in &self.setting_domains {
            if key == d {
                return true;
            }
            if key.len() > d.len() && key.starts_with(d) && key.as_bytes()[d.len()] == b'.' {
                return true;
            }
        }
        false
    }
}
