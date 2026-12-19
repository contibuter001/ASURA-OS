//! Per-app parsers for config import.

use crate::import::{
    capitalize, describe_exec, find_config, norm_combo, toren_shipped, ConflictMine, ConflictToren,
    ScanApp, ScanConflict, ScanItem,
};
use crate::import_types::WindowRule;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Default)]
pub struct ImportBind {
    pub raw: String,
    pub combo: String,
    pub norm: String,
    pub dispatcher: String,
    pub action: String,
    pub value: String,
    pub ingestable: bool,
    pub desc: String,
    pub native: String,
}

#[derive(Clone, Debug, Default)]
pub struct ImportRule {
    pub raw: String,
    pub rule: WindowRule,
}

#[derive(Clone, Debug, Default)]
pub struct RawLine {
    pub kind: String,
    pub raw: String,
    pub conf: String,
}

#[derive(Clone, Debug, Default)]
pub struct HyprScan {
    pub binds: Vec<ImportBind>,
    pub rules: Vec<ImportRule>,
    pub raws: Vec<RawLine>,
}

pub fn parse_hyprland(src: &str) -> (Vec<ScanItem>, HyprScan) {
    let vars = collect_vars(src);
    let mut items = Vec::new();
    let mut hs = HyprScan::default();
    let mut section: Vec<String> = Vec::new();

    for raw in src.split('\n') {
        let line = strip_inline_comment(raw);
        let t = line.trim();
        if t.is_empty() {
            continue;
        }
        if t.ends_with('{') && !t.contains('=') {
            section.push(t.trim_end_matches('{').trim().to_string());
            continue;
        }
        if t == "}" {
            section.pop();
            continue;
        }
        let Some((key, mut val)) = split_kv(t) else {
            continue;
        };
        val = subst_vars(&val, &vars);
        let lkey = key.to_ascii_lowercase();
        let origin = raw.trim().to_string();
        if key.starts_with('$') {
            continue;
        }

        if is_bind_keyword(&lkey) {
            let mut b = parse_bind(&val, &origin);
            b.native = format!("{key} = {val}");
            items.push(ScanItem {
                kind: "bind".into(),
                raw: origin,
                combo: b.combo.clone(),
                dispatcher: b.dispatcher.clone(),
                ingestable: b.ingestable,
            });
            hs.binds.push(b);
        } else if lkey == "windowrule" || lkey == "windowrulev2" {
            let r = parse_window_rule(&val, &origin);
            hs.rules.push(r);
            items.push(ScanItem {
                kind: "windowrule".into(),
                raw: origin,
                ingestable: true,
                ..ScanItem::default()
            });
        } else if lkey == "monitor" {
            hs.raws.push(RawLine {
                kind: "monitor".into(),
                raw: origin.clone(),
                conf: format!("{key} = {val}"),
            });
            items.push(ScanItem {
                kind: "monitor".into(),
                raw: origin,
                ingestable: false,
                ..ScanItem::default()
            });
        } else if lkey == "env" || lkey == "envd" {
            hs.raws.push(RawLine {
                kind: "env".into(),
                raw: origin.clone(),
                conf: format!("{key} = {val}"),
            });
            items.push(ScanItem {
                kind: "env".into(),
                raw: origin,
                ingestable: false,
                ..ScanItem::default()
            });
        } else if is_exec_keyword(&lkey) {
            hs.raws.push(RawLine {
                kind: "exec".into(),
                raw: origin.clone(),
                conf: format!("{key} = {val}"),
            });
            items.push(ScanItem {
                kind: "exec".into(),
                raw: origin,
                ingestable: false,
                ..ScanItem::default()
            });
        } else {
            let mut path = section.clone();
            path.extend(split_colon_path(&key));
            hs.raws.push(RawLine {
                kind: "setting".into(),
                raw: origin.clone(),
                conf: format!("{} = {val}", path.join(":")),
            });
            items.push(ScanItem {
                kind: "setting".into(),
                raw: origin,
                ingestable: false,
                ..ScanItem::default()
            });
        }
    }
    (items, hs)
}

fn parse_bind(val: &str, raw: &str) -> ImportBind {
    let f = split_n_comma_trim(val, 4);
    let mut b = ImportBind {
        raw: raw.to_string(),
        ..ImportBind::default()
    };
    let mods = f.first().cloned().unwrap_or_default();
    let key_name = f.get(1).cloned().unwrap_or_default();
    let disp = f.get(2).cloned().unwrap_or_default();
    let args = f.get(3).cloned().unwrap_or_default();
    let mut toks: Vec<String> = mods
        .split_whitespace()
        .map(|m| m.to_ascii_uppercase())
        .collect();
    if !key_name.is_empty() {
        toks.push(key_name);
    }
    b.combo = toks.join(" + ");
    b.norm = norm_combo(&b.combo);
    b.dispatcher = disp.clone();

    match disp.to_ascii_lowercase().as_str() {
        "exec" => {
            b.action = "exec".into();
            b.value = args.clone();
            b.ingestable = true;
            b.desc = capitalize(&describe_exec(&args));
        }
        "killactive" | "close" => {
            b.action = "close".into();
            b.ingestable = true;
            b.desc = "Close window".into();
        }
        "fullscreen" => {
            b.action = "fullscreen".into();
            b.ingestable = true;
            b.desc = "Fullscreen".into();
        }
        "togglefloating" => {
            b.action = "togglefloating".into();
            b.ingestable = true;
            b.desc = "Toggle floating".into();
        }
        _ => {
            b.action = disp.to_ascii_lowercase();
            b.value = args.clone();
            b.ingestable = false;
            b.desc = capitalize(format!("{disp} {args}").trim());
        }
    }
    b
}

fn parse_window_rule(val: &str, raw: &str) -> ImportRule {
    let f = split_comma_trim(val);
    let mut r = WindowRule::default();
    if let Some(first) = f.first() {
        let toks: Vec<&str> = first.split_whitespace().collect();
        if let Some(action) = toks.first() {
            r.action = action.to_ascii_lowercase();
            if toks.len() > 1 {
                r.value = rule_value(&r.action, &toks[1..]);
            }
        }
    }
    for spec in f.iter().skip(1) {
        if let Some(rest) = spec.strip_prefix("class:") {
            r.class = rest.to_string();
        } else if let Some(rest) = spec.strip_prefix("title:") {
            r.title = rest.to_string();
        } else if !spec.contains(':') && r.class.is_empty() {
            r.class = spec.clone();
        }
    }
    ImportRule {
        raw: raw.to_string(),
        rule: r,
    }
}

fn rule_value(action: &str, toks: &[&str]) -> String {
    match action {
        "size" => toks.join("x"),
        "move" => toks.join(" "),
        _ => toks.first().copied().unwrap_or("").to_string(),
    }
}

fn split_colon_path(key: &str) -> Vec<String> {
    key.split(':')
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .map(|s| s.to_string())
        .collect()
}

pub fn hypr_conflicts(binds: &[ImportBind]) -> Vec<ScanConflict> {
    let shipped = toren_shipped();
    let mut seen: HashMap<String, ImportBind> = HashMap::new();
    let mut done: HashSet<String> = HashSet::new();
    let mut out = Vec::new();
    for b in binds {
        let n = b.norm.clone();
        if n.is_empty() || done.contains(&n) {
            continue;
        }
        if let Some(si) = shipped.get(&n) {
            out.push(ScanConflict {
                combo: b.combo.clone(),
                norm: n.clone(),
                toren: ConflictToren {
                    action: si.action.clone(),
                    desc: si.desc.clone(),
                },
                mine: ConflictMine {
                    raw: b.raw.clone(),
                    desc: b.desc.clone(),
                },
                kind: "shipped".into(),
            });
            done.insert(n);
            continue;
        }
        if let Some(first) = seen.get(&n) {
            out.push(ScanConflict {
                combo: b.combo.clone(),
                norm: n.clone(),
                toren: ConflictToren {
                    action: first.action.clone(),
                    desc: first.desc.clone(),
                },
                mine: ConflictMine {
                    raw: b.raw.clone(),
                    desc: b.desc.clone(),
                },
                kind: "duplicate".into(),
            });
            done.insert(n);
            continue;
        }
        seen.insert(n, b.clone());
    }
    out.sort_by(|a, b| a.norm.cmp(&b.norm));
    out
}

pub fn scan_hyprland(source: &str) -> Option<ScanApp> {
    let path = find_config(source, "hypr", "hyprland.conf")?;
    let b = fs::read_to_string(&path).ok()?;
    let (items, hs) = parse_hyprland(&b);
    Some(ScanApp {
        id: "hyprland".into(),
        name: "Hyprland".into(),
        present: true,
        path: Path::new(&path)
            .parent()
            .map(|p| p.display().to_string())
            .unwrap_or_default(),
        tier: "deep".into(),
        summary: format!(
            "{} keybinds, {} window rules, {} settings",
            hs.binds.len(),
            hs.rules.len(),
            hs.raws.len()
        ),
        items,
        conflicts: hypr_conflicts(&hs.binds),
    })
}

pub fn scan_kitty(source: &str) -> Option<ScanApp> {
    let path = find_config(source, "kitty", "kitty.conf")?;
    let b = fs::read_to_string(&path).unwrap_or_default();
    let items = conf_setting_items(&b, "#");
    Some(ScanApp {
        id: "kitty".into(),
        name: "kitty".into(),
        present: true,
        path: Path::new(&path)
            .parent()
            .map(|p| p.display().to_string())
            .unwrap_or_default(),
        tier: "layer".into(),
        summary: format!("{} settings", items.len()),
        items,
        conflicts: Vec::new(),
    })
}

pub fn scan_fish(source: &str) -> Option<ScanApp> {
    let path = find_config(source, "fish", "config.fish")?;
    let dir = Path::new(&path)
        .parent()
        .map(|p| p.to_path_buf())
        .unwrap_or_else(|| PathBuf::from("."));
    let mut items = vec![ScanItem {
        kind: "file".into(),
        raw: "config.fish".into(),
        ingestable: false,
        ..ScanItem::default()
    }];
    let mut extra = 0;
    for sub in ["functions", "conf.d"] {
        if let Ok(entries) = fs::read_dir(dir.join(sub)) {
            for e in entries.flatten() {
                if e.path().is_dir() {
                    continue;
                }
                items.push(ScanItem {
                    kind: "file".into(),
                    raw: format!("{sub}/{}", e.file_name().to_string_lossy()),
                    ingestable: false,
                    ..ScanItem::default()
                });
                extra += 1;
            }
        }
    }
    let summary = if extra > 0 {
        format!("config.fish, {extra} extra files")
    } else {
        "config.fish".into()
    };
    Some(ScanApp {
        id: "fish".into(),
        name: "fish".into(),
        present: true,
        path: dir.display().to_string(),
        tier: "layer".into(),
        summary,
        items,
        conflicts: Vec::new(),
    })
}

pub fn scan_fastfetch(source: &str) -> Option<ScanApp> {
    let path = find_config(source, "fastfetch", "config.jsonc")?;
    Some(ScanApp {
        id: "fastfetch".into(),
        name: "fastfetch".into(),
        present: true,
        path: Path::new(&path)
            .parent()
            .map(|p| p.display().to_string())
            .unwrap_or_default(),
        tier: "layer".into(),
        summary: "fastfetch config".into(),
        items: vec![ScanItem {
            kind: "file".into(),
            raw: "config.jsonc".into(),
            ingestable: false,
            ..ScanItem::default()
        }],
        conflicts: Vec::new(),
    })
}

pub fn scan_generic(source: &str) -> Vec<ScanApp> {
    let known = ["hypr", "kitty", "fish", "fastfetch"];
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for root in [PathBuf::from(source), Path::new(source).join(".config")] {
        let Ok(entries) = fs::read_dir(&root) else {
            continue;
        };
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if !e.path().is_dir()
                || known.contains(&name.as_str())
                || name.starts_with('.')
                || seen.contains(&name)
            {
                continue;
            }
            let files = list_regular_files(&e.path());
            if files.is_empty() {
                continue;
            }
            seen.insert(name.clone());
            let items = files
                .iter()
                .map(|f| ScanItem {
                    kind: "file".into(),
                    raw: f.clone(),
                    ingestable: false,
                    ..ScanItem::default()
                })
                .collect::<Vec<_>>();
            out.push(ScanApp {
                id: name.clone(),
                name,
                present: true,
                path: e.path().display().to_string(),
                tier: "drop".into(),
                summary: format!("{} files", files.len()),
                items,
                conflicts: Vec::new(),
            });
        }
    }
    out.sort_by(|a, b| a.id.cmp(&b.id));
    out
}

fn conf_setting_items(src: &str, comment: &str) -> Vec<ScanItem> {
    let mut items = Vec::new();
    for line in src.split('\n') {
        let t = line.trim();
        if t.is_empty() || t.starts_with(comment) {
            continue;
        }
        items.push(ScanItem {
            kind: "setting".into(),
            raw: t.to_string(),
            ingestable: false,
            ..ScanItem::default()
        });
    }
    items
}

fn list_regular_files(dir: &Path) -> Vec<String> {
    let mut out = Vec::new();
    fn walk(base: &Path, dir: &Path, out: &mut Vec<String>) {
        let Ok(entries) = fs::read_dir(dir) else {
            return;
        };
        for e in entries.flatten() {
            let p = e.path();
            if p.is_dir() {
                walk(base, &p, out);
            } else if let Ok(rel) = p.strip_prefix(base) {
                out.push(rel.display().to_string());
            }
        }
    }
    walk(dir, dir, &mut out);
    out.sort();
    out
}

fn collect_vars(src: &str) -> HashMap<String, String> {
    let mut vars = HashMap::new();
    for line in src.split('\n') {
        let t = strip_inline_comment(line);
        let t = t.trim();
        if !t.starts_with('$') {
            continue;
        }
        if let Some((k, v)) = split_kv(t) {
            vars.insert(k, v);
        }
    }
    vars
}

fn subst_vars(s: &str, vars: &HashMap<String, String>) -> String {
    if vars.is_empty() {
        return s.to_string();
    }
    let mut names: Vec<&String> = vars.keys().collect();
    names.sort_by(|a, b| b.len().cmp(&a.len()));
    let mut out = s.to_string();
    for n in names {
        out = out.replace(n, &vars[n]);
    }
    out
}

fn strip_inline_comment(line: &str) -> String {
    let mut in_s = false;
    let mut in_d = false;
    for (i, r) in line.char_indices() {
        match r {
            '\'' if !in_d => in_s = !in_s,
            '"' if !in_s => in_d = !in_d,
            '#' if !in_s && !in_d => return line[..i].to_string(),
            _ => {}
        }
    }
    line.to_string()
}

fn split_kv(t: &str) -> Option<(String, String)> {
    let i = t.find('=')?;
    Some((t[..i].trim().to_string(), t[i + 1..].trim().to_string()))
}

fn split_comma_trim(s: &str) -> Vec<String> {
    s.split(',').map(|p| p.trim().to_string()).collect()
}

fn split_n_comma_trim(s: &str, n: usize) -> Vec<String> {
    s.splitn(n, ',').map(|p| p.trim().to_string()).collect()
}

fn is_bind_keyword(lkey: &str) -> bool {
    let Some(rest) = lkey.strip_prefix("bind") else {
        return false;
    };
    rest.chars().all(|r| "lrenmtispd".contains(r))
}

fn is_exec_keyword(lkey: &str) -> bool {
    matches!(lkey, "exec" | "exec-once" | "execr" | "exec-shutdown")
}
