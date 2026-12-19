use std::collections::BTreeSet;
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::PathBuf;

pub fn list_cursor_themes() -> Vec<String> {
    let mut seen = BTreeSet::new();
    for dir in icon_search_dirs() {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for e in entries.flatten() {
            let path = dir.join(e.file_name());
            if path.is_dir() && path.join("cursors").is_dir() {
                seen.insert(e.file_name().to_string_lossy().into_owned());
            }
        }
    }
    seen.into_iter().collect()
}

fn icon_search_dirs() -> Vec<PathBuf> {
    let home = std::env::var("HOME").unwrap_or_default();
    let data_home = match std::env::var("XDG_DATA_HOME") {
        Ok(b) if !b.is_empty() => PathBuf::from(b),
        _ => PathBuf::from(&home).join(".local/share"),
    };
    vec![
        PathBuf::from(&home).join(".icons"),
        data_home.join("icons"),
        PathBuf::from("/usr/share/icons"),
        PathBuf::from("/usr/local/share/icons"),
    ]
}

pub fn list_kb_layouts() -> Vec<std::collections::BTreeMap<String, String>> {
    let mut out = parse_xkb_layouts("/usr/share/X11/xkb/rules/base.lst");
    if out.is_empty() {
        out = parse_xkb_layouts("/usr/share/X11/xkb/rules/evdev.lst");
    }
    if out.is_empty() {
        for c in ["us", "gb", "de", "fr", "es", "it", "ru", "jp"] {
            let mut m = std::collections::BTreeMap::new();
            m.insert("code".into(), c.into());
            m.insert("name".into(), c.to_ascii_uppercase());
            out.push(m);
        }
    }
    out
}

pub fn list_kb_variants(layout: &str) -> Vec<std::collections::BTreeMap<String, String>> {
    let mut out = parse_xkb_variants("/usr/share/X11/xkb/rules/base.lst", layout);
    if out.is_empty() {
        out = parse_xkb_variants("/usr/share/X11/xkb/rules/evdev.lst", layout);
    }
    out
}

fn parse_xkb_variants(
    path: &str,
    layout: &str,
) -> Vec<std::collections::BTreeMap<String, String>> {
    let Ok(f) = fs::File::open(path) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut in_block = false;
    for line in BufReader::new(f).lines().flatten() {
        let t = line.trim();
        if t.starts_with('!') {
            in_block = t == "! variant";
            continue;
        }
        if !in_block || t.is_empty() {
            continue;
        }
        let fields: Vec<&str> = t.split_whitespace().collect();
        if fields.len() < 2 {
            continue;
        }
        let code = fields[0];
        let rest = t[code.len()..].trim();
        let Some((layouts, desc)) = rest.split_once(':') else {
            continue;
        };
        let matched = layouts.split(',').any(|l| l.trim() == layout);
        if !matched {
            continue;
        }
        let mut m = std::collections::BTreeMap::new();
        m.insert("code".into(), code.to_string());
        m.insert("name".into(), desc.trim().to_string());
        out.push(m);
    }
    out
}

fn parse_xkb_layouts(path: &str) -> Vec<std::collections::BTreeMap<String, String>> {
    let Ok(f) = fs::File::open(path) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut in_block = false;
    for line in BufReader::new(f).lines().flatten() {
        let t = line.trim();
        if t.starts_with('!') {
            in_block = t == "! layout";
            continue;
        }
        if !in_block || t.is_empty() {
            continue;
        }
        let fields: Vec<&str> = t.split_whitespace().collect();
        if fields.len() < 2 {
            continue;
        }
        let code = fields[0];
        let name = t[code.len()..].trim();
        let mut m = std::collections::BTreeMap::new();
        m.insert("code".into(), code.to_string());
        m.insert("name".into(), name.to_string());
        out.push(m);
    }
    out
}
