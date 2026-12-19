//! `toren binds` — keybinding catalogue as JSON.

use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::flags::{new_flags, parse_flags};
use crate::helpers::{EXIT_FAIL, EXIT_OK, EXIT_USAGE};
use crate::usage::BINDS_USAGE;

const BINDS_PATH: &str = "/usr/share/toren/session/binds.json";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Alternate {
    pub chord: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub argument: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Bind {
    pub id: String,
    pub category: String,
    pub label: String,
    pub chord: String,
    pub kind: String,
    pub action: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub argument: String,
    #[serde(default, skip_serializing_if = "String::is_empty", rename = "releaseAction")]
    pub release_action: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub also: Vec<Alternate>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Category {
    pub id: String,
    pub label: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct Catalogue {
    pub categories: Vec<Category>,
    pub binds: Vec<Bind>,
}

pub fn load_catalogue(path: &str) -> Result<Catalogue, String> {
    let data = fs::read(path).map_err(|e| e.to_string())?;
    serde_json::from_slice(&data).map_err(|e| format!("the catalogue is not readable: {e}"))
}

pub fn binds_catalogue(root: &str) -> Result<Catalogue, String> {
    let path = Path::new(root).join(BINDS_PATH.trim_start_matches('/'));
    let path = if root.is_empty() {
        BINDS_PATH.to_string()
    } else {
        path.to_string_lossy().into()
    };
    if let Ok(catalogue) = load_catalogue(&path) {
        return Ok(catalogue);
    }
    let override_path = std::env::var("ASURA_BINDS").unwrap_or_default();
    if override_path.is_empty() {
        return Err(format!(
            "the keybinding catalogue is not installed in {path}; install the toren package, or set ASURA_BINDS to the catalogue's path"
        ));
    }
    load_catalogue(&override_path).map_err(|e| format!("ASURA_BINDS={override_path}: {e}"))
}

pub fn toren_binds(args: &[String]) -> i32 {
    let mut set = new_flags();
    set.string("root", "");
    if parse_flags(&mut set, args).is_err() {
        eprint!("{BINDS_USAGE}");
        return EXIT_USAGE;
    }
    match binds_catalogue(&set.get_string("root")) {
        Err(err) => {
            eprintln!("toren binds: {err}");
            EXIT_FAIL
        }
        Ok(catalogue) => match serde_json::to_string_pretty(&catalogue) {
            Ok(body) => {
                println!("{body}");
                EXIT_OK
            }
            Err(err) => {
                eprintln!("toren binds: {err}");
                EXIT_FAIL
            }
        },
    }
}
