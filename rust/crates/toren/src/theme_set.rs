//! Named looks: `toren theme set/new/remove/export/import`.

use std::fs::{self, File};
use std::io::{self, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use flate2::Compression;
use serde::{Deserialize, Serialize};

use crate::app::app_title_from_id;
use crate::flags::{new_flags, parse_flags};
use crate::helpers::{home_dir, run_user_hooks, EXIT_FAIL, EXIT_OK, EXIT_USAGE};
use crate::plugin_env::plugin_xdg;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct NamedTheme {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub wallpaper: String,
    #[serde(default)]
    pub mode: String,
    #[serde(default)]
    pub scheme: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub accent: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub yours: bool,
    #[serde(skip)]
    pub user_dir: String,
}

struct ThemePaths {
    catalog: String,
    wallpapers: String,
    switcher: String,
}

static THEME_PATHS: Mutex<Option<ThemePaths>> = Mutex::new(None);
static SWITCHER_STUB: Mutex<bool> = Mutex::new(false);
static SWITCHER_CALLS: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn theme_paths() -> ThemePaths {
    let guard = THEME_PATHS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(p) = guard.as_ref() {
        return ThemePaths {
            catalog: p.catalog.clone(),
            wallpapers: p.wallpapers.clone(),
            switcher: p.switcher.clone(),
        };
    }
    ThemePaths {
        catalog: "/usr/share/toren/shell-desktop/toren/themes.json".into(),
        wallpapers: "/usr/share/toren/backgrounds".into(),
        switcher: "/usr/share/toren/shell-desktop/scripts/colors/switchwall.sh".into(),
    }
}

pub fn set_theme_paths(catalog: &str, wallpapers: &str) {
    let mut guard = THEME_PATHS.lock().unwrap_or_else(|e| e.into_inner());
    *guard = Some(ThemePaths {
        catalog: catalog.to_string(),
        wallpapers: wallpapers.to_string(),
        switcher: "/usr/share/toren/shell-desktop/scripts/colors/switchwall.sh".into(),
    });
}

pub fn reset_theme_paths() {
    *THEME_PATHS.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

pub fn stub_theme_switcher(on: bool) {
    *SWITCHER_STUB.lock().unwrap_or_else(|e| e.into_inner()) = on;
    SWITCHER_CALLS.lock().unwrap_or_else(|e| e.into_inner()).clear();
}

pub fn theme_switcher_calls() -> Vec<String> {
    SWITCHER_CALLS.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

fn theme_run_switcher(args: &[&str]) -> Result<(), String> {
    if *SWITCHER_STUB.lock().unwrap_or_else(|e| e.into_inner()) {
        SWITCHER_CALLS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(args.join(" "));
        return Ok(());
    }
    let switcher = theme_paths().switcher;
    let status = std::process::Command::new(&switcher)
        .args(args)
        .status()
        .map_err(|e| e.to_string())?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("exit {}", status.code().unwrap_or(1)))
    }
}

fn theme_name_ok(name: &str) -> bool {
    !name.is_empty() && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

fn accent_ok(accent: &str) -> bool {
    accent.len() == 7
        && accent.starts_with('#')
        && accent[1..].chars().all(|c| c.is_ascii_hexdigit())
}

fn scheme_ok(scheme: &str) -> bool {
    matches!(
        scheme,
        "scheme-content"
            | "scheme-expressive"
            | "scheme-fidelity"
            | "scheme-fruit-salad"
            | "scheme-monochrome"
            | "scheme-neutral"
            | "scheme-rainbow"
            | "scheme-tonal-spot"
    )
}

pub fn user_themes_dir() -> String {
    Path::new(&plugin_xdg("XDG_CONFIG_HOME", ".config"))
        .join("toren/themes")
        .to_string_lossy()
        .into()
}

pub fn load_named_themes(path: &str) -> Result<Vec<NamedTheme>, String> {
    let body = fs::read(path).map_err(|e| e.to_string())?;
    let doc: serde_json::Value = serde_json::from_slice(&body).map_err(|e| format!("{path}: {e}"))?;
    let themes = doc
        .get("themes")
        .cloned()
        .unwrap_or(serde_json::Value::Array(vec![]));
    serde_json::from_value(themes).map_err(|e| format!("{path}: {e}"))
}

pub fn load_user_themes() -> Result<Vec<NamedTheme>, String> {
    let dir = user_themes_dir();
    let mut matches = Vec::new();
    if let Ok(entries) = fs::read_dir(&dir) {
        for entry in entries.flatten() {
            let meta = entry.path().join("theme.json");
            if meta.is_file() {
                matches.push(meta);
            }
        }
    }
    matches.sort();
    let mut out = Vec::new();
    for p in matches {
        let body = fs::read(&p).map_err(|e| format!("{}: {e}", p.display()))?;
        let mut th: NamedTheme =
            serde_json::from_slice(&body).map_err(|e| format!("{}: {e}", p.display()))?;
        let dir = p.parent().unwrap_or(Path::new(".")).to_path_buf();
        if th.name.is_empty() {
            th.name = dir
                .file_name()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default();
        }
        if th.title.is_empty() {
            th.title = app_title_from_id(&th.name);
        }
        th.user_dir = dir.to_string_lossy().into();
        th.yours = true;
        out.push(th);
    }
    Ok(out)
}

pub fn load_merged_themes() -> Result<Vec<NamedTheme>, String> {
    let paths = theme_paths();
    let mut shipped = Vec::new();
    if !paths.catalog.is_empty() {
        match load_named_themes(&paths.catalog) {
            Ok(t) => shipped = t,
            Err(err) if !Path::new(&paths.catalog).exists() => {
                let _ = err;
            }
            Err(err) => return Err(err),
        }
    }
    let user = load_user_themes()?;
    if shipped.is_empty() && user.is_empty() && !paths.catalog.is_empty() && !Path::new(&paths.catalog).exists()
    {
        return Err(format!("{}: No such file or directory", paths.catalog));
    }
    let mut out = Vec::new();
    let mut index = std::collections::HashMap::new();
    for t in shipped {
        index.insert(t.name.clone(), out.len());
        out.push(t);
    }
    for u in user {
        if let Some(&pos) = index.get(&u.name) {
            out[pos] = u;
        } else {
            index.insert(u.name.clone(), out.len());
            out.push(u);
        }
    }
    Ok(out)
}

pub fn theme_resolve_wallpaper(t: &NamedTheme) -> String {
    if !t.user_dir.is_empty() {
        return Path::new(&t.user_dir).join(&t.wallpaper).to_string_lossy().into();
    }
    Path::new(&theme_paths().wallpapers)
        .join(&t.wallpaper)
        .to_string_lossy()
        .into()
}

pub fn validate_named_theme(t: &NamedTheme) -> Result<(), String> {
    if t.name.is_empty() || !theme_name_ok(&t.name) {
        return Err(format!(
            "name {:?} must be lowercase letters, digits and dashes",
            t.name
        ));
    }
    if t.mode != "dark" && t.mode != "light" {
        return Err(format!("{}: mode {:?} is not dark or light", t.name, t.mode));
    }
    if !scheme_ok(&t.scheme) {
        return Err(format!(
            "{}: scheme {:?} is not one matugen knows",
            t.name, t.scheme
        ));
    }
    if !t.accent.is_empty() && !accent_ok(&t.accent) {
        return Err(format!("{}: accent {:?} is not #rrggbb", t.name, t.accent));
    }
    if t.wallpaper.is_empty()
        || t.wallpaper == "."
        || t.wallpaper == ".."
        || t.wallpaper.contains('/')
        || t.wallpaper.contains('\\')
    {
        return Err(format!(
            "{}: wallpaper {:?} must be a file name beside theme.json or in backgrounds",
            t.name, t.wallpaper
        ));
    }
    Ok(())
}

pub fn validate_look_picture(path: &str) -> Result<(), String> {
    let meta = fs::metadata(path).map_err(|e| format!("picture {path}: {e}"))?;
    if !meta.is_file() {
        return Err(format!("picture {path} is not a regular file"));
    }
    if meta.len() == 0 {
        return Err(format!("picture {path} is empty"));
    }
    let mut file = File::open(path).map_err(|e| format!("picture {path}: {e}"))?;
    let mut hdr = [0u8; 16];
    let n = file.read(&mut hdr).map_err(|e| format!("picture {path}: {e}"))?;
    if n >= 12 && &hdr[..4] == b"RIFF" && &hdr[8..12] == b"WEBP" {
        return Ok(());
    }
    if n >= 8 && &hdr[..8] == b"\x89PNG\r\n\x1a\n" {
        let decoder = png::Decoder::new(BufReader::new(
            File::open(path).map_err(|e| e.to_string())?,
        ));
        decoder
            .read_info()
            .map_err(|e| format!("picture {path} is not a readable image: {e}"))?;
        return Ok(());
    }
    if n >= 3 && hdr[0] == 0xFF && hdr[1] == 0xD8 && hdr[2] == 0xFF {
        return Ok(());
    }
    if n >= 6 && (&hdr[..6] == b"GIF87a" || &hdr[..6] == b"GIF89a") {
        return Ok(());
    }
    Err(format!("picture {path} is not a readable image"))
}

pub fn validate_named_look(t: &NamedTheme, wall_dir: &str) -> Result<(), String> {
    validate_named_theme(t)?;
    validate_look_picture(&Path::new(wall_dir).join(&t.wallpaper).to_string_lossy())
}

pub fn theme_state_file() -> String {
    let base = std::env::var("XDG_STATE_HOME").unwrap_or_else(|_| {
        Path::new(&home_dir())
            .join(".local/state")
            .to_string_lossy()
            .into()
    });
    Path::new(&base).join("toren/theme").to_string_lossy().into()
}

pub fn theme_list_looks(w: &mut dyn Write) -> i32 {
    let themes = match load_merged_themes() {
        Ok(t) => t,
        Err(err) => {
            eprintln!("toren theme list: {err}");
            return EXIT_FAIL;
        }
    };
    let current = fs::read_to_string(theme_state_file())
        .map(|s| s.trim().to_string())
        .unwrap_or_default();
    let _ = writeln!(w, "Looks for the desktop (toren theme set NAME):");
    for t in themes {
        let mark = if t.name == current { "*" } else { " " };
        let tag = if t.yours { " (yours)" } else { "" };
        let _ = writeln!(w, "{mark} {:<14} {:<5} {}{tag}", t.name, t.mode, t.wallpaper);
    }
    EXIT_OK
}

pub fn theme_set(args: &[String]) -> i32 {
    let themes = match load_merged_themes() {
        Ok(t) => t,
        Err(err) => {
            eprintln!("toren theme set: {err}");
            return EXIT_FAIL;
        }
    };
    if args.is_empty() {
        return theme_list_looks(&mut io::stdout());
    }
    if args.len() > 1 {
        eprintln!("usage: toren theme set [NAME]");
        return EXIT_USAGE;
    }
    let Some(chosen) = themes.iter().find(|t| t.name == args[0]) else {
        let names: Vec<_> = themes.iter().map(|t| t.name.as_str()).collect();
        eprintln!(
            "toren theme set: no look {:?}; one of: {}",
            args[0],
            names.join(", ")
        );
        return EXIT_USAGE;
    };
    if let Err(err) = validate_named_theme(chosen) {
        eprintln!("toren theme set: {err}");
        return EXIT_FAIL;
    }
    let wall = theme_resolve_wallpaper(chosen);
    if fs::metadata(&wall).is_err() {
        eprintln!("toren theme set: the wallpaper {wall} is not installed");
        return EXIT_FAIL;
    }
    if let Err(err) = theme_run_switcher(&["--image", &wall, "--mode", &chosen.mode, "--type", &chosen.scheme])
    {
        eprintln!("toren theme set: applying the wallpaper and colours: {err}");
        return EXIT_FAIL;
    }
    if !chosen.accent.is_empty() {
        if let Err(err) = theme_run_switcher(&[
            "--noswitch",
            "--color",
            &chosen.accent,
            "--mode",
            &chosen.mode,
            "--type",
            &chosen.scheme,
        ]) {
            eprintln!("toren theme set: applying the accent colour: {err}");
            return EXIT_FAIL;
        }
    }
    let state = theme_state_file();
    let _ = fs::create_dir_all(Path::new(&state).parent().unwrap_or(Path::new(".")));
    let _ = fs::write(&state, format!("{}\n", chosen.name));
    println!(
        "look: {} ({}, {}). The desktop, terminal, btop and GTK apps follow; open apps may need a restart.",
        chosen.title, chosen.mode, chosen.wallpaper
    );
    run_user_hooks(
        "post-theme",
        &[
            ("ASURA_THEME_NAME", &chosen.name),
            ("ASURA_THEME_WALLPAPER", &chosen.wallpaper),
            ("ASURA_THEME_MODE", &chosen.mode),
            ("ASURA_THEME_SCHEME", &chosen.scheme),
            ("ASURA_THEME_ACCENT", &chosen.accent),
        ],
    );
    EXIT_OK
}

const THEME_NEW_USAGE: &str = "Usage: toren theme new <name> --from <image> [flags]\n\nCreates a user look in ~/.config/toren/themes/<name>/theme.json and copies the\nimage next to it. User looks override shipped looks on a name clash.\n\n  --from PATH      source wallpaper image (PNG, JPEG, GIF, or WebP)\n  --mode M         dark (default) or light\n  --scheme S       Material scheme (default: scheme-tonal-spot)\n  --accent HEX     optional fixed #RRGGBB accent colour\n  --title T        display title (default: title-cased <name>)\n  --force          overwrite an existing user look with this name\n  --dry-run        validate and print what would be written without writing\n";

pub fn theme_new(args: &[String]) -> i32 {
    if args.len() == 1 && (args[0] == "-h" || args[0] == "--help") {
        print!("{THEME_NEW_USAGE}");
        return EXIT_OK;
    }
    let mut set = new_flags();
    set.string("from", "");
    set.string("mode", "dark");
    set.string("scheme", "scheme-tonal-spot");
    set.string("accent", "");
    set.string("title", "");
    set.bool("force", false);
    set.bool("dry-run", false);
    let positional = match parse_flags(&mut set, args) {
        Ok(p) => p,
        Err(_) => {
            eprint!("{THEME_NEW_USAGE}");
            return EXIT_USAGE;
        }
    };
    if positional.len() != 1 || set.get_string("from").trim().is_empty() {
        eprint!("{THEME_NEW_USAGE}");
        return EXIT_USAGE;
    }
    let name = positional[0].clone();
    let mut scheme_val = set.get_string("scheme").trim().to_string();
    if !scheme_val.is_empty() && !scheme_val.starts_with("scheme-") && scheme_ok(&format!("scheme-{scheme_val}"))
    {
        scheme_val = format!("scheme-{scheme_val}");
    }
    let from_path = set.get_string("from").trim().to_string();
    if let Err(err) = validate_look_picture(&from_path) {
        eprintln!("toren theme new: {err}");
        return EXIT_FAIL;
    }
    let mut display_title = set.get_string("title").trim().to_string();
    if display_title.is_empty() {
        display_title = app_title_from_id(&name);
    }
    let wallpaper = Path::new(&from_path)
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let th = NamedTheme {
        name: name.clone(),
        title: display_title,
        wallpaper: wallpaper.clone(),
        mode: set.get_string("mode").trim().to_string(),
        scheme: scheme_val,
        accent: set.get_string("accent").trim().to_string(),
        yours: false,
        user_dir: String::new(),
    };
    if let Err(err) = validate_named_theme(&th) {
        eprintln!("toren theme new: {err}");
        return EXIT_USAGE;
    }
    let dir = Path::new(&user_themes_dir()).join(&name);
    let meta_path = dir.join("theme.json");
    let dest_img = dir.join(&th.wallpaper);
    if !set.get_bool("force") && meta_path.exists() {
        eprintln!(
            "toren theme new: {} already exists (pass --force to overwrite)",
            meta_path.display()
        );
        return EXIT_FAIL;
    }
    let mut raw = serde_json::to_vec_pretty(&th).unwrap_or_default();
    raw.push(b'\n');
    if set.get_bool("dry-run") {
        println!("dry-run: would create look {name:?} ({})", th.title);
        println!("  would copy {from_path} -> {}", dest_img.display());
        println!("  would write {}", meta_path.display());
        return EXIT_OK;
    }
    if let Err(err) = fs::create_dir_all(&dir) {
        eprintln!("toren theme new: {err}");
        return EXIT_FAIL;
    }
    if let Err(err) = copy_theme_file(&from_path, &dest_img.to_string_lossy()) {
        eprintln!("toren theme new: {err}");
        return EXIT_FAIL;
    }
    if let Err(err) = fs::write(&meta_path, raw) {
        eprintln!("toren theme new: {err}");
        return EXIT_FAIL;
    }
    println!("created look {} ({}) in {}", th.name, th.title, dir.display());
    EXIT_OK
}

fn copy_theme_file(src: &str, dst: &str) -> io::Result<()> {
    let src_abs = fs::canonicalize(src).unwrap_or_else(|_| PathBuf::from(src));
    let dst_abs = PathBuf::from(dst);
    if src_abs == dst_abs {
        return Ok(());
    }
    fs::copy(src, dst)?;
    Ok(())
}

pub fn theme_remove(args: &[String]) -> i32 {
    if args.len() != 1 {
        eprintln!("usage: toren theme remove <name>");
        return EXIT_USAGE;
    }
    let name = &args[0];
    if !theme_name_ok(name) {
        eprintln!("toren theme remove: invalid look name {name:?}");
        return EXIT_USAGE;
    }
    let dir = Path::new(&user_themes_dir()).join(name);
    if !dir.join("theme.json").exists() {
        if let Ok(shipped) = load_named_themes(&theme_paths().catalog) {
            if shipped.iter().any(|s| s.name == *name) {
                eprintln!("toren theme remove: {name:?} is a shipped look and cannot be removed");
                return EXIT_FAIL;
            }
        }
        eprintln!(
            "toren theme remove: user look {name:?} not found under {}",
            user_themes_dir()
        );
        return EXIT_FAIL;
    }
    if let Err(err) = fs::remove_dir_all(&dir) {
        eprintln!("toren theme remove: {err}");
        return EXIT_FAIL;
    }
    println!("removed user look {name}");
    EXIT_OK
}

pub fn theme_export(args: &[String]) -> i32 {
    if args.len() != 2 {
        eprintln!("usage: toren theme export <name> <file.tar.gz>");
        return EXIT_USAGE;
    }
    let name = &args[0];
    let out_path = &args[1];
    let themes = match load_merged_themes() {
        Ok(t) => t,
        Err(err) => {
            eprintln!("toren theme export: {err}");
            return EXIT_FAIL;
        }
    };
    let Some(chosen) = themes.iter().find(|t| t.name == *name) else {
        eprintln!("toren theme export: no look {name:?}");
        return EXIT_FAIL;
    };
    let wall_path = theme_resolve_wallpaper(chosen);
    let wall_dir = Path::new(&wall_path)
        .parent()
        .unwrap_or(Path::new("."))
        .to_string_lossy();
    if let Err(err) = validate_named_look(chosen, &wall_dir) {
        eprintln!("toren theme export: {err}");
        return EXIT_FAIL;
    }
    let clean = NamedTheme {
        name: chosen.name.clone(),
        title: chosen.title.clone(),
        wallpaper: chosen.wallpaper.clone(),
        mode: chosen.mode.clone(),
        scheme: chosen.scheme.clone(),
        accent: chosen.accent.clone(),
        yours: false,
        user_dir: String::new(),
    };
    let mut meta = serde_json::to_vec_pretty(&clean).unwrap_or_default();
    meta.push(b'\n');
    let img = match fs::read(&wall_path) {
        Ok(b) => b,
        Err(err) => {
            eprintln!("toren theme export: {err}");
            return EXIT_FAIL;
        }
    };
    if let Some(parent) = Path::new(out_path).parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Err(err) = write_theme_archive(out_path, &chosen.name, &meta, &chosen.wallpaper, &img) {
        eprintln!("toren theme export: {err}");
        return EXIT_FAIL;
    }
    println!("exported look {} to {out_path}", chosen.name);
    EXIT_OK
}

fn write_theme_archive(
    out_path: &str,
    name: &str,
    meta: &[u8],
    wallpaper: &str,
    img: &[u8],
) -> io::Result<()> {
    let file = File::create(out_path)?;
    let mut gz = GzEncoder::new(file, Compression::default());
    write_tar_entry(&mut gz, &format!("{name}/theme.json"), meta)?;
    write_tar_entry(&mut gz, &format!("{name}/{wallpaper}"), img)?;
    gz.write_all(&[0u8; 1024])?;
    gz.finish()?;
    Ok(())
}

fn write_tar_entry(w: &mut impl Write, name: &str, data: &[u8]) -> io::Result<()> {
    let mut header = [0u8; 512];
    let name_bytes = name.as_bytes();
    let n = name_bytes.len().min(100);
    header[..n].copy_from_slice(&name_bytes[..n]);
    write_octal(&mut header[100..108], 0o644);
    write_octal(&mut header[108..116], 0);
    write_octal(&mut header[116..124], 0);
    write_octal(&mut header[124..136], data.len() as u64);
    write_octal(&mut header[136..148], 0);
    header[148..156].fill(b' ');
    header[156] = b'0';
    header[257..263].copy_from_slice(b"ustar\0");
    header[263..265].copy_from_slice(b"00");
    let sum: u32 = header.iter().map(|b| *b as u32).sum();
    write_octal(&mut header[148..156], sum as u64);
    header[155] = b' ';
    w.write_all(&header)?;
    w.write_all(data)?;
    let pad = (512 - (data.len() % 512)) % 512;
    if pad > 0 {
        w.write_all(&vec![0u8; pad])?;
    }
    Ok(())
}

fn write_octal(dst: &mut [u8], value: u64) {
    let width = dst.len().saturating_sub(1);
    let s = format!("{value:0width$o}");
    let bytes = s.as_bytes();
    let start = width.saturating_sub(bytes.len());
    dst[..width].fill(b'0');
    if bytes.len() <= width {
        dst[start..start + bytes.len()].copy_from_slice(bytes);
    }
    dst[width] = 0;
}

pub fn theme_import(args: &[String]) -> i32 {
    let mut set = new_flags();
    set.bool("force", false);
    let positional = match parse_flags(&mut set, args) {
        Ok(p) => p,
        Err(_) => return EXIT_USAGE,
    };
    if positional.len() != 1 {
        eprintln!("usage: toren theme import [--force] <file.tar.gz>");
        return EXIT_USAGE;
    }
    let file = match File::open(&positional[0]) {
        Ok(f) => f,
        Err(err) => {
            eprintln!("toren theme import: {err}");
            return EXIT_FAIL;
        }
    };
    let gz = GzDecoder::new(file);
    let tmp = match tempfile_dir() {
        Ok(d) => d,
        Err(err) => {
            eprintln!("toren theme import: {err}");
            return EXIT_FAIL;
        }
    };
    let result = import_from_tar(gz, &tmp, set.get_bool("force"));
    let _ = fs::remove_dir_all(&tmp);
    result
}

fn tempfile_dir() -> io::Result<PathBuf> {
    let dir = env_temp().join(format!(
        "toren-theme-import-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    fs::create_dir_all(&dir)?;
    Ok(dir)
}

fn env_temp() -> PathBuf {
    std::env::temp_dir()
}

fn import_from_tar(mut reader: impl Read, tmp: &Path, force: bool) -> i32 {
    const MAX: u64 = 64 << 20;
    let mut total = 0u64;
    let mut meta_path = None;
    loop {
        let mut header = [0u8; 512];
        match reader.read_exact(&mut header) {
            Ok(()) => {}
            Err(err) if err.kind() == io::ErrorKind::UnexpectedEof => break,
            Err(err) => {
                eprintln!("toren theme import: {err}");
                return EXIT_FAIL;
            }
        }
        if header.iter().all(|b| *b == 0) {
            break;
        }
        let name = tar_name(&header);
        let typeflag = header[156];
        let size = parse_octal(&header[124..136]).unwrap_or(0);
        if typeflag == b'5' {
            skip_tar_data(&mut reader, size);
            continue;
        }
        if typeflag != 0 && typeflag != b'0' {
            eprintln!("toren theme import: refusing non-regular entry {name:?}");
            return EXIT_FAIL;
        }
        let clean = name.replace('\\', "/");
        if clean.starts_with('/') || clean == ".." || clean.starts_with("../") {
            eprintln!("toren theme import: unsafe path {name:?}");
            return EXIT_FAIL;
        }
        let base = Path::new(&clean)
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        let dest = tmp.join(&base);
        if dest.exists() {
            eprintln!("toren theme import: duplicate archive entry {base:?}");
            return EXIT_FAIL;
        }
        if total + size > MAX {
            eprintln!("toren theme import: archive exceeds 64 MiB limit");
            return EXIT_FAIL;
        }
        let mut data = vec![0u8; size as usize];
        if reader.read_exact(&mut data).is_err() {
            eprintln!("toren theme import: truncated archive");
            return EXIT_FAIL;
        }
        let pad = (512 - (size as usize % 512)) % 512;
        if pad > 0 {
            let mut skip = vec![0u8; pad];
            let _ = reader.read_exact(&mut skip);
        }
        if let Err(err) = fs::write(&dest, &data) {
            eprintln!("toren theme import: {err}");
            return EXIT_FAIL;
        }
        total += size;
        if base == "theme.json" {
            meta_path = Some(dest);
        }
    }
    let Some(meta_path) = meta_path else {
        eprintln!("toren theme import: archive does not contain theme.json");
        return EXIT_FAIL;
    };
    let raw = match fs::read(&meta_path) {
        Ok(b) => b,
        Err(err) => {
            eprintln!("toren theme import: {err}");
            return EXIT_FAIL;
        }
    };
    let th: NamedTheme = match serde_json::from_slice(&raw) {
        Ok(t) => t,
        Err(err) => {
            eprintln!("toren theme import: invalid theme.json: {err}");
            return EXIT_FAIL;
        }
    };
    if let Err(err) = validate_named_look(&th, &tmp.to_string_lossy()) {
        eprintln!("toren theme import: {err}");
        return EXIT_FAIL;
    }
    let target_dir = Path::new(&user_themes_dir()).join(&th.name);
    let target_meta = target_dir.join("theme.json");
    if !force && target_meta.exists() {
        eprintln!(
            "toren theme import: user look {:?} already exists (pass --force to overwrite)",
            th.name
        );
        return EXIT_FAIL;
    }
    if let Err(err) = fs::create_dir_all(&target_dir) {
        eprintln!("toren theme import: {err}");
        return EXIT_FAIL;
    }
    let clean = NamedTheme {
        name: th.name.clone(),
        title: th.title.clone(),
        wallpaper: th.wallpaper.clone(),
        mode: th.mode.clone(),
        scheme: th.scheme.clone(),
        accent: th.accent.clone(),
        yours: false,
        user_dir: String::new(),
    };
    let mut clean_bytes = serde_json::to_vec_pretty(&clean).unwrap_or_default();
    clean_bytes.push(b'\n');
    if let Err(err) = copy_theme_file(
        &tmp.join(&th.wallpaper).to_string_lossy(),
        &target_dir.join(&th.wallpaper).to_string_lossy(),
    ) {
        eprintln!("toren theme import: {err}");
        return EXIT_FAIL;
    }
    if let Err(err) = fs::write(&target_meta, clean_bytes) {
        eprintln!("toren theme import: {err}");
        return EXIT_FAIL;
    }
    println!(
        "imported look {} ({}) to {}",
        th.name,
        th.title,
        target_dir.display()
    );
    EXIT_OK
}

fn tar_name(header: &[u8; 512]) -> String {
    let raw = &header[..100];
    let end = raw.iter().position(|b| *b == 0).unwrap_or(100);
    String::from_utf8_lossy(&raw[..end]).into_owned()
}

fn parse_octal(bytes: &[u8]) -> Option<u64> {
    let s = String::from_utf8_lossy(bytes);
    let trimmed = s.trim_matches(|c: char| c == '\0' || c == ' ');
    u64::from_str_radix(trimmed, 8).ok()
}

fn skip_tar_data(reader: &mut impl Read, size: u64) {
    let padded = size + ((512 - (size % 512)) % 512);
    let mut left = padded;
    let mut buf = [0u8; 512];
    while left > 0 {
        let n = left.min(512) as usize;
        if reader.read_exact(&mut buf[..n]).is_err() {
            break;
        }
        left -= n as u64;
    }
}
