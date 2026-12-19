//! Store entries the Hyprland config importer produces.

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Keybind {
    pub keys: String,
    pub action: String,
    pub value: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub release: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct WindowRule {
    pub class: String,
    pub title: String,
    pub action: String,
    pub value: String,
}
