//! The daemon's settings store: the full shell.json store from
//! `toren-shell-p2b-core` (defaults, validation, contract keys, file lock,
//! external-edit watch), behind the byte-slice `patch` the bar and dock verbs
//! use.

use serde_json::{Map, Value};
use std::ops::Deref;
use std::path::Path;
use toren_shell_p2b_core::settings as core;

pub use core::ChangeFn as ChangeCallback;

pub struct SettingsStore {
    inner: core::SettingsStore,
}

impl SettingsStore {
    pub fn new(path: &Path) -> Self {
        Self {
            inner: core::SettingsStore::new(path),
        }
    }

    /// Patch one dotted path with a JSON-encoded value.
    pub fn patch(&self, path: &str, value: &[u8]) -> Result<(), String> {
        if value.is_empty() {
            return Err("missing value".into());
        }
        let text = std::str::from_utf8(value).map_err(|e| format!("value: {e}"))?;
        self.inner.patch_json(path, text)
    }

    /// Patch one dotted path with an already-parsed value.
    pub fn patch_value(&self, path: &str, value: Value) -> Result<(), String> {
        self.inner.patch(path, value)
    }

    pub fn raw_snapshot(&self) -> Map<String, Value> {
        self.inner.raw_snapshot()
    }

    pub fn core(&self) -> &core::SettingsStore {
        &self.inner
    }
}

impl Deref for SettingsStore {
    type Target = core::SettingsStore;
    fn deref(&self) -> &Self::Target {
        &self.inner
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    fn temp() -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!(
            "toren-shell-settings-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn patch_persists_and_notifies() {
        let d = temp();
        let store = SettingsStore::new(&d.join("shell.json"));
        let hits = Arc::new(AtomicUsize::new(0));
        let h = hits.clone();
        store.set_on_change(Some(Arc::new(move |_f: &[u8]| {
            h.fetch_add(1, Ordering::SeqCst);
        })));
        store.patch("qsbar.barPosition", b"\"bottom\"").unwrap();
        assert_eq!(hits.load(Ordering::SeqCst), 1);
        let disk: Value =
            serde_json::from_slice(&std::fs::read(d.join("shell.json")).unwrap()).unwrap();
        assert_eq!(disk["qsbar"]["barPosition"], "bottom");
        assert_eq!(store.raw_snapshot()["qsbar"]["barPosition"], "bottom");
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn patch_rejects_empty_and_bad_json() {
        let d = temp();
        let store = SettingsStore::new(&d.join("shell.json"));
        assert!(store.patch("dock", b"").is_err());
        assert!(store.patch("dock", b"{").is_err());
        assert!(store.patch("", b"1").is_err());
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn contract_key_is_validated_and_resettable() {
        let d = temp();
        let store = SettingsStore::new(&d.join("shell.json"));
        assert!(store.patch("theme.theme", b"42").is_err());
        store.patch("theme.theme", b"\"Default\"").unwrap();
        assert_eq!(store.theme_name(), "Default");
        store.reset("theme.theme").unwrap();
        // passthrough keys have no shipped default
        assert!(store.reset("qsbar").is_err());
        let _ = std::fs::remove_dir_all(d);
    }
}
