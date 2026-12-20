//! Typed clipboard history streamed on the `clipboard` topic.

use crate::daemon::Daemon;
use crate::paths::{cache_home, sock_path, state_dir};
use crate::statestream::StateTopic;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::fs;
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub const CLIP_MAX_ENTRIES: usize = 100;
pub const CLIP_MAX_ENTRY_BYTES: usize = 10 << 20;
pub const CLIP_TEXT_PREVIEW_LEN: usize = 200;
pub const CLIP_THUMBNAIL_SIZE: i32 = 512;
pub const CLIP_PERSIST_ENV: &str = "ASURA_CLIP_PERSIST";
pub const CLIP_PRUNE_EVERY: Duration = Duration::from_secs(7 * 24 * 3600);
const CLIP_PERSIST_BIN: &str = "wl-clip-persist";

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ClipEntry {
    pub id: u64,
    pub kind: String,
    pub mime: String,
    pub size: usize,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub preview: String,
    #[serde(default, skip_serializing_if = "String::is_empty", rename = "thumb")]
    pub thumb_path: String,
    #[serde(default, skip_serializing_if = "is_zero_i32", rename = "thumbW")]
    pub thumb_w: i32,
    #[serde(default, skip_serializing_if = "is_zero_i32", rename = "thumbH")]
    pub thumb_h: i32,
    pub starred: bool,
    #[serde(skip)]
    pub hash: u64,
    #[serde(skip)]
    pub ts_nanos: u128,
    #[serde(skip)]
    pub data: Vec<u8>,
    #[serde(skip)]
    pub thumb_bytes: usize,
}

fn is_zero_i32(v: &i32) -> bool {
    *v == 0
}

impl Default for ClipEntry {
    fn default() -> Self {
        Self {
            id: 0,
            kind: String::new(),
            mime: String::new(),
            size: 0,
            preview: String::new(),
            thumb_path: String::new(),
            thumb_w: 0,
            thumb_h: 0,
            starred: false,
            hash: 0,
            ts_nanos: 0,
            data: Vec::new(),
            thumb_bytes: 0,
        }
    }
}

pub struct ClipState {
    inner: Mutex<ClipInner>,
    topic: Option<Arc<StateTopic>>,
    pub cache_dir: PathBuf,
    pub state_dir: PathBuf,
    pub data_dir: PathBuf,
}

struct ClipInner {
    entries: Vec<ClipEntry>,
    next_id: u64,
    last_prune: Option<u64>,
}

#[derive(Serialize, Deserialize)]
struct PersistedClip {
    #[serde(rename = "nextID")]
    next_id: u64,
    #[serde(default, rename = "lastPrune", skip_serializing_if = "is_zero_u64")]
    last_prune: u64,
    entries: Vec<PersistedEntry>,
}

fn is_zero_u64(v: &u64) -> bool {
    *v == 0
}

#[derive(Serialize, Deserialize)]
struct PersistedEntry {
    id: u64,
    kind: String,
    mime: String,
    size: usize,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    preview: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    thumb: String,
    #[serde(default, rename = "thumbW")]
    thumb_w: i32,
    #[serde(default, rename = "thumbH")]
    thumb_h: i32,
    #[serde(default, rename = "thumbBytes")]
    thumb_bytes: usize,
    #[serde(default)]
    starred: bool,
    hash: u64,
    ts: u128,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct ClipStats {
    pub items: usize,
    pub starred: usize,
    pub bytes: i64,
    #[serde(rename = "textBytes")]
    pub text_bytes: i64,
    #[serde(rename = "imageBytes")]
    pub image_bytes: i64,
    #[serde(rename = "otherBytes")]
    pub other_bytes: i64,
    #[serde(rename = "lastPrune", skip_serializing_if = "is_zero_u64")]
    pub last_prune: u64,
}

impl ClipState {
    pub fn new(topic: Option<Arc<StateTopic>>, cache_dir: PathBuf, state_dir: PathBuf, data_dir: PathBuf) -> Self {
        Self {
            inner: Mutex::new(ClipInner {
                entries: Vec::new(),
                next_id: 0,
                last_prune: None,
            }),
            topic,
            cache_dir,
            state_dir,
            data_dir,
        }
    }

    fn index_path(&self) -> PathBuf {
        self.state_dir.join("index.json")
    }

    pub fn data_path(&self, hash: u64) -> PathBuf {
        self.data_dir.join(format!("{hash:016x}.bin"))
    }

    fn write_data(&self, hash: u64, data: &[u8]) {
        if self.data_dir.as_os_str().is_empty() {
            return;
        }
        let p = self.data_path(hash);
        if p.exists() {
            return;
        }
        let tmp = PathBuf::from(format!("{}.tmp", p.display()));
        if fs::write(&tmp, data).is_ok() {
            let _ = fs::rename(&tmp, &p);
        }
    }

    fn persist_locked(&self, g: &ClipInner) {
        if self.state_dir.as_os_str().is_empty() {
            return;
        }
        let mut p = PersistedClip {
            next_id: g.next_id,
            last_prune: g.last_prune.unwrap_or(0),
            entries: Vec::new(),
        };
        for e in &g.entries {
            p.entries.push(PersistedEntry {
                id: e.id,
                kind: e.kind.clone(),
                mime: e.mime.clone(),
                size: e.size,
                preview: e.preview.clone(),
                thumb: e.thumb_path.clone(),
                thumb_w: e.thumb_w,
                thumb_h: e.thumb_h,
                thumb_bytes: e.thumb_bytes,
                starred: e.starred,
                hash: e.hash,
                ts: e.ts_nanos,
            });
        }
        if let Ok(raw) = serde_json::to_vec(&p) {
            let tmp = PathBuf::from(format!("{}.tmp", self.index_path().display()));
            if fs::write(&tmp, raw).is_ok() {
                let _ = fs::rename(&tmp, self.index_path());
            }
        }
    }

    pub fn load(&self) {
        if self.state_dir.as_os_str().is_empty() {
            return;
        }
        let Ok(raw) = fs::read(self.index_path()) else {
            return;
        };
        let Ok(p) = serde_json::from_slice::<PersistedClip>(&raw) else {
            return;
        };
        let mut g = self.inner.lock().unwrap();
        g.next_id = p.next_id;
        if p.last_prune > 0 {
            g.last_prune = Some(p.last_prune);
        }
        let mut keep = std::collections::HashSet::new();
        let mut thumbs = std::collections::HashSet::new();
        for pe in p.entries {
            let Ok(data) = fs::read(self.data_path(pe.hash)) else {
                continue;
            };
            if data.is_empty() {
                continue;
            }
            let mut e = ClipEntry {
                id: pe.id,
                kind: pe.kind,
                mime: pe.mime,
                size: pe.size,
                preview: pe.preview,
                thumb_path: pe.thumb,
                thumb_w: pe.thumb_w,
                thumb_h: pe.thumb_h,
                starred: pe.starred,
                hash: pe.hash,
                ts_nanos: pe.ts,
                data,
                thumb_bytes: pe.thumb_bytes,
            };
            if !e.thumb_path.is_empty() {
                match fs::metadata(&e.thumb_path) {
                    Err(_) => {
                        e.thumb_path.clear();
                        e.thumb_bytes = 0;
                        if e.kind == "image" {
                            e.kind = "binary".into();
                        }
                    }
                    Ok(fi) if e.thumb_bytes == 0 => e.thumb_bytes = fi.len() as usize,
                    _ => {}
                }
            }
            if e.id > g.next_id {
                g.next_id = e.id;
            }
            keep.insert(pe.hash);
            if !e.thumb_path.is_empty() {
                if let Some(name) = Path::new(&e.thumb_path).file_name() {
                    thumbs.insert(name.to_string_lossy().into_owned());
                }
            }
            g.entries.push(e);
        }
        drop(g);
        if let Ok(files) = fs::read_dir(&self.data_dir) {
            for f in files.flatten() {
                let name = f.file_name().to_string_lossy().into_owned();
                if let Some(hex) = name.strip_suffix(".bin") {
                    if let Ok(h) = u64::from_str_radix(hex, 16) {
                        if !keep.contains(&h) {
                            let _ = fs::remove_file(f.path());
                        }
                    }
                }
            }
        }
        if let Ok(files) = fs::read_dir(&self.cache_dir) {
            for f in files.flatten() {
                let name = f.file_name().to_string_lossy().into_owned();
                if name.ends_with(".png") && !thumbs.contains(&name) {
                    let _ = fs::remove_file(f.path());
                }
            }
        }
    }

    fn build_entry(&self, mime: &str, data: &[u8]) -> ClipEntry {
        let (kind, preview, thumb, w, h) = classify_clip(mime, data);
        let mut e = ClipEntry {
            kind,
            mime: mime.to_string(),
            size: data.len(),
            preview,
            thumb_w: w,
            thumb_h: h,
            hash: clip_hash(data),
            ts_nanos: now_nanos(),
            data: data.to_vec(),
            ..ClipEntry::default()
        };
        if let Some(thumb) = thumb {
            let p = self.cache_dir.join(format!("thumb-{:016x}.png", e.hash));
            if fs::create_dir_all(&self.cache_dir).is_ok() && fs::write(&p, &thumb).is_ok() {
                e.thumb_path = p.to_string_lossy().into_owned();
                e.thumb_bytes = thumb.len();
            } else {
                e.kind = "binary".into();
                e.thumb_w = 0;
                e.thumb_h = 0;
            }
        }
        e
    }

    pub fn push_locked_for_test(&self, e: ClipEntry) {
        let mut g = self.inner.lock().unwrap();
        push_locked(&mut g, e, self);
    }

    pub fn ingest(&self, mime: &str, data: &[u8]) {
        if data.is_empty() {
            return;
        }
        let data = if data.len() > CLIP_MAX_ENTRY_BYTES {
            &data[..CLIP_MAX_ENTRY_BYTES]
        } else {
            data
        };
        let e = self.build_entry(mime, data);
        self.write_data(e.hash, data);
        {
            let mut g = self.inner.lock().unwrap();
            push_locked(&mut g, e, self);
            self.persist_locked(&g);
        }
        self.publish();
    }

    pub fn star(&self, id: u64, starred: bool) -> Result<(), String> {
        let found = {
            let mut g = self.inner.lock().unwrap();
            let mut found = false;
            for e in &mut g.entries {
                if e.id == id {
                    e.starred = starred;
                    found = true;
                    break;
                }
            }
            if found {
                self.persist_locked(&g);
            }
            found
        };
        if !found {
            return Err(format!("no clipboard entry {id}"));
        }
        self.publish();
        Ok(())
    }

    pub fn promote_locked_for_test(&self, id: u64) -> Option<ClipEntry> {
        let mut g = self.inner.lock().unwrap();
        promote_locked(&mut g, id)
    }

    pub fn copy(&self, id: u64) -> Result<(), String> {
        let (data, mime) = {
            let mut g = self.inner.lock().unwrap();
            let Some(e) = promote_locked(&mut g, id) else {
                return Err(format!("no clipboard entry {id}"));
            };
            self.persist_locked(&g);
            (e.data, e.mime)
        };
        self.publish();
        wl_copy(&mime, &data)
    }

    pub fn copy_file(&self, mime: &str, path: &str) -> Result<(), String> {
        let mut data = fs::read(path).map_err(|e| e.to_string())?;
        if data.is_empty() {
            return Err(format!("clip-copy: empty file {path}"));
        }
        if data.len() > CLIP_MAX_ENTRY_BYTES {
            data.truncate(CLIP_MAX_ENTRY_BYTES);
        }
        wl_copy(mime, &data)?;
        self.ingest(mime, &data);
        Ok(())
    }

    pub fn del(&self, id: u64) {
        {
            let mut g = self.inner.lock().unwrap();
            if let Some(i) = g.entries.iter().position(|e| e.id == id) {
                let e = g.entries.remove(i);
                if !e.thumb_path.is_empty() {
                    let _ = fs::remove_file(&e.thumb_path);
                }
                if !self.data_dir.as_os_str().is_empty() {
                    let _ = fs::remove_file(self.data_path(e.hash));
                }
            }
            self.persist_locked(&g);
        }
        self.publish();
    }

    pub fn clear(&self) {
        {
            let mut g = self.inner.lock().unwrap();
            let mut kept = Vec::new();
            for e in g.entries.drain(..) {
                if e.starred {
                    kept.push(e);
                    continue;
                }
                if !e.thumb_path.is_empty() {
                    let _ = fs::remove_file(&e.thumb_path);
                }
                if !self.data_dir.as_os_str().is_empty() {
                    let _ = fs::remove_file(self.data_path(e.hash));
                }
            }
            g.entries = kept;
            self.persist_locked(&g);
        }
        self.publish();
    }

    fn publish(&self) {
        let Some(topic) = &self.topic else {
            return;
        };
        let g = self.inner.lock().unwrap();
        let frame = json!({ "entries": g.entries });
        drop(g);
        if let Ok(b) = serde_json::to_vec(&frame) {
            topic.publish(b);
        }
    }

    pub fn list(&self) -> Vec<ClipEntry> {
        self.inner.lock().unwrap().entries.clone()
    }

    pub fn stats(&self) -> ClipStats {
        let g = self.inner.lock().unwrap();
        let mut st = ClipStats {
            items: g.entries.len(),
            last_prune: g.last_prune.unwrap_or(0),
            ..ClipStats::default()
        };
        for e in &g.entries {
            let n = e.data.len() as i64 + e.thumb_bytes as i64;
            st.bytes += n;
            if e.starred {
                st.starred += 1;
            }
            match e.kind.as_str() {
                "text" => st.text_bytes += n,
                "image" => st.image_bytes += n,
                _ => st.other_bytes += n,
            }
        }
        st
    }

    pub fn prune_if_due(&self, on: bool, now: u64) -> bool {
        if !on {
            return false;
        }
        {
            let mut g = self.inner.lock().unwrap();
            match g.last_prune {
                None => {
                    g.last_prune = Some(now);
                    self.persist_locked(&g);
                    return false;
                }
                Some(last) if now.saturating_sub(last) < CLIP_PRUNE_EVERY.as_secs() => {
                    return false;
                }
                Some(_) => {
                    g.last_prune = Some(now);
                }
            }
        }
        self.clear();
        true
    }

    pub fn ids_for_test(&self) -> Vec<u64> {
        self.inner.lock().unwrap().entries.iter().map(|e| e.id).collect()
    }

    pub fn star_all_for_test(&self) {
        let mut g = self.inner.lock().unwrap();
        for e in &mut g.entries {
            e.starred = true;
        }
    }
}

fn push_locked(g: &mut ClipInner, mut e: ClipEntry, state: &ClipState) {
    if let Some(i) = g.entries.iter().position(|ex| ex.hash == e.hash) {
        e.id = g.entries[i].id;
        e.starred = g.entries[i].starred;
        g.entries.remove(i);
        g.entries.insert(0, e);
        return;
    }
    g.next_id += 1;
    e.id = g.next_id;
    g.entries.insert(0, e);
    if g.entries.len() > CLIP_MAX_ENTRIES {
        drop_oldest_unstarred(g, state);
    }
}

fn drop_oldest_unstarred(g: &mut ClipInner, state: &ClipState) {
    for i in (0..g.entries.len()).rev() {
        if g.entries[i].starred {
            continue;
        }
        let old = g.entries.remove(i);
        if !old.thumb_path.is_empty() {
            let _ = fs::remove_file(&old.thumb_path);
        }
        if !state.data_dir.as_os_str().is_empty() {
            let _ = fs::remove_file(state.data_path(old.hash));
        }
        return;
    }
}

fn promote_locked(g: &mut ClipInner, id: u64) -> Option<ClipEntry> {
    let i = g.entries.iter().position(|e| e.id == id)?;
    g.entries[i].ts_nanos = now_nanos();
    let e = g.entries.remove(i);
    g.entries.insert(0, e.clone());
    Some(e)
}

fn now_nanos() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0)
}

pub fn clip_hash(data: &[u8]) -> u64 {
    let mut hash = 0xcbf29ce484222325u64;
    for b in data {
        hash ^= u64::from(*b);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

pub fn truncate_runes(s: &str, n: usize) -> String {
    let chars: Vec<char> = s.chars().collect();
    if chars.len() <= n {
        s.to_string()
    } else {
        chars[..n].iter().collect()
    }
}

pub fn classify_clip(mime: &str, data: &[u8]) -> (String, String, Option<Vec<u8>>, i32, i32) {
    if mime.starts_with("text/") {
        let preview = truncate_runes(&String::from_utf8_lossy(data), CLIP_TEXT_PREVIEW_LEN);
        return ("text".into(), preview, None, 0, 0);
    }
    if mime.starts_with("image/") {
        if let Some((t, w, h)) = thumbnail_png(data, CLIP_THUMBNAIL_SIZE) {
            return ("image".into(), String::new(), Some(t), w, h);
        }
        return ("binary".into(), String::new(), None, 0, 0);
    }
    ("binary".into(), String::new(), None, 0, 0)
}

pub fn browser_internal_mime(t: &str) -> bool {
    t.starts_with("chromium/x-internal-")
}

pub fn pick_best_mime(offered: &[String]) -> String {
    let usable: Vec<String> = offered
        .iter()
        .filter(|t| !browser_internal_mime(t))
        .cloned()
        .collect();
    let has = |t: &str| usable.iter().any(|x| x == t);
    for t in [
        "text/plain;charset=utf-8",
        "text/plain",
        "UTF8_STRING",
        "STRING",
        "TEXT",
    ] {
        if has(t) {
            return t.to_string();
        }
    }
    for t in ["image/png", "image/jpeg", "image/bmp", "image/tiff"] {
        if has(t) {
            return t.to_string();
        }
    }
    usable.first().cloned().unwrap_or_default()
}

pub fn is_clip_persist_cmdline(argv: &[String]) -> bool {
    argv.iter()
        .any(|a| Path::new(a).file_name().and_then(|n| n.to_str()) == Some(CLIP_PERSIST_BIN))
}

pub fn is_clip_watcher_cmdline(argv: &[String], self_path: &str) -> bool {
    let has_self = argv.iter().any(|a| a == self_path);
    let has_ingest = argv.iter().any(|a| a == "__clip-ingest");
    has_self && has_ingest
}

fn clip_cache_dir() -> PathBuf {
    cache_home().join("toren").join("clipboard")
}

fn clip_state_dir() -> PathBuf {
    state_dir().join("toren").join("clipboard")
}

pub fn start(d: &Arc<Daemon>) {
    let cache = clip_cache_dir();
    let _ = fs::create_dir_all(&cache);
    let state = clip_state_dir();
    let data = state.join("data");
    let _ = fs::create_dir_all(&data);
    let topic = d.register_topic("clipboard");
    let s = Arc::new(ClipState::new(Some(topic), cache, state, data));
    s.load();
    *d.clip.lock().unwrap() = Some(s.clone());
    s.publish();

    let sc = s.clone();
    d.register_call(
        "clipboard.copy",
        Arc::new(move |raw| {
            let id = raw.get("entry").and_then(|v| v.as_u64()).unwrap_or(0);
            sc.copy(id)?;
            Ok(json!(null))
        }),
    );
    let sd = s.clone();
    d.register_call(
        "clipboard.delete",
        Arc::new(move |raw| {
            let id = raw.get("entry").and_then(|v| v.as_u64()).unwrap_or(0);
            sd.del(id);
            Ok(json!(null))
        }),
    );
    let scl = s.clone();
    d.register_call(
        "clipboard.clear",
        Arc::new(move |_| {
            scl.clear();
            Ok(json!(null))
        }),
    );
    let ss = s.clone();
    d.register_call(
        "clipboard.star",
        Arc::new(move |raw| {
            let id = raw.get("entry").and_then(|v| v.as_u64()).unwrap_or(0);
            let starred = raw.get("starred").and_then(|v| v.as_bool()).unwrap_or(false);
            ss.star(id, starred)?;
            Ok(json!(null))
        }),
    );
    let sl = s.clone();
    d.register_call(
        "clipboard.list",
        Arc::new(move |_| Ok(json!(sl.list()))),
    );
    let st = s.clone();
    d.register_call(
        "clipboard.stats",
        Arc::new(move |_| Ok(serde_json::to_value(st.stats()).unwrap_or(json!({})))),
    );

    if std::env::var("TOREN_SHELL_TEST").ok().as_deref() == Some("1") {
        return;
    }
    let sw = s.clone();
    thread::spawn(move || sw.watch());
    let sk = s.clone();
    thread::spawn(move || sk.keep_selection());
    let sp = s.clone();
    let dd = d.clone();
    thread::spawn(move || loop {
        let on = dd
            .settings_store()
            .map(|st| st.bool_at("clipboard.pruneWeekly"))
            .unwrap_or(false);
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        sp.prune_if_due(on, now);
        thread::sleep(Duration::from_secs(15 * 60));
    });
}

impl ClipState {
    fn watch(&self) {
        let Ok(self_path) = std::env::current_exe() else {
            return;
        };
        let self_s = self_path.to_string_lossy().into_owned();
        reap_stray_clip_watchers(&self_s);
        loop {
            let mut cmd = Command::new("wl-paste");
            cmd.args(["--watch", &self_s, "__clip-ingest"]);
            unsafe {
                cmd.pre_exec(|| {
                    libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL);
                    Ok(())
                });
            }
            match cmd.spawn() {
                Ok(mut child) => {
                    let _ = child.wait();
                }
                Err(_) => return,
            }
            thread::sleep(Duration::from_secs(2));
        }
    }

    fn keep_selection(&self) {
        reap_stray_clip_persist();
        loop {
            let mut cmd = Command::new(CLIP_PERSIST_BIN);
            cmd.args(["--clipboard", "regular"]);
            cmd.env(CLIP_PERSIST_ENV, "1");
            unsafe {
                cmd.pre_exec(|| {
                    libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL);
                    Ok(())
                });
            }
            match cmd.spawn() {
                Ok(mut child) => {
                    let _ = child.wait();
                }
                Err(_) => return,
            }
            thread::sleep(Duration::from_secs(2));
        }
    }
}

fn reap_stray_clip_watchers(self_path: &str) {
    let me = std::process::id();
    let Ok(entries) = fs::read_dir("/proc") else {
        return;
    };
    for e in entries.flatten() {
        let Ok(pid) = e.file_name().to_string_lossy().parse::<u32>() else {
            continue;
        };
        if pid == me {
            continue;
        }
        let Ok(raw) = fs::read(format!("/proc/{pid}/cmdline")) else {
            continue;
        };
        let argv: Vec<String> = raw
            .split(|b| *b == 0)
            .filter(|s| !s.is_empty())
            .map(|s| String::from_utf8_lossy(s).into_owned())
            .collect();
        if is_clip_watcher_cmdline(&argv, self_path) {
            unsafe {
                libc::kill(pid as i32, libc::SIGKILL);
            }
        }
    }
}

fn reap_stray_clip_persist() {
    let me = std::process::id();
    let Ok(entries) = fs::read_dir("/proc") else {
        return;
    };
    for e in entries.flatten() {
        let Ok(pid) = e.file_name().to_string_lossy().parse::<u32>() else {
            continue;
        };
        if pid == me {
            continue;
        }
        let Ok(raw) = fs::read(format!("/proc/{pid}/cmdline")) else {
            continue;
        };
        let argv: Vec<String> = raw
            .split(|b| *b == 0)
            .filter(|s| !s.is_empty())
            .map(|s| String::from_utf8_lossy(s).into_owned())
            .collect();
        if !is_clip_persist_cmdline(&argv) {
            continue;
        }
        let Ok(env) = fs::read(format!("/proc/{pid}/environ")) else {
            continue;
        };
        if !String::from_utf8_lossy(&env).contains(&format!("{CLIP_PERSIST_ENV}=1")) {
            continue;
        }
        unsafe {
            libc::kill(pid as i32, libc::SIGKILL);
        }
    }
}

fn wl_copy(mime: &str, data: &[u8]) -> Result<(), String> {
    let mut child = Command::new("wl-copy")
        .args(["--type", mime])
        .stdin(Stdio::piped())
        .spawn()
        .map_err(|e| e.to_string())?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin.write_all(data).map_err(|e| e.to_string())?;
    }
    let status = child.wait().map_err(|e| e.to_string())?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("wl-copy exited with {status}"))
    }
}

pub fn run_clip_ingest() {
    thread::spawn(|| {
        thread::sleep(Duration::from_secs(5));
        std::process::exit(0);
    });
    if let Ok(st) = std::env::var("CLIPBOARD_STATE") {
        if st == "clear" || st == "sensitive" {
            return;
        }
    }
    let Ok(types_out) = Command::new("wl-paste").arg("--list-types").output() else {
        return;
    };
    let offered: Vec<String> = String::from_utf8_lossy(&types_out.stdout)
        .split_whitespace()
        .map(|s| s.to_string())
        .collect();
    let mime = pick_best_mime(&offered);
    if mime.is_empty() {
        return;
    }
    let Ok(data_out) = Command::new("wl-paste").args(["-n", "-t", &mime]).output() else {
        return;
    };
    let mut data = data_out.stdout;
    if data.is_empty() {
        return;
    }
    if data.len() > CLIP_MAX_ENTRY_BYTES {
        data.truncate(CLIP_MAX_ENTRY_BYTES);
    }
    let Ok(mut conn) = UnixStream::connect(sock_path()) else {
        return;
    };
    let _ = conn.set_write_timeout(Some(Duration::from_secs(3)));
    let header = format!("clip-ingest {mime} {}\n", data.len());
    if conn.write_all(header.as_bytes()).is_err() {
        return;
    }
    let _ = conn.write_all(&data);
}

pub fn clip_ingest(d: &Daemon, cmd: &str, r: &mut impl Read) -> String {
    let Some(clip) = d.clip.lock().unwrap().clone() else {
        return "err clipboard not running".into();
    };
    let fields: Vec<&str> = cmd.split_whitespace().collect();
    if fields.len() != 3 {
        return "err clip-ingest: usage clip-ingest <mime> <len>".into();
    }
    let Ok(n) = fields[2].parse::<usize>() else {
        return "err clip-ingest: bad length".into();
    };
    if n > CLIP_MAX_ENTRY_BYTES {
        return "err clip-ingest: bad length".into();
    }
    let mut buf = vec![0u8; n];
    if r.read_exact(&mut buf).is_err() {
        return "err clip-ingest: short read".into();
    }
    clip.ingest(fields[1], &buf);
    "ok".into()
}

pub fn clip_copy(d: &Daemon, cmd: &str) -> String {
    let Some(clip) = d.clip.lock().unwrap().clone() else {
        return "err clipboard not running".into();
    };
    let mut parts = cmd.splitn(3, ' ');
    let _ = parts.next();
    let mime = parts.next().unwrap_or("");
    let path = parts.next().unwrap_or("");
    if mime.is_empty() || path.is_empty() {
        return "err clip-copy: usage clip-copy <mime> <path>".into();
    }
    match clip.copy_file(mime, path) {
        Ok(()) => "ok".into(),
        Err(e) => format!("err clip-copy: {e}"),
    }
}

// ── PNG codec (no extra crates) ─────────────────────────────────────────────

fn thumbnail_png(data: &[u8], max: i32) -> Option<(Vec<u8>, i32, i32)> {
    let (w, h, rgba) = decode_png(data)?;
    if w <= 0 || h <= 0 {
        return None;
    }
    let (nw, nh) = fit_box(w, h, max);
    let mut dst = vec![0u8; (nw * nh * 4) as usize];
    for y in 0..nh {
        let sy = y * h / nh;
        for x in 0..nw {
            let sx = x * w / nw;
            let si = ((sy * w + sx) * 4) as usize;
            let di = ((y * nw + x) * 4) as usize;
            dst[di..di + 4].copy_from_slice(&rgba[si..si + 4]);
        }
    }
    let encoded = encode_png(nw, nh, &dst)?;
    Some((encoded, nw, nh))
}

fn fit_box(w: i32, h: i32, max: i32) -> (i32, i32) {
    if w <= max && h <= max {
        return (w, h);
    }
    if w >= h {
        let mut nh = max * h / w;
        if nh < 1 {
            nh = 1;
        }
        (max, nh)
    } else {
        let mut nw = max * w / h;
        if nw < 1 {
            nw = 1;
        }
        (nw, max)
    }
}

pub fn encode_png(w: i32, h: i32, rgba: &[u8]) -> Option<Vec<u8>> {
    if w <= 0 || h <= 0 || rgba.len() < (w * h * 4) as usize {
        return None;
    }
    let mut raw = Vec::with_capacity(((w * 4 + 1) * h) as usize);
    for y in 0..h {
        raw.push(0);
        let start = (y * w * 4) as usize;
        raw.extend_from_slice(&rgba[start..start + (w * 4) as usize]);
    }
    let compressed = zlib_store(&raw);
    let mut out = vec![137, 80, 78, 71, 13, 10, 26, 10];
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&(w as u32).to_be_bytes());
    ihdr.extend_from_slice(&(h as u32).to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
    write_chunk(&mut out, b"IHDR", &ihdr);
    write_chunk(&mut out, b"IDAT", &compressed);
    write_chunk(&mut out, b"IEND", &[]);
    Some(out)
}

fn write_chunk(out: &mut Vec<u8>, typ: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(typ);
    out.extend_from_slice(data);
    let mut crc_src = Vec::from(*typ);
    crc_src.extend_from_slice(data);
    out.extend_from_slice(&crc32(&crc_src).to_be_bytes());
}

fn decode_png(data: &[u8]) -> Option<(i32, i32, Vec<u8>)> {
    if data.len() < 8 || data[..8] != [137, 80, 78, 71, 13, 10, 26, 10] {
        return None;
    }
    let mut i = 8;
    let mut w = 0i32;
    let mut h = 0i32;
    let mut bit_depth = 0u8;
    let mut color = 0u8;
    let mut idat = Vec::new();
    while i + 12 <= data.len() {
        let len = u32::from_be_bytes(data[i..i + 4].try_into().ok()?) as usize;
        if i + 12 + len > data.len() {
            return None;
        }
        let typ = &data[i + 4..i + 8];
        let chunk = &data[i + 8..i + 8 + len];
        if typ == b"IHDR" {
            if chunk.len() < 13 {
                return None;
            }
            w = u32::from_be_bytes(chunk[0..4].try_into().ok()?) as i32;
            h = u32::from_be_bytes(chunk[4..8].try_into().ok()?) as i32;
            bit_depth = chunk[8];
            color = chunk[9];
        } else if typ == b"IDAT" {
            idat.extend_from_slice(chunk);
        } else if typ == b"IEND" {
            break;
        }
        i += 12 + len;
    }
    if w <= 0 || h <= 0 || bit_depth != 8 {
        return None;
    }
    let bpp = match color {
        0 => 1,
        2 => 3,
        4 => 2,
        6 => 4,
        _ => return None,
    };
    let inflated = zlib_inflate(&idat)?;
    let stride = (w * bpp) as usize;
    if inflated.len() < (h as usize) * (stride + 1) {
        return None;
    }
    let mut prev = vec![0u8; stride];
    let mut rgba = vec![0u8; (w * h * 4) as usize];
    for y in 0..h as usize {
        let row_start = y * (stride + 1);
        let filter = inflated[row_start];
        let mut row = inflated[row_start + 1..row_start + 1 + stride].to_vec();
        unfilter(filter, &mut row, &prev, bpp as usize)?;
        for x in 0..w as usize {
            let di = (y * w as usize + x) * 4;
            match color {
                0 => {
                    let g = row[x];
                    rgba[di] = g;
                    rgba[di + 1] = g;
                    rgba[di + 2] = g;
                    rgba[di + 3] = 255;
                }
                2 => {
                    rgba[di] = row[x * 3];
                    rgba[di + 1] = row[x * 3 + 1];
                    rgba[di + 2] = row[x * 3 + 2];
                    rgba[di + 3] = 255;
                }
                4 => {
                    let g = row[x * 2];
                    rgba[di] = g;
                    rgba[di + 1] = g;
                    rgba[di + 2] = g;
                    rgba[di + 3] = row[x * 2 + 1];
                }
                _ => {
                    rgba[di..di + 4].copy_from_slice(&row[x * 4..x * 4 + 4]);
                }
            }
        }
        prev = row;
    }
    Some((w, h, rgba))
}

fn unfilter(filter: u8, row: &mut [u8], prev: &[u8], bpp: usize) -> Option<()> {
    match filter {
        0 => {}
        1 => {
            for i in bpp..row.len() {
                row[i] = row[i].wrapping_add(row[i - bpp]);
            }
        }
        2 => {
            for i in 0..row.len() {
                row[i] = row[i].wrapping_add(prev[i]);
            }
        }
        3 => {
            for i in 0..row.len() {
                let a = if i >= bpp { row[i - bpp] } else { 0 };
                let b = prev[i];
                row[i] = row[i].wrapping_add(((a as u16 + b as u16) / 2) as u8);
            }
        }
        4 => {
            for i in 0..row.len() {
                let a = if i >= bpp { row[i - bpp] } else { 0 };
                let b = prev[i];
                let c = if i >= bpp { prev[i - bpp] } else { 0 };
                row[i] = row[i].wrapping_add(paeth(a, b, c));
            }
        }
        _ => return None,
    }
    Some(())
}

fn paeth(a: u8, b: u8, c: u8) -> u8 {
    let p = a as i16 + b as i16 - c as i16;
    let pa = (p - a as i16).abs();
    let pb = (p - b as i16).abs();
    let pc = (p - c as i16).abs();
    if pa <= pb && pa <= pc {
        a
    } else if pb <= pc {
        b
    } else {
        c
    }
}

fn zlib_store(data: &[u8]) -> Vec<u8> {
    let mut out = vec![0x78, 0x01];
    let mut i = 0;
    while i < data.len() || data.is_empty() {
        let remaining = data.len() - i;
        let chunk = remaining.min(65535);
        let last = i + chunk >= data.len();
        out.push(if last { 1 } else { 0 });
        out.extend_from_slice(&(chunk as u16).to_le_bytes());
        out.extend_from_slice(&(!(chunk as u16)).to_le_bytes());
        out.extend_from_slice(&data[i..i + chunk]);
        i += chunk;
        if data.is_empty() {
            break;
        }
    }
    out.extend_from_slice(&adler32(data).to_be_bytes());
    out
}

fn zlib_inflate(data: &[u8]) -> Option<Vec<u8>> {
    if data.len() < 6 {
        return None;
    }
    inflate(&data[2..data.len() - 4])
}

struct BitReader<'a> {
    data: &'a [u8],
    pos: usize,
    bit: u32,
    buf: u32,
}

impl<'a> BitReader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self {
            data,
            pos: 0,
            bit: 0,
            buf: 0,
        }
    }
    fn get(&mut self, n: u32) -> Option<u32> {
        while self.bit < n {
            if self.pos >= self.data.len() {
                return None;
            }
            self.buf |= (self.data[self.pos] as u32) << self.bit;
            self.pos += 1;
            self.bit += 8;
        }
        let v = self.buf & ((1 << n) - 1);
        self.buf >>= n;
        self.bit -= n;
        Some(v)
    }
    fn align(&mut self) {
        self.buf = 0;
        self.bit = 0;
    }
}

fn inflate(data: &[u8]) -> Option<Vec<u8>> {
    let mut br = BitReader::new(data);
    let mut out = Vec::new();
    loop {
        let last = br.get(1)?;
        let typ = br.get(2)?;
        match typ {
            0 => {
                br.align();
                if br.pos + 4 > br.data.len() {
                    return None;
                }
                let len = u16::from_le_bytes(br.data[br.pos..br.pos + 2].try_into().ok()?) as usize;
                br.pos += 4;
                if br.pos + len > br.data.len() {
                    return None;
                }
                out.extend_from_slice(&br.data[br.pos..br.pos + len]);
                br.pos += len;
            }
            1 => inflate_huffman(&mut br, &mut out, &fixed_lit(), &fixed_dist())?,
            2 => {
                let (lit, dist) = read_dynamic_tables(&mut br)?;
                inflate_huffman(&mut br, &mut out, &lit, &dist)?;
            }
            _ => return None,
        }
        if last == 1 {
            break;
        }
    }
    Some(out)
}

struct Huff {
    counts: [u16; 16],
    symbols: Vec<u16>,
}

fn build_huff(lengths: &[u8]) -> Huff {
    let mut counts = [0u16; 16];
    for &l in lengths {
        if l > 0 {
            counts[l as usize] += 1;
        }
    }
    let mut offs = [0u16; 16];
    for i in 1..16 {
        offs[i] = offs[i - 1] + counts[i - 1];
    }
    let mut symbols = vec![0u16; lengths.len()];
    for (sym, &l) in lengths.iter().enumerate() {
        if l > 0 {
            symbols[offs[l as usize] as usize] = sym as u16;
            offs[l as usize] += 1;
        }
    }
    Huff { counts, symbols }
}

fn decode_sym(br: &mut BitReader, h: &Huff) -> Option<u16> {
    let mut code = 0i32;
    let mut first = 0i32;
    let mut index = 0i32;
    for len in 1..16 {
        code |= br.get(1)? as i32;
        let count = h.counts[len] as i32;
        if code - first < count {
            return Some(h.symbols[(index + (code - first)) as usize]);
        }
        index += count;
        first = (first + count) << 1;
        code <<= 1;
    }
    None
}

fn inflate_huffman(br: &mut BitReader, out: &mut Vec<u8>, lit: &Huff, dist: &Huff) -> Option<()> {
    const LEN_BASE: [u16; 29] = [
        3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115,
        131, 163, 195, 227, 258,
    ];
    const LEN_EXTRA: [u8; 29] = [
        0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
    ];
    const DIST_BASE: [u16; 30] = [
        1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
        2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
    ];
    const DIST_EXTRA: [u8; 30] = [
        0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12,
        13, 13,
    ];
    loop {
        let sym = decode_sym(br, lit)?;
        if sym < 256 {
            out.push(sym as u8);
        } else if sym == 256 {
            return Some(());
        } else {
            let idx = (sym - 257) as usize;
            if idx >= 29 {
                return None;
            }
            let len = LEN_BASE[idx] as usize + br.get(LEN_EXTRA[idx] as u32)? as usize;
            let dsym = decode_sym(br, dist)? as usize;
            if dsym >= 30 {
                return None;
            }
            let distv = DIST_BASE[dsym] as usize + br.get(DIST_EXTRA[dsym] as u32)? as usize;
            if distv == 0 || distv > out.len() {
                return None;
            }
            for _ in 0..len {
                let b = out[out.len() - distv];
                out.push(b);
            }
        }
    }
}

fn fixed_lit() -> Huff {
    let mut lengths = [0u8; 288];
    for i in 0..144 {
        lengths[i] = 8;
    }
    for i in 144..256 {
        lengths[i] = 9;
    }
    for i in 256..280 {
        lengths[i] = 7;
    }
    for i in 280..288 {
        lengths[i] = 8;
    }
    build_huff(&lengths)
}

fn fixed_dist() -> Huff {
    build_huff(&[5u8; 30])
}

fn read_dynamic_tables(br: &mut BitReader) -> Option<(Huff, Huff)> {
    let hlit = br.get(5)? as usize + 257;
    let hdist = br.get(5)? as usize + 1;
    let hclen = br.get(4)? as usize + 4;
    const ORDER: [usize; 19] = [16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15];
    let mut clen = [0u8; 19];
    for i in 0..hclen {
        clen[ORDER[i]] = br.get(3)? as u8;
    }
    let clh = build_huff(&clen);
    let mut lengths = vec![0u8; hlit + hdist];
    let mut i = 0;
    while i < lengths.len() {
        let sym = decode_sym(br, &clh)?;
        match sym {
            0..=15 => {
                lengths[i] = sym as u8;
                i += 1;
            }
            16 => {
                if i == 0 {
                    return None;
                }
                let rep = br.get(2)? as usize + 3;
                let prev = lengths[i - 1];
                for _ in 0..rep {
                    if i >= lengths.len() {
                        return None;
                    }
                    lengths[i] = prev;
                    i += 1;
                }
            }
            17 => {
                let rep = br.get(3)? as usize + 3;
                for _ in 0..rep {
                    if i >= lengths.len() {
                        return None;
                    }
                    lengths[i] = 0;
                    i += 1;
                }
            }
            18 => {
                let rep = br.get(7)? as usize + 11;
                for _ in 0..rep {
                    if i >= lengths.len() {
                        return None;
                    }
                    lengths[i] = 0;
                    i += 1;
                }
            }
            _ => return None,
        }
    }
    Some((build_huff(&lengths[..hlit]), build_huff(&lengths[hlit..])))
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xffff_ffffu32;
    for &b in data {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xedb8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

fn adler32(data: &[u8]) -> u32 {
    let mut a = 1u32;
    let mut b = 0u32;
    for &x in data {
        a = (a + u32::from(x)) % 65521;
        b = (b + a) % 65521;
    }
    (b << 16) | a
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::temp_dir;

    fn tiny_png(w: i32, h: i32) -> Vec<u8> {
        let mut rgba = vec![0u8; (w * h * 4) as usize];
        for px in rgba.chunks_mut(4) {
            px[0] = 10;
            px[1] = 20;
            px[2] = 30;
            px[3] = 255;
        }
        encode_png(w, h, &rgba).unwrap()
    }

    fn empty_state() -> ClipState {
        ClipState::new(None, PathBuf::new(), PathBuf::new(), PathBuf::new())
    }

    #[test]
    fn clip_history_rules() {
        let s = empty_state();
        for (i, h) in [100u64, 200, 300].into_iter().enumerate() {
            s.push_locked_for_test(ClipEntry {
                hash: h,
                kind: "text".into(),
                preview: format!("e{i}"),
                ..ClipEntry::default()
            });
        }
        assert_eq!(s.ids_for_test(), vec![3, 2, 1]);
        s.push_locked_for_test(ClipEntry {
            hash: 100,
            kind: "text".into(),
            preview: "dup".into(),
            ..ClipEntry::default()
        });
        assert_eq!(s.list().len(), 3);
        assert_eq!(s.ids_for_test(), vec![1, 3, 2]);
        assert_eq!(s.list()[0].preview, "dup");

        let s = empty_state();
        let n = CLIP_MAX_ENTRIES + 5;
        for i in 0..n {
            s.push_locked_for_test(ClipEntry {
                hash: 1000 + i as u64,
                ..ClipEntry::default()
            });
        }
        assert_eq!(s.list().len(), CLIP_MAX_ENTRIES);
        assert_eq!(s.list()[0].id, n as u64);
        assert_eq!(s.list().last().unwrap().id, 6);
    }

    #[test]
    fn clip_promote() {
        let s = empty_state();
        for h in [10u64, 20, 30] {
            s.push_locked_for_test(ClipEntry {
                hash: h,
                ..ClipEntry::default()
            });
        }
        assert!(s.promote_locked_for_test(1).is_some());
        assert_eq!(s.ids_for_test(), vec![1, 3, 2]);
        assert!(s.promote_locked_for_test(99).is_none());
    }

    #[test]
    fn classify_clip_cases() {
        let (kind, preview, thumb, _, _) = classify_clip("text/plain", &vec![b'a'; 250]);
        assert_eq!(kind, "text");
        assert_eq!(preview.chars().count(), CLIP_TEXT_PREVIEW_LEN);
        assert!(thumb.is_none());
        let png = tiny_png(8, 4);
        let (kind, _, thumb, w, h) = classify_clip("image/png", &png);
        assert_eq!(kind, "image");
        assert!(thumb.is_some());
        assert_eq!((w, h), (8, 4));
        let (kind, _, thumb, _, _) = classify_clip("image/png", b"not a png");
        assert_eq!(kind, "binary");
        assert!(thumb.is_none());
        assert_eq!(classify_clip("application/pdf", b"%PDF").0, "binary");
    }

    #[test]
    fn pick_best_mime_cases() {
        let cases: &[(&[&str], &str)] = &[
            (&["text/html", "text/plain", "text/plain;charset=utf-8"], "text/plain;charset=utf-8"),
            (&["text/html", "text/plain"], "text/plain"),
            (&["image/bmp", "STRING", "TEXT"], "STRING"),
            (&["image/bmp", "image/png"], "image/png"),
            (&["image/tiff", "image/jpeg"], "image/jpeg"),
            (&["application/x-thing"], "application/x-thing"),
            (&["chromium/x-internal-source-rfh-token"], ""),
            (&["chromium/x-internal-source-url"], ""),
            (&["chromium/x-internal-source-rfh-token", "image/png"], "image/png"),
            (&["chromium/x-internal-source-rfh-token", "text/plain"], "text/plain"),
            (&[], ""),
        ];
        for (offered, want) in cases {
            let offered: Vec<String> = offered.iter().map(|s| s.to_string()).collect();
            assert_eq!(pick_best_mime(&offered), *want);
        }
    }

    #[test]
    fn clip_ingest_size_rules() {
        let s = empty_state();
        s.ingest("text/plain", &[]);
        assert!(s.list().is_empty());
        s.ingest("text/plain", &vec![b'a'; CLIP_MAX_ENTRY_BYTES + 100]);
        assert_eq!(s.list().len(), 1);
        assert_eq!(s.list()[0].size, CLIP_MAX_ENTRY_BYTES);
    }

    #[test]
    fn truncate_runes_cases() {
        assert_eq!(truncate_runes("héllo", 3), "hél");
        assert_eq!(truncate_runes("hi", 5), "hi");
    }

    fn persist_state() -> (ClipState, PathBuf) {
        let dir = temp_dir();
        let data = dir.join("data");
        fs::create_dir_all(&data).unwrap();
        let cache = temp_dir();
        (
            ClipState::new(None, cache, dir.clone(), data),
            dir,
        )
    }

    #[test]
    fn clip_persistence() {
        let (s, dir) = persist_state();
        s.ingest("text/plain", b"hello");
        s.ingest("text/plain", b"world");
        let s2 = ClipState::new(None, s.cache_dir.clone(), dir.clone(), dir.join("data"));
        s2.load();
        assert_eq!(s2.list().len(), 2);
        assert_eq!(s2.list()[0].preview, "world");
        assert_eq!(s2.list()[0].data, b"world");
        assert_eq!(s2.inner.lock().unwrap().next_id, s.inner.lock().unwrap().next_id);
    }

    #[test]
    fn clip_star_persistence() {
        let (s, dir) = persist_state();
        s.ingest("text/plain", b"keep");
        s.ingest("text/plain", b"junk");
        s.star(1, true).unwrap();
        let s2 = ClipState::new(None, s.cache_dir.clone(), dir.clone(), dir.join("data"));
        s2.load();
        let mut by = std::collections::HashMap::new();
        for e in s2.list() {
            by.insert(e.preview, e.starred);
        }
        assert!(by["keep"]);
        assert!(!by["junk"]);
    }

    #[test]
    fn clip_star_duplicate_preserved() {
        let s = empty_state();
        s.push_locked_for_test(ClipEntry {
            hash: 100,
            kind: "text".into(),
            preview: "keep".into(),
            ..ClipEntry::default()
        });
        s.star(1, true).unwrap();
        s.push_locked_for_test(ClipEntry {
            hash: 100,
            kind: "text".into(),
            preview: "keep-again".into(),
            ..ClipEntry::default()
        });
        assert_eq!(s.list().len(), 1);
        assert!(s.list()[0].starred);
        assert_eq!(s.list()[0].id, 1);
    }

    #[test]
    fn clip_star_toggle_and_unknown() {
        let s = empty_state();
        s.push_locked_for_test(ClipEntry {
            hash: 1,
            kind: "text".into(),
            preview: "a".into(),
            ..ClipEntry::default()
        });
        s.star(1, true).unwrap();
        assert!(s.list()[0].starred);
        s.star(1, false).unwrap();
        assert!(!s.list()[0].starred);
        assert!(s.star(999, true).is_err());
    }

    #[test]
    fn clip_clear_preserves_starred() {
        let (s, _) = persist_state();
        s.ingest("text/plain", b"keep");
        s.ingest("text/plain", b"drop");
        let mut keep_hash = 0;
        let mut drop_hash = 0;
        for e in s.list() {
            if e.preview == "keep" {
                keep_hash = e.hash;
            } else {
                drop_hash = e.hash;
            }
        }
        s.star(1, true).unwrap();
        s.clear();
        assert_eq!(s.list().len(), 1);
        assert_eq!(s.list()[0].preview, "keep");
        assert!(s.data_path(keep_hash).exists());
        assert!(!s.data_path(drop_hash).exists());
    }

    #[test]
    fn clip_overflow_spare_starred() {
        let s = empty_state();
        for i in 0..CLIP_MAX_ENTRIES {
            s.push_locked_for_test(ClipEntry {
                hash: 1 + i as u64,
                ..ClipEntry::default()
            });
        }
        s.star(1, true).unwrap();
        for i in 0..5 {
            s.push_locked_for_test(ClipEntry {
                hash: 1000 + i as u64,
                ..ClipEntry::default()
            });
        }
        assert_eq!(s.list().len(), CLIP_MAX_ENTRIES);
        assert!(s.list().iter().any(|e| e.id == 1));
        let prev = s.ids_for_test();
        s.star_all_for_test();
        s.push_locked_for_test(ClipEntry {
            hash: 9999,
            ..ClipEntry::default()
        });
        let present: std::collections::HashSet<u64> = s.ids_for_test().into_iter().collect();
        for id in prev {
            assert!(present.contains(&id), "starred {id} evicted");
        }
    }

    #[test]
    fn clip_stats_survive_reload() {
        let (s, dir) = persist_state();
        s.ingest("text/plain", b"hello");
        s.ingest("image/png", &tiny_png(8, 8));
        s.star(1, true).unwrap();
        let st = s.stats();
        assert_eq!(st.items, 2);
        assert_eq!(st.starred, 1);
        assert_eq!(st.text_bytes, 5);
        assert!(st.image_bytes > tiny_png(8, 8).len() as i64);
        assert_eq!(st.bytes, st.text_bytes + st.image_bytes + st.other_bytes);
        let s2 = ClipState::new(None, s.cache_dir.clone(), dir.clone(), dir.join("data"));
        s2.load();
        assert_eq!(s2.stats(), st);
    }

    #[test]
    fn clip_auto_prune() {
        let (s, dir) = persist_state();
        s.ingest("text/plain", b"junk");
        s.ingest("text/plain", b"keep");
        s.star(2, true).unwrap();
        let now = 1_700_000_000u64;
        assert!(!s.prune_if_due(false, now));
        assert!(!s.prune_if_due(true, now));
        assert_eq!(s.list().len(), 2);
        assert!(!s.prune_if_due(true, now + CLIP_PRUNE_EVERY.as_secs() - 60));
        assert_eq!(s.list().len(), 2);
        assert!(s.prune_if_due(true, now + CLIP_PRUNE_EVERY.as_secs()));
        assert_eq!(s.list().len(), 1);
        assert_eq!(s.list()[0].preview, "keep");
        let s2 = ClipState::new(None, s.cache_dir.clone(), dir.clone(), dir.join("data"));
        s2.load();
        assert!(!s2.prune_if_due(true, now + CLIP_PRUNE_EVERY.as_secs() + 60));
    }

    #[test]
    fn clip_sweeps_orphan_thumbnails() {
        let (s, dir) = persist_state();
        s.ingest("image/png", &tiny_png(8, 8));
        assert_eq!(s.list().len(), 1);
        assert!(!s.list()[0].thumb_path.is_empty());
        let live = s.list()[0].thumb_path.clone();
        let orphan = s.cache_dir.join("thumb-00000000deadbeef.png");
        fs::write(&orphan, b"stale thumbnail bytes").unwrap();
        let s2 = ClipState::new(None, s.cache_dir.clone(), dir.clone(), dir.join("data"));
        s2.load();
        assert!(!orphan.exists());
        assert!(Path::new(&live).exists());
    }

    #[test]
    fn clip_persist_cmdline() {
        assert!(is_clip_persist_cmdline(&[
            "wl-clip-persist".into(),
            "--clipboard".into(),
            "regular".into()
        ]));
        assert!(is_clip_persist_cmdline(&[
            "/usr/bin/wl-clip-persist".into(),
            "--clipboard".into(),
            "regular".into()
        ]));
        assert!(!is_clip_persist_cmdline(&[
            "wl-paste".into(),
            "--watch".into(),
            "/home/u/.local/bin/toren-shell".into(),
            "__clip-ingest".into()
        ]));
        assert!(!is_clip_persist_cmdline(&[]));
    }

    #[test]
    fn clip_watcher_cmdline() {
        let selfp = "/home/u/.local/bin/toren-shell";
        assert!(is_clip_watcher_cmdline(
            &[
                "wl-paste".into(),
                "--watch".into(),
                selfp.into(),
                "__clip-ingest".into()
            ],
            selfp
        ));
        assert!(is_clip_watcher_cmdline(
            &[selfp.into(), "__clip-ingest".into()],
            selfp
        ));
        assert!(!is_clip_watcher_cmdline(
            &[
                "wl-paste".into(),
                "--watch".into(),
                "/usr/bin/cliphist".into(),
                "store".into()
            ],
            selfp
        ));
        assert!(!is_clip_watcher_cmdline(&[selfp.into(), "daemon".into()], selfp));
    }

    #[test]
    fn clip_list_snapshot() {
        let s = empty_state();
        assert!(s.list().is_empty());
        s.push_locked_for_test(ClipEntry {
            hash: 1,
            kind: "text".into(),
            preview: "a".into(),
            ..ClipEntry::default()
        });
        s.push_locked_for_test(ClipEntry {
            hash: 2,
            kind: "text".into(),
            preview: "b".into(),
            ..ClipEntry::default()
        });
        let mut got = s.list();
        assert_eq!(got.len(), 2);
        assert_eq!(got[0].hash, 2);
        got[0].hash = 99;
        assert_eq!(s.list()[0].hash, 2);
    }
}
