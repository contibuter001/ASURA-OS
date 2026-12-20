use crate::helpers::{config_home, Context};
use crate::model::{Category, Item, SourceState};
use serde_json::Value;
use std::fs;

/// The bar styles are built into the shell, so this category only reports them
/// and which one shell.json selects: Bar Studio's style shelf reads it.
/// Nothing installs or removes a bar style.
pub struct BarProvider;

impl BarProvider {
    pub fn new() -> Self {
        BarProvider
    }
}

impl Default for BarProvider {
    fn default() -> Self {
        BarProvider::new()
    }
}

/// The roster is the shell's own: Bar Studio's style shelf offers exactly top
/// and side, and those are the two barstyles the shell ships. There is no
/// third entry to list.
pub fn builtin_bar_styles() -> Vec<Item> {
    vec![
        Item {
            id: "top".to_string(),
            name: "Top".to_string(),
            summary: "The default top bar".to_string(),
            description: "The shell's default top bar.".to_string(),
            tags: vec![
                "top".to_string(),
                "horizontal".to_string(),
                "built-in".to_string(),
            ],
            ..Item::default()
        },
        Item {
            id: "side".to_string(),
            name: "Side".to_string(),
            summary: "Ink spine".to_string(),
            description: "The built-in left rail: paper, ink, and a vertical working edge."
                .to_string(),
            tags: vec![
                "rail".to_string(),
                "vertical".to_string(),
                "built-in".to_string(),
            ],
            ..Item::default()
        },
    ]
}

impl crate::catalog::Provider for BarProvider {
    fn category(&self) -> Category {
        Category {
            id: "barstyles".to_string(),
            name: "Bar styles".to_string(),
            group: "wear".to_string(),
            description: "Complete bar compositions for the Toren shell.".to_string(),
            ..Category::default()
        }
    }

    fn load(&self, _ctx: &Context, _refresh: bool) -> (Vec<Item>, SourceState, Option<String>) {
        let mut active = read_bar_style_selection(&config_home().join("toren").join("shell.json"));
        if active.is_empty() {
            active = "top".to_string();
        }
        let mut items = builtin_bar_styles();
        for style in &mut items {
            style.category = "barstyles".to_string();
            style.installed = true;
            style.active = style.id == active;
            style.metadata.insert("core".to_string(), Value::Bool(true));
        }
        (items, SourceState::default(), None)
    }

    fn install(&self, _ctx: &Context, id: &str) -> Result<(), String> {
        Err(format!(
            "the {} bar style is built in and already installed",
            id
        ))
    }

    fn remove(&self, _ctx: &Context, id: &str) -> Result<(), String> {
        Err(format!(
            "the {} bar style is built in and cannot be removed",
            id
        ))
    }
}

pub fn read_bar_style_selection(path: &std::path::Path) -> String {
    let Ok(raw) = fs::read_to_string(path) else {
        return String::new();
    };
    let Ok(value) = serde_json::from_str::<Value>(&raw) else {
        return String::new();
    };
    match value.get("barStyle") {
        Some(Value::String(style)) => style.clone(),
        _ => String::new(),
    }
}
