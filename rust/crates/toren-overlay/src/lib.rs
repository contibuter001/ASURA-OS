//! Materialization model for Toren's overlay.
//!
//! A user's override always wins at its mirrored path, and no update can
//! clobber it. Paths come from [`Paths`] rather than the process environment,
//! so tests can run the real code against a temporary directory.

mod overlay;
mod timeutil;
mod update;

pub use overlay::{
    clean_relative, default_paths, doctor, materialize, reset, resolve, Drift, Entry, Paths,
    Resolution, Source, DRIFT_MISSING, DRIFT_ORPHAN, DRIFT_STALE, DRIFT_USER_EDIT, EDITS_DIR,
};
pub use update::{
    hand_to_owner, keep_revisions, revisions, rollback, set_keep_revisions, status_of, update,
    Revision, Status, KEEP_REVISIONS_DEFAULT,
};

#[cfg(test)]
mod tests;
