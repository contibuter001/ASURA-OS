//! Undo a config import from its backup manifest.

use crate::desktop::{apply_desktop, clear_generated_config, desktop_store_path};
use crate::error::{err, Result};
use crate::import::{ImportManifest, UndoResult};
use crate::import_apply::rel_paths;
use crate::util::{atomic_write, config_home};
use std::fs;
use std::path::PathBuf;

fn backups_dir() -> PathBuf {
    config_home().join("toren").join("import-backups")
}

pub fn undo_import(ts: &str) -> Result<UndoResult> {
    let base = backups_dir();
    let ts = if ts.is_empty() {
        latest_import(&base)?
    } else {
        ts.to_string()
    };
    let dir = base.join(&ts);
    let mb = fs::read(dir.join("manifest.json"))
        .map_err(|e| err(format!("no import to undo for {ts:?}: {e}")))?;
    let man: ImportManifest =
        serde_json::from_slice(&mb).map_err(|e| err(format!("parse manifest: {e}")))?;

    let mut restored = Vec::new();
    for f in &man.files {
        if !f.backup.is_empty() {
            let data = fs::read(&f.backup).map_err(|e| err(format!("read backup {}: {e}", f.backup)))?;
            atomic_write(&f.path, &data, 0o644)?;
        } else if let Err(e) = fs::remove_file(&f.path) {
            if e.kind() != std::io::ErrorKind::NotFound {
                return Err(err(format!("remove {}: {e}", f.path)));
            }
        }
        restored.push(f.path.clone());
    }
    if desktop_store_path().exists() {
        let _ = apply_desktop();
    } else {
        clear_generated_config();
    }
    Ok(UndoResult {
        ts: man.ts,
        restored: rel_paths(&restored),
    })
}

fn latest_import(base: &PathBuf) -> Result<String> {
    let entries = fs::read_dir(base).map_err(|_| err("no imports to undo"))?;
    let mut stamps = Vec::new();
    for e in entries.flatten() {
        if !e.path().is_dir() {
            continue;
        }
        if base.join(e.file_name()).join("manifest.json").exists() {
            stamps.push(e.file_name().to_string_lossy().into_owned());
        }
    }
    if stamps.is_empty() {
        return Err(err("no imports to undo"));
    }
    stamps.sort();
    Ok(stamps.pop().unwrap())
}
