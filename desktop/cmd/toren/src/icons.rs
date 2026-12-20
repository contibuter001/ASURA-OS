//! `toren icons` — resolve icon names to files.

use std::collections::{HashMap, HashSet};
use std::env;
use std::fs;
use std::path::Path;
use std::process::Command;

use serde::Serialize;

use crate::helpers::{home_dir, xdg_data_dirs, EXIT_FAIL, EXIT_OK};
use crate::usage::ICONS_USAGE;

const ICON_TARGET_SIZE: i32 = 256;

#[derive(Clone, Debug, Serialize)]
pub struct IconIndex {
    pub theme: String,
    pub chain: Vec<String>,
    pub icons: HashMap<String, String>,
}

#[derive(Clone, Debug)]
struct IconCand {
    path: String,
    tier: i32,
    size: i32,
    svg: bool,
}

fn icon_size_fit(size: i32) -> i32 {
    if size >= ICON_TARGET_SIZE {
        (1 << 30) - size
    } else {
        size
    }
}

fn icon_better(a: &IconCand, b: &IconCand) -> bool {
    if a.tier != b.tier {
        return a.tier > b.tier;
    }
    let (fa, fb) = (icon_size_fit(a.size), icon_size_fit(b.size));
    if fa != fb {
        return fa > fb;
    }
    a.svg && !b.svg
}

pub fn toren_icons(args: &[String]) -> i32 {
    if args.len() == 1 && (args[0] == "-h" || args[0] == "--help") {
        print!("{ICONS_USAGE}");
        return EXIT_OK;
    }
    let index = build_icon_index();
    if args.is_empty() {
        match serde_json::to_string(&index) {
            Ok(encoded) => {
                println!("{encoded}");
                EXIT_OK
            }
            Err(err) => {
                eprintln!("toren icons: {err}");
                EXIT_FAIL
            }
        }
    } else {
        for name in args {
            println!("{}", resolve_icon_name(name, &index));
        }
        EXIT_OK
    }
}

pub fn resolve_icon_name(name: &str, index: &IconIndex) -> String {
    if name.is_empty() {
        return String::new();
    }
    if name.starts_with('/') {
        if Path::new(name).is_file() {
            return name.to_string();
        }
        return String::new();
    }
    index.icons.get(name).cloned().unwrap_or_default()
}

pub fn build_icon_index() -> IconIndex {
    let mut pixmaps = Vec::new();
    for dir in xdg_data_dirs() {
        pixmaps.push(Path::new(&dir).join("pixmaps").to_string_lossy().into());
    }
    build_icon_index_from(&current_icon_theme(), &icon_roots(), &pixmaps)
}

pub fn build_icon_index_from(theme: &str, roots: &[String], pixmaps: &[String]) -> IconIndex {
    let chain = icon_theme_chain(theme, roots);
    let mut icons = HashMap::new();
    for name in &chain {
        let mut best = HashMap::new();
        for root in roots {
            scan_icon_theme_dir(&Path::new(root).join(name).to_string_lossy(), &mut best);
        }
        for (icon, cand) in best {
            icons.entry(icon).or_insert(cand.path);
        }
    }
    for dir in pixmaps {
        scan_icon_pixmaps(dir, &mut icons);
    }
    IconIndex {
        theme: theme.to_string(),
        chain,
        icons,
    }
}

fn current_icon_theme() -> String {
    if let Ok(out) = Command::new("gsettings")
        .args(["get", "org.gnome.desktop.interface", "icon-theme"])
        .output()
    {
        if out.status.success() {
            let name = String::from_utf8_lossy(&out.stdout)
                .trim()
                .trim_matches(|c| c == '\'' || c == '"')
                .to_string();
            if !name.is_empty() {
                return name;
            }
        }
    }
    for version in ["gtk-4.0", "gtk-3.0"] {
        let name = gtk_settings_icon_theme(version);
        if !name.is_empty() {
            return name;
        }
    }
    String::new()
}

pub fn gtk_settings_icon_theme(version: &str) -> String {
    let config = env::var("XDG_CONFIG_HOME").unwrap_or_else(|_| {
        Path::new(&home_dir()).join(".config").to_string_lossy().into()
    });
    let Ok(body) = fs::read_to_string(Path::new(&config).join(version).join("settings.ini")) else {
        return String::new();
    };
    for line in body.lines() {
        let line = line.trim();
        if let Some((key, value)) = line.split_once('=') {
            if key.trim() == "gtk-icon-theme-name" {
                return value.trim().trim_matches(|c| c == '\'' || c == '"').to_string();
            }
        }
    }
    String::new()
}

fn icon_roots() -> Vec<String> {
    let mut roots = Vec::new();
    for (i, dir) in xdg_data_dirs().into_iter().enumerate() {
        roots.push(Path::new(&dir).join("icons").to_string_lossy().into());
        if i == 0 {
            let home = home_dir();
            if !home.is_empty() {
                roots.push(Path::new(&home).join(".icons").to_string_lossy().into());
            }
        }
    }
    roots
}

pub fn icon_theme_chain(theme: &str, roots: &[String]) -> Vec<String> {
    let mut chain = Vec::new();
    let mut seen = HashSet::new();
    seen.insert("hicolor".to_string());
    fn visit(name: &str, roots: &[String], chain: &mut Vec<String>, seen: &mut HashSet<String>) {
        if name.is_empty() || !seen.insert(name.to_string()) {
            return;
        }
        chain.push(name.to_string());
        for parent in icon_theme_inherits(name, roots) {
            visit(&parent, roots, chain, seen);
        }
    }
    visit(theme, roots, &mut chain, &mut seen);
    if !seen.contains("Adwaita") && icon_theme_installed("Adwaita", roots) {
        visit("Adwaita", roots, &mut chain, &mut seen);
    }
    chain.push("hicolor".into());
    chain
}

fn icon_theme_installed(theme: &str, roots: &[String]) -> bool {
    roots
        .iter()
        .any(|root| Path::new(root).join(theme).join("index.theme").is_file())
}

fn icon_theme_inherits(theme: &str, roots: &[String]) -> Vec<String> {
    for root in roots {
        if let Ok(body) = fs::read(Path::new(root).join(theme).join("index.theme")) {
            return parse_icon_inherits(&body);
        }
    }
    Vec::new()
}

pub fn parse_icon_inherits(body: &[u8]) -> Vec<String> {
    let text = String::from_utf8_lossy(body);
    let mut section = String::new();
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') && line.ends_with(']') {
            section = line[1..line.len() - 1].to_string();
            continue;
        }
        if section != "Icon Theme" {
            continue;
        }
        if let Some((key, value)) = line.split_once('=') {
            if key.trim() != "Inherits" {
                continue;
            }
            return value
                .split(',')
                .map(|p| p.trim().to_string())
                .filter(|p| !p.is_empty())
                .collect();
        }
    }
    Vec::new()
}

fn scan_icon_theme_dir(dir: &str, best: &mut HashMap<String, IconCand>) {
    let mut seen = HashSet::new();
    fn walk(current: &str, theme_dir: &str, best: &mut HashMap<String, IconCand>, seen: &mut HashSet<String>) {
        let key = fs::canonicalize(current)
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_else(|_| current.to_string());
        if !seen.insert(key) {
            return;
        }
        let Ok(entries) = fs::read_dir(current) else {
            return;
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let path = Path::new(current).join(&name);
            let path_s = path.to_string_lossy().into_owned();
            if let Some((cand, icon)) = classify_icon_file(theme_dir, &path_s, &name) {
                match best.get(&icon) {
                    Some(prior) if !icon_better(&cand, prior) => {}
                    _ => {
                        best.insert(icon, cand);
                    }
                }
                continue;
            }
            let mut is_dir = entry.file_type().map(|t| t.is_dir()).unwrap_or(false);
            if entry.file_type().map(|t| t.is_symlink()).unwrap_or(false) {
                match fs::metadata(&path) {
                    Ok(info) => is_dir = info.is_dir(),
                    Err(_) => continue,
                }
            }
            if is_dir {
                walk(&path_s, theme_dir, best, seen);
            }
        }
    }
    walk(dir, dir, best, &mut seen);
}

fn classify_icon_file(theme_dir: &str, path: &str, base: &str) -> Option<(IconCand, String)> {
    let ext = Path::new(base)
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if ext != "svg" && ext != "png" && ext != "xpm" {
        return None;
    }
    let name = Path::new(base)
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let rel = Path::new(path).strip_prefix(theme_dir).ok()?;
    let parts: Vec<String> = rel
        .to_string_lossy()
        .replace('\\', "/")
        .split('/')
        .map(|s| s.to_string())
        .collect();
    let svg = ext == "svg";
    let mut scalable = false;
    let mut symbolic = name.ends_with("-symbolic");
    let mut size = 0;
    if parts.len() > 1 {
        for part in &parts[..parts.len() - 1] {
            if part == "scalable" {
                scalable = true;
            }
            if part == "symbolic" {
                symbolic = true;
            }
            let n = parse_icon_size_dir(part);
            if n > size {
                size = n;
            }
        }
    }
    let mut tier = 2;
    if symbolic {
        tier = 1;
    } else if scalable && svg {
        tier = 3;
    }
    if scalable && size == 0 {
        size = 1 << 20;
    }
    Some((
        IconCand {
            path: path.to_string(),
            tier,
            size,
            svg,
        },
        name,
    ))
}

pub fn parse_icon_size_dir(name: &str) -> i32 {
    let mut name = name.to_string();
    let mut multiple = 1;
    if let Some(at) = name.find('@') {
        let suffix = name[at + 1..].to_string();
        name = name[..at].to_string();
        if let Some(factor) = suffix.strip_suffix('x') {
            if let Ok(n) = factor.parse::<i32>() {
                if n > 0 {
                    multiple = n;
                }
            }
        }
    }
    let end = name.chars().take_while(|c| c.is_ascii_digit()).count();
    if end == 0 {
        return 0;
    }
    name[..end].parse::<i32>().unwrap_or(0) * multiple
}

fn scan_icon_pixmaps(dir: &str, icons: &mut HashMap<String, String>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let rank = |ext: &str| match ext {
        "svg" => 3,
        "png" => 2,
        "xpm" => 1,
        _ => 0,
    };
    let mut best: HashMap<String, (String, i32)> = HashMap::new();
    for entry in entries.flatten() {
        if entry.path().is_dir() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        let ext = Path::new(&name)
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let r = rank(&ext);
        if r == 0 {
            continue;
        }
        let stem = Path::new(&name)
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        match best.get(&stem) {
            Some((_, cur)) if r <= *cur => {}
            _ => {
                best.insert(stem, (entry.path().to_string_lossy().into(), r));
            }
        }
    }
    for (name, (path, _)) in best {
        icons.entry(name).or_insert(path);
    }
}
