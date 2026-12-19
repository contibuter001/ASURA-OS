//! `toren theme` — generate, render, list, and check palettes.

use std::env;
use std::fs;
use std::path::Path;

use toren_theme::{
    check_roles, extract, generate, load, render, shell_colors, write, Colour, Options,
    DEFAULT_SCHEME,
};

use crate::flags::{new_flags, parse_flags};
use crate::helpers::{home_dir, EXIT_FAIL, EXIT_OK, EXIT_USAGE};
use crate::theme_set::{theme_export, theme_import, theme_list_looks, theme_new, theme_remove, theme_set};
use crate::usage::{RENDER_USAGE, THEME_USAGE};

pub fn toren_theme(args: &[String]) -> i32 {
    if args.is_empty() {
        eprint!("{THEME_USAGE}");
        return EXIT_USAGE;
    }
    match args[0].as_str() {
        "set" => theme_set(&args[1..]),
        "new" => theme_new(&args[1..]),
        "remove" => theme_remove(&args[1..]),
        "export" => theme_export(&args[1..]),
        "import" => theme_import(&args[1..]),
        "generate" => theme_generate(&args[1..]),
        "render" => theme_render(&args[1..]),
        "current" => theme_current(),
        "list" => theme_list(&args[1..]),
        "check" => theme_check(),
        other => {
            eprintln!("toren theme: unknown subcommand {other:?}");
            EXIT_USAGE
        }
    }
}

pub fn theme_output_path() -> String {
    if let Ok(dir) = env::var("XDG_CACHE_HOME") {
        if !dir.is_empty() {
            return Path::new(&dir).join("toren/colors.json").to_string_lossy().into();
        }
    }
    let home = home_dir();
    if home.is_empty() {
        return env::temp_dir()
            .join("toren-colors.json")
            .to_string_lossy()
            .into();
    }
    Path::new(&home)
        .join(".cache/toren/colors.json")
        .to_string_lossy()
        .into()
}

fn theme_generate(args: &[String]) -> i32 {
    let mut set = new_flags();
    set.string("image", "");
    set.string("mode", "smart");
    set.string("scheme", DEFAULT_SCHEME);
    set.float("contrast", 0.0);
    set.float("lightness-dark", 0.0);
    set.float("lightness-light", 0.0);
    set.int("source-color-index", 0);
    set.bool("json", false);
    set.string("prefer", "");
    set.bool("dry-run", false);
    let positional = match parse_flags(&mut set, args) {
        Ok(p) => p,
        Err(_) => return EXIT_USAGE,
    };
    let mut path = set.get_string("image");
    let mut rest = positional;
    if path.is_empty() && rest.len() == 1 {
        path = rest.remove(0);
    }
    if path.is_empty() || !rest.is_empty() {
        eprintln!("toren theme generate: needs one image");
        return EXIT_USAGE;
    }

    let palette = match extract(&path) {
        Ok(p) => p,
        Err(err) => {
            eprintln!("toren theme: {err}");
            return EXIT_FAIL;
        }
    };
    let mode = set.get_string("mode");
    let dark = match mode.as_str() {
        "dark" => true,
        "light" => false,
        "smart" => palette.is_dark(),
        other => {
            eprintln!("toren theme generate: --mode is dark, light or smart, not {other:?}");
            return EXIT_USAGE;
        }
    };
    if palette.ranked.is_empty() {
        eprintln!("toren theme: no colours in {path}");
        return EXIT_FAIL;
    }
    let index = set.get_int("source-color-index") as usize;
    let seed = palette.ranked[index.min(palette.ranked.len() - 1)];
    let generated = match generate(
        seed,
        Options {
            scheme: set.get_string("scheme"),
            contrast: set.get_float("contrast"),
            lightness_dark: set.get_float("lightness-dark"),
            lightness_light: set.get_float("lightness-light"),
        },
    ) {
        Ok(g) => g,
        Err(err) => {
            eprintln!("toren theme generate: {err}");
            return EXIT_USAGE;
        }
    };

    if set.get_bool("json") {
        match serde_json::to_string_pretty(&generated.matugen(dark)) {
            Ok(body) => {
                println!("{body}");
                return EXIT_OK;
            }
            Err(err) => {
                eprintln!("toren theme: {err}");
                return EXIT_FAIL;
            }
        }
    }

    let out = theme_output_path();
    if let Err(err) = write(&out, &shell_colors(&generated.flat(dark))) {
        eprintln!("toren theme: {err}");
        return EXIT_FAIL;
    }
    let tones = Path::new(&out)
        .parent()
        .unwrap_or(Path::new("."))
        .join("tones.json");
    if let Err(err) = write(&tones, &generated.tones()) {
        eprintln!("toren theme: {err}");
        return EXIT_FAIL;
    }
    let mode_name = if dark { "dark" } else { "light" };
    println!(
        "from      {}  ({}, {}, seed {})",
        palette.source,
        mode_name,
        generated.name,
        seed.hex()
    );
    if let Ok(roles) = load(&out) {
        print_roles(&roles);
    }
    println!("\nwritten to {out}");
    EXIT_OK
}

fn theme_render(args: &[String]) -> i32 {
    let mut set = new_flags();
    set.string("c", "");
    set.string("config", "");
    set.string("palette", "");
    let mut positional = match parse_flags(&mut set, args) {
        Ok(p) => p,
        Err(_) => return EXIT_USAGE,
    };
    let mut config = set.get_string("config");
    if config.is_empty() {
        config = set.get_string("c");
    }
    if !positional.is_empty() && positional[0] == "json" {
        positional.remove(0);
    }
    let mut carrier_path = set.get_string("palette");
    if carrier_path.is_empty() && positional.len() == 1 {
        carrier_path = positional.remove(0);
    }
    if config.is_empty() || carrier_path.is_empty() || !positional.is_empty() {
        eprint!("{RENDER_USAGE}");
        return EXIT_USAGE;
    }
    let body = match fs::read(&carrier_path) {
        Ok(b) => b,
        Err(err) => {
            eprintln!("toren theme render: {err}");
            return EXIT_FAIL;
        }
    };
    let carrier: serde_json::Value = match serde_json::from_slice(&body) {
        Ok(v) => v,
        Err(err) => {
            eprintln!("toren theme render: {carrier_path}: {err}");
            return EXIT_FAIL;
        }
    };
    let (done, err) = render(&config, &carrier);
    for r in done {
        println!("{:<14} {:<22} {}", r.block, r.status, r.dest);
    }
    if let Some(err) = err {
        eprintln!("toren theme render: {err}");
        return EXIT_FAIL;
    }
    EXIT_OK
}

fn theme_current() -> i32 {
    let path = theme_output_path();
    match load(&path) {
        Ok(roles) => {
            print_roles(&roles);
            EXIT_OK
        }
        Err(err) => {
            eprintln!("toren theme current: {err}");
            eprintln!("  no palette has been generated yet; run `toren theme generate IMAGE`");
            EXIT_FAIL
        }
    }
}

fn theme_check() -> i32 {
    let path = theme_output_path();
    let roles = match load(&path) {
        Ok(r) => r,
        Err(err) => {
            eprintln!("toren theme check: {err}");
            return EXIT_FAIL;
        }
    };
    let problems = check_roles(&roles.into_iter().collect());
    if !problems.is_empty() {
        eprintln!("toren theme check: {} problem(s):", problems.len());
        for problem in problems {
            eprintln!("  {problem}");
        }
        return EXIT_FAIL;
    }
    println!("palette in {path} is readable at every pair");
    EXIT_OK
}

fn theme_list(args: &[String]) -> i32 {
    if args.is_empty() {
        return theme_list_looks(&mut std::io::stdout());
    }
    if args.len() > 1 {
        eprintln!("toren theme list: takes at most one directory");
        return EXIT_USAGE;
    }
    let dir = &args[0];
    let entries = match fs::read_dir(dir) {
        Ok(e) => e,
        Err(err) => {
            eprintln!("toren theme list: {err}");
            return EXIT_FAIL;
        }
    };
    let mut found = 0;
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
        if !matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "webp") {
            continue;
        }
        let path = Path::new(dir).join(&name);
        match extract(&path) {
            Err(err) => {
                eprintln!("  {name:<20} {err}");
            }
            Ok(palette) => {
                found += 1;
                let mut status = "ok".to_string();
                let problems = palette.check();
                if !problems.is_empty() {
                    status = format!("UNREADABLE ({})", problems.len());
                }
                println!(
                    "  {name:<20} accent {}  bg {}  text {}  lum {:.2}  {status}",
                    palette.accent.hex(),
                    palette.background.hex(),
                    palette.text.hex(),
                    palette.luminance
                );
            }
        }
    }
    if found == 0 {
        eprintln!("toren theme list: no images in {dir}");
        return EXIT_FAIL;
    }
    EXIT_OK
}

fn print_roles(roles: &std::collections::HashMap<String, Colour>) {
    for name in [
        "surface",
        "onSurface",
        "onSurfaceVariant",
        "primary",
        "onPrimary",
        "secondary",
        "tertiary",
        "outline",
        "error",
    ] {
        let hex = roles.get(name).map(|c| c.hex()).unwrap_or_default();
        println!("{name:<18} {hex}");
    }
}
