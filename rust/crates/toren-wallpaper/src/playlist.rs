use crate::config::{load_json, save_json};
use crate::store::Store;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc, Mutex, Weak};
use std::thread;
use std::time::Duration;

// Playlist is one ordered set of wallpapers the picker manages. Curated lists
// hold explicit member keys; smart lists resolve members from a saved query
// against the catalog. State persists to playlists.json in the store dir.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Playlist {
    pub id: i64,
    pub name: String,
    pub kind: String,
    pub source: String,
    pub order: String,
    pub dwell: i64,
    pub position: i64,
    #[serde(default)]
    pub members: Vec<String>,
}

// playlistAssignment binds one output (monitor) to the playlist rotating on it.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Assignment {
    pub output: String,
    pub id: i64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct PlaylistState {
    #[serde(default, rename = "playlists")]
    pub lists: Vec<Playlist>,
    #[serde(default)]
    pub assignments: Vec<Assignment>,
    #[serde(default, rename = "nextID")]
    pub next_id: i64,
}

// playlistManager owns playlist CRUD, per-output assignment, persistence, and
// the rotation timers. It mirrors randomRotation's ticker model, one ticker per
// active playlist, advancing position and applying to assigned outputs.
#[derive(Clone)]
pub struct PlaylistManager {
    pub inner: Arc<Mutex<PlaylistState>>,
    dir: PathBuf,
    pub store: Store,
    pub stops: Arc<Mutex<HashMap<i64, mpsc::Sender<()>>>>,
    daemon: Arc<Mutex<Option<Weak<crate::daemon::Inner>>>>,
}

impl PlaylistManager {
    pub fn new(cache: &Path, store: Store, _wall: PathBuf) -> Self {
        let dir = cache.join("wallpaper");
        let mut st: PlaylistState = load_json(&dir.join("playlists.json"));
        if st.next_id < 1 {
            st.next_id = 1;
        }
        Self {
            inner: Arc::new(Mutex::new(st)),
            dir,
            store,
            stops: Arc::new(Mutex::new(HashMap::new())),
            daemon: Arc::new(Mutex::new(None)),
        }
    }

    pub(crate) fn attach(&self, daemon: Weak<crate::daemon::Inner>) {
        *self.daemon.lock().unwrap() = Some(daemon);
    }

    fn save(&self, s: &PlaylistState) {
        save_json(&self.dir.join("playlists.json"), s);
    }

    fn find_index(s: &PlaylistState, id: i64) -> Option<usize> {
        s.lists.iter().position(|p| p.id == id)
    }

    pub fn create(&self, name: &str) -> i64 {
        let mut s = self.inner.lock().unwrap();
        let id = s.next_id;
        s.next_id += 1;
        s.lists.push(Playlist {
            id,
            name: name.into(),
            kind: "curated".into(),
            order: "added".into(),
            dwell: 300,
            ..Default::default()
        });
        self.save(&s);
        id
    }

    pub fn update(&self, id: i64, field: &str, value: &str) -> bool {
        let mut s = self.inner.lock().unwrap();
        let Some(idx) = Self::find_index(&s, id) else {
            return false;
        };
        match field {
            "name" => s.lists[idx].name = value.into(),
            "dwell" => s.lists[idx].dwell = parse_dwell(value),
            "source" => s.lists[idx].source = value.into(),
            "order" => s.lists[idx].order = value.into(),
            "kind" => s.lists[idx].kind = value.into(),
            _ => return false,
        }
        self.save(&s);
        if self.has_outputs_locked(&s, id) {
            self.start_rotation_locked(&s, id);
        }
        true
    }

    pub fn delete(&self, id: i64) -> bool {
        let mut s = self.inner.lock().unwrap();
        let found = Self::find_index(&s, id).is_some();
        s.lists.retain(|p| p.id != id);
        s.assignments.retain(|a| a.id != id);
        self.stop_rotation_locked(id);
        self.save(&s);
        found
    }

    pub fn add_member(&self, id: i64, key: &str) -> bool {
        let mut s = self.inner.lock().unwrap();
        let Some(idx) = Self::find_index(&s, id) else {
            return false;
        };
        if s.lists[idx].members.iter().any(|k| k == key) {
            return true;
        }
        s.lists[idx].members.push(key.into());
        self.save(&s);
        true
    }

    pub fn remove_member(&self, id: i64, key: &str) -> bool {
        let mut s = self.inner.lock().unwrap();
        let Some(idx) = Self::find_index(&s, id) else {
            return false;
        };
        s.lists[idx].members.retain(|k| k != key);
        self.save(&s);
        true
    }

    // moveMember shifts key by delta positions within a curated list.
    pub fn move_member(&self, id: i64, key: &str, delta: i64) -> bool {
        let mut s = self.inner.lock().unwrap();
        let Some(idx) = Self::find_index(&s, id) else {
            return false;
        };
        let Some(pos) = s.lists[idx].members.iter().position(|k| k == key) else {
            return false;
        };
        let len = s.lists[idx].members.len() as i64;
        let dst = (pos as i64 + delta).clamp(0, len - 1) as usize;
        let item = s.lists[idx].members.remove(pos);
        s.lists[idx].members.insert(dst, item);
        self.save(&s);
        true
    }

    // members resolves the ordered member rows for the picker's detail panel.
    pub fn members(&self, id: i64) -> Vec<Value> {
        let s = self.inner.lock().unwrap();
        let Some(idx) = Self::find_index(&s, id) else {
            return vec![];
        };
        self.resolve(&s.lists[idx])
            .into_iter()
            .map(|k| {
                if let Some(e) = self.store.get(&k) {
                    json!({
                        "key": e.key,
                        "kind": e.kind,
                        "preview": nullable(&e.video_prev),
                        "thumb": nullable(&e.thumb),
                        "thumb_sm": nullable(&e.thumb_sm),
                    })
                } else {
                    json!({"key": k})
                }
            })
            .collect()
    }

    // snapshot returns the playlists + assignments + outputs the picker renders.
    pub fn snapshot(&self, outputs: Vec<String>) -> Value {
        let s = self.inner.lock().unwrap();
        let lists: Vec<Value> = s
            .lists
            .iter()
            .map(|p| {
                json!({
                    "id": p.id,
                    "name": p.name,
                    "kind": if p.kind.is_empty() { "curated" } else { &p.kind },
                    "source": if p.source.is_empty() { Value::Null } else { json!(p.source) },
                    "order": if p.order.is_empty() { "added" } else { &p.order },
                    "dwell": dwell_or(p.dwell),
                    "position": p.position,
                    "count": self.resolve(p).len(),
                })
            })
            .collect();
        let assigns: Vec<Value> = s
            .assignments
            .iter()
            .map(|a| json!({"output": a.output, "id": a.id}))
            .collect();
        json!({"playlists": lists, "assignments": assigns, "outputs": outputs})
    }

    // assign binds output to playlist id (replacing any prior binding) and starts
    // rotation, applying the current member immediately.
    pub fn assign(&self, output: &str, id: i64) -> bool {
        let mut s = self.inner.lock().unwrap();
        if Self::find_index(&s, id).is_none() {
            return false;
        }
        s.assignments.retain(|a| a.output != output);
        s.assignments.push(Assignment {
            output: output.into(),
            id,
        });
        self.save(&s);
        self.start_rotation_locked(&s, id);
        self.apply_current_locked(&mut s, id, vec![output.to_string()]);
        true
    }

    // toggle flips output's binding to id: on if absent/different, off if same.
    pub fn toggle(&self, output: &str, id: i64) -> bool {
        let current = {
            let s = self.inner.lock().unwrap();
            s.assignments
                .iter()
                .find(|a| a.output == output)
                .map(|a| a.id)
        };
        if current == Some(id) {
            self.unassign(output)
        } else {
            self.assign(output, id)
        }
    }

    pub fn unassign(&self, output: &str) -> bool {
        let mut s = self.inner.lock().unwrap();
        let Some(pos) = s.assignments.iter().position(|a| a.output == output) else {
            return false;
        };
        let id = s.assignments[pos].id;
        s.assignments.retain(|a| a.output != output);
        self.save(&s);
        if !self.has_outputs_locked(&s, id) {
            self.stop_rotation_locked(id);
        }
        true
    }

    // stop unassigns every output from id and halts its rotation.
    pub fn stop(&self, id: i64) -> bool {
        let mut s = self.inner.lock().unwrap();
        s.assignments.retain(|a| a.id != id);
        self.stop_rotation_locked(id);
        self.save(&s);
        true
    }

    // stopAll halts every assigned playlist's rotation and drops its bindings,
    // so nothing auto-advances and resumeAll finds nothing to restart.
    pub fn stop_all(&self) {
        let ids = {
            let s = self.inner.lock().unwrap();
            let mut ids = Vec::new();
            for a in &s.assignments {
                if !ids.contains(&a.id) {
                    ids.push(a.id);
                }
            }
            ids
        };
        for id in ids {
            self.stop(id);
        }
    }

    // anyAssigned reports whether any playlist is bound to an output (i.e.
    // rotating).
    pub fn any_assigned(&self) -> bool {
        !self.inner.lock().unwrap().assignments.is_empty()
    }

    // playNow applies the current member of id to its outputs right away.
    pub fn play_now(&self, id: i64) -> bool {
        let mut s = self.inner.lock().unwrap();
        if Self::find_index(&s, id).is_none() {
            return false;
        }
        let outputs = self.outputs_for_locked(&s, id);
        self.apply_current_locked(&mut s, id, outputs);
        true
    }

    // resumeAll restarts rotation timers for every assigned playlist on startup.
    pub fn resume_all(&self) {
        let s = self.inner.lock().unwrap();
        let mut seen = Vec::new();
        for a in &s.assignments {
            if !seen.contains(&a.id) {
                seen.push(a.id);
            }
        }
        for id in seen {
            self.start_rotation_locked(&s, id);
        }
    }

    // ---- rotation ----

    fn start_rotation_locked(&self, s: &PlaylistState, id: i64) {
        self.stop_rotation_locked(id);
        let Some(idx) = Self::find_index(s, id) else {
            return;
        };
        let dwell = dwell_or(s.lists[idx].dwell);
        self.start_rotation_timer(id, Duration::from_secs(dwell.max(1) as u64));
    }

    fn start_rotation_timer(&self, id: i64, interval: Duration) {
        let (tx, rx) = mpsc::channel::<()>();
        self.stops.lock().unwrap().insert(id, tx);
        let manager = self.clone();
        thread::spawn(move || loop {
            match rx.recv_timeout(interval) {
                Ok(()) => continue,
                Err(mpsc::RecvTimeoutError::Timeout) => manager.advance(id),
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
        });
    }

    fn stop_rotation_locked(&self, id: i64) {
        self.stops.lock().unwrap().remove(&id);
    }

    // advance steps id to its next member and applies it to id's outputs.
    pub fn advance(&self, id: i64) {
        let mut s = self.inner.lock().unwrap();
        let Some(idx) = Self::find_index(&s, id) else {
            return;
        };
        let keys = self.resolve(&s.lists[idx]);
        if keys.is_empty() {
            return;
        }
        s.lists[idx].position = (s.lists[idx].position + 1).rem_euclid(keys.len() as i64);
        self.save(&s);
        let key = keys[s.lists[idx].position as usize].clone();
        let outputs = self.outputs_for_locked(&s, id);
        self.apply_key_locked(&key, &outputs);
    }

    fn apply_current_locked(&self, s: &mut PlaylistState, id: i64, outputs: Vec<String>) {
        let Some(idx) = Self::find_index(s, id) else {
            return;
        };
        let keys = self.resolve(&s.lists[idx]);
        if keys.is_empty() {
            return;
        }
        if s.lists[idx].position < 0 || s.lists[idx].position >= keys.len() as i64 {
            s.lists[idx].position = 0;
        }
        let key = keys[s.lists[idx].position as usize].clone();
        self.apply_key_locked(&key, &outputs);
    }

    fn apply_key_locked(&self, key: &str, outputs: &[String]) {
        let Some(e) = self.store.get(key) else {
            return;
        };
        let Some(inner) = self
            .daemon
            .lock()
            .unwrap()
            .as_ref()
            .and_then(Weak::upgrade)
        else {
            return;
        };
        let d = crate::daemon::Daemon { inner };
        let cfg = d.config();
        let path = if !e.video_file.is_empty() {
            PathBuf::from(&e.video_file)
        } else {
            cfg.wallpaper_dir().join(&e.name)
        };
        let path = path.to_string_lossy().to_string();
        let _ = crate::apply::apply_wallpaper(
            &d,
            &crate::verbs::type_of(&path),
            &path,
            "set",
            outputs,
            &HashMap::new(),
            &HashMap::new(),
        );
    }

    // resolve returns the ordered member keys for a list: explicit members for
    // curated, or a name-substring query over the catalog for smart lists.
    fn resolve(&self, pl: &Playlist) -> Vec<String> {
        let mut keys = if pl.kind == "smart" {
            let q = pl.source.trim().to_lowercase();
            self.store
                .list(false)
                .into_iter()
                .filter(|e| q.is_empty() || e.name.to_lowercase().contains(&q))
                .map(|e| e.key)
                .collect()
        } else {
            pl.members.clone()
        };
        if pl.order == "name" {
            keys.sort();
        }
        keys
    }

    // ---- assignment helpers ----

    #[cfg(test)]
    pub fn assigned(&self, output: &str) -> Option<i64> {
        self.inner
            .lock()
            .unwrap()
            .assignments
            .iter()
            .find(|a| a.output == output)
            .map(|a| a.id)
    }

    #[cfg(test)]
    pub fn has_outputs(&self, id: i64) -> bool {
        self.has_outputs_locked(&self.inner.lock().unwrap(), id)
    }

    fn has_outputs_locked(&self, s: &PlaylistState, id: i64) -> bool {
        s.assignments.iter().any(|a| a.id == id)
    }

    fn outputs_for_locked(&self, s: &PlaylistState, id: i64) -> Vec<String> {
        s.assignments
            .iter()
            .filter(|a| a.id == id)
            .map(|a| a.output.clone())
            .collect()
    }
}

fn nullable(s: &str) -> Value {
    if s.is_empty() {
        Value::Null
    } else {
        json!(s)
    }
}

pub fn dwell_or(d: i64) -> i64 {
    if d < 5 {
        300
    } else {
        d
    }
}

pub fn parse_dwell(s: &str) -> i64 {
    let trimmed = s.trim();
    if trimmed.is_empty() || !trimmed.chars().all(|c| c.is_ascii_digit()) {
        return 300;
    }
    dwell_or(trimmed.parse().unwrap_or(0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Entry;
    use std::fs;
    use std::time::{Instant, SystemTime, UNIX_EPOCH};

    fn setup() -> (PathBuf, PlaylistManager) {
        let d = std::env::temp_dir().join(format!(
            "toren-playlist-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&d).unwrap();
        let store = Store::open(&d);
        {
            let mut s = store.inner.lock().unwrap();
            for k in ["a.png", "b.png", "c.png"] {
                s.entries.insert(
                    k.into(),
                    Entry {
                        key: k.into(),
                        name: k.into(),
                        kind: "static".into(),
                        ..Default::default()
                    },
                );
            }
            s.entries.insert(
                "ocean-blue.png".into(),
                Entry {
                    key: "ocean-blue.png".into(),
                    name: "ocean-blue.png".into(),
                    ..Default::default()
                },
            );
            s.entries.insert(
                "ocean-deep.png".into(),
                Entry {
                    key: "ocean-deep.png".into(),
                    name: "ocean-deep.png".into(),
                    ..Default::default()
                },
            );
        }
        let m = PlaylistManager::new(&d, store, d.clone());
        (d, m)
    }

    #[test]
    fn crud_members_assign_advance_and_smart() {
        let (d, m) = setup();
        let id = m.create("Favourites");
        assert_eq!(id, 1);
        assert!(m.update(id, "dwell", "45"));
        for k in ["a.png", "b.png", "c.png", "a.png"] {
            m.add_member(id, k);
        }
        assert_eq!(m.members(id).len(), 3);
        m.move_member(id, "a.png", 2);
        assert_eq!(m.members(id)[2]["key"], "a.png");
        m.remove_member(id, "b.png");
        assert_eq!(m.members(id).len(), 2);
        assert!(m.assign("DP-1", id));
        assert_eq!(m.assigned("DP-1"), Some(id));
        assert!(m.stops.lock().unwrap().contains_key(&id));
        assert!(m.has_outputs(id));
        assert!(m.toggle("DP-1", id));
        assert_eq!(m.assigned("DP-1"), None);
        assert!(!m.has_outputs(id));
        assert!(!m.stops.lock().unwrap().contains_key(&id));
        m.assign("DP-1", id);
        m.assign("HDMI-A-1", id);
        m.stop(id);
        assert!(!m.has_outputs(id));
        assert!(!m.stops.lock().unwrap().contains_key(&id));
        assert!(m.play_now(id));
        assert!(!m.play_now(999));
        let pl = m.create("Wrap");
        for k in ["a.png", "b.png", "c.png"] {
            m.add_member(pl, k);
        }
        for want in [1, 2, 0, 1] {
            m.advance(pl);
            assert_eq!(
                m.inner
                    .lock()
                    .unwrap()
                    .lists
                    .iter()
                    .find(|p| p.id == pl)
                    .unwrap()
                    .position,
                want
            );
        }
        let smart = m.create("Ocean");
        m.update(smart, "kind", "smart");
        m.update(smart, "source", "ocean");
        assert_eq!(m.members(smart).len(), 2);
        let _ = fs::remove_dir_all(d);
    }

    #[test]
    fn assign_toggle_stop_and_resume_manage_timers() {
        let (d, m) = setup();
        let id = m.create("Rotation");
        m.add_member(id, "a.png");
        m.add_member(id, "b.png");
        assert!(m.assign("DP-1", id));
        assert!(m.stops.lock().unwrap().contains_key(&id));
        // Updating an active playlist restarts its timer.
        assert!(m.update(id, "dwell", "45"));
        assert!(m.stops.lock().unwrap().contains_key(&id));
        // Toggling the same binding off stops the rotation.
        assert!(m.toggle("DP-1", id));
        assert!(!m.has_outputs(id));
        assert!(!m.stops.lock().unwrap().contains_key(&id));
        // Assigning two outputs, unassigning one keeps the timer running.
        assert!(m.assign("DP-1", id));
        assert!(m.assign("HDMI-A-1", id));
        assert!(m.unassign("DP-1"));
        assert!(m.stops.lock().unwrap().contains_key(&id));
        assert!(m.unassign("HDMI-A-1"));
        assert!(!m.stops.lock().unwrap().contains_key(&id));
        // resumeAll restarts every distinct assigned playlist.
        assert!(m.assign("DP-1", id));
        m.stop(id);
        assert!(!m.stops.lock().unwrap().contains_key(&id));
        assert!(m.assign("DP-1", id));
        m.stops.lock().unwrap().clear();
        m.resume_all();
        assert!(m.stops.lock().unwrap().contains_key(&id));
        assert!(m.any_assigned());
        m.stop_all();
        assert!(!m.any_assigned());
        assert!(!m.stops.lock().unwrap().contains_key(&id));
        // Deleting an assigned playlist removes its binding and timer.
        assert!(m.assign("DP-1", id));
        assert!(m.delete(id));
        assert!(!m.stops.lock().unwrap().contains_key(&id));
        let _ = fs::remove_dir_all(d);
    }

    #[test]
    fn rotation_timer_advances_position() {
        let (d, m) = setup();
        let id = m.create("Timer");
        m.add_member(id, "a.png");
        m.add_member(id, "b.png");
        m.start_rotation_timer(id, Duration::from_millis(20));
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            let pos = m
                .inner
                .lock()
                .unwrap()
                .lists
                .iter()
                .find(|p| p.id == id)
                .unwrap()
                .position;
            if pos == 1 {
                break;
            }
            assert!(Instant::now() < deadline, "timer never advanced playlist");
            std::thread::sleep(Duration::from_millis(10));
        }
        m.stop_rotation_locked(id);
        std::thread::sleep(Duration::from_millis(60));
        let _ = fs::remove_dir_all(d);
    }

    #[test]
    fn assign_and_advance_apply_to_outputs_through_daemon() {
        let _lock = crate::TEST_ENV_LOCK.lock().unwrap();
        let root = std::env::temp_dir().join(format!(
            "toren-playlist-apply-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let walls = root.join("walls");
        let cache = root.join("cache");
        fs::create_dir_all(&walls).unwrap();
        fs::create_dir_all(&cache).unwrap();
        let _home = crate::TestEnv::set("HOME", &root);
        let _state = crate::TestEnv::set("XDG_STATE_HOME", root.join("state"));
        let _config = crate::TestEnv::set("XDG_CONFIG_HOME", root.join("config"));
        let _cache = crate::TestEnv::set("XDG_CACHE_HOME", root.join("cache"));
        let _headless = crate::TestEnv::set("ASURA_WALLPAPER_HEADLESS", "1");
        crate::image_codec::write_png(
            &crate::image_codec::RgbaImage::new(4, 4),
            &walls.join("a.png"),
        )
        .unwrap();
        crate::image_codec::write_png(
            &crate::image_codec::RgbaImage::new(4, 4),
            &walls.join("b.png"),
        )
        .unwrap();
        let mut cfg = crate::config::Config::default();
        cfg.paths.cache = cache.display().to_string();
        cfg.paths.wallpaper = walls.display().to_string();
        let d = crate::daemon::Daemon::new(cfg);
        {
            let mut s = d.store().inner.lock().unwrap();
            for k in ["a.png", "b.png"] {
                s.entries.insert(
                    k.into(),
                    Entry {
                        key: k.into(),
                        name: k.into(),
                        kind: "static".into(),
                        ..Default::default()
                    },
                );
            }
        }
        let m = d.playlists();
        let id = m.create("Apply");
        m.add_member(id, "a.png");
        m.add_member(id, "b.png");
        assert!(m.assign("DP-1", id));
        let state = d.outputs_state_raw();
        assert_eq!(state["DP-1"]["path"], json!(walls.join("a.png").display().to_string()));
        m.advance(id);
        let state = d.outputs_state_raw();
        assert_eq!(state["DP-1"]["path"], json!(walls.join("b.png").display().to_string()));
        m.stop(id);
        let _ = fs::remove_dir_all(root);
    }
}
