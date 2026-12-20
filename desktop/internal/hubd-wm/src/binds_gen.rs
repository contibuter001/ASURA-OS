use crate::binds::{
    chord_key, expand_chord, family_rebind, load_catalogue, numpad_aliases, split_chord, CatalogBind,
    BIND_APP, BIND_SHELL, BIND_WM,
};
use crate::binds_lua::{conf_bind_lua, packaged_binds_lua_path, parse_lua_binds, write_lua_bind, LuaBind};
use crate::paths::{file_exists, hypr_config_dir};
use crate::settings::hl_str;
use crate::store::{Keybind, Overrides};
use regex::Regex;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

static RE_VAR_DEF: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\$([A-Za-z_][A-Za-z0-9_]*)\s*=\s*(.*)$").unwrap());
static RE_BIND_DEF: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^bind([a-z]*)\s*=\s*(.*)$").unwrap());
static RE_SOURCE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^source\s*=\s*(.*)$").unwrap());

pub fn gen_keybind(k: &Keybind) -> String {
    if k.keys.trim().is_empty() {
        return String::new();
    }
    let dsp = match k.action.as_str() {
        "exec" | "" => {
            if k.value.trim().is_empty() {
                return String::new();
            }
            format!("exec, {}", hl_str(&k.value))
        }
        "close" => "killactive,".into(),
        "fullscreen" => "fullscreen, 0".into(),
        "togglefloating" => "togglefloating,".into(),
        _ => return String::new(),
    };
    let flag = if k.release { "r" } else { "" };
    let line = |chord: &str| -> String {
        let (mods, key) = split_chord(chord);
        if key.is_empty() {
            return String::new();
        }
        format!("bind{flag} = {mods}, {}, {dsp}\n", hl_str(&key))
    };
    let mut out = line(&k.keys);
    if out.is_empty() {
        return String::new();
    }
    for twin in numpad_aliases(&k.keys) {
        out.push_str(&line(&twin));
    }
    out
}

pub fn gen_unbinds(o: &Overrides) -> String {
    let mut b = String::new();
    for c in o.unbind_list() {
        let (mods, key) = split_chord(c.trim());
        if key.is_empty() {
            continue;
        }
        b.push_str(&format!("unbind = {mods}, {}\n", hl_str(&key)));
    }
    b
}

#[derive(Clone, Debug, Default)]
pub struct ConfBind {
    pub flags: String,
    pub chord: String,
    pub rest: String,
}

fn generated_name(name: &str) -> bool {
    matches!(
        name,
        "settings.conf" | "rebinds.conf" | "user.conf" | "toren.conf"
    )
}

/// The hyprland.conf the session loads.
pub fn packaged_config_path() -> PathBuf {
    if let Ok(p) = std::env::var("ASURA_HYPRLAND_CONFIG") {
        if !p.is_empty() {
            return PathBuf::from(p);
        }
    }
    for p in [
        PathBuf::from("/usr/share/toren/hyprland/hyprland.conf"),
        hypr_config_dir().join("hyprland.conf"),
    ] {
        if file_exists(&p) {
            return p;
        }
    }
    PathBuf::from("/usr/share/toren/hyprland/hyprland.conf")
}

fn expand_home(p: &str) -> String {
    if p == "~" || p.starts_with("~/") {
        let home = std::env::var("HOME").unwrap_or_default();
        let rest = p.strip_prefix('~').unwrap_or(p);
        // Go filepath.Join drops earlier elements when a later one is absolute.
        if rest.starts_with('/') {
            return rest.to_string();
        }
        return PathBuf::from(home).join(rest).to_string_lossy().into_owned();
    }
    p.to_string()
}

fn clean_path(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in path.components() {
        match c {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    if out.as_os_str().is_empty() {
        PathBuf::from(".")
    } else {
        out
    }
}

/// Drops a trailing "# comment".
pub fn strip_comment(line: &str) -> String {
    let bytes = line.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] != b'#' {
            i += 1;
            continue;
        }
        if i + 1 < bytes.len() && bytes[i + 1] == b'#' {
            i += 2;
            continue;
        }
        if i == 0 || bytes[i - 1] == b' ' || bytes[i - 1] == b'\t' {
            return line[..i].to_string();
        }
        i += 1;
    }
    line.to_string()
}

pub fn parse_conf_binds(
    path: &Path,
    vars: &mut HashMap<String, String>,
    seen: &mut HashMap<String, bool>,
) -> Vec<ConfBind> {
    let path = clean_path(path);
    let key = path.to_string_lossy().into_owned();
    if seen.get(&key).copied().unwrap_or(false) {
        return Vec::new();
    }
    seen.insert(key, true);
    let Ok(raw) = fs::read(&path) else {
        return Vec::new();
    };
    let text = String::from_utf8_lossy(&raw);
    let mut out = Vec::new();
    for line in text.split('\n') {
        let mut line = strip_comment(line).trim().to_string();
        if line.is_empty() {
            continue;
        }
        if let Some(m) = RE_VAR_DEF.captures(&line) {
            vars.insert(m[1].to_string(), m[2].trim().to_string());
            continue;
        }
        for (name, val) in vars.iter() {
            line = line.replace(&format!("${name}"), val);
        }
        if let Some(m) = RE_SOURCE.captures(&line) {
            let mut target = expand_home(m[1].trim());
            if !Path::new(&target).is_absolute() {
                target = path
                    .parent()
                    .unwrap_or_else(|| Path::new("."))
                    .join(&target)
                    .to_string_lossy()
                    .into_owned();
            }
            if generated_name(
                Path::new(&target)
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or(""),
            ) {
                continue;
            }
            out.extend(parse_conf_binds(Path::new(&target), vars, seen));
            continue;
        }
        let Some(m) = RE_BIND_DEF.captures(&line) else {
            continue;
        };
        let flags = m[1].to_string();
        if flags.contains('m') {
            continue;
        }
        let parts: Vec<&str> = m[2].splitn(3, ',').collect();
        if parts.len() < 3 {
            continue;
        }
        let mods = parts[0].trim();
        let key = parts[1].trim();
        if key.is_empty() {
            continue;
        }
        out.push(ConfBind {
            flags,
            chord: chord_of(mods, key),
            rest: parts[2].trim().to_string(),
        });
    }
    out
}

fn chord_of(mods: &str, key: &str) -> String {
    let up = mods.to_uppercase();
    let mut tokens = Vec::new();
    for (name, find) in [
        ("SUPER", "SUPER"),
        ("SUPER", "WIN"),
        ("SUPER", "LOGO"),
        ("SUPER", "MOD4"),
        ("SUPER", "META"),
        ("CTRL", "CTRL"),
        ("CTRL", "CONTROL"),
        ("ALT", "ALT"),
        ("ALT", "MOD1"),
        ("SHIFT", "SHIFT"),
    ] {
        if up.contains(find) {
            tokens.push(name.to_string());
        }
    }
    tokens.push(key.to_string());
    chord_key(&tokens.join(" + "))
}

const REBINDS_HEADER: &str = "# Generated by Toren Settings (the Keybinds page). Do not edit this file: every\n# rebind made in the Hub rewrites it. A rebind is an unbind of the shipped chord\n# followed by the same bind on the chord you chose.\n\n";

pub fn render_rebinds(o: &Overrides) -> Vec<u8> {
    let mut b = String::from(REBINDS_HEADER);
    let rebinds = o.rebinds();
    if rebinds.is_empty() {
        return b.into_bytes();
    }
    let cat = match load_catalogue() {
        Ok(c) => c,
        Err(err) => {
            b.push_str(&format!(
                "# the bind catalogue could not be read ({err}), so no rebind is written\n"
            ));
            return b.into_bytes();
        }
    };
    let shipped = parse_conf_binds(
        &packaged_config_path(),
        &mut HashMap::new(),
        &mut HashMap::new(),
    );
    let mut by_chord: HashMap<String, Vec<ConfBind>> = HashMap::new();
    for cb in shipped {
        by_chord.entry(cb.chord.clone()).or_default().push(cb);
    }
    let mut by_default = HashMap::new();
    for c in cat {
        by_default.insert(c.chord.clone(), c);
    }
    let mut defaults: Vec<String> = rebinds.keys().cloned().collect();
    defaults.sort();
    for def in defaults {
        let Some(c) = by_default.get(def.trim()) else {
            continue;
        };
        if c.locked {
            continue;
        }
        let to = rebinds.get(&def).map(|s| s.trim().to_string()).unwrap_or_default();
        if to.is_empty() || to == c.chord {
            continue;
        }
        if c.family {
            let (eff, ok) = family_rebind(&c.chord, &rebinds);
            if !ok {
                continue;
            }
            for n in 1..=10 {
                emit_rebind(
                    &mut b,
                    c,
                    &expand_chord(&c.chord, n),
                    &expand_chord(&eff, n),
                    &by_chord,
                );
                let fa = numpad_aliases(&expand_chord(&c.chord, n));
                let ta = numpad_aliases(&expand_chord(&eff, n));
                if !fa.is_empty() && !ta.is_empty() {
                    emit_rebind(&mut b, c, &fa[0], &ta[0], &by_chord);
                }
            }
            continue;
        }
        emit_rebind(&mut b, c, &c.chord, &to, &by_chord);
    }
    b.into_bytes()
}

fn emit_rebind(
    b: &mut String,
    c: &CatalogBind,
    from: &str,
    to: &str,
    by_chord: &HashMap<String, Vec<ConfBind>>,
) {
    let (from_mods, from_key) = split_chord(from);
    let (to_mods, to_key) = split_chord(to);
    if from_key.is_empty() || to_key.is_empty() {
        return;
    }
    let mut binds = by_chord.get(&chord_key(from)).cloned().unwrap_or_default();
    if binds.is_empty() {
        binds = synthesise(c, from);
    }
    if binds.is_empty() {
        return;
    }
    b.push_str(&format!("unbind = {from_mods}, {}\n", hl_str(&from_key)));
    let existing_on_to = by_chord.get(&chord_key(to)).cloned().unwrap_or_default();
    for cb in binds {
        let already = existing_on_to
            .iter()
            .any(|existing| existing.flags == cb.flags && existing.rest == cb.rest);
        if !already {
            b.push_str(&format!(
                "bind{} = {to_mods}, {}, {}\n",
                cb.flags,
                hl_str(&to_key),
                cb.rest
            ));
        }
    }
}

pub fn render_rebinds_lua(o: &Overrides) -> Vec<u8> {
    let mut b = String::from(
        "-- Generated by Toren Settings — rebinds.lua\n-- For each rebind, an unbind of the shipped chord and the new bind on the chosen chord.\n\n",
    );
    let rebinds = o.rebinds();
    if rebinds.is_empty() {
        return b.into_bytes();
    }
    let cat = match load_catalogue() {
        Ok(c) => c,
        Err(err) => {
            b.push_str(&format!(
                "-- the bind catalogue could not be read ({err}), so no rebind is written\n"
            ));
            return b.into_bytes();
        }
    };
    let shipped = parse_conf_binds(
        &packaged_config_path(),
        &mut HashMap::new(),
        &mut HashMap::new(),
    );
    let lua_shipped = parse_lua_binds(packaged_binds_lua_path());
    let mut by_chord: HashMap<String, Vec<ConfBind>> = HashMap::new();
    for cb in shipped {
        by_chord.entry(cb.chord.clone()).or_default().push(cb);
    }
    let mut by_default = HashMap::new();
    for c in cat {
        by_default.insert(c.chord.clone(), c);
    }
    let mut defaults: Vec<String> = rebinds.keys().cloned().collect();
    defaults.sort();
    for def in defaults {
        let Some(c) = by_default.get(def.trim()) else {
            continue;
        };
        if c.locked {
            continue;
        }
        let to = rebinds.get(&def).map(|s| s.trim().to_string()).unwrap_or_default();
        if to.is_empty() || to == c.chord {
            continue;
        }
        if c.family {
            let (eff, ok) = family_rebind(&c.chord, &rebinds);
            if !ok {
                continue;
            }
            for n in 1..=10 {
                emit_rebind_lua(
                    &mut b,
                    c,
                    &expand_chord(&c.chord, n),
                    &expand_chord(&eff, n),
                    &by_chord,
                    &lua_shipped,
                );
                let fa = numpad_aliases(&expand_chord(&c.chord, n));
                let ta = numpad_aliases(&expand_chord(&eff, n));
                if !fa.is_empty() && !ta.is_empty() {
                    emit_rebind_lua(&mut b, c, &fa[0], &ta[0], &by_chord, &lua_shipped);
                }
            }
            continue;
        }
        emit_rebind_lua(&mut b, c, &c.chord, &to, &by_chord, &lua_shipped);
    }
    b.into_bytes()
}

fn emit_rebind_lua(
    b: &mut String,
    c: &CatalogBind,
    from: &str,
    to: &str,
    by_chord: &HashMap<String, Vec<ConfBind>>,
    lua_shipped: &HashMap<String, Vec<LuaBind>>,
) {
    let (_, from_key) = split_chord(from);
    let (_, to_key) = split_chord(to);
    if from_key.is_empty() || to_key.is_empty() {
        return;
    }
    let mut binds = lua_shipped.get(&chord_key(from)).cloned().unwrap_or_default();
    if binds.is_empty() {
        let mut conf = by_chord.get(&chord_key(from)).cloned().unwrap_or_default();
        if conf.is_empty() {
            conf = synthesise(c, from);
        }
        for cb in conf {
            binds.push(conf_bind_lua(&cb));
        }
    }
    if binds.is_empty() {
        return;
    }
    b.push_str(&format!("hl.unbind({})\n", toren_hypr::quote_lua(from)));
    for lb in binds {
        write_lua_bind(b, to, &lb);
    }
}

fn synthesise(c: &CatalogBind, chord: &str) -> Vec<ConfBind> {
    let press = match c.kind.as_str() {
        BIND_WM => {
            if c.argument.is_empty() {
                format!("{},", c.action)
            } else {
                format!("{}, {}", c.action, c.argument)
            }
        }
        BIND_SHELL => {
            let mut p = format!("exec, toren ipc call toren {}", c.action);
            if !c.argument.is_empty() {
                p.push(' ');
                p.push_str(&c.argument);
            }
            p
        }
        BIND_APP => format!("exec, {}", c.action),
        _ => return Vec::new(),
    };
    if c.action.is_empty() {
        return Vec::new();
    }
    let mut out = vec![ConfBind {
        flags: String::new(),
        chord: chord.to_string(),
        rest: press,
    }];
    if !c.release_action.is_empty() {
        out.push(ConfBind {
            flags: "r".into(),
            chord: chord.to_string(),
            rest: format!("exec, toren ipc call toren {}", c.release_action),
        });
    }
    out
}
