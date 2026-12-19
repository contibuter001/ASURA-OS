use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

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

fn better(a: &IconCand, b: &IconCand) -> bool {
    if a.tier != b.tier {
        return a.tier > b.tier;
    }
    if a.size != b.size {
        return a.size > b.size;
    }
    if a.svg != b.svg {
        return a.svg;
    }
    false
}

pub fn run_icons(args: &[String]) -> i32 {
    let idx = build_icon_index();
    if args.is_empty() {
        match serde_json::to_string(&idx) {
            Ok(b) => {
                println!("{b}");
                0
            }
            Err(e) => {
                eprintln!("toren-shell: icons: {e}");
                1
            }
        }
    } else {
        for name in args {
            println!("{}", resolve_icon_name(name, &idx));
        }
        0
    }
}

pub fn resolve_icon_name(name: &str, idx: &IconIndex) -> String {
    if name.is_empty() {
        return String::new();
    }
    if name.starts_with('/') {
        if Path::new(name).exists() {
            return name.to_string();
        }
        return String::new();
    }
    idx.icons.get(name).cloned().unwrap_or_default()
}

pub fn build_icon_index() -> IconIndex {
    build_index(&current_icon_theme(), &icon_roots(), "/usr/share/pixmaps")
}

pub fn build_index(theme: &str, roots: &[String], pixmaps_dir: &str) -> IconIndex {
    let chain = icon_theme_chain(theme, roots);
    let mut icons = HashMap::new();
    for t in &chain {
        let mut best: HashMap<String, IconCand> = HashMap::new();
        for root in roots {
            scan_theme_dir(&PathBuf::from(root).join(t), &mut best);
        }
        for (name, c) in best {
            icons.entry(name).or_insert(c.path);
        }
    }
    scan_pixmaps(pixmaps_dir, &mut icons);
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
            let s = String::from_utf8_lossy(&out.stdout)
                .trim()
                .trim_matches(|c| c == '\'' || c == '"')
                .to_string();
            if !s.is_empty() {
                return s;
            }
        }
    }
    let s = gtk_icon_theme_name();
    if !s.is_empty() {
        return s;
    }
    "hicolor".into()
}

fn gtk_icon_theme_name() -> String {
    let cfg = std::env::var("XDG_CONFIG_HOME").unwrap_or_else(|_| {
        PathBuf::from(std::env::var("HOME").unwrap_or_default())
            .join(".config")
            .to_string_lossy()
            .into_owned()
    });
    let Ok(data) = fs::read_to_string(PathBuf::from(cfg).join("gtk-3.0/settings.ini")) else {
        return String::new();
    };
    for line in data.lines() {
        let line = line.trim();
        if let Some(v) = line.strip_prefix("gtk-icon-theme-name") {
            let v = v.trim();
            if let Some(v) = v.strip_prefix('=') {
                return v.trim().trim_matches(|c| c == '\'' || c == '"').to_string();
            }
        }
    }
    String::new()
}

pub fn icon_roots() -> Vec<String> {
    let home = std::env::var("HOME").unwrap_or_default();
    let data_home = std::env::var("XDG_DATA_HOME").unwrap_or_else(|_| format!("{home}/.local/share"));
    let data_dirs =
        std::env::var("XDG_DATA_DIRS").unwrap_or_else(|_| "/usr/local/share:/usr/share".into());
    let mut roots = vec![
        format!("{data_home}/icons"),
        format!("{home}/.icons"),
    ];
    for d in data_dirs.split(':') {
        if !d.is_empty() {
            roots.push(format!("{d}/icons"));
        }
    }
    roots
}

pub fn icon_theme_chain(theme: &str, roots: &[String]) -> Vec<String> {
    let mut chain = Vec::new();
    let mut seen = HashSet::new();
    fn visit(
        t: &str,
        roots: &[String],
        chain: &mut Vec<String>,
        seen: &mut HashSet<String>,
    ) {
        if t.is_empty() || seen.contains(t) {
            return;
        }
        seen.insert(t.to_string());
        chain.push(t.to_string());
        for parent in theme_inherits(t, roots) {
            visit(&parent, roots, chain, seen);
        }
    }
    visit(theme, roots, &mut chain, &mut seen);
    if !seen.contains("hicolor") {
        chain.push("hicolor".into());
    }
    chain
}

fn theme_inherits(theme: &str, roots: &[String]) -> Vec<String> {
    for root in roots {
        let path = PathBuf::from(root).join(theme).join("index.theme");
        if let Ok(data) = fs::read(&path) {
            return parse_inherits(&data);
        }
    }
    Vec::new()
}

pub fn parse_inherits(data: &[u8]) -> Vec<String> {
    let text = String::from_utf8_lossy(data);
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
        if let Some(v) = line.strip_prefix("Inherits") {
            let v = v.trim();
            if let Some(v) = v.strip_prefix('=') {
                return v
                    .split(',')
                    .map(|p| p.trim().to_string())
                    .filter(|p| !p.is_empty())
                    .collect();
            }
        }
    }
    Vec::new()
}

fn scan_theme_dir(dir: &Path, best: &mut HashMap<String, IconCand>) {
    let mut seen = HashSet::new();
    fn walk(theme_dir: &Path, cur: &Path, best: &mut HashMap<String, IconCand>, seen: &mut HashSet<PathBuf>) {
        let key = fs::canonicalize(cur).unwrap_or_else(|_| cur.to_path_buf());
        if !seen.insert(key) {
            return;
        }
        let Ok(entries) = fs::read_dir(cur) else {
            return;
        };
        for e in entries.flatten() {
            let name = e.file_name();
            let name = name.to_string_lossy();
            let p = cur.join(e.file_name());
            if let Some((c, iname)) = classify_icon(theme_dir, &p, &name) {
                match best.get(&iname) {
                    Some(prev) if !better(&c, prev) => {}
                    _ => {
                        best.insert(iname, c);
                    }
                }
                continue;
            }
            let mut is_dir = e.path().is_dir();
            if e.file_type().map(|t| t.is_symlink()).unwrap_or(false) {
                match fs::metadata(&p) {
                    Ok(info) => is_dir = info.is_dir(),
                    Err(_) => continue,
                }
            }
            if is_dir {
                walk(theme_dir, &p, best, seen);
            }
        }
    }
    walk(dir, dir, best, &mut seen);
}

fn classify_icon(theme_dir: &Path, p: &Path, base: &str) -> Option<(IconCand, String)> {
    let ext = Path::new(base)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if ext != "svg" && ext != "png" && ext != "xpm" {
        return None;
    }
    let name = Path::new(base)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(base)
        .to_string();
    let rel = p.strip_prefix(theme_dir).ok()?;
    let comps: Vec<String> = rel
        .iter()
        .map(|c| c.to_string_lossy().into_owned())
        .collect();
    let svg = ext == "svg";
    let mut is_scalable = false;
    let mut is_symbolic = name.ends_with("-symbolic");
    let mut size = 0;
    if comps.len() > 1 {
        for c in &comps[..comps.len() - 1] {
            match c.as_str() {
                "scalable" => is_scalable = true,
                "symbolic" => is_symbolic = true,
                _ => {}
            }
            let s = parse_size_dir(c);
            if s > size {
                size = s;
            }
        }
    }
    let tier = if is_symbolic {
        1
    } else if is_scalable && svg {
        3
    } else {
        2
    };
    if is_scalable && size == 0 {
        size = 1 << 20;
    }
    Some((
        IconCand {
            path: p.to_string_lossy().into_owned(),
            tier,
            size,
            svg,
        },
        name,
    ))
}

pub fn parse_size_dir(name: &str) -> i32 {
    let mut name = name.to_string();
    let mut mult = 1;
    if let Some(i) = name.find('@') {
        let suffix = name[i + 1..].to_string();
        name = name[..i].to_string();
        if let Some(m) = suffix.strip_suffix('x') {
            if let Ok(n) = m.parse::<i32>() {
                if n > 0 {
                    mult = n;
                }
            }
        }
    }
    let end = name
        .chars()
        .take_while(|c| c.is_ascii_digit())
        .count();
    if end == 0 {
        return 0;
    }
    name[..end].parse::<i32>().unwrap_or(0) * mult
}

fn scan_pixmaps(dir: &str, icons: &mut HashMap<String, String>) {
    if dir.is_empty() {
        return;
    }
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
    for e in entries.flatten() {
        if e.path().is_dir() {
            continue;
        }
        let name = e.file_name().to_string_lossy().into_owned();
        let ext = Path::new(&name)
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let r = rank(&ext);
        if r == 0 {
            continue;
        }
        let stem = Path::new(&name)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or(&name)
            .to_string();
        match best.get(&stem) {
            Some((_, cur)) if r <= *cur => {}
            _ => {
                best.insert(stem, (e.path().to_string_lossy().into_owned(), r));
            }
        }
    }
    for (name, (path, _)) in best {
        icons.entry(name).or_insert(path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::temp_dir;
    use std::fs;

    fn touch(path: &Path) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, []).unwrap();
    }

    fn write_index_theme(root: &Path, theme: &str, inherits: &str) {
        let dir = root.join(theme);
        fs::create_dir_all(&dir).unwrap();
        let mut body = format!("[Icon Theme]\nName={theme}\n");
        if !inherits.is_empty() {
            body.push_str(&format!("Inherits={inherits}\n"));
        }
        fs::write(dir.join("index.theme"), body).unwrap();
    }

    #[test]
    fn parse_size_dir_cases() {
        let cases = [
            ("48", 48),
            ("48x48", 48),
            ("256x256", 256),
            ("512x512", 512),
            ("48x48@2x", 96),
            ("32@2x", 64),
            ("scalable", 0),
            ("symbolic", 0),
            ("apps", 0),
            ("", 0),
        ];
        for (inn, want) in cases {
            assert_eq!(parse_size_dir(inn), want, "{inn}");
        }
    }

    #[test]
    fn parse_inherits_icon_theme_section_only() {
        let data = b"[Icon Theme]\nName=X\nInherits=a,b, c\n\n[48x48/apps]\nSize=48\nInherits=ignored\n";
        assert_eq!(parse_inherits(data), vec!["a", "b", "c"]);
    }

    #[test]
    fn icon_theme_chain_inherits() {
        let root = temp_dir();
        write_index_theme(&root, "themeA", "themeB,themeC");
        write_index_theme(&root, "themeB", "themeC");
        write_index_theme(&root, "themeC", "hicolor");
        let got = icon_theme_chain("themeA", &[root.to_string_lossy().into_owned()]);
        assert_eq!(got, vec!["themeA", "themeB", "themeC", "hicolor"]);
    }

    #[test]
    fn size_preference_within_theme() {
        let root = temp_dir();
        write_index_theme(&root, "theme", "");
        let base = root.join("theme");
        touch(&base.join("16x16/apps/pref.png"));
        touch(&base.join("48x48/apps/pref.png"));
        touch(&base.join("scalable/apps/pref.svg"));
        touch(&base.join("symbolic/apps/pref.svg"));
        touch(&base.join("64x64/apps/raster.png"));
        touch(&base.join("48x48@2x/apps/raster.png"));
        let idx = build_index("theme", &[root.to_string_lossy().into_owned()], "");
        assert_eq!(
            idx.icons.get("pref").map(String::as_str),
            Some(base.join("scalable/apps/pref.svg").to_str().unwrap())
        );
        assert_eq!(
            idx.icons.get("raster").map(String::as_str),
            Some(base.join("48x48@2x/apps/raster.png").to_str().unwrap())
        );
    }

    #[test]
    fn first_theme_wins() {
        let root = temp_dir();
        write_index_theme(&root, "themeA", "themeB");
        write_index_theme(&root, "themeB", "");
        touch(&root.join("themeA/16x16/apps/dup.png"));
        touch(&root.join("themeB/scalable/apps/dup.svg"));
        let idx = build_index("themeA", &[root.to_string_lossy().into_owned()], "");
        assert_eq!(
            idx.icons.get("dup").map(String::as_str),
            Some(root.join("themeA/16x16/apps/dup.png").to_str().unwrap())
        );
    }

    #[test]
    fn earlier_root_wins() {
        let user = temp_dir();
        let sys = temp_dir();
        write_index_theme(&user, "theme", "");
        write_index_theme(&sys, "theme", "");
        touch(&user.join("theme/scalable/apps/app.svg"));
        touch(&sys.join("theme/scalable/apps/app.svg"));
        let idx = build_index(
            "theme",
            &[
                user.to_string_lossy().into_owned(),
                sys.to_string_lossy().into_owned(),
            ],
            "",
        );
        assert_eq!(
            idx.icons.get("app").map(String::as_str),
            Some(user.join("theme/scalable/apps/app.svg").to_str().unwrap())
        );
    }

    #[test]
    fn pixmaps_fallback() {
        let root = temp_dir();
        let pix = temp_dir();
        write_index_theme(&root, "theme", "");
        touch(&root.join("theme/scalable/apps/themed.svg"));
        touch(&pix.join("themed.png"));
        touch(&pix.join("only.png"));
        touch(&pix.join("only.svg"));
        touch(&pix.join("only.xpm"));
        let idx = build_index(
            "theme",
            &[root.to_string_lossy().into_owned()],
            pix.to_str().unwrap(),
        );
        assert_eq!(
            idx.icons.get("themed").map(String::as_str),
            Some(root.join("theme/scalable/apps/themed.svg").to_str().unwrap())
        );
        assert_eq!(
            idx.icons.get("only").map(String::as_str),
            Some(pix.join("only.svg").to_str().unwrap())
        );
    }

    #[test]
    fn symbolic_naming() {
        let root = temp_dir();
        write_index_theme(&root, "theme", "");
        let base = root.join("theme");
        touch(&base.join("scalable/apps/go-home.svg"));
        touch(&base.join("scalable/apps/go-home-symbolic.svg"));
        let idx = build_index("theme", &[root.to_string_lossy().into_owned()], "");
        assert_eq!(
            idx.icons.get("go-home").map(String::as_str),
            Some(base.join("scalable/apps/go-home.svg").to_str().unwrap())
        );
        assert!(idx.icons.contains_key("go-home-symbolic"));
    }

    #[test]
    fn resolve_icon_name_cases() {
        let dir = temp_dir();
        let real = dir.join("real.svg");
        touch(&real);
        let mut icons = HashMap::new();
        icons.insert(
            "kitty".into(),
            "/usr/share/icons/hicolor/scalable/apps/kitty.svg".into(),
        );
        let idx = IconIndex {
            theme: String::new(),
            chain: vec![],
            icons,
        };
        assert_eq!(resolve_icon_name(real.to_str().unwrap(), &idx), real.to_str().unwrap());
        assert_eq!(resolve_icon_name("/no/such/icon.svg", &idx), "");
        assert_eq!(
            resolve_icon_name("kitty", &idx),
            "/usr/share/icons/hicolor/scalable/apps/kitty.svg"
        );
        assert_eq!(resolve_icon_name("nope", &idx), "");
        assert_eq!(resolve_icon_name("", &idx), "");
    }
}
