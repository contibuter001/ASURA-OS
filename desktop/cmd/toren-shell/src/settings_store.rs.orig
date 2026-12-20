//! Minimal internal settings store used by Phase 2A modules and tests.
//! The full daemon settings hook remains deferred to Phase 2B.

use serde_json::{Map, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

pub type ChangeCallback = Arc<dyn Fn(&[u8]) + Send + Sync>;

pub struct SettingsStore {
    inner: Mutex<Inner>,
}

struct Inner {
    path: PathBuf,
    raw: Map<String, Value>,
    theme: String,
    mtime: Option<SystemTime>,
    on_change: Option<ChangeCallback>,
}

impl SettingsStore {
    pub fn new(path: &Path) -> Self {
        let store = Self {
            inner: Mutex::new(Inner {
                path: path.to_path_buf(),
                raw: Map::new(),
                theme: "Default".into(),
                mtime: None,
                on_change: None,
            }),
        };
        store.reload();
        store
    }

    pub fn path(&self) -> PathBuf {
        self.inner.lock().unwrap().path.clone()
    }

    pub fn raw_snapshot(&self) -> Map<String, Value> {
        self.inner.lock().unwrap().raw.clone()
    }

    pub fn frame(&self) -> Vec<u8> {
        let g = self.inner.lock().unwrap();
        serde_json::to_vec(&Value::Object(g.raw.clone())).unwrap_or_else(|_| b"{}".to_vec())
    }

    pub fn patch(&self, path: &str, value: &[u8]) -> Result<(), String> {
        let segs = split_path(path)?;
        if value.is_empty() {
            return Err("missing value".into());
        }
        let parsed: Value =
            serde_json::from_slice(value).map_err(|e| format!("value: {e}"))?;
        let mut g = self.inner.lock().unwrap();
        let mut full = g.raw.clone();
        set_by_path(&mut full, &segs, parsed)?;
        persist_locked(&g.path, &full)?;
        g.raw = full;
        g.mtime = fs::metadata(&g.path).ok().and_then(|m| m.modified().ok());
        if let Some(theme) = g
            .raw
            .get("theme")
            .and_then(|t| t.get("theme"))
            .and_then(|t| t.as_str())
        {
            g.theme = theme.to_string();
        }
        let frame = serde_json::to_vec(&Value::Object(g.raw.clone())).unwrap_or_else(|_| b"{}".to_vec());
        let cb = g.on_change.clone();
        drop(g);
        if let Some(cb) = cb {
            cb(&frame);
        }
        Ok(())
    }

    pub fn reset(&self, path: &str) -> Result<(), String> {
        Err(format!(
            "reset {path:?}: passthrough key has no shipped default; patch its value instead"
        ))
    }

    pub fn reload(&self) {
        let path = self.path();
        let Ok(b) = fs::read(&path) else {
            return;
        };
        let Ok(Value::Object(raw)) = serde_json::from_slice::<Value>(&b) else {
            return;
        };
        let mut g = self.inner.lock().unwrap();
        g.mtime = fs::metadata(&path).ok().and_then(|m| m.modified().ok());
        g.raw = raw;
        if let Some(theme) = g
            .raw
            .get("theme")
            .and_then(|t| t.get("theme"))
            .and_then(|t| t.as_str())
        {
            g.theme = theme.to_string();
        }
        let frame = serde_json::to_vec(&Value::Object(g.raw.clone())).unwrap_or_else(|_| b"{}".to_vec());
        let cb = g.on_change.clone();
        drop(g);
        if let Some(cb) = cb {
            cb(&frame);
        }
    }

    pub fn bool_at(&self, path: &str) -> bool {
        let g = self.inner.lock().unwrap();
        get_by_path(&g.raw, &path.split('.').map(|s| s.to_string()).collect::<Vec<_>>())
            .and_then(|v| v.as_bool())
            .unwrap_or(false)
    }

    pub fn theme_name(&self) -> String {
        self.inner.lock().unwrap().theme.clone()
    }

    pub fn set_on_change(&self, f: Option<ChangeCallback>) {
        self.inner.lock().unwrap().on_change = f;
    }
}

fn split_path(path: &str) -> Result<Vec<String>, String> {
    if path.is_empty() {
        return Err("empty path".into());
    }
    let segs: Vec<String> = path.split('.').map(|s| s.to_string()).collect();
    if segs.iter().any(|s| s.is_empty()) {
        return Err(format!("malformed path {path:?}: empty segment"));
    }
    Ok(segs)
}

fn get_by_path<'a>(m: &'a Map<String, Value>, segs: &[String]) -> Option<&'a Value> {
    let mut cur = m.get(&segs[0])?;
    for seg in &segs[1..] {
        cur = cur.as_object()?.get(seg)?;
    }
    Some(cur)
}

fn set_by_path(m: &mut Map<String, Value>, segs: &[String], mut value: Value) -> Result<(), String> {
    let mut cur = m;
    for seg in &segs[..segs.len() - 1] {
        if !cur.contains_key(seg) {
            cur.insert(seg.clone(), Value::Object(Map::new()));
        }
        match cur.get_mut(seg) {
            Some(Value::Object(_)) => {}
            _ => return Err(format!("cannot descend into {seg:?}: not an object")),
        }
        cur = cur.get_mut(seg).unwrap().as_object_mut().unwrap();
    }
    let last = segs.last().unwrap();
    if segs.len() == 1 {
        if let (Some(Value::Object(existing)), Value::Object(incoming)) =
            (cur.get(last).cloned(), value.clone())
        {
            let mut merged = existing;
            for (k, v) in incoming {
                merged.insert(k, v);
            }
            value = Value::Object(merged);
        }
    }
    cur.insert(last.clone(), value);
    Ok(())
}

fn persist_locked(path: &Path, full: &Map<String, Value>) -> Result<(), String> {
    if path.as_os_str().is_empty() {
        return Err("no config path".into());
    }
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let mut b = serde_json::to_vec_pretty(&Value::Object(full.clone())).map_err(|e| e.to_string())?;
    b.push(b'\n');
    let tmp = PathBuf::from(format!("{}.tmp", path.display()));
    fs::write(&tmp, b).map_err(|e| e.to_string())?;
    fs::rename(&tmp, path).map_err(|e| e.to_string())
}
