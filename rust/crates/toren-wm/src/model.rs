use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Capability(pub &'static str);
// Owned serde-compatible constants are represented by &'static str in the public API.
pub const CAP_WORKSPACES: Capability = Capability("workspaces");
pub const CAP_SPECIAL_WORKSPACE: Capability = Capability("specialWorkspace");
pub const CAP_WORKSPACE_MOVE_TO_OUTPUT: Capability = Capability("workspaceMoveToOutput");
pub const CAP_WINDOW_WORKSPACE_MAP: Capability = Capability("windowWorkspaceMap");
pub const CAP_WINDOW_GEOMETRY: Capability = Capability("windowGeometry");
pub const CAP_FOCUS_HISTORY: Capability = Capability("focusHistory");
pub const CAP_WINDOW_RULES: Capability = Capability("windowRules");
pub const CAP_LAYER_RULES: Capability = Capability("layerRules");
pub const CAP_SUBMAP: Capability = Capability("submap");
pub const CAP_GLOBAL_SHORTCUTS: Capability = Capability("globalShortcuts");
pub const CAP_FOCUS_GRAB: Capability = Capability("focusGrab");
pub const CAP_SCREEN_SHADER: Capability = Capability("screenShader");
pub const CAP_PLUGINS: Capability = Capability("plugins");
pub const CAP_LIVE_CONFIG_EVAL: Capability = Capability("liveConfigEval");
pub const CAP_CONFIG_RELOAD: Capability = Capability("configReload");
pub const CAP_ANIMATIONS: Capability = Capability("animations");
pub const CAP_CURSOR_SET: Capability = Capability("cursorSet");
pub const CAP_NATIVE_OVERVIEW: Capability = Capability("nativeOverview");
pub const CAP_OVERVIEW_BACKDROP: Capability = Capability("overviewBackdrop");
pub const CAP_OUTPUT_POWER: Capability = Capability("outputPower");
pub const CAP_KEYBOARD_LAYOUT_SWITCH: Capability = Capability("keyboardLayoutSwitch");
pub const CAP_MONITOR_CONFIG: Capability = Capability("monitorConfig");
pub const CAP_OUTPUT_MIRROR: Capability = Capability("outputMirror");
pub const CAP_OUTPUT_HDR: Capability = Capability("outputHdr");
pub const CAP_WINDOW_FLOAT: Capability = Capability("windowFloat");
pub const CAP_TILED_LAYOUT: Capability = Capability("tiledLayout");
pub const CAP_SESSION_EXIT: Capability = Capability("sessionExit");
pub const CAP_NIGHT_LIGHT: Capability = Capability("nightLight");
pub const CAP_TOUCHPAD_TOGGLE: Capability = Capability("touchpadToggle");
pub const CAP_PALETTE_BORDER: Capability = Capability("paletteBorder");

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Caps {
    pub name: String,
    #[serde(skip_serializing_if = "String::is_empty")] pub version: String,
    #[serde(skip_serializing_if = "String::is_empty")] pub instance: String,
    pub supports: Vec<String>,
    #[serde(rename = "workspaceModel")] pub workspace_model: WorkspaceModel,
    #[serde(rename = "settingDomains")] pub setting_domains: Vec<String>,
    #[serde(rename = "configFiles", skip_serializing_if = "Vec::is_empty")] pub config_files: Vec<String>,
    #[serde(rename = "generatedFiles", skip_serializing_if = "Vec::is_empty")] pub generated_files: Vec<String>,
    #[serde(rename = "portalBackend", skip_serializing_if = "String::is_empty")] pub portal_backend: String,
    #[serde(rename = "nightLightProcess", skip_serializing_if = "String::is_empty")] pub night_light_process: String,
    #[serde(rename = "windowRuleActions", skip_serializing_if = "Vec::is_empty")] pub window_rule_actions: Vec<String>,
}
impl Caps {
    pub fn has(&self, want: Capability) -> bool { self.supports.iter().any(|s| s == want.0) }
    pub fn owns_domain(&self, key: &str) -> bool { self.setting_domains.iter().any(|d| key == d || key.strip_prefix(d).is_some_and(|suffix| suffix.starts_with('.'))) }
}
pub fn all_capabilities() -> Vec<Capability> { vec![CAP_WORKSPACES,CAP_SPECIAL_WORKSPACE,CAP_WORKSPACE_MOVE_TO_OUTPUT,CAP_WINDOW_WORKSPACE_MAP,CAP_WINDOW_GEOMETRY,CAP_FOCUS_HISTORY,CAP_WINDOW_RULES,CAP_LAYER_RULES,CAP_SUBMAP,CAP_GLOBAL_SHORTCUTS,CAP_FOCUS_GRAB,CAP_SCREEN_SHADER,CAP_PLUGINS,CAP_LIVE_CONFIG_EVAL,CAP_CONFIG_RELOAD,CAP_ANIMATIONS,CAP_CURSOR_SET,CAP_NATIVE_OVERVIEW,CAP_OVERVIEW_BACKDROP,CAP_OUTPUT_POWER,CAP_KEYBOARD_LAYOUT_SWITCH,CAP_MONITOR_CONFIG,CAP_OUTPUT_MIRROR,CAP_OUTPUT_HDR,CAP_WINDOW_FLOAT,CAP_TILED_LAYOUT,CAP_SESSION_EXIT,CAP_NIGHT_LIGHT,CAP_TOUCHPAD_TOGGLE,CAP_PALETTE_BORDER] }

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WorkspaceModel { Fixed, Dynamic }
impl Default for WorkspaceModel { fn default() -> Self { Self::Fixed } }

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Serialize, Deserialize)]
# [serde(rename_all = "lowercase")]
pub enum FrameKind { #[serde(rename="focus")] Focus, #[serde(rename="keyboard")] Keyboard, #[serde(rename="outputs")] Outputs, #[serde(rename="workspaces")] Workspaces, #[serde(rename="windows")] Windows, #[serde(rename="overview")] Overview, #[serde(rename="ready")] Ready }
impl FrameKind { pub fn as_str(self) -> &'static str { match self { Self::Focus=>"focus",Self::Keyboard=>"keyboard",Self::Outputs=>"outputs",Self::Workspaces=>"workspaces",Self::Windows=>"windows",Self::Overview=>"overview",Self::Ready=>"ready" } } }

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Output {
    pub name:String,pub width:i64,pub height:i64,pub scale:f64,
    #[serde(skip_serializing_if="is_false")] pub focused:bool,
    #[serde(skip_serializing_if="String::is_empty")] pub active_workspace:String,
    #[serde(skip_serializing_if="String::is_empty")] pub make:String,
    #[serde(skip_serializing_if="String::is_empty")] pub model:String,
    #[serde(skip_serializing_if="is_zero_i64")] pub physical_width:i64,
    #[serde(skip_serializing_if="is_false")] pub disabled:bool,
    #[serde(skip_serializing_if="is_zero_i64")] pub x:i64,#[serde(skip_serializing_if="is_zero_i64")] pub y:i64,
    #[serde(skip_serializing_if="is_zero_i64")] pub transform:i64,#[serde(skip_serializing_if="is_false")] pub vrr:bool,
    #[serde(skip_serializing_if="String::is_empty")] pub mode:String,
    #[serde(skip_serializing_if="Vec::is_empty")] pub modes:Vec<String>,
    #[serde(skip_serializing_if="String::is_empty")] pub mirror:String,
    #[serde(skip_serializing_if="String::is_empty")] pub color_mode:String,
    #[serde(skip_serializing_if="is_zero_f64")] pub sdr_brightness:f64,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all="camelCase")]
pub struct Workspace { pub id:String,pub name:String,#[serde(skip_serializing_if="String::is_empty")]pub output:String,#[serde(skip_serializing_if="is_false")]pub active:bool,pub windows:i64,#[serde(skip_serializing_if="is_false")]pub fullscreen:bool,#[serde(skip_serializing_if="is_false")]pub special:bool,#[serde(skip_serializing_if="String::is_empty")]pub layout:String }
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all="camelCase")]
pub struct Window { pub id:String,#[serde(skip_serializing_if="String::is_empty")]pub app_id:String,#[serde(skip_serializing_if="String::is_empty")]pub title:String,#[serde(skip_serializing_if="String::is_empty")]pub workspace:String,#[serde(skip_serializing_if="String::is_empty")]pub output:String,pub focus_order:i64,#[serde(skip_serializing_if="is_false")]pub floating:bool,#[serde(skip_serializing_if="is_zero_i64")]pub x:i64,#[serde(skip_serializing_if="is_zero_i64")]pub y:i64,#[serde(skip_serializing_if="is_zero_i64")]pub width:i64,#[serde(skip_serializing_if="is_zero_i64")]pub height:i64 }
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all="camelCase")]
pub struct Frame { pub kind:FrameKind,#[serde(skip_serializing_if="String::is_empty")]pub focused_output:String,#[serde(skip_serializing_if="Vec::is_empty")]pub outputs:Vec<Output>,#[serde(skip_serializing_if="Vec::is_empty")]pub workspaces:Vec<Workspace>,#[serde(skip_serializing_if="Vec::is_empty")]pub windows:Vec<Window>,#[serde(skip_serializing_if="String::is_empty")]pub keyboard_layout:String,#[serde(skip_serializing_if="Vec::is_empty")]pub keyboard_layouts:Vec<String>,#[serde(skip_serializing_if="is_false")]pub overview_open:bool }
impl Default for FrameKind { fn default()->Self { Self::Ready } }
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all="camelCase")]
pub struct Snapshot { #[serde(skip_serializing_if="String::is_empty")]pub focused_output:String,#[serde(skip_serializing_if="Vec::is_empty")]pub outputs:Vec<Output>,#[serde(skip_serializing_if="Vec::is_empty")]pub workspaces:Vec<Workspace>,#[serde(skip_serializing_if="Vec::is_empty")]pub windows:Vec<Window>,#[serde(skip_serializing_if="String::is_empty")]pub keyboard_layout:String,#[serde(skip_serializing_if="Vec::is_empty")]pub keyboard_layouts:Vec<String> }
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all="camelCase")]
pub struct ApplyReport { pub provider:String,#[serde(skip_serializing_if="Vec::is_empty")]pub written:Vec<String>,#[serde(skip_serializing_if="Vec::is_empty")]pub unhonored:Vec<Unhonored>,#[serde(skip_serializing_if="is_false")]pub reload_needed:bool }
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Unhonored { pub key:String,pub reason:String }
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all="camelCase")]
pub struct OutputLayout { pub name:String,pub enabled:bool,#[serde(skip_serializing_if="String::is_empty")]pub mode:String,#[serde(skip_serializing_if="is_zero_f64")]pub scale:f64,#[serde(skip_serializing_if="is_zero_i64")]pub x:i64,#[serde(skip_serializing_if="is_zero_i64")]pub y:i64,#[serde(skip_serializing_if="is_zero_i64")]pub transform:i64,#[serde(skip_serializing_if="is_false")]pub vrr:bool,#[serde(skip_serializing_if="String::is_empty")]pub mirror:String,#[serde(skip_serializing_if="String::is_empty")]pub color_mode:String,#[serde(skip_serializing_if="is_zero_f64")]pub sdr_brightness:f64 }
fn is_false(v:&bool)->bool{!*v} fn is_zero_i64(v:&i64)->bool{*v==0} fn is_zero_f64(v:&f64)->bool{*v==0.0}
