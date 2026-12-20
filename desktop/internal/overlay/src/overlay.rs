use std::fs;
use std::io;
use std::path::{Component, Path};

/// Directory name of the user's overlay inside the materialized config.
pub const EDITS_DIR: &str = "user_edits";

pub const DRIFT_USER_EDIT: &str = "user edit";
pub const DRIFT_STALE: &str = "stale";
pub const DRIFT_MISSING: &str = "missing";
pub const DRIFT_ORPHAN: &str = "orphan";

/// Roots the overlay model is built on.
#[derive(Clone, Debug, Default)]
pub struct Paths {
    pub home: String,
    pub base: String,
    pub etc: String,
    pub config: String,
    pub edits: String,
    pub state: String,
}

/// Installed layout rooted at a user's home directory.
pub fn default_paths(home: &str) -> Paths {
    let home_path = Path::new(home);
    Paths {
        home: home.to_string(),
        base: "/usr/share/toren".to_string(),
        etc: "/etc/toren".to_string(),
        config: home_path.join(".config").join("toren").to_string_lossy().into(),
        edits: home_path
            .join(".config")
            .join("toren")
            .join("user_edits")
            .to_string_lossy()
            .into(),
        state: home_path
            .join(".local")
            .join("state")
            .join("toren")
            .to_string_lossy()
            .into(),
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Source {
    UserEdit,
    Materialized,
    Base,
    None,
}

impl Source {
    pub fn as_str(self) -> &'static str {
        match self {
            Source::UserEdit => "user_edit",
            Source::Materialized => "materialized",
            Source::Base => "base",
            Source::None => "none",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Resolution {
    pub path: String,
    pub source: Source,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Entry {
    pub path: String,
    pub source: Source,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Drift {
    pub path: String,
    pub reason: String,
}

fn io_err(msg: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::Other, msg.into())
}

fn is_edit_path(relative: &str) -> bool {
    relative == EDITS_DIR || relative.starts_with(&format!("{EDITS_DIR}/"))
}

fn rel_from(root: &Path, path: &Path) -> io::Result<String> {
    path.strip_prefix(root)
        .map(|p| p.to_string_lossy().replace('\\', "/"))
        .map_err(|e| io_err(e.to_string()))
}

fn walk_dir(root: &Path, mut visit: impl FnMut(&Path, &fs::Metadata) -> io::Result<bool>) -> io::Result<()> {
    fn rec(
        path: &Path,
        visit: &mut impl FnMut(&Path, &fs::Metadata) -> io::Result<bool>,
    ) -> io::Result<()> {
        let meta = fs::symlink_metadata(path)?;
        let skip_children = visit(path, &meta)?;
        if skip_children || !meta.is_dir() {
            return Ok(());
        }
        let mut entries: Vec<_> = fs::read_dir(path)?.collect::<Result<Vec<_>, _>>()?;
        entries.sort_by_key(|e| e.file_name());
        for entry in entries {
            rec(&entry.path(), visit)?;
        }
        Ok(())
    }
    rec(root, &mut visit)
}

fn materialize_into(source_root: &Path, dest_root: &Path, edits_root: &Path) -> io::Result<()> {
    walk_dir(source_root, |path, meta| {
        let relative = rel_from(source_root, path)?;
        if relative.is_empty() || relative == "." {
            return Ok(false);
        }

        if is_edit_path(&relative) {
            return Ok(meta.is_dir());
        }

        if meta.is_dir() {
            // Go MkdirAll's the source path, which already exists.
            return Ok(false);
        }

        if !meta.is_file() {
            return Ok(false);
        }

        let mut source = path.to_path_buf();
        let edit = edits_root.join(&relative);
        if fs::symlink_metadata(&edit).is_ok() {
            source = edit;
        }

        let data = fs::read(&source)?;
        let target = dest_root.join(&relative);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(&target, data)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&target, fs::Permissions::from_mode(0o644))?;
        }
        Ok(false)
    })
}

fn prune_orphans(paths: &Paths) -> io::Result<()> {
    let findings = doctor(paths)?;
    for finding in findings {
        if finding.reason == DRIFT_ORPHAN {
            let target = Path::new(&paths.config).join(&finding.path);
            match fs::remove_file(&target) {
                Ok(()) => {}
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => return Err(e),
            }
            let mut parent = target.parent().map(Path::to_path_buf);
            let config = Path::new(&paths.config);
            while let Some(dir) = parent {
                if dir == config || dir.as_os_str() == "." || dir.as_os_str() == "/" {
                    break;
                }
                if fs::remove_dir(&dir).is_err() {
                    break;
                }
                parent = dir.parent().map(Path::to_path_buf);
            }
        }
    }
    Ok(())
}

/// Lay the base into the user's config, preserving every user edit.
pub fn materialize(paths: &Paths) -> io::Result<()> {
    fs::create_dir_all(&paths.edits).map_err(|e| {
        io_err(format!("overlay: creating the overlay directory: {e}"))
    })?;
    materialize_into(
        Path::new(&paths.base),
        Path::new(&paths.config),
        Path::new(&paths.edits),
    )
    .map_err(|e| {
        io_err(format!(
            "overlay: materializing {} into {}: {e}",
            paths.base, paths.config
        ))
    })?;
    prune_orphans(paths).map_err(|e| io_err(format!("overlay: pruning orphans: {e}")))?;
    Ok(())
}

/// Where a mirrored path's live content comes from.
pub fn resolve(paths: &Paths, relative: &str) -> Resolution {
    if fs::symlink_metadata(Path::new(&paths.edits).join(relative)).is_ok() {
        return Resolution {
            path: relative.to_string(),
            source: Source::UserEdit,
        };
    }
    if fs::symlink_metadata(Path::new(&paths.config).join(relative)).is_ok() {
        return Resolution {
            path: relative.to_string(),
            source: Source::Materialized,
        };
    }
    if fs::symlink_metadata(Path::new(&paths.base).join(relative)).is_ok() {
        return Resolution {
            path: relative.to_string(),
            source: Source::Base,
        };
    }
    Resolution {
        path: relative.to_string(),
        source: Source::None,
    }
}

/// Drop one overlay file back to the base.
pub fn reset(paths: &Paths, relative: &str) -> io::Result<()> {
    let clean = clean_relative(relative)?;
    let edit = Path::new(&paths.edits).join(&clean);
    match fs::symlink_metadata(&edit) {
        Ok(_) => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            return Err(io_err(format!(
                "overlay: {relative} has no user edit to reset"
            )));
        }
        Err(e) => return Err(e),
    }
    fs::remove_file(&edit)?;

    let base = Path::new(&paths.base).join(&clean);
    let data = match fs::read(&base) {
        Ok(data) => data,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    };
    let target = Path::new(&paths.config).join(&clean);
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(&target, data)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&target, fs::Permissions::from_mode(0o644))?;
    }
    Ok(())
}

fn same_content(a: &Path, b: &Path) -> io::Result<bool> {
    let first = fs::read(a)?;
    match fs::read(b) {
        Ok(second) => Ok(first == second),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}

fn is_theme_rendered(path: &Path) -> bool {
    match fs::read(path) {
        Ok(data) => data.windows(b"Rendered by toren theme".len()).any(|w| w == b"Rendered by toren theme"),
        Err(_) => false,
    }
}

fn is_user_config(relative: &str) -> bool {
    let parts: Vec<&str> = relative.split('/').collect();
    if parts.iter().any(|part| part.starts_with('.')) {
        return true;
    }
    if parts[0] == "current" || parts[0] == "agent" {
        return true;
    }
    if parts[0] == "desktop" && parts.len() == 2 && parts[1] == "config.json" {
        return true;
    }
    if parts[0] == "hyprland" && parts.len() == 2 {
        match parts[1] {
            "monitors-auto.conf" | "monitors-user.conf" | "settings.conf" | "rebinds.conf"
            | "toren.conf" | "user.conf" | "shell.conf" | "vm-perf.conf" | "layouts.lua" => {
                return true;
            }
            _ => {}
        }
    }
    if parts.len() == 1 {
        if let Some(ext) = Path::new(relative).extension().and_then(|e| e.to_str()) {
            if ext == "json" || ext == "toml" || ext == "lock" {
                return true;
            }
        }
    }
    false
}

/// How the config tree differs from the base. Opens nothing for writing.
pub fn doctor(paths: &Paths) -> io::Result<Vec<Drift>> {
    let mut findings = Vec::new();
    let mut seen = std::collections::HashSet::new();

    let base = Path::new(&paths.base);
    match walk_dir(base, |path, meta| {
        if meta.is_dir() || !meta.is_file() {
            return Ok(false);
        }
        let relative = rel_from(base, path)?;
        seen.insert(relative.clone());
        match resolve(paths, &relative).source {
            Source::UserEdit => findings.push(Drift {
                path: relative,
                reason: DRIFT_USER_EDIT.to_string(),
            }),
            Source::Materialized => {
                let dest = Path::new(&paths.config).join(&relative);
                let same = same_content(path, &dest)?;
                if !same && !is_theme_rendered(&dest) {
                    findings.push(Drift {
                        path: relative,
                        reason: DRIFT_STALE.to_string(),
                    });
                }
            }
            _ => findings.push(Drift {
                path: relative,
                reason: DRIFT_MISSING.to_string(),
            }),
        }
        Ok(false)
    }) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }

    let config = Path::new(&paths.config);
    match walk_dir(config, |path, meta| {
        if meta.is_dir() {
            let name = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("");
            if path != config
                && (name.starts_with('.')
                    || name == EDITS_DIR
                    || name == "current"
                    || name == "agent")
            {
                return Ok(true);
            }
            return Ok(false);
        }
        if !meta.is_file() {
            return Ok(false);
        }
        let relative = rel_from(config, path)?;
        if is_edit_path(&relative) || is_user_config(&relative) {
            return Ok(false);
        }
        if seen.contains(&relative) {
            return Ok(false);
        }
        findings.push(Drift {
            path: relative,
            reason: DRIFT_ORPHAN.to_string(),
        });
        Ok(false)
    }) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }

    findings.sort_by(|a, b| a.path.cmp(&b.path).then(a.reason.cmp(&b.reason)));
    Ok(findings)
}

fn clean_path(path: &str) -> String {
    let absolute = path.starts_with('/');
    let mut parts: Vec<&str> = Vec::new();
    for component in Path::new(path).components() {
        match component {
            Component::RootDir | Component::Prefix(_) => {}
            Component::CurDir => {}
            Component::ParentDir => {
                if let Some(last) = parts.last() {
                    if *last != ".." {
                        parts.pop();
                        continue;
                    }
                }
                if !absolute {
                    parts.push("..");
                }
            }
            Component::Normal(s) => parts.push(s.to_str().unwrap_or("")),
        }
    }
    let joined = parts.join("/");
    if absolute {
        if joined.is_empty() {
            "/".to_string()
        } else {
            format!("/{joined}")
        }
    } else if joined.is_empty() {
        ".".to_string()
    } else {
        joined
    }
}

/// Validate a path the user typed. Escapes are rejected rather than normalized.
pub fn clean_relative(path: &str) -> io::Result<String> {
    if path.is_empty() {
        return Err(io_err("overlay: empty path"));
    }
    let cleaned = clean_path(path);
    if cleaned.starts_with('/')
        || cleaned == ".."
        || cleaned.starts_with("../")
    {
        return Err(io_err(format!(
            "overlay: {path:?} is outside the overlay; paths are relative to {EDITS_DIR}"
        )));
    }
    if cleaned == EDITS_DIR || cleaned.starts_with(&format!("{EDITS_DIR}/")) {
        return Err(io_err(format!("overlay: {path:?} names the overlay itself")));
    }
    Ok(cleaned)
}
