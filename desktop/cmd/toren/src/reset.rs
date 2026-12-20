//! `toren reset` — drop user edits or restore desktop defaults.

use std::fs;
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use toren_overlay::{hand_to_owner, materialize, reset, Paths};
use walkdir::WalkDir;

use crate::flags::{new_flags, parse_flags};
use crate::helpers::{home_dir, EXIT_FAIL, EXIT_OK, EXIT_USAGE};
use crate::status::overlay_paths;

pub const RESET_USAGE: &str = r#"Usage: toren reset <path> [flags]
       toren reset --desktop [flags]
       toren reset --restore BACKUP [flags]

Drops user edits and restores defaults.

  <path>              drop one user edit and restore that file from the base
  --desktop           reset desktop configuration back to Toren defaults (desktop config.json,
                      Hyprland user files, shell state), backing up current files to a dated folder
  --restore BACKUP    restore a previous desktop configuration backup byte-for-byte
  --root DIR          operate on a tree under this directory
"#;

fn resolve_user_home(root: &str) -> String {
    if !root.is_empty() {
        return root.to_string();
    }
    let home = home_dir();
    if home.is_empty() {
        "/".into()
    } else {
        home
    }
}

fn copy_file(src: &Path, dst: &Path) -> io::Result<()> {
    if let Some(parent) = dst.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::copy(src, dst)?;
    if let Ok(meta) = fs::metadata(src) {
        let _ = fs::set_permissions(dst, fs::Permissions::from_mode(meta.permissions().mode()));
    }
    Ok(())
}

fn copy_tree(src: &Path, dst: &Path, skip: &str) -> io::Result<()> {
    for entry in WalkDir::new(src).into_iter().flatten() {
        let path = entry.path();
        if !skip.is_empty()
            && (path == Path::new(skip) || path.starts_with(Path::new(skip)))
        {
            continue;
        }
        let rel = path.strip_prefix(src).unwrap_or(path);
        let target = dst.join(rel);
        if entry.file_type().is_dir() {
            fs::create_dir_all(&target)?;
        } else {
            copy_file(path, &target)?;
        }
    }
    Ok(())
}

fn utc_stamp() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let t = secs as libc::time_t;
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    unsafe { libc::gmtime_r(&t, &mut tm) };
    format!(
        "{:04}{:02}{:02}-{:02}{:02}{:02}",
        tm.tm_year + 1900,
        tm.tm_mon + 1,
        tm.tm_mday,
        tm.tm_hour,
        tm.tm_min,
        tm.tm_sec
    )
}

fn reset_desktop_config(root: &str, paths: &Paths) -> i32 {
    let home = resolve_user_home(root);
    let state_dir = Path::new(&home).join(".local/state/toren");
    let backups_base = state_dir.join("backups");
    let backup_dir = backups_base.join(format!("desktop-{}", utc_stamp()));
    if let Err(err) = fs::create_dir_all(&backup_dir) {
        eprintln!("toren reset: failed to create backup dir: {err}");
        return EXIT_FAIL;
    }
    let targets = [
        ".config/toren/desktop",
        ".config/toren/hyprland",
        ".config/toren/user_edits",
        ".local/state/toren",
        ".local/state/quickshell",
    ];
    for rel in targets {
        let src = Path::new(&home).join(rel);
        if !src.exists() {
            continue;
        }
        let dst = backup_dir.join(rel);
        let skip = if rel == ".local/state/toren" {
            backups_base.to_string_lossy().into_owned()
        } else {
            String::new()
        };
        if let Err(err) = copy_tree(&src, &dst, &skip) {
            eprintln!("toren reset: failed to backup {rel}: {err}");
            return EXIT_FAIL;
        }
    }
    let _ = fs::remove_dir_all(Path::new(&home).join(".config/toren/desktop"));
    let _ = fs::remove_dir_all(Path::new(&home).join(".config/toren/hyprland"));
    let _ = fs::remove_dir_all(Path::new(&home).join(".config/toren/user_edits"));
    let _ = fs::remove_dir_all(Path::new(&home).join(".local/state/quickshell"));
    if let Ok(entries) = fs::read_dir(&state_dir) {
        for e in entries.flatten() {
            if e.file_name() == "backups" {
                continue;
            }
            let _ = fs::remove_dir_all(e.path());
            let _ = fs::remove_file(e.path());
        }
    }
    let _ = materialize(paths);
    if let Err(err) = hand_to_owner(paths) {
        eprintln!("toren reset: {err}");
    }
    println!("desktop configuration backed up to {}", backup_dir.display());
    println!("desktop configuration reset to ASURA defaults");
    EXIT_OK
}

fn restore_desktop_backup(backup_dir: &str, root: &str, paths: &Paths) -> i32 {
    let info = fs::metadata(backup_dir);
    if info.as_ref().map(|i| !i.is_dir()).unwrap_or(true) {
        eprintln!("toren reset: backup directory not found: {backup_dir}");
        return EXIT_FAIL;
    }
    let home = resolve_user_home(root);
    for entry in WalkDir::new(backup_dir).into_iter().flatten() {
        let path = entry.path();
        let rel = match path.strip_prefix(backup_dir) {
            Ok(r) => r,
            Err(_) => continue,
        };
        if rel.as_os_str().is_empty() {
            continue;
        }
        let target = Path::new(&home).join(rel);
        if entry.file_type().is_dir() {
            if let Err(err) = fs::create_dir_all(&target) {
                eprintln!("toren reset: restore failed: {err}");
                return EXIT_FAIL;
            }
        } else if let Err(err) = copy_file(path, &target) {
            eprintln!("toren reset: restore failed: {err}");
            return EXIT_FAIL;
        }
    }
    let _ = materialize(paths);
    if let Err(err) = hand_to_owner(paths) {
        eprintln!("toren reset: {err}");
    }
    println!("restored desktop configuration from {backup_dir}");
    EXIT_OK
}

pub fn toren_reset(args: &[String]) -> i32 {
    let mut set = new_flags();
    set.string("root", "");
    set.bool("desktop", false);
    set.string("restore", "");
    let positional = match parse_flags(&mut set, args) {
        Ok(p) => p,
        Err(_) => return EXIT_USAGE,
    };
    let root = set.get_string("root");
    let paths = match overlay_paths(&root) {
        Ok(p) => p,
        Err(err) => {
            eprintln!("toren reset: {err}");
            return EXIT_FAIL;
        }
    };
    let restore = set.get_string("restore");
    if !restore.is_empty() {
        if set.get_bool("desktop") || !positional.is_empty() {
            eprintln!("toren reset: --restore cannot be combined with other arguments");
            return EXIT_USAGE;
        }
        return restore_desktop_backup(&restore, &root, &paths);
    }
    if set.get_bool("desktop") {
        if !positional.is_empty() {
            eprintln!("toren reset: --desktop takes no positional path");
            return EXIT_USAGE;
        }
        return reset_desktop_config(&root, &paths);
    }
    if positional.len() != 1 {
        eprintln!("toren reset: specify a file path, --desktop, or --restore BACKUP");
        return EXIT_USAGE;
    }
    if let Err(err) = reset(&paths, &positional[0]) {
        eprintln!("toren reset: {err}");
        return EXIT_FAIL;
    }
    println!("{} is back to the base", positional[0]);
    EXIT_OK
}
