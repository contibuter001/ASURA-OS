use crate::helpers::env_string;
use std::env;
use std::path::{Component, PathBuf};

/// catalogDirFor finds the local catalogue directory for a product kind
/// (plugins, themes, barstyles). The binary is installed under
/// /usr/share/toren/store/catalog/<kind>, while a checkout keeps it at
/// <repo>/catalog/<kind>; `cargo test` runs in the package directory, so a
/// walk up from both the working directory and the executable covers every
/// case.
pub fn catalog_dir_for(kind: &str) -> String {
    // TOREN_CATALOG_DIR points at another catalogue (tests, a checkout); the
    // older ASURA_CATALOG_DIR name is still read.
    let mut override_dir = env_string("TOREN_CATALOG_DIR");
    if override_dir.is_empty() {
        override_dir = env_string("ASURA_CATALOG_DIR");
    }
    if !override_dir.is_empty() {
        let path = clean_path(PathBuf::from(override_dir).join(kind));
        if path.is_dir() {
            return path.to_string_lossy().into_owned();
        }
        return String::new();
    }

    let mut candidates: Vec<PathBuf> =
        vec![PathBuf::from("/usr/share/toren/store/catalog").join(kind)];
    if let Ok(exe) = env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(clean_path(
                dir.join("..")
                    .join("share")
                    .join("toren")
                    .join("store")
                    .join("catalog")
                    .join(kind),
            ));
            candidates.push(clean_path(
                dir.join("..").join("..").join("catalog").join(kind),
            ));
            candidates.push(clean_path(
                dir.join("..")
                    .join("..")
                    .join("..")
                    .join("catalog")
                    .join(kind),
            ));
        }
    }
    if let Ok(mut base) = env::current_dir() {
        loop {
            // Go's loop guard skips the filesystem root itself.
            if base == base.parent().unwrap_or(&base) {
                break;
            }
            candidates.push(base.join("catalog").join(kind));
            let is_toren_store = base
                .file_name()
                .map(|name| name == "toren-store")
                .unwrap_or(false);
            if is_toren_store && candidates.len() > 20 {
                break;
            }
            match base.parent() {
                Some(parent) if parent != base => base = parent.to_path_buf(),
                _ => break,
            }
        }
    }
    for candidate in candidates {
        if candidate.is_dir() {
            return candidate.to_string_lossy().into_owned();
        }
    }
    String::new()
}

fn clean_path(path: PathBuf) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::Prefix(prefix) => out.push(prefix.as_os_str()),
            Component::RootDir => out.push(Component::RootDir.as_os_str()),
            Component::CurDir => {}
            Component::ParentDir => {
                if !out.pop() && !out.has_root() {
                    out.push("..");
                }
            }
            Component::Normal(part) => out.push(part),
        }
    }
    out
}
