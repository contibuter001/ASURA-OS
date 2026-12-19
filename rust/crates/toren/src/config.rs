//! `toren config` — read and write Toren's settings.

use std::env;
use std::path::Path;

use toren_hub::{export, pages, slug};
use toren_settings::{available, load, Catalogue, Ref};

use crate::helpers::{EXIT_FAIL, EXIT_OK, EXIT_USAGE};
use crate::ipc::notify_shell;
use crate::usage::CONFIG_USAGE;
use crate::values::config_values;

const SETTINGS_DIR: &str = "/usr/share/glib-2.0/schemas";

pub fn settings_catalogue(root: &str) -> Result<Catalogue, String> {
    let dir = Path::new(root).join(SETTINGS_DIR.trim_start_matches('/'));
    let dir = if root.is_empty() {
        SETTINGS_DIR.to_string()
    } else {
        dir.to_string_lossy().into()
    };
    if let Ok(catalogue) = load(&dir) {
        return Ok(catalogue);
    }
    let override_dir = env::var("ASURA_SCHEMA_DIR").unwrap_or_default();
    if override_dir.is_empty() {
        return Err(format!(
            "Toren's schemas are not installed in {dir}; install the toren package, or set ASURA_SCHEMA_DIR to a directory of org.toren.*.gschema.xml"
        ));
    }
    load(&override_dir).map_err(|e| format!("ASURA_SCHEMA_DIR={override_dir}: {e}"))
}

pub fn toren_config(args: &[String]) -> i32 {
    if args.is_empty() {
        eprint!("{CONFIG_USAGE}");
        return EXIT_USAGE;
    }
    let catalogue = match settings_catalogue("") {
        Ok(c) => c,
        Err(err) => {
            eprintln!("toren config: {err}");
            return EXIT_FAIL;
        }
    };
    match args[0].as_str() {
        "list" => config_list(&catalogue, &args[1..]),
        "get" => config_get(&catalogue, &args[1..]),
        "set" => config_set(&catalogue, &args[1..]),
        "reset" => config_reset(&catalogue, &args[1..]),
        "pages" => config_pages(),
        "export" => config_export(&catalogue),
        "values" => config_values(&catalogue),
        other => {
            eprintln!("toren config: unknown subcommand {other:?}");
            EXIT_USAGE
        }
    }
}

fn config_list(catalogue: &Catalogue, args: &[String]) -> i32 {
    let mut only = String::new();
    if args.len() == 2 && args[0] == "--page" {
        only = args[1].clone();
    } else if !args.is_empty() {
        eprintln!("toren config list: takes no arguments, or --page SLUG");
        return EXIT_USAGE;
    }

    let mut values = std::collections::HashMap::new();
    if available() {
        for reference in catalogue.refs() {
            if let Ok(value) = catalogue.get(&reference) {
                values.insert(format!("{} {}", reference.schema, reference.key), value);
            }
        }
    }

    let mut page = String::new();
    for reference in catalogue.refs() {
        let qualified = format!("{}.{}", reference.schema, reference.key);
        if !only.is_empty() {
            match slug(&qualified) {
                Some(found) if found == only => {}
                _ => continue,
            }
        }
        if !page.is_empty() && page != reference.schema {
            println!();
        }
        page = reference.schema.clone();

        let value = values
            .get(&format!("{} {}", reference.schema, reference.key))
            .cloned()
            .unwrap_or_else(|| "(default)".into());

        let Ok((key, schema)) = catalogue.lookup(&reference) else {
            continue;
        };
        print!("{:<34} {:<20} {}", reference.key, key.r#type, value);
        if !key.r#enum.is_empty() {
            print!("   {}", schema.nicks(&key.r#enum).join("|"));
        } else if key.has_range {
            print!("   {}..{}", key.min, key.max);
        }
        if let Some(s) = slug(&qualified) {
            print!("   [{s}]");
        }
        println!();
    }
    EXIT_OK
}

fn config_get(catalogue: &Catalogue, args: &[String]) -> i32 {
    if args.len() != 2 {
        eprintln!("toren config get: needs SCHEMA and KEY");
        return EXIT_USAGE;
    }
    let reference = Ref::new(&args[0], &args[1]);
    if !available() {
        eprintln!(
            "toren config: gsettings is not installed, so the current value cannot be read; the default is in the schema"
        );
        return EXIT_FAIL;
    }
    match catalogue.get(&reference) {
        Ok(value) => {
            println!("{value}");
            EXIT_OK
        }
        Err(err) => {
            eprintln!("toren config get: {err}");
            EXIT_FAIL
        }
    }
}

fn config_set(catalogue: &Catalogue, args: &[String]) -> i32 {
    if args.len() != 3 {
        eprintln!("toren config set: needs SCHEMA, KEY and VALUE");
        return EXIT_USAGE;
    }
    let reference = Ref::new(&args[0], &args[1]);
    let mut value = args[2].clone();

    if let Ok((key, schema)) = catalogue.lookup(&reference) {
        if !key.r#enum.is_empty() {
            if let Ok(number) = value.parse::<i64>() {
                if let Some(values) = schema.enums.get(&key.r#enum) {
                    for permitted in values {
                        if permitted.value == number {
                            value = permitted.nick.clone();
                            break;
                        }
                    }
                }
            }
        }
    }

    if let Err(err) = catalogue.validate_value(&reference, &value) {
        eprintln!("toren config set: {err}");
        return EXIT_FAIL;
    }
    if !available() {
        eprintln!("toren config: gsettings is not installed");
        return EXIT_FAIL;
    }
    if let Err(err) = catalogue.set(&reference, &value) {
        eprintln!("toren config set: {err}");
        return EXIT_FAIL;
    }
    notify_shell();
    if let Some(s) = slug(&format!("{}.{}", reference.schema, reference.key)) {
        println!("{reference} set. Visible in the Hub under {s:?}.");
    } else {
        println!("{reference} set.");
    }
    EXIT_OK
}

fn config_reset(catalogue: &Catalogue, args: &[String]) -> i32 {
    if args.len() != 2 {
        eprintln!("toren config reset: needs SCHEMA and KEY");
        return EXIT_USAGE;
    }
    let reference = Ref::new(&args[0], &args[1]);
    if !available() {
        eprintln!("toren config: gsettings is not installed");
        return EXIT_FAIL;
    }
    if let Err(err) = catalogue.reset(&reference) {
        eprintln!("toren config reset: {err}");
        return EXIT_FAIL;
    }
    println!("{reference} reset to its default.");
    EXIT_OK
}

fn config_export(catalogue: &Catalogue) -> i32 {
    let document = export(catalogue);
    match serde_json::to_string_pretty(&document) {
        Ok(body) => {
            println!("{body}");
            EXIT_OK
        }
        Err(err) => {
            eprintln!("toren config export: {err}");
            EXIT_FAIL
        }
    }
}

fn config_pages() -> i32 {
    println!("{:<12} {:<20} {}", "PAGE", "TITLE", "SETTINGS");
    for page in pages() {
        println!(
            "{:<12} {:<20} {}",
            page.slug,
            page.title,
            page.keys.join(", ")
        );
    }
    println!();
    println!("Every setting has a page and every page has a command.");
    EXIT_OK
}
