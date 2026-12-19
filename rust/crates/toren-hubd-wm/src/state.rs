use serde::{Deserialize, Serialize};

pub const FRAME_FOCUS: &str = "focus";
pub const FRAME_KEYBOARD: &str = "keyboard";
pub const FRAME_OUTPUTS: &str = "outputs";
pub const FRAME_WORKSPACES: &str = "workspaces";
pub const FRAME_WINDOWS: &str = "windows";
pub const FRAME_OVERVIEW: &str = "overview";
pub const FRAME_READY: &str = "ready";

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Output {
    pub name: String,
    pub width: i32,
    pub height: i32,
    pub scale: f64,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub focused: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub active_workspace: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub make: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub model: String,
    #[serde(default, skip_serializing_if = "is_zero_i32")]
    pub physical_width: i32,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub disabled: bool,
    #[serde(default, skip_serializing_if = "is_zero_i32")]
    pub x: i32,
    #[serde(default, skip_serializing_if = "is_zero_i32")]
    pub y: i32,
    #[serde(default, skip_serializing_if = "is_zero_i32")]
    pub transform: i32,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub vrr: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub mode: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub modes: Vec<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub mirror: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub color_mode: String,
    #[serde(default, skip_serializing_if = "is_zero_f64")]
    pub sdr_brightness: f64,
}

fn is_zero_i32(v: &i32) -> bool {
    *v == 0
}
fn is_zero_f64(v: &f64) -> bool {
    *v == 0.0
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Workspace {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub output: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub active: bool,
    pub windows: i32,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub fullscreen: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub special: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub layout: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Window {
    pub id: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub app_id: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub title: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub workspace: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub output: String,
    pub focus_order: i32,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub floating: bool,
    #[serde(default, skip_serializing_if = "is_zero_i32")]
    pub x: i32,
    #[serde(default, skip_serializing_if = "is_zero_i32")]
    pub y: i32,
    #[serde(default, skip_serializing_if = "is_zero_i32")]
    pub width: i32,
    #[serde(default, skip_serializing_if = "is_zero_i32")]
    pub height: i32,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Frame {
    pub kind: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub focused_output: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub outputs: Vec<Output>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub workspaces: Vec<Workspace>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub windows: Vec<Window>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub keyboard_layout: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub keyboard_layouts: Vec<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub overview_open: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub focused_output: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub outputs: Vec<Output>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub workspaces: Vec<Workspace>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub windows: Vec<Window>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub keyboard_layout: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub keyboard_layouts: Vec<String>,
}
