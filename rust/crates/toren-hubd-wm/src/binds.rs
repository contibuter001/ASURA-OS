use serde::Deserialize;
use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;

use crate::paths::{config_home, file_exists};

pub const BIND_WM: &str = "wm";
pub const BIND_SHELL: &str = "shell";
pub const BIND_APP: &str = "app";
pub const BIND_CUSTOM: &str = "custom";

#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct BindRow {
    pub id: String,
    pub category: String,
    pub label: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub hint: String,
    pub keys: Vec<String>,
    pub default: String,
    pub chord: String,
    pub kind: String,
    pub rebindable: bool,
    pub locked: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub unhonored: String,
}

#[derive(Clone, Debug, Default)]
pub struct CatalogBind {
    pub id: String,
    pub category: String,
    pub label: String,
    pub hint: String,
    pub chord: String,
    pub kind: String,
    pub locked: bool,
    pub action: String,
    pub argument: String,
    pub release_action: String,
    pub family: bool,
    pub numpad: bool,
}

#[derive(Deserialize)]
struct CatalogueFile {
    #[serde(default)]
    categories: Vec<Cat>,
    #[serde(default)]
    binds: Vec<CatBind>,
}

#[derive(Deserialize)]
struct Cat {
    #[serde(default)]
    id: String,
    #[serde(default)]
    label: String,
}

#[derive(Deserialize)]
struct CatBind {
    #[serde(default)]
    id: String,
    #[serde(default)]
    category: String,
    #[serde(default)]
    label: String,
    #[serde(default)]
    hint: String,
    #[serde(default)]
    chord: String,
    #[serde(default)]
    kind: String,
    #[serde(default)]
    action: String,
    #[serde(default)]
    argument: String,
    #[serde(default, rename = "releaseAction")]
    release_action: String,
    #[serde(default)]
    locked: bool,
}

/// Parses binds.json. Unknown fields are tolerated on purpose.
pub fn decode_catalogue(raw: &[u8]) -> Result<Vec<CatalogBind>, String> {
    let f: CatalogueFile =
        serde_json::from_slice(raw).map_err(|e| format!("bind catalogue: {e}"))?;
    let mut labels = HashMap::new();
    for c in f.categories {
        labels.insert(c.id, c.label);
    }
    let mut out = Vec::with_capacity(f.binds.len());
    for b in f.binds {
        let mut cat = labels.get(&b.category).cloned().unwrap_or_default();
        if cat.is_empty() {
            cat = b.category.clone();
        }
        out.push(CatalogBind {
            id: b.id,
            category: cat,
            label: b.label,
            hint: b.hint,
            chord: b.chord.clone(),
            kind: b.kind,
            locked: b.locked || chord_has_token(&b.chord, |t| t.starts_with("XF86")),
            action: b.action,
            argument: b.argument,
            release_action: b.release_action,
            family: b.chord.contains("{n}"),
            numpad: b.chord.contains("KP_{n}"),
        });
    }
    Ok(out)
}

/// Where the packaged catalogue is read from.
pub fn catalogue_path() -> PathBuf {
    if let Ok(p) = std::env::var("ASURA_BINDS_JSON") {
        if !p.is_empty() {
            return PathBuf::from(p);
        }
    }
    for p in [
        config_home().join("toren").join("session").join("binds.json"),
        PathBuf::from("/usr/share/toren/session/binds.json"),
    ] {
        if file_exists(&p) {
            return p;
        }
    }
    PathBuf::from("/usr/share/toren/session/binds.json")
}

pub fn load_catalogue() -> Result<Vec<CatalogBind>, String> {
    let raw = fs::read(catalogue_path()).map_err(|e| e.to_string())?;
    decode_catalogue(&raw)
}

fn chord_has_token(chord: &str, want: impl Fn(&str) -> bool) -> bool {
    chord.split('+').any(|tok| want(tok.trim()))
}

/// Substitutes a family placeholder for the nth member's key.
pub fn expand_chord(chord: &str, n: i32) -> String {
    chord.replacen("{n}", &(n % 10).to_string(), 1)
}

impl CatalogBind {
    pub fn expand(&self) -> Vec<String> {
        if !self.family {
            return vec![self.chord.clone()];
        }
        (1..=10).map(|n| expand_chord(&self.chord, n)).collect()
    }
}

pub fn modifier_order(tok: &str) -> Option<i32> {
    match tok {
        "SUPER" => Some(0),
        "CTRL" => Some(1),
        "ALT" => Some(2),
        "SHIFT" => Some(3),
        _ => None,
    }
}

/// Resolves a family's stored rebind.
pub fn family_rebind(def: &str, rebinds: &HashMap<String, String>) -> (String, bool) {
    let to = rebinds.get(def).map(|s| s.trim().to_string()).unwrap_or_default();
    if to.is_empty() || to == def {
        return (def.to_string(), false);
    }
    let parts: Vec<&str> = to.split(" + ").collect();
    let def_parts: Vec<&str> = def.split(" + ").collect();
    if parts.is_empty() || def_parts.is_empty() {
        return (def.to_string(), false);
    }
    if parts[parts.len() - 1] != def_parts[def_parts.len() - 1] {
        return (def.to_string(), false);
    }
    for tok in &parts[..parts.len() - 1] {
        if modifier_order(&tok.to_uppercase()).is_none() {
            return (def.to_string(), false);
        }
    }
    (to, true)
}

pub fn numpad_numlock_off(key: &str) -> Option<&'static str> {
    match key {
        "KP_1" => Some("KP_End"),
        "KP_2" => Some("KP_Down"),
        "KP_3" => Some("KP_Next"),
        "KP_4" => Some("KP_Left"),
        "KP_5" => Some("KP_Begin"),
        "KP_6" => Some("KP_Right"),
        "KP_7" => Some("KP_Home"),
        "KP_8" => Some("KP_Up"),
        "KP_9" => Some("KP_Prior"),
        "KP_0" => Some("KP_Insert"),
        _ => None,
    }
}

pub fn numpad_off_names() -> HashMap<String, bool> {
    let mut off = HashMap::new();
    for k in [
        "KP_1", "KP_2", "KP_3", "KP_4", "KP_5", "KP_6", "KP_7", "KP_8", "KP_9", "KP_0",
    ] {
        if let Some(v) = numpad_numlock_off(k) {
            off.insert(v.to_string(), true);
        }
    }
    off
}

/// Returns the chord again with its number-pad digit swapped for the NumLock-off keysym.
pub fn numpad_aliases(chord: &str) -> Vec<String> {
    let parts: Vec<&str> = chord.split(" + ").collect();
    for (i, p) in parts.iter().enumerate() {
        if let Some(off) = numpad_numlock_off(p) {
            let mut aliased: Vec<String> = parts.iter().map(|s| s.to_string()).collect();
            aliased[i] = off.to_string();
            return vec![aliased.join(" + ")];
        }
    }
    Vec::new()
}

fn display_name(tok: &str) -> Option<&'static str> {
    match tok {
        "SUPER" => Some("Super"),
        "SHIFT" => Some("Shift"),
        "CTRL" => Some("Ctrl"),
        "ALT" => Some("Alt"),
        "Return" => Some("Enter"),
        "Escape" => Some("Esc"),
        "space" => Some("Space"),
        "Prior" => Some("Page Up"),
        "Next" => Some("Page Down"),
        "grave" => Some("`"),
        "comma" => Some(","),
        "bracketleft" => Some("["),
        "bracketright" => Some("]"),
        "mouse:272" => Some("LMB"),
        "mouse:273" => Some("RMB"),
        "mouse_up" => Some("Scroll Up"),
        "mouse_down" => Some("Scroll Down"),
        "XF86AudioRaiseVolume" => Some("Vol +"),
        "XF86AudioLowerVolume" => Some("Vol -"),
        "XF86AudioMute" => Some("Mute"),
        "XF86AudioPlay" => Some("Play"),
        "XF86AudioNext" => Some("Next"),
        "XF86AudioPrev" => Some("Prev"),
        "XF86MonBrightnessUp" => Some("Brightness +"),
        "XF86MonBrightnessDown" => Some("Brightness -"),
        "XF86TouchpadToggle" => Some("Touchpad"),
        "XF86TouchpadOn" => Some("Touchpad On"),
        "XF86TouchpadOff" => Some("Touchpad Off"),
        _ => None,
    }
}

/// Splits a chord into the tokens the sheet renders.
pub fn display_keys(chord: &str) -> Vec<String> {
    chord.split(" + ").map(display_token).collect()
}

fn display_token(tok: &str) -> String {
    if let Some(name) = display_name(tok) {
        return name.to_string();
    }
    match tok {
        "{n}" => return "1 … 0".into(),
        "KP_{n}" => return "Num 1 … 0".into(),
        _ => {}
    }
    if let Some(d) = tok.strip_prefix("KP_") {
        if d.len() == 1 && d.as_bytes()[0].is_ascii_digit() {
            return format!("Num {d}");
        }
    }
    tok.to_string()
}

/// A chord's clash-detection form.
pub fn norm_chord(chord: &str) -> String {
    let mut mods = Vec::new();
    let mut keys = Vec::new();
    for raw in chord.split('+') {
        let tok = raw.trim();
        if tok.is_empty() {
            continue;
        }
        let up = tok.to_uppercase();
        if modifier_order(&up).is_some() {
            mods.push(up);
            continue;
        }
        keys.push(tok.to_string());
    }
    mods.sort_by_key(|m| modifier_order(m).unwrap_or(99));
    mods.extend(keys);
    mods.join(" + ")
}

/// Returns the hyprlang pair for a catalogue chord.
pub fn split_chord(chord: &str) -> (String, String) {
    let mut ms = Vec::new();
    let mut key = String::new();
    for raw in chord.split('+') {
        let tok = raw.trim();
        if tok.is_empty() {
            continue;
        }
        let up = tok.to_uppercase();
        if modifier_order(&up).is_some() {
            ms.push(up);
            continue;
        }
        key = tok.to_string();
    }
    ms.sort_by_key(|m| modifier_order(m).unwrap_or(99));
    (ms.join(" "), key)
}

/// Comparison form of a chord: normalised, and lower case.
pub fn chord_key(chord: &str) -> String {
    norm_chord(chord).to_lowercase()
}
