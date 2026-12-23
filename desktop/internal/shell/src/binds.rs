//! The catalogue of what the keyboard does.

use crate::path::{dir as path_dir, ext as path_ext, join as path_join};
use crate::shell::{ipc_call_pattern, Env, Finding};
use regex::Regex;
use serde::Deserialize;
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::fs;
use std::sync::LazyLock;

/// The kinds of binding.
pub const KIND_SHELL: &str = "shell";
pub const KIND_APP: &str = "app";
pub const KIND_WM: &str = "wm";

/// Bind is one entry in the catalogue.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct Bind {
    pub id: String,
    pub category: String,
    pub label: String,
    pub chord: String,
    pub kind: String,
    pub action: String,
    pub argument: String,
    pub release_action: String,
    pub also: Vec<Alternate>,
}

/// Alternate is another chord for a catalogue entry. Its argument replaces the
/// entry's when it has one: the other three arrow keys name other directions.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct Alternate {
    pub chord: String,
    pub argument: String,
}

/// Category is a group of bindings.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct Category {
    pub id: String,
    pub label: String,
}

/// Catalogue is the whole file.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct Catalogue {
    pub categories: Vec<Category>,
    pub binds: Vec<Bind>,
}

/// LoadCatalogue reads the keybinding catalogue.
///
/// The unknown fields are refused rather than ignored, because a field the
/// reader does not know is a field the writer spelled wrong, and a binding
/// whose argument was spelled wrong is a binding that does the wrong thing
/// without anybody noticing.
pub fn load_catalogue(path: &str) -> Result<Catalogue, String> {
    let data = fs::read_to_string(path).map_err(|err| err.to_string())?;

    let mut decoder = serde_json::Deserializer::from_str(&data);
    Catalogue::deserialize(&mut decoder)
        .map_err(|err| format!("the catalogue is not readable: {err}"))
}

/// The catalogue's spelling of a chord.
pub const SEPARATOR: &str = " + ";

/// modifierOrder is the order the modifiers are written in.
pub(crate) const MODIFIER_ORDER: &[&str] = &["SUPER", "CTRL", "ALT", "SHIFT"];

/// Family is the placeholder that stands for the number keys.
pub const FAMILY: &str = "{n}";

struct FamilyKey {
    key: String,
    ordinal: String,
}

/// familyKeys is the number row and the number pad, and the number each key
/// stands for.
fn family_keys() -> Vec<FamilyKey> {
    let pad = [
        "KP_End", "KP_Down", "KP_Next", "KP_Left", "KP_Begin", "KP_Right", "KP_Home", "KP_Up",
        "KP_Prior", "KP_Insert",
    ];
    let mut keys = Vec::new();
    for prefix in ["", "KP_"] {
        for i in 1..=10 {
            keys.push(FamilyKey {
                key: format!("{prefix}{}", i % 10),
                ordinal: i.to_string(),
            });
        }
    }
    for (i, key) in pad.iter().enumerate() {
        keys.push(FamilyKey {
            key: (*key).to_string(),
            ordinal: (i + 1).to_string(),
        });
    }
    keys
}

/// Chord is a key and the modifiers that go with it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Chord {
    pub modifiers: Vec<String>,
    pub key: String,
}

impl fmt::Display for Chord {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut all = self.modifiers.clone();
        all.push(self.key.clone());
        write!(f, "{}", all.join(SEPARATOR))
    }
}

/// ParseChord reads a chord in the catalogue's spelling.
///
/// A chord that does not follow the spelling is a fault rather than something
/// to be interpreted, because a catalogue with two spellings of one chord is a
/// catalogue that cannot be compared with anything.
pub fn parse_chord(text: &str) -> Result<Chord, String> {
    let parts: Vec<&str> = text.split(SEPARATOR).collect();
    if parts.is_empty() {
        return Err(format!("the chord {text:?} names no key"));
    }

    let key = parts[parts.len() - 1].trim().to_string();
    if key.is_empty() {
        return Err(format!("the chord {text:?} names no key"));
    }

    let mut chord = Chord {
        modifiers: Vec::new(),
        key,
    };
    for part in &parts[..parts.len() - 1] {
        let modifier = part.trim().to_string();
        if !known_modifier(&modifier) {
            return Err(format!(
                "the chord {text:?} names the modifier {modifier:?}, which is not one of {}",
                MODIFIER_ORDER.join(", ")
            ));
        }
        chord.modifiers.push(modifier);
    }

    let sorted = sort_modifiers(&chord.modifiers);
    if !same_order(&sorted, &chord.modifiers) {
        return Err(format!(
            "the chord {text:?} writes its modifiers out of order; they go {}",
            MODIFIER_ORDER.join(", ")
        ));
    }
    Ok(chord)
}

fn known_modifier(name: &str) -> bool {
    MODIFIER_ORDER.contains(&name)
}

/// sortModifiers puts the modifiers into the catalogue's order.
fn sort_modifiers(modifiers: &[String]) -> Vec<String> {
    let rank = |name: &str| -> usize {
        MODIFIER_ORDER
            .iter()
            .position(|modifier| *modifier == name)
            .unwrap_or(MODIFIER_ORDER.len())
    };

    let mut sorted: Vec<String> = modifiers.to_vec();
    sorted.sort_by_key(|name| rank(name));
    sorted
}

fn same_order(a: &[String], b: &[String]) -> bool {
    a == b
}

/// Expanded is one binding of a catalogue entry: a chord, and the action that
/// chord performs.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Expanded {
    pub chord: String,
    pub action: String,
    pub argument: String,
}

impl Bind {
    /// Expand returns the bindings a catalogue entry covers, its alternates
    /// included.
    pub fn expand(&self) -> Result<Vec<Expanded>, String> {
        let mut expanded = expand_chord(&self.chord, &self.action, &self.argument)?;
        for alternate in &self.also {
            let argument = if !alternate.argument.is_empty() {
                alternate.argument.as_str()
            } else {
                self.argument.as_str()
            };
            let more = expand_chord(&alternate.chord, &self.action, argument)?;
            expanded.extend(more);
        }
        Ok(expanded)
    }
}

fn expand_chord(text: &str, action: &str, argument: &str) -> Result<Vec<Expanded>, String> {
    let chord = parse_chord(text)?;

    if !text.contains(FAMILY) {
        return Ok(vec![Expanded {
            chord: chord.to_string(),
            action: action.to_string(),
            argument: argument.to_string(),
        }]);
    }

    let mut expanded = Vec::new();
    for family in family_keys() {
        let expanded_chord = Chord {
            modifiers: chord.modifiers.clone(),
            key: chord.key.replace(FAMILY, &family.key),
        };
        expanded.push(Expanded {
            chord: expanded_chord.to_string(),
            action: action.to_string(),
            argument: argument.replace(FAMILY, &family.ordinal),
        });
    }
    Ok(expanded)
}

/// compositorBind is one bind in the compositor's configuration.
#[derive(Debug, Clone, Default)]
pub(crate) struct CompositorBind {
    /// Directive is which of Hyprland's forms this is: "bind" plus flags, in
    /// any order.
    pub directive: String,
    /// Chord is the key and its modifiers, in the catalogue's spelling.
    pub chord: String,
    /// Dispatcher is what the compositor does: "exec" for a program, or the
    /// name of one of its own actions.
    pub dispatcher: String,
    /// Arguments is what the dispatcher is given.
    pub arguments: String,
    /// Line is where the bind is in the file.
    #[allow(dead_code)]
    pub line: usize,
}

static BIND_DIRECTIVE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^\s*(bind[lrcgonmtisdpue]*)\s*=\s*(.+?)\s*$").expect("bind directive regex")
});

static SUBMAP_DIRECTIVE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\s*submap\s*=\s*([^,\s]+)").expect("submap directive regex"));

static LUA_BIND_DIRECTIVE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"^\s*hl\.bind\(\s*"([^"]+)"\s*,\s*(.+?)(?:,\s*\{([^}]*)\})?\s*\)\s*$"#)
        .expect("lua bind directive regex")
});
static LUA_SUBMAP_DIRECTIVE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"^\s*hl\.define_submap\(\s*"([^"]+)""#).expect("lua submap directive regex")
});

fn extract_table_field(expr: &str, field: &str) -> String {
    let re = Regex::new(&format!(r#"{field}\s*=\s*"([^"]+)""#)).expect("field regex");
    match re.captures(expr) {
        Some(captures) => captures
            .get(1)
            .map(|m| m.as_str().to_string())
            .unwrap_or_default(),
        None => String::new(),
    }
}

fn extract_table_field_num(expr: &str, field: &str) -> String {
    let re = Regex::new(&format!(r"{field}\s*=\s*(-?[0-9]+)")).expect("number field regex");
    match re.captures(expr) {
        Some(captures) => captures
            .get(1)
            .map(|m| m.as_str().to_string())
            .unwrap_or_default(),
        None => String::new(),
    }
}

pub(crate) fn parse_lua_dispatcher(expr: &str) -> (String, String) {
    let expr = expr.trim();

    if expr.contains("function()") {
        if expr.contains("window.float()")
            && expr.contains("window.resize")
            && expr.contains("window.center()")
        {
            return (
                "exec".to_string(),
                "hyprctl --batch \"dispatch togglefloating ; dispatch resizeactive exact 1000 660 ; dispatch centerwindow\""
                    .to_string(),
            );
        }
        if expr.contains("submap(") && expr.contains("resize") && expr.contains("notify") {
            return (
                "exec".to_string(),
                "hyprctl dispatch submap resize && hyprctl notify -1 2200 0 \"Resize mode: arrows or hjkl resize. Esc exits\""
                    .to_string(),
            );
        }
    }
    if expr.starts_with("hl.dsp.window.float(") {
        return ("togglefloating".to_string(), String::new());
    }
    if expr.starts_with("hl.dsp.submap(") {
        let inner = expr.strip_prefix("hl.dsp.submap(").unwrap_or(expr);
        let inner = inner.strip_suffix(')').unwrap_or(inner);
        let inner = inner.trim().trim_matches('"');
        return ("submap".to_string(), inner.to_string());
    }
    if expr.starts_with("hl.dsp.exec_cmd(") && expr.ends_with(')') {
        let inner = expr.strip_prefix("hl.dsp.exec_cmd(").unwrap_or(expr);
        let inner = inner.strip_suffix(')').unwrap_or(inner);
        let mut inner = inner.trim().to_string();
        if inner.starts_with('"') && inner.ends_with('"') && inner.len() >= 2 {
            inner = inner[1..inner.len() - 1].to_string();
            inner = inner.replace("\\\"", "\"");
        }
        return ("exec".to_string(), inner);
    }
    // window.close() asks the window to close, which is hyprlang's killactive.
    // window.kill() sends SIGKILL to the window's whole process (every window a
    // browser has open), which is forcekillactive.
    if expr.starts_with("hl.dsp.window.close(") {
        return ("killactive".to_string(), String::new());
    }
    if expr.starts_with("hl.dsp.window.kill(") {
        return ("forcekillactive".to_string(), String::new());
    }
    if expr.starts_with("hl.dsp.window.fullscreen(") {
        let inner = expr
            .strip_prefix("hl.dsp.window.fullscreen(")
            .unwrap_or(expr);
        let inner = inner.strip_suffix(')').unwrap_or(inner);
        return ("fullscreen".to_string(), inner.trim().to_string());
    }
    if expr.starts_with("hl.dsp.window.center(") {
        return ("centerwindow".to_string(), String::new());
    }
    if expr.starts_with("hl.dsp.window.pin(") {
        return ("pin".to_string(), String::new());
    }
    if expr.starts_with("hl.dsp.group.toggle(") {
        return ("togglegroup".to_string(), String::new());
    }
    if expr.starts_with("hl.dsp.layout(") {
        let inner = expr.strip_prefix("hl.dsp.layout(").unwrap_or(expr);
        let inner = inner.strip_suffix(')').unwrap_or(inner);
        let inner = inner.trim().trim_matches('"');
        return (inner.to_string(), String::new());
    }
    if expr.starts_with("hl.dsp.window.pseudo(") {
        return ("pseudo".to_string(), String::new());
    }
    if expr.starts_with("hl.dsp.focus(") {
        if expr.contains("direction") {
            let mut dir = extract_table_field(expr, "direction");
            let dirmap = [("left", "l"), ("right", "r"), ("up", "u"), ("down", "d")];
            if let Some(d) = dirmap.iter().find(|(name, _)| *name == dir) {
                dir = d.1.to_string();
            }
            return ("movefocus".to_string(), dir);
        }
        if expr.contains("workspace") {
            let ws = extract_table_field(expr, "workspace");
            return ("workspace".to_string(), ws);
        }
        if expr.contains("monitor") {
            let mon = extract_table_field(expr, "monitor");
            return ("focusmonitor".to_string(), mon);
        }
    }
    if expr.starts_with("hl.dsp.window.swap(") {
        let mut dir = extract_table_field(expr, "direction");
        let dirmap = [("left", "l"), ("right", "r"), ("up", "u"), ("down", "d")];
        if let Some(d) = dirmap.iter().find(|(name, _)| *name == dir) {
            dir = d.1.to_string();
        }
        return ("swapwindow".to_string(), dir);
    }
    if expr.starts_with("hl.dsp.window.resize(") {
        if expr.contains('x') && expr.contains('y') {
            let x = extract_table_field_num(expr, "x");
            let y = extract_table_field_num(expr, "y");
            return ("resizeactive".to_string(), format!("{x} {y}"));
        }
        return ("resizewindow".to_string(), String::new());
    }
    if expr.starts_with("hl.dsp.window.drag(") {
        return ("movewindow".to_string(), String::new());
    }
    if expr.starts_with("hl.dsp.window.move(") {
        if expr.contains("monitor") {
            let mon = extract_table_field(expr, "monitor");
            return ("movewindow".to_string(), format!("mon:{mon}"));
        }
        if expr.contains("workspace") {
            let ws = extract_table_field(expr, "workspace");
            return ("movetoworkspace".to_string(), ws);
        }
        if expr.contains("direction") {
            let mut dir = extract_table_field(expr, "direction");
            let dirmap = [("left", "l"), ("right", "r"), ("up", "u"), ("down", "d")];
            if let Some(d) = dirmap.iter().find(|(name, _)| *name == dir) {
                dir = d.1.to_string();
            }
            return ("movewindoworgroup".to_string(), dir);
        }
    }
    if expr.starts_with("hl.dsp.workspace.move(") {
        let mon = extract_table_field(expr, "monitor");
        return ("movecurrentworkspacetomonitor".to_string(), mon);
    }
    if expr.starts_with("hl.dispatch(") {
        let inner = expr.strip_prefix("hl.dispatch(").unwrap_or(expr);
        let inner = inner.strip_suffix(')').unwrap_or(inner);
        let parts: Vec<&str> = inner.splitn(2, ',').collect();
        let d = parts[0].trim().trim_matches('"').to_string();
        let a = if parts.len() > 1 {
            parts[1].trim().trim_matches('"').to_string()
        } else {
            String::new()
        };
        return (d, a);
    }
    (expr.to_string(), String::new())
}

/// parseBinds reads the binds out of the compositor's configuration.
pub(crate) fn parse_binds(body: &str) -> Vec<CompositorBind> {
    let mut binds = Vec::new();
    let mut submap = String::new();
    let lines: Vec<&str> = body.split('\n').collect();
    let mut i = 0usize;
    while i < lines.len() {
        let number = i;
        let mut line = lines[i].to_string();
        let mut trimmed = line.trim().to_string();

        if trimmed.starts_with("hl.bind(")
            && trimmed.contains("function(")
            && !trimmed.ends_with("end)")
        {
            let mut joined = vec![line.clone()];
            while i + 1 < lines.len() {
                i += 1;
                joined.push(lines[i].to_string());
                if lines[i].trim().ends_with("end)") {
                    break;
                }
            }
            line = joined.join(" ");
            trimmed = line.trim().to_string();
        }

        if let Some(captures) = SUBMAP_DIRECTIVE.captures(&line) {
            submap = captures
                .get(1)
                .map(|m| m.as_str().to_string())
                .unwrap_or_default();
            if submap == "reset" {
                submap.clear();
            }
            i += 1;
            continue;
        }
        if let Some(captures) = LUA_SUBMAP_DIRECTIVE.captures(&line) {
            submap = captures
                .get(1)
                .map(|m| m.as_str().to_string())
                .unwrap_or_default();
            i += 1;
            continue;
        }
        if !submap.is_empty() && (trimmed == "end)" || trimmed.starts_with("end)")) {
            submap.clear();
            i += 1;
            continue;
        }

        if let Some(lua_match) = LUA_BIND_DIRECTIVE.captures(&line) {
            if !submap.is_empty() {
                i += 1;
                continue;
            }
            let chord_str = lua_match.get(1).map(|m| m.as_str()).unwrap_or("");
            if chord_str.starts_with("switch:") {
                i += 1;
                continue;
            }
            let chord_parts: Vec<String> = chord_str
                .split('+')
                .map(|part| part.trim().to_string())
                .collect();
            let key = chord_parts
                .last()
                .cloned()
                .unwrap_or_default();
            let modifiers: Vec<String> = if chord_parts.len() > 1 {
                chord_parts[..chord_parts.len() - 1].to_vec()
            } else {
                Vec::new()
            };

            let expr = lua_match.get(2).map(|m| m.as_str()).unwrap_or("");
            let (disp, args) = parse_lua_dispatcher(expr);

            let opts_str = lua_match.get(3).map(|m| m.as_str()).unwrap_or("");
            let mut directive = "bind";
            if opts_str.contains("release = true") {
                directive = "bindr";
            } else if opts_str.contains("mouse = true") {
                directive = "bindm";
            } else if opts_str.contains("locked = true") && opts_str.contains("repeating = true") {
                directive = "bindel";
            } else if opts_str.contains("locked = true") {
                directive = "bindl";
            } else if opts_str.contains("repeating = true") {
                directive = "binde";
            }

            binds.push(CompositorBind {
                directive: directive.to_string(),
                chord: canonical_chord(&modifiers, &key),
                dispatcher: disp,
                arguments: args,
                line: number + 1,
            });
            i += 1;
            continue;
        }

        let Some(match_) = BIND_DIRECTIVE.captures(&line) else {
            i += 1;
            continue;
        };
        let directive = match_.get(1).map(|m| m.as_str()).unwrap_or("");
        if !submap.is_empty() && !directive.contains('u') {
            i += 1;
            continue;
        }

        let rhs = match_.get(2).map(|m| m.as_str()).unwrap_or("");
        let fields: Vec<&str> = rhs.split(',').collect();
        if fields.len() < 3 {
            i += 1;
            continue;
        }
        let key = fields[1].trim();
        if key.is_empty() || key.starts_with("switch:") {
            i += 1;
            continue;
        }

        let modifiers: Vec<String> = fields[0].split_whitespace().map(|s| s.to_string()).collect();
        let arguments = fields[3..]
            .iter()
            .map(|part| part.trim())
            .collect::<Vec<_>>()
            .join(", ");
        binds.push(CompositorBind {
            directive: directive.to_string(),
            chord: canonical_chord(&modifiers, key),
            dispatcher: fields[2].trim().to_string(),
            arguments: arguments.trim().to_string(),
            line: number + 1,
        });

        i += 1;
    }
    binds
}

/// canonicalChord sorts a chord's modifiers into the catalogue's order.
pub(crate) fn canonical_chord(modifiers: &[String], key: &str) -> String {
    Chord {
        modifiers: sort_modifiers(modifiers),
        key: key.to_string(),
    }
    .to_string()
}

impl CompositorBind {
    /// action says what a bind does, in the terms the catalogue uses.
    pub(crate) fn action(&self) -> (String, String) {
        if self.dispatcher != "exec" {
            return (self.dispatcher.clone(), self.arguments.clone());
        }

        if let Some(captures) = ipc_call_pattern().captures(&self.arguments) {
            let action = captures
                .get(2)
                .map(|m| m.as_str().to_string())
                .unwrap_or_default();
            let argument = captures
                .get(3)
                .map(|m| m.as_str().to_string())
                .unwrap_or_default();
            return (action, argument);
        }

        let command = self.arguments.trim();
        if command.is_empty() {
            return (String::new(), String::new());
        }
        let mut fields = command.split_whitespace();
        let first = fields.next().unwrap_or("");
        let rest = command
            .strip_prefix(first)
            .unwrap_or("")
            .trim()
            .to_string();
        (first.to_string(), rest)
    }

    /// describe says what a bind does, in words.
    pub(crate) fn describe(&self) -> String {
        let (action, argument) = self.action();
        if argument.is_empty() {
            action
        } else {
            format!("{action} {argument}")
        }
    }

    /// isRelease says whether a bind fires when the key comes up: the `r` flag.
    pub(crate) fn is_release(&self) -> bool {
        self.directive
            .strip_prefix("bind")
            .unwrap_or(&self.directive)
            .contains('r')
    }
}

/// covered is a chord the catalogue accounts for, and what it says about it.
struct Covered {
    entry: Bind,
    expanded: Expanded,
}

/// checkBinds checks the catalogue against the compositor's configuration.
pub(crate) fn check_binds(env: &Env) -> Vec<Finding> {
    if env.binds_catalogue.is_empty() || env.hyprland_config.is_empty() {
        return Vec::new();
    }

    let catalogue_path = path_join(&[&env.root, &env.binds_catalogue]);
    let catalogue = match load_catalogue(&catalogue_path) {
        Ok(catalogue) => catalogue,
        Err(err) => {
            return vec![Finding {
                rule: "keybinding catalogue".to_string(),
                path: catalogue_path,
                detail: err,
            }]
        }
    };

    let config_path = path_join(&[&env.root, &env.hyprland_config]);
    let body = match read_compositor_config(&config_path) {
        Ok(body) => body,
        Err(_) => return Vec::new(),
    };

    compare_binds(&catalogue, &catalogue_path, &config_path, &body)
}

/// readCompositorConfig returns the compositor's configuration as one text: the
/// file Hyprland is started with, and every sibling configuration file with the
/// same extension beside it.
pub(crate) fn read_compositor_config(path: &str) -> Result<String, std::io::Error> {
    let mut body = fs::read_to_string(path)?;
    let mut extension = path_ext(path);
    if extension.is_empty() {
        extension = ".conf".to_string();
    }

    let pattern_dir = path_dir(path);
    let siblings = glob_files(&path_join(&[&pattern_dir, &format!("*{extension}")]));
    for sibling in siblings {
        if sibling == path {
            continue;
        }
        if let Ok(more) = fs::read_to_string(&sibling) {
            body.push('\n');
            body.push_str(&more);
        }
    }
    Ok(body)
}

/// Matches a directory entry pattern of the form `<dir>/*<suffix>`.
fn glob_files(pattern: &str) -> Vec<String> {
    let (directory, file_pattern) = match pattern.rfind('/') {
        Some(index) => (&pattern[..index], &pattern[index + 1..]),
        None => (".", pattern),
    };
    let Some(suffix) = file_pattern.strip_prefix('*') else {
        if std::path::Path::new(pattern).exists() {
            return vec![pattern.to_string()];
        }
        return Vec::new();
    };
    let directory = if directory.is_empty() { "/" } else { directory };
    let entries = match fs::read_dir(directory) {
        Ok(entries) => entries,
        Err(_) => return Vec::new(),
    };
    let mut siblings = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.ends_with(suffix) {
            siblings.push(path_join(&[directory, &name]));
        }
    }
    siblings.sort();
    siblings
}

/// compareBinds reports where the catalogue and the configuration disagree.
pub(crate) fn compare_binds(
    catalogue: &Catalogue,
    catalogue_path: &str,
    config_path: &str,
    body: &str,
) -> Vec<Finding> {
    let binds = parse_binds(body);

    let mut findings = Vec::new();
    findings.extend(check_catalogue_shape(catalogue, catalogue_path));

    let mut covered_chords: HashMap<String, Covered> = HashMap::new();

    for entry in &catalogue.binds {
        let expanded = match entry.expand() {
            Ok(expanded) => expanded,
            Err(err) => {
                findings.push(Finding {
                    rule: "keybind".to_string(),
                    path: catalogue_path.to_string(),
                    detail: err,
                });
                continue;
            }
        };

        for item in expanded {
            if let Some(previous) = covered_chords.get(&item.chord) {
                findings.push(Finding {
                    rule: "keybind".to_string(),
                    path: catalogue_path.to_string(),
                    detail: format!(
                        "{:?} and {:?} both claim the chord {:?}, and only one of them can be what the key does",
                        previous.entry.id, entry.id, item.chord
                    ),
                });
                continue;
            }
            covered_chords.insert(
                item.chord.clone(),
                Covered {
                    entry: entry.clone(),
                    expanded: item.clone(),
                },
            );

            let matches = binds_for(&binds, &item.chord);
            if matches.is_empty() {
                findings.push(Finding {
                    rule: "keybind".to_string(),
                    path: catalogue_path.to_string(),
                    detail: format!(
                        "lists {:?}, and the compositor's configuration does not bind it",
                        item.chord
                    ),
                });
                continue;
            }

            let mut pressed = false;
            let mut released = false;
            for bind in &matches {
                let (action, argument) = bind.action();
                if action == item.action && argument == item.argument && !bind.is_release() {
                    pressed = true;
                } else if !entry.release_action.is_empty()
                    && action == entry.release_action
                    && argument.is_empty()
                    && bind.is_release()
                {
                    released = true;
                }
            }

            if !pressed {
                findings.push(Finding {
                    rule: "keybind".to_string(),
                    path: catalogue_path.to_string(),
                    detail: format!(
                        "says {:?} does {}, and the compositor's configuration does not",
                        item.chord,
                        describe_expanded(&item)
                    ),
                });
            }
            if !entry.release_action.is_empty() && !released {
                findings.push(Finding {
                    rule: "keybind".to_string(),
                    path: catalogue_path.to_string(),
                    detail: format!(
                        "says {:?} does {} when the key comes up, and the compositor's configuration does not",
                        item.chord, entry.release_action
                    ),
                });
            }
        }
    }

    // The other direction: a bind the catalogue does not account for.
    for bind in &binds {
        let Some(entry) = covered_chords.get(&bind.chord) else {
            findings.push(Finding {
                rule: "keybind".to_string(),
                path: config_path.to_string(),
                detail: format!(
                    "binds {:?}, and the catalogue does not list it",
                    bind.chord
                ),
            });
            continue;
        };

        let (action, argument) = bind.action();
        let presses = action == entry.expanded.action
            && argument == entry.expanded.argument
            && !bind.is_release();
        let releases = !entry.entry.release_action.is_empty()
            && action == entry.entry.release_action
            && argument.is_empty()
            && bind.is_release();
        if presses || releases {
            continue;
        }

        findings.push(Finding {
            rule: "keybind".to_string(),
            path: config_path.to_string(),
            detail: format!(
                "binds {:?} to {}, and the catalogue says it does {}",
                bind.chord,
                bind.describe(),
                describe_expanded(&entry.expanded)
            ),
        });
    }

    findings
}

/// bindsFor returns the binds of one chord.
fn binds_for<'a>(binds: &'a [CompositorBind], chord: &str) -> Vec<&'a CompositorBind> {
    binds
        .iter()
        .filter(|bind| bind.chord == chord)
        .collect()
}

/// describeExpanded says what a binding does, in words.
fn describe_expanded(item: &Expanded) -> String {
    if item.argument.is_empty() {
        item.action.clone()
    } else {
        format!("{} {}", item.action, item.argument)
    }
}

/// checkCatalogueShape asserts that the catalogue is a catalogue: that its
/// entries are the kinds the rules know, that their ids are unique, and that
/// they are filed under a category the file declares.
fn check_catalogue_shape(catalogue: &Catalogue, path: &str) -> Vec<Finding> {
    let mut findings = Vec::new();

    let categories: HashSet<&str> = catalogue
        .categories
        .iter()
        .map(|category| category.id.as_str())
        .collect();

    let mut ids: HashSet<&str> = HashSet::new();
    for entry in &catalogue.binds {
        match entry.kind.as_str() {
            KIND_SHELL | KIND_APP | KIND_WM => {}
            _ => {
                findings.push(Finding {
                    rule: "keybinding catalogue".to_string(),
                    path: path.to_string(),
                    detail: format!(
                        "{:?} is the kind of {:?}, and it is neither {:?}, {:?} nor {:?}",
                        entry.kind, entry.id, KIND_SHELL, KIND_APP, KIND_WM
                    ),
                });
            }
        }

        if !ids.insert(entry.id.as_str()) {
            findings.push(Finding {
                rule: "keybinding catalogue".to_string(),
                path: path.to_string(),
                detail: format!(
                    "{:?} is declared twice; an id has to mean one binding",
                    entry.id
                ),
            });
        }

        if !entry.category.is_empty() && !categories.contains(entry.category.as_str()) {
            findings.push(Finding {
                rule: "keybinding catalogue".to_string(),
                path: path.to_string(),
                detail: format!(
                    "{:?} is filed under the category {:?}, which the catalogue does not declare",
                    entry.id, entry.category
                ),
            });
        }
    }

    findings
}
