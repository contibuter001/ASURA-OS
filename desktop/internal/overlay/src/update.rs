use crate::overlay::{materialize, Paths};
use crate::timeutil::UtcTime;
use std::fs;
use std::io::{self, Write};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};

pub(crate) const REVISION_FILE: &str = "revision";
pub(crate) const REVISIONS_DIR: &str = "revisions";

pub const KEEP_REVISIONS_DEFAULT: usize = 3;

static KEEP_REVISIONS: AtomicUsize = AtomicUsize::new(KEEP_REVISIONS_DEFAULT);

pub fn keep_revisions() -> usize {
    KEEP_REVISIONS.load(Ordering::SeqCst)
}

pub fn set_keep_revisions(keep: usize) {
    KEEP_REVISIONS.store(keep, Ordering::SeqCst);
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Revision {
    pub id: String,
    pub recorded_at: String,
    pub previous: String,
    pub preserved: String,
}

fn io_err(msg: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::Other, msg.into())
}

/// Snapshot, preserve, fetch, re-materialize.
pub fn update(
    paths: &Paths,
    snapshot: Option<&dyn Fn(&Paths) -> io::Result<()>>,
    fetch: Option<&dyn Fn() -> io::Result<()>>,
) -> io::Result<()> {
    if let Some(snapshot) = snapshot {
        snapshot(paths).map_err(|e| {
            io_err(format!(
                "update: snapshotting the config before anything else: {e}"
            ))
        })?;
    }

    let _previous = record_revision(paths)?;

    if let Some(fetch) = fetch {
        fetch().map_err(|e| io_err(format!("update: fetching packages: {e}")))?;
    }

    materialize(paths).map_err(|e| io_err(format!("update: {e}")))?;
    hand_to_owner(paths).map_err(|e| io_err(format!("update: {e}")))?;
    Ok(())
}

pub(crate) fn record_revision(paths: &Paths) -> io::Result<Revision> {
    let now = UtcTime::now();
    let id = revision_id(now, &Path::new(&paths.state).join(REVISIONS_DIR));

    let preserved = Path::new(&paths.state).join(REVISIONS_DIR).join(&id);
    preserve_tree(Path::new(&paths.base), &preserved)?;

    let mut revision = Revision {
        id: id.clone(),
        recorded_at: now.rfc3339(),
        previous: String::new(),
        preserved: preserved.to_string_lossy().into(),
    };
    if let Ok(current) = read_revision(paths) {
        revision.previous = current.id;
    }

    let record_path = preserved.join(REVISION_FILE);
    write_revision_file(&record_path, &revision)?;
    write_revision(paths, &revision)?;

    give_to_state_owner(
        paths,
        &[
            preserved.to_string_lossy().into_owned(),
            Path::new(&paths.state)
                .join(REVISIONS_DIR)
                .to_string_lossy()
                .into_owned(),
        ],
    )?;
    prune_revisions(paths, keep_revisions())?;
    Ok(revision)
}

fn revision_id(now: UtcTime, root: &Path) -> String {
    let base = now.revision_id();
    let mut candidate = base.clone();
    let mut attempt = 1;
    loop {
        match fs::metadata(root.join(&candidate)) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return candidate,
            _ => {
                candidate = format!("{base}-{attempt}");
                attempt += 1;
            }
        }
    }
}

pub fn rollback(paths: &Paths) -> io::Result<Revision> {
    let current = read_revision(paths).map_err(|e| io_err(format!("rollback: {e}")))?;
    if current.previous.is_empty() {
        return Err(io_err(format!(
            "rollback: {} is the first recorded revision; there is nothing to go back to",
            current.id
        )));
    }

    let previous = read_revision_by_id(paths, &current.previous)?;
    if previous.preserved.is_empty() {
        return Err(io_err(format!(
            "rollback: revision {} recorded no preserved base to restore",
            previous.id
        )));
    }

    restore_tree(Path::new(&previous.preserved), Path::new(&paths.base)).map_err(|e| {
        io_err(format!(
            "rollback: restoring the base from {}: {e}",
            previous.preserved
        ))
    })?;

    materialize(paths).map_err(|e| io_err(format!("rollback: {e}")))?;
    hand_to_owner(paths).map_err(|e| io_err(format!("rollback: {e}")))?;

    write_revision(paths, &previous)?;
    Ok(previous)
}

pub fn revisions(paths: &Paths) -> io::Result<Vec<Revision>> {
    let dir = Path::new(&paths.state).join(REVISIONS_DIR);
    let entries = match fs::read_dir(&dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };

    let mut revisions = Vec::new();
    for entry in entries {
        let entry = entry?;
        if !entry.path().is_dir() {
            continue;
        }
        if let Ok(revision) = read_revision_from(&entry.path().join(REVISION_FILE)) {
            revisions.push(revision);
        }
    }
    Ok(revisions)
}

pub(crate) fn read_revision(paths: &Paths) -> io::Result<Revision> {
    read_revision_from(&Path::new(&paths.state).join(REVISION_FILE))
}

fn read_revision_by_id(paths: &Paths, id: &str) -> io::Result<Revision> {
    if id.is_empty() {
        return Err(io_err("no revision id given"));
    }
    read_revision_from(
        &Path::new(&paths.state)
            .join(REVISIONS_DIR)
            .join(id)
            .join(REVISION_FILE),
    )
}

pub(crate) fn read_revision_from(path: &Path) -> io::Result<Revision> {
    let data = fs::read_to_string(path).map_err(|e| {
        io_err(format!("reading revision record {}: {e}", path.display()))
    })?;

    let mut revision = Revision::default();
    for line in data.split('\n') {
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        match key {
            "id" => revision.id = value.to_string(),
            "recorded_at" => {
                revision.recorded_at = UtcTime::parse_rfc3339(value)
                    .unwrap_or_else(UtcTime::zero)
                    .rfc3339();
            }
            "previous" => revision.previous = value.to_string(),
            "preserved" => revision.preserved = value.to_string(),
            _ => {}
        }
    }
    if revision.id.is_empty() {
        return Err(io_err(format!(
            "revision record {} has no id",
            path.display()
        )));
    }
    Ok(revision)
}

pub(crate) fn write_revision(paths: &Paths, revision: &Revision) -> io::Result<()> {
    write_revision_file(&Path::new(&paths.state).join(REVISION_FILE), revision)
}

pub(crate) fn write_revision_file(path: &Path, revision: &Revision) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }

    let mut body = format!("id={}\nrecorded_at={}\n", revision.id, revision.recorded_at);
    if !revision.previous.is_empty() {
        body.push_str(&format!("previous={}\n", revision.previous));
    }
    if !revision.preserved.is_empty() {
        body.push_str(&format!("preserved={}\n", revision.preserved));
    }

    fs::write(path, body.as_bytes())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
    }
    Ok(())
}

fn preserve_tree(source: &Path, dest: &Path) -> io::Result<()> {
    match fs::metadata(source) {
        Ok(_) => copy_tree(source, dest),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
    }
}

fn restore_tree(preserved: &Path, dest: &Path) -> io::Result<()> {
    match fs::metadata(preserved) {
        Ok(_) => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            return Err(io_err(format!(
                "no preserved base at {}",
                preserved.display()
            )));
        }
        Err(e) => return Err(e),
    }
    match fs::remove_dir_all(dest) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    copy_tree(preserved, dest)
}

fn copy_tree(source: &Path, dest: &Path) -> io::Result<()> {
    fn rec(source: &Path, dest: &Path, path: &Path) -> io::Result<()> {
        let meta = fs::symlink_metadata(path)?;
        let relative = path.strip_prefix(source).unwrap_or(path);
        let target = dest.join(relative);
        if meta.is_dir() {
            fs::create_dir_all(&target)?;
            let mut entries: Vec<_> = fs::read_dir(path)?.collect::<Result<Vec<_>, _>>()?;
            entries.sort_by_key(|e| e.file_name());
            for entry in entries {
                rec(source, dest, &entry.path())?;
            }
            return Ok(());
        }
        if !meta.is_file() {
            return Ok(());
        }
        let data = fs::read(path)?;
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(&target, data)?;
        fs::set_permissions(&target, meta.permissions())?;
        Ok(())
    }
    rec(source, dest, source)
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Status {
    pub revision: String,
    pub previous: String,
    pub edits: i32,
    pub stale: i32,
    pub missing: i32,
}

pub fn status_of(paths: &Paths) -> io::Result<Status> {
    let mut status = Status::default();
    if let Ok(revision) = read_revision(paths) {
        status.revision = revision.id;
        status.previous = revision.previous;
    }
    let findings = crate::overlay::doctor(paths)?;
    for finding in findings {
        match finding.reason.as_str() {
            crate::overlay::DRIFT_USER_EDIT => status.edits += 1,
            crate::overlay::DRIFT_STALE => status.stale += 1,
            crate::overlay::DRIFT_MISSING => status.missing += 1,
            _ => {}
        }
    }
    Ok(status)
}

pub(crate) fn prune_revisions(paths: &Paths, keep: usize) -> io::Result<()> {
    let dir = Path::new(&paths.state).join(REVISIONS_DIR);
    let entries = match fs::read_dir(&dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    };
    let mut names = Vec::new();
    for entry in entries {
        let entry = entry?;
        if entry.path().is_dir() {
            names.push(entry.file_name().to_string_lossy().into_owned());
        }
    }
    names.sort();
    let mut protected = std::collections::HashSet::new();
    if let Ok(current) = read_revision(paths) {
        protected.insert(current.id);
        protected.insert(current.previous);
    }
    for (i, name) in names.iter().enumerate() {
        if i >= names.len().saturating_sub(keep) || protected.contains(name) {
            continue;
        }
        let target = dir.join(name);
        if let Err(err) = fs::remove_dir_all(&target) {
            let _ = writeln!(
                io::stderr(),
                "toren update: could not remove the old revision {name} ({err}); remove it with: sudo rm -r {}",
                target.display()
            );
        }
    }
    Ok(())
}

pub fn hand_to_owner(paths: &Paths) -> io::Result<()> {
    hand_to_owner_with(paths, geteuid() == 0, &|path, uid, gid| lchown(path, uid, gid))
}

pub(crate) type ChownFn<'a> = &'a dyn Fn(&Path, u32, u32) -> io::Result<()>;

pub(crate) fn hand_to_owner_with(paths: &Paths, as_root: bool, chown: ChownFn<'_>) -> io::Result<()> {
    if !as_root {
        return Ok(());
    }
    let Some((uid, gid)) = home_owner(paths) else {
        return Ok(());
    };
    for root in [&paths.config, &paths.state] {
        chown_tree(Path::new(root), uid, gid, chown).map_err(|e| {
            io_err(format!("update: giving {root} to its owner: {e}"))
        })?;
    }
    Ok(())
}

fn give_to_state_owner(paths: &Paths, extra: &[String]) -> io::Result<()> {
    give_to_state_owner_with(
        paths,
        geteuid() == 0,
        &|path, uid, gid| lchown(path, uid, gid),
        extra,
    )
}

pub(crate) fn give_to_state_owner_with(
    paths: &Paths,
    as_root: bool,
    chown: ChownFn<'_>,
    extra: &[String],
) -> io::Result<()> {
    if !as_root {
        return Ok(());
    }
    let Some((uid, gid)) = home_owner(paths) else {
        return Ok(());
    };
    let mut roots = vec![paths.state.clone()];
    roots.extend(extra.iter().cloned());
    for root in roots {
        chown_tree(Path::new(&root), uid, gid, chown).map_err(|e| {
            io_err(format!("update: giving {root} to its owner: {e}"))
        })?;
    }
    Ok(())
}

fn chown_tree(root: &Path, uid: u32, gid: u32, chown: ChownFn<'_>) -> io::Result<()> {
    fn rec(path: &Path, uid: u32, gid: u32, chown: ChownFn<'_>) -> io::Result<()> {
        let meta = match fs::symlink_metadata(path) {
            Ok(meta) => meta,
            Err(e) => return Err(e),
        };
        chown(path, uid, gid)?;
        if meta.is_dir() {
            let mut entries: Vec<_> = fs::read_dir(path)?.collect::<Result<Vec<_>, _>>()?;
            entries.sort_by_key(|e| e.file_name());
            for entry in entries {
                rec(&entry.path(), uid, gid, chown)?;
            }
        }
        Ok(())
    }
    match rec(root, uid, gid, chown) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
    }
}

pub(crate) fn home_owner(paths: &Paths) -> Option<(u32, u32)> {
    if !paths.home.is_empty() {
        if let Ok(meta) = fs::metadata(&paths.home) {
            #[cfg(unix)]
            {
                use std::os::unix::fs::MetadataExt;
                if meta.uid() != 0 {
                    return Some((meta.uid(), meta.gid()));
                }
            }
        }
    }
    if !paths.state.is_empty() {
        if let Ok(meta) = fs::metadata(&paths.state) {
            #[cfg(unix)]
            {
                use std::os::unix::fs::MetadataExt;
                if meta.uid() != 0 {
                    return Some((meta.uid(), meta.gid()));
                }
            }
        }
    }
    let uid = std::env::var("SUDO_UID").ok().and_then(|v| v.parse::<u32>().ok());
    let gid = std::env::var("SUDO_GID").ok().and_then(|v| v.parse::<u32>().ok());
    if let (Some(uid), Some(gid)) = (uid, gid) {
        if uid != 0 && gid != 0 {
            return Some((uid, gid));
        }
    }
    None
}

pub(crate) fn geteuid() -> u32 {
    extern "C" {
        fn geteuid() -> u32;
    }
    unsafe { geteuid() }
}

fn lchown(path: &Path, uid: u32, gid: u32) -> io::Result<()> {
    #[cfg(unix)]
    {
        std::os::unix::fs::lchown(path, Some(uid), Some(gid))
    }
    #[cfg(not(unix))]
    {
        let _ = (path, uid, gid);
        Ok(())
    }
}
