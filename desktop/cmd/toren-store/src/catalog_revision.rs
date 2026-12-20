use crate::helpers::{env_string, home_dir};
use crate::model::{Catalog, Item};
use sha2::{Digest, Sha256};
use std::fs;
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::PathBuf;

/// catalogRevision is a stable fingerprint of what the catalogue offers: the
/// sorted identity of every item (category, id, version, manifest digest), its
/// gates, and the project it says it comes from. It ignores volatile fields
/// (generatedAt, offline flags, local install state) so it changes only when
/// upstream content does -- a new item, a version bump, a changed manifest, a
/// pause/resume, a product newly declaring (or dropping) the window manager it
/// is written for, or a product (re)naming its upstream or community invite.
pub fn catalog_revision(cat: &Catalog) -> String {
    let mut lines: Vec<String> = cat
        .items
        .iter()
        .map(|it| {
            [
                it.category.clone(),
                it.id.clone(),
                it.version.clone(),
                it.manifest_sha256.clone(),
                gate_fingerprint(it),
                provenance_fingerprint(it),
            ]
            .join("\x1f")
        })
        .collect();
    lines.sort();
    let mut hasher = Sha256::new();
    hasher.update(lines.join("\n").as_bytes());
    hex::encode(hasher.finalize())
}

/// gateFingerprint encodes an item's gates as one field of its revision line:
/// the window manager it declares (or "any"), a digest of the package managers
/// it is limited to (only when it declares some, so items without the gate keep
/// their revision), and "active" when downloads are open or else the paused
/// marker with a digest of the user-facing reason. The reason is hashed, not
/// embedded, so text taken from a registry can never forge a field or line
/// boundary. A reason without the pause flag is ignored, exactly as the store
/// ignores it.
pub fn gate_fingerprint(it: &Item) -> String {
    let mut manager = it.required_window_manager.trim().to_string();
    if manager.is_empty() {
        manager = "any".to_string();
    }
    if !it.required_package_managers.is_empty() {
        let mut sorted = it.required_package_managers.clone();
        sorted.sort();
        let mut hasher = Sha256::new();
        hasher.update(sorted.join(",").as_bytes());
        let digest = hasher.finalize();
        manager.push_str(&format!("\x1fpm:{}", hex::encode(&digest[..8])));
    }
    format!("{}\x1f{}", manager, pause_fingerprint(it))
}

/// pauseFingerprint is the download half of gateFingerprint.
pub fn pause_fingerprint(it: &Item) -> String {
    if !it.download_paused {
        return "active".to_string();
    }
    let mut hasher = Sha256::new();
    hasher.update(it.download_pause_reason.as_bytes());
    let digest = hasher.finalize();
    format!("paused:{}", hex::encode(&digest[..8]))
}

/// provenanceFingerprint digests the links a product advertises for itself.
/// They are display-only, but a catalogue that gained them on an unchanged
/// item is still a change the user should see, so the pair is hashed rather
/// than embedded: a registry value can never forge a field or line boundary
/// into the revision.
pub fn provenance_fingerprint(it: &Item) -> String {
    if it.upstream.is_empty() && it.discord.is_empty() {
        return String::new();
    }
    let mut hasher = Sha256::new();
    hasher.update(format!("{}\x1f{}", it.upstream, it.discord).as_bytes());
    let digest = hasher.finalize();
    format!("prov:{}", hex::encode(&digest[..8]))
}

/// seenRevisionPath is the last catalogue revision the user has looked at.
pub fn seen_revision_path() -> PathBuf {
    let cache = env_string("XDG_CACHE_HOME");
    if !cache.is_empty() {
        PathBuf::from(cache)
            .join("toren-store")
            .join("seen-revision")
    } else {
        home_dir()
            .join(".cache")
            .join("toren-store")
            .join("seen-revision")
    }
}

pub fn read_seen_revision() -> String {
    match fs::read_to_string(seen_revision_path()) {
        Ok(text) => text.trim().to_string(),
        Err(_) => String::new(),
    }
}

/// writeSeenRevision records rev as the acknowledged baseline. Best effort: a
/// failure only means the refresh dot may show once more, never a broken
/// store.
pub fn write_seen_revision(rev: &str) {
    if rev.is_empty() {
        return;
    }
    let path = seen_revision_path();
    let Some(parent) = path.parent() else {
        return;
    };
    let _ = fs::DirBuilder::new()
        .recursive(true)
        .mode(0o755)
        .create(parent);
    if let Ok(mut file) = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o644)
        .open(&path)
    {
        let _ = file.write_all(format!("{}\n", rev).as_bytes());
    }
}
