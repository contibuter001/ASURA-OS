//! Stage v2: per-wallpaper cut-out artifacts, the parallax layer stack, the
//! coalescing generation worker, IPC verbs and legacy registry/settings folds.

use crate::util;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};

pub const STAGE_EFFECT_OFF: &str = "off";
pub const STAGE_EFFECT_DEPTH: &str = "depth";
pub const STAGE_EFFECT_PARALLAX: &str = "parallax";

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct StageLayer {
    pub out: String,
    pub label: String,
    pub enabled: bool,
    pub front: bool,
    pub depth: f64,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct StageWall {
    pub effect: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub layers: Vec<StageLayer>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct StageWalls {
    pub current: String,
    pub walls: BTreeMap<String, StageWall>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct StageIndex {
    pub source: String,
    pub model: String,
    pub matting: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct StageQuality {
    pub model: String,
    pub matting: bool,
}

#[derive(Clone, Debug, Default)]
pub struct StageTarget {
    pub slot: String,
    pub source: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct StageWallFrame {
    pub effect: String,
    pub subject: String,
    pub background: String,
    pub rev: i64,
    pub layers: Vec<StageLayer>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct StageFrame {
    pub current: String,
    pub busy: bool,
    pub stage: String,
    pub percent: i32,
    pub walls: BTreeMap<String, StageWallFrame>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct WallpaperFrameEntry {
    pub path: String,
    pub live: bool,
    pub video: bool,
    pub depth: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct WallpaperFrame {
    #[serde(rename = "default")]
    pub default_entry: WallpaperFrameEntry,
    pub outputs: BTreeMap<String, WallpaperFrameEntry>,
}

impl WallpaperFrame {
    pub fn set_default_path(&mut self, p: &str) {
        self.default_entry = WallpaperFrameEntry {
            path: p.to_string(),
            ..Default::default()
        };
    }
}

pub type PublishFn = Arc<dyn Fn(&[u8]) + Send + Sync>;
pub type DepthPublishFn = Arc<dyn Fn(&str, &str, &str) + Send + Sync>;
pub type VoidFn = Arc<dyn Fn() + Send + Sync>;

static STAGE_CUT_PID: AtomicI32 = AtomicI32::new(0);

fn log_stage(what: &str, err: Option<&str>) {
    match err {
        Some(e) => eprintln!("stage: {what}: {e}"),
        None => eprintln!("stage: {what}"),
    }
}

pub fn stage_cut_pid() -> i32 {
    STAGE_CUT_PID.load(Ordering::SeqCst)
}

// --- paths -----------------------------------------------------------------

pub fn stage_walls_path() -> PathBuf {
    util::state_dir().join("toren").join("stage-walls.json")
}

pub fn stage_dir() -> PathBuf {
    util::home_dir().join("Pictures").join("Stage")
}

pub fn stage_stem(source: &str) -> String {
    let base = Path::new(source)
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    match base.rfind('.') {
        Some(i) => base[..i].to_string(),
        None => base,
    }
}

pub fn stage_wall_dir(source: &str) -> PathBuf {
    stage_dir().join(stage_stem(source))
}

pub fn stage_subject_out(source: &str) -> String {
    stage_wall_dir(source)
        .join("subject.png")
        .to_string_lossy()
        .into_owned()
}

pub fn stage_background_out(source: &str) -> String {
    stage_wall_dir(source)
        .join("background.png")
        .to_string_lossy()
        .into_owned()
}

pub fn stage_index_path(source: &str) -> PathBuf {
    stage_wall_dir(source).join(".index.json")
}

pub fn stage_progress_path() -> PathBuf {
    util::state_dir().join("toren").join("stage").join("progress")
}

fn file_mod_time(p: &str) -> i64 {
    fs::metadata(p)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn is_dir_path(p: &Path) -> bool {
    fs::metadata(p).map(|m| m.is_dir()).unwrap_or(false)
}

fn is_file_path(p: &Path) -> bool {
    fs::metadata(p).map(|m| m.is_file()).unwrap_or(false)
}

fn copy_file(src: &Path, dst: &Path) -> Result<(), String> {
    let body = fs::read(src).map_err(|e| e.to_string())?;
    if let Some(parent) = dst.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    fs::write(dst, body).map_err(|e| e.to_string())
}

fn write_json_file_atomic<T: Serialize>(path: &Path, v: &T) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let b = serde_json::to_vec_pretty(v).map_err(|e| e.to_string())?;
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let n = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let tmp = parent.join(format!(
        ".stage-{}-{}.tmp",
        std::process::id(),
        n
    ));
    fs::write(&tmp, &b).map_err(|e| e.to_string())?;
    if let Err(e) = fs::rename(&tmp, path) {
        let _ = fs::remove_file(&tmp);
        return Err(e.to_string());
    }
    Ok(())
}

// --- registry --------------------------------------------------------------

pub fn load_stage_walls() -> StageWalls {
    let mut w = StageWalls::default();
    if let Ok(b) = fs::read(stage_walls_path()) {
        if let Ok(parsed) = serde_json::from_slice::<StageWalls>(&b) {
            w = parsed;
        }
    }
    w
}

pub fn save_stage_walls(w: &StageWalls) -> Result<(), String> {
    write_json_file_atomic(&stage_walls_path(), w)
}

pub fn load_stage_index(source: &str) -> StageIndex {
    let mut idx = StageIndex::default();
    if let Ok(b) = fs::read(stage_index_path(source)) {
        if let Ok(parsed) = serde_json::from_slice::<StageIndex>(&b) {
            idx = parsed;
        }
    }
    idx
}

pub fn save_stage_index(source: &str, idx: &StageIndex) {
    if let Err(e) = write_json_file_atomic(&stage_index_path(source), idx) {
        log_stage("save index", Some(&e));
    }
}

// --- settings --------------------------------------------------------------

pub fn stage_config() -> StageQuality {
    let def = stage_quality_for("draft");
    let dir = util::toren_config_dir();
    if dir.as_os_str().is_empty() {
        return def;
    }
    let Ok(b) = fs::read(dir.join("stage.json")) else {
        return def;
    };
    let Ok(m) = serde_json::from_slice::<Map<String, Value>>(&b) else {
        return def;
    };
    let tier = m
        .get("quality")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    stage_quality_for(tier)
}

pub fn stage_quality_for(tier: &str) -> StageQuality {
    match tier {
        "standard" => StageQuality {
            model: "u2netp".into(),
            matting: true,
        },
        "fine" => StageQuality {
            model: "birefnet-general-lite".into(),
            matting: true,
        },
        _ => StageQuality {
            model: "u2netp".into(),
            matting: false,
        },
    }
}

// --- engine ----------------------------------------------------------------

pub fn stage_engine_bin() -> String {
    if let Some(bin) = util::env_nonempty("ASURA_STAGE_ENGINE") {
        return bin;
    }
    if let Some(dir) = util::env_nonempty("ASURA_SHELL_DIR") {
        let p = Path::new(&dir).join("scripts").join("toren-stage");
        if is_file_path(&p) {
            return p.to_string_lossy().into_owned();
        }
    }
    "toren-stage".into()
}

fn wait_child_timeout(
    child: &mut std::process::Child,
    deadline: Instant,
    kill_group: bool,
    record_pid: bool,
) -> Result<std::process::ExitStatus, String> {
    let pid = child.id() as i32;
    if record_pid {
        STAGE_CUT_PID.store(pid, Ordering::SeqCst);
    }
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                if record_pid {
                    STAGE_CUT_PID.store(0, Ordering::SeqCst);
                }
                return Ok(status);
            }
            Ok(None) => {
                if Instant::now() >= deadline {
                    if kill_group {
                        unsafe {
                            libc::kill(-pid, libc::SIGKILL);
                        }
                    } else {
                        let _ = child.kill();
                    }
                    let _ = child.wait();
                    if record_pid {
                        STAGE_CUT_PID.store(0, Ordering::SeqCst);
                    }
                    return Err("engine timed out".into());
                }
                thread::sleep(Duration::from_millis(10));
            }
            Err(e) => {
                if record_pid {
                    STAGE_CUT_PID.store(0, Ordering::SeqCst);
                }
                return Err(e.to_string());
            }
        }
    }
}

pub fn stage_engine_available() -> bool {
    let bin = stage_engine_bin();
    let mut cmd = Command::new(&bin);
    cmd.arg("check")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let Ok(mut child) = cmd.spawn() else {
        return false;
    };
    let deadline = Instant::now() + Duration::from_secs(5);
    matches!(wait_child_timeout(&mut child, deadline, false, false), Ok(s) if s.success())
}

pub fn stage_models_json() -> String {
    let bin = stage_engine_bin();
    let mut cmd = Command::new(&bin);
    cmd.args(["models", "--json"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let Ok(mut child) = cmd.spawn() else {
        return "err stage models: spawn failed".into();
    };
    let mut out = child.stdout.take();
    let deadline = Instant::now() + Duration::from_secs(10);
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return "err stage models: timed out".into();
                }
                thread::sleep(Duration::from_millis(10));
            }
            Err(e) => return format!("err stage models: {e}"),
        }
    };
    if !status.success() {
        return format!("err stage models: exit {status}");
    }
    let mut buf = Vec::new();
    if let Some(out) = out.as_mut() {
        let _ = std::io::Read::read_to_end(out, &mut buf);
    }
    String::from_utf8_lossy(&buf).trim().to_string()
}

/// Runs one engine subcommand bounded and cancellable, in its own process group.
pub fn run_engine(timeout: Duration, args: &[String]) -> Result<(), String> {
    let bin = stage_engine_bin();
    let mut cmd = Command::new(&bin);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    unsafe {
        cmd.pre_exec(|| {
            libc::setpgid(0, 0);
            Ok(())
        });
    }
    let mut child = cmd.spawn().map_err(|e| e.to_string())?;
    let deadline = Instant::now() + timeout;
    match wait_child_timeout(&mut child, deadline, true, true)? {
        s if s.success() => Ok(()),
        s => Err(format!("engine exit {s}")),
    }
}

pub fn stage_cancel() {
    let pid = STAGE_CUT_PID.load(Ordering::SeqCst);
    if pid <= 0 {
        return;
    }
    unsafe {
        libc::kill(-pid, libc::SIGKILL);
    }
}

// --- progress --------------------------------------------------------------

pub fn reset_stage_progress() {
    let p = stage_progress_path();
    if let Some(parent) = p.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let _ = fs::write(p, b"");
}

pub fn write_stage_progress(rec: &Value) {
    let p = stage_progress_path();
    if let Some(parent) = p.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let Ok(mut b) = serde_json::to_vec(rec) else {
        return;
    };
    b.push(b'\n');
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(&p) {
        let _ = f.write_all(&b);
    }
}

pub fn read_last_stage_phase() -> String {
    let Ok(b) = fs::read_to_string(stage_progress_path()) else {
        return String::new();
    };
    let mut phase = String::new();
    for line in b.split('\n') {
        let line = line.trim();
        if line.is_empty() || !line.starts_with('{') {
            continue;
        }
        let Ok(Value::Object(rec)) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        if let Some(Value::String(p)) = rec.get("phase") {
            phase = p.clone();
        }
    }
    phase
}

// --- reuse rules -----------------------------------------------------------

pub fn subject_fresh(source: &str, out: &str) -> bool {
    let ot = file_mod_time(out);
    ot > 0 && ot >= file_mod_time(source)
}

pub fn background_fresh(source: &str, out: &str) -> bool {
    subject_fresh(source, out)
}

fn subject_matches(source: &str, out: &str, q: &StageQuality) -> bool {
    if !subject_fresh(source, out) {
        return false;
    }
    let idx = load_stage_index(source);
    idx.source == source && idx.model == q.model && idx.matting == q.matting
}

// --- layers ----------------------------------------------------------------

pub fn new_subject_layer(out: &str) -> StageLayer {
    StageLayer {
        out: out.to_string(),
        label: "Subject".into(),
        enabled: true,
        front: true,
        depth: 0.5,
    }
}

fn manual_layer_re() -> &'static regex::Regex {
    static RE: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    RE.get_or_init(|| regex::Regex::new(r"^layer-(\d{2,})\.png$").unwrap())
}

fn manual_index(name: &str) -> Option<i32> {
    let caps = manual_layer_re().captures(name)?;
    caps[1].parse::<i32>().ok()
}

pub fn manual_layers(source: &str) -> Vec<StageLayer> {
    let dir = stage_wall_dir(source);
    let Ok(entries) = fs::read_dir(&dir) else {
        return vec![];
    };
    let mut found: Vec<(i32, StageLayer)> = Vec::new();
    for e in entries.flatten() {
        if e.path().is_dir() {
            continue;
        }
        let name = e.file_name().to_string_lossy().into_owned();
        let Some(idx) = manual_index(&name) else {
            continue;
        };
        let out = dir.join(&name).to_string_lossy().into_owned();
        found.push((
            idx,
            StageLayer {
                out,
                label: format!("Layer {idx}"),
                enabled: true,
                front: false,
                depth: 0.5,
            },
        ));
    }
    found.sort_by_key(|(idx, _)| *idx);
    found.into_iter().map(|(_, l)| l).collect()
}

pub fn next_manual_index(dir: &Path) -> i32 {
    let mut next = 1;
    if let Ok(entries) = fs::read_dir(dir) {
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if let Some(idx) = manual_index(&name) {
                if idx >= next {
                    next = idx + 1;
                }
            }
        }
    }
    next
}

pub fn derive_layers(source: &str, prev: &[StageLayer]) -> Vec<StageLayer> {
    let mut next = vec![new_subject_layer(&stage_subject_out(source))];
    next.extend(manual_layers(source));
    let mut by_out: BTreeMap<String, StageLayer> = BTreeMap::new();
    for p in prev {
        by_out.insert(p.out.clone(), p.clone());
    }
    for l in next.iter_mut() {
        if let Some(p) = by_out.get(&l.out) {
            l.enabled = p.enabled;
            l.front = p.front;
            l.depth = p.depth;
        }
    }
    next
}

// --- host / worker ---------------------------------------------------------

pub struct StageHost {
    wall: Mutex<WallpaperFrame>,
    pub busy: AtomicBool,
    pub force: AtomicBool,
    pub gen: AtomicBool,
    wake: Mutex<bool>,
    wake_cv: Condvar,
    publish: Mutex<Option<PublishFn>>,
    depth_publish: Mutex<Option<DepthPublishFn>>,
    depth_clear: Mutex<Option<VoidFn>>,
    on_wall_change: Mutex<Option<VoidFn>>,
}

impl Default for StageHost {
    fn default() -> Self {
        Self::new()
    }
}

impl StageHost {
    pub fn new() -> Self {
        Self {
            wall: Mutex::new(WallpaperFrame::default()),
            busy: AtomicBool::new(false),
            force: AtomicBool::new(false),
            gen: AtomicBool::new(false),
            wake: Mutex::new(false),
            wake_cv: Condvar::new(),
            publish: Mutex::new(None),
            depth_publish: Mutex::new(None),
            depth_clear: Mutex::new(None),
            on_wall_change: Mutex::new(None),
        }
    }

    pub fn set_publish(&self, cb: PublishFn) {
        *self.publish.lock().unwrap_or_else(|e| e.into_inner()) = Some(cb);
    }

    pub fn set_depth_publish(&self, cb: DepthPublishFn) {
        *self.depth_publish.lock().unwrap_or_else(|e| e.into_inner()) = Some(cb);
    }

    pub fn set_depth_clear(&self, cb: VoidFn) {
        *self.depth_clear.lock().unwrap_or_else(|e| e.into_inner()) = Some(cb);
    }

    pub fn set_on_wall_change(&self, cb: VoidFn) {
        *self.on_wall_change.lock().unwrap_or_else(|e| e.into_inner()) = Some(cb);
    }

    pub fn set_wall_frame(&self, f: WallpaperFrame) {
        *self.wall.lock().unwrap_or_else(|e| e.into_inner()) = f;
    }

    pub fn show_wall(&self, pic: &str) {
        let mut f = WallpaperFrame::default();
        f.set_default_path(pic);
        self.set_wall_frame(f);
    }

    pub fn current_wall(&self) -> String {
        self.wall
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .default_entry
            .path
            .clone()
    }

    pub fn wall_frame(&self) -> WallpaperFrame {
        self.wall
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    pub fn take_force(&self) -> bool {
        self.force.swap(false, Ordering::SeqCst)
    }

    pub fn take_gen(&self) -> bool {
        self.gen.swap(false, Ordering::SeqCst)
    }

    pub fn schedule_stage(&self) {
        let mut w = self.wake.lock().unwrap_or_else(|e| e.into_inner());
        *w = true;
        self.wake_cv.notify_one();
    }

    pub fn take_wake(&self) -> bool {
        let mut w = self.wake.lock().unwrap_or_else(|e| e.into_inner());
        std::mem::replace(&mut *w, false)
    }

    pub fn wait_wake(&self) -> bool {
        let mut w = self.wake.lock().unwrap_or_else(|e| e.into_inner());
        while !*w {
            w = self.wake_cv.wait(w).unwrap_or_else(|e| e.into_inner());
        }
        *w = false;
        true
    }

    fn depth_publish(&self, slot: &str, source: &str, out: &str) {
        let cb = self
            .depth_publish
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        if let Some(cb) = cb {
            cb(slot, source, out);
        }
    }

    fn depth_clear(&self) {
        let cb = self
            .depth_clear
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        if let Some(cb) = cb {
            cb();
        }
    }

    pub fn publish_stage(&self) {
        let frame = self.build_stage_frame();
        if let Ok(b) = serde_json::to_vec(&frame) {
            let cb = self.publish.lock().unwrap_or_else(|e| e.into_inner()).clone();
            if let Some(cb) = cb {
                cb(&b);
            }
        }
    }

    // --- wallpaper frame bridge ---

    pub fn consume_wallpaper_frame(&self, f: WallpaperFrame) {
        let (src_changed, wake_depth) = {
            let mut wall = self.wall.lock().unwrap_or_else(|e| e.into_inner());
            let src_changed = !same_wall_sources(&wall, &f);
            let wake_depth = src_changed || missing_depth(&f);
            *wall = f;
            (src_changed, wake_depth)
        };
        if wake_depth {
            self.schedule_stage();
        }
        if src_changed {
            let cb = self
                .on_wall_change
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone();
            if let Some(cb) = cb {
                cb();
            }
        }
    }

    pub fn consume_wallpaper_frames(&self, input: &str) {
        for line in input.lines() {
            let Ok(f) = serde_json::from_str::<WallpaperFrame>(line) else {
                continue;
            };
            self.consume_wallpaper_frame(f);
        }
    }

    // --- worker ---

    pub fn stage_worker(self: &Arc<Self>) {
        loop {
            self.wait_wake();
            self.reconcile_stage(self.take_force(), self.take_gen());
        }
    }

    // --- reconcile ---

    fn stage_targets(&self) -> Vec<StageTarget> {
        let f = self.wall_frame();
        let mut out = Vec::new();
        let d = &f.default_entry;
        if !d.path.is_empty()
            && !d.live
            && !d.video
            && !is_video_path(&d.path)
            && is_file_path(Path::new(&d.path))
        {
            out.push(StageTarget {
                slot: String::new(),
                source: d.path.clone(),
            });
        }
        for (name, e) in &f.outputs {
            if !e.path.is_empty()
                && !e.live
                && !e.video
                && !is_video_path(&e.path)
                && is_file_path(Path::new(&e.path))
            {
                out.push(StageTarget {
                    slot: name.clone(),
                    source: e.path.clone(),
                });
            }
        }
        out
    }

    pub fn reconcile_stage(&self, force: bool, gen: bool) {
        let wall = self.current_wall();
        let mut reg = load_stage_walls();
        if reg.current != wall {
            reg.current = wall;
            if let Err(e) = save_stage_walls(&reg) {
                log_stage("save current", Some(&e));
            }
        }
        let available = if force || gen {
            stage_engine_available()
        } else {
            false
        };
        let q = stage_config();
        let mut dirty = false;
        let mut subject_published = false;
        for t in self.stage_targets() {
            let mut e = reg.walls.get(&t.source).cloned().unwrap_or_default();
            let effect = e.effect.clone();
            if effect.is_empty() || effect == STAGE_EFFECT_OFF {
                continue;
            }
            let prev_bytes = serde_json::to_vec(&e).unwrap_or_default();
            let subject_exists =
                self.ensure_artifacts(&t.source, &effect, &q, force, gen, available);
            e.layers = derive_layers(&t.source, &e.layers);
            reg.walls.insert(t.source.clone(), e.clone());
            let new_bytes = serde_json::to_vec(&e).unwrap_or_default();
            if prev_bytes != new_bytes {
                dirty = true;
            }
            if effect == STAGE_EFFECT_DEPTH && subject_exists {
                self.depth_publish(&t.slot, &t.source, &stage_subject_out(&t.source));
                subject_published = true;
            }
        }
        if !subject_published {
            self.depth_clear();
        }
        if dirty {
            if let Err(e) = save_stage_walls(&reg) {
                log_stage("save walls", Some(&e));
            }
        }
        self.busy.store(false, Ordering::SeqCst);
        self.publish_stage();
    }

    fn ensure_artifacts(
        &self,
        source: &str,
        effect: &str,
        q: &StageQuality,
        force: bool,
        gen: bool,
        available: bool,
    ) -> bool {
        let subj = stage_subject_out(source);
        let bg = stage_background_out(source);
        let mut did_cut = false;
        let subject_exists = if force || (gen && !subject_matches(source, &subj, q)) {
            if available {
                if let Err(e) = self.run_cut(source, &subj, q) {
                    log_stage(&format!("cut {}", stage_stem(source)), Some(&e));
                    return false;
                }
                save_stage_index(
                    source,
                    &StageIndex {
                        source: source.to_string(),
                        model: q.model.clone(),
                        matting: q.matting,
                    },
                );
                did_cut = true;
                true
            } else {
                subject_fresh(source, &subj)
            }
        } else {
            subject_fresh(source, &subj)
        };
        if effect == STAGE_EFFECT_PARALLAX && subject_exists {
            if (did_cut || force || !background_fresh(source, &bg)) && available {
                if !did_cut {
                    reset_stage_progress();
                }
                if let Err(e) = self.run_inpaint(source, &subj, &bg) {
                    log_stage(&format!("inpaint {}", stage_stem(source)), Some(&e));
                }
            }
        }
        if did_cut {
            write_stage_progress(&serde_json::json!({"phase": "done"}));
        }
        subject_exists
    }

    fn engine_cut(&self, source: &str, out: &str, q: &StageQuality) -> Result<(), String> {
        if let Some(parent) = Path::new(out).parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let mut args = vec![
            "cut".to_string(),
            source.to_string(),
            out.to_string(),
            "--model".to_string(),
            q.model.clone(),
        ];
        if q.matting {
            args.push("--matting".into());
        }
        run_engine(Duration::from_secs(300), &args)?;
        if !is_file_path(Path::new(out)) {
            return Err("cut png missing".into());
        }
        Ok(())
    }

    fn run_cut(&self, source: &str, out: &str, q: &StageQuality) -> Result<(), String> {
        reset_stage_progress();
        self.busy.store(true, Ordering::SeqCst);
        write_stage_progress(&serde_json::json!({"phase": "cut", "model": q.model}));
        self.publish_stage();
        if let Err(e) = self.engine_cut(source, out, q) {
            write_stage_progress(&serde_json::json!({"phase": "error", "error": e}));
            return Err(e);
        }
        Ok(())
    }

    fn run_inpaint(&self, source: &str, subj: &str, bg: &str) -> Result<(), String> {
        self.busy.store(true, Ordering::SeqCst);
        write_stage_progress(&serde_json::json!({"phase": "inpaint"}));
        self.publish_stage();
        let args = vec![
            "inpaint".to_string(),
            source.to_string(),
            subj.to_string(),
            bg.to_string(),
        ];
        if let Err(e) = run_engine(Duration::from_secs(120), &args) {
            write_stage_progress(
                &serde_json::json!({"phase": "error", "error": e, "warning": "inpaint failed"}),
            );
            return Err(e);
        }
        Ok(())
    }

    // --- topic ---

    pub fn build_stage_frame(&self) -> StageFrame {
        let reg = load_stage_walls();
        let cur = self.current_wall();
        let busy = self.busy.load(Ordering::SeqCst);
        let mut stage_str = String::new();
        let mut percent = 0i32;
        if busy {
            match read_last_stage_phase().as_str() {
                "cut" => {
                    stage_str = "cut".into();
                    percent = 40;
                }
                "inpaint" => {
                    stage_str = "inpaint".into();
                    percent = 80;
                }
                _ => {
                    stage_str = String::new();
                    percent = 5;
                }
            }
        }
        let mut paths: BTreeSet<String> = BTreeSet::new();
        if !cur.is_empty() {
            paths.insert(cur.clone());
        }
        for t in self.stage_targets() {
            paths.insert(t.source);
        }
        let mut walls: BTreeMap<String, StageWallFrame> = BTreeMap::new();
        for p in paths {
            let e = reg.walls.get(&p).cloned().unwrap_or_default();
            let effect = if e.effect.is_empty() {
                STAGE_EFFECT_OFF.to_string()
            } else {
                e.effect
            };
            let mut wf = StageWallFrame {
                effect: effect.clone(),
                layers: vec![],
                ..Default::default()
            };
            if effect != STAGE_EFFECT_OFF {
                let layers = derive_layers(&p, &e.layers);
                let subj = stage_subject_out(&p);
                if subject_fresh(&p, &subj) {
                    wf.subject = subj;
                }
                let mut rev: i64 = 0;
                if effect == STAGE_EFFECT_PARALLAX {
                    let bg = stage_background_out(&p);
                    if is_file_path(Path::new(&bg)) {
                        wf.background = bg;
                        let r = file_mod_time(&wf.background);
                        if r > rev {
                            rev = r;
                        }
                    }
                }
                for l in &layers {
                    let r = file_mod_time(&l.out);
                    if r > rev {
                        rev = r;
                    }
                }
                wf.rev = rev;
                wf.layers = layers;
            }
            walls.insert(p, wf);
        }
        StageFrame {
            current: cur,
            busy,
            stage: stage_str,
            percent,
            walls,
        }
    }

    pub fn stage_status_json(&self) -> String {
        serde_json::to_string(&self.build_stage_frame()).unwrap_or_else(|_| "{}".into())
    }

    // --- verbs ---

    pub fn stage_set_effect(&self, eff: &str) {
        let wall = self.current_wall();
        if wall.is_empty() {
            return;
        }
        let mut reg = load_stage_walls();
        let mut e = reg.walls.get(&wall).cloned().unwrap_or_default();
        e.effect = eff.to_string();
        reg.walls.insert(wall.clone(), e);
        reg.current = wall;
        if let Err(err) = save_stage_walls(&reg) {
            log_stage("set-effect save", Some(&err));
        }
        if eff == STAGE_EFFECT_OFF {
            self.depth_clear();
            self.publish_stage();
            return;
        }
        self.gen.store(true, Ordering::SeqCst);
        self.schedule_stage();
        self.publish_stage();
    }

    pub fn stage_set_layer(&self, index_arg: &str, body: &str) -> Result<(), String> {
        let wall = self.current_wall();
        if wall.is_empty() {
            return Err("no active wallpaper".into());
        }
        let index: i32 = index_arg
            .parse()
            .map_err(|_| format!("bad index: {index_arg}"))?;
        #[derive(Deserialize)]
        struct Patch {
            enabled: Option<bool>,
            front: Option<bool>,
            depth: Option<f64>,
        }
        let patch: Patch = serde_json::from_str(body).map_err(|e| e.to_string())?;
        let mut reg = load_stage_walls();
        let mut e = reg.walls.get(&wall).cloned().unwrap_or_default();
        e.layers = derive_layers(&wall, &e.layers);
        if index < 0 || index as usize >= e.layers.len() {
            return Err(format!("layer index out of range: {index}"));
        }
        let i = index as usize;
        if let Some(v) = patch.enabled {
            e.layers[i].enabled = v;
        }
        if let Some(v) = patch.front {
            e.layers[i].front = v;
        }
        if let Some(v) = patch.depth {
            e.layers[i].depth = v;
        }
        reg.walls.insert(wall.clone(), e);
        reg.current = wall;
        save_stage_walls(&reg)?;
        self.publish_stage();
        Ok(())
    }

    pub fn stage_add_layer(&self, src: &str) -> Result<String, String> {
        let wall = self.current_wall();
        if wall.is_empty() {
            return Err("no active wallpaper".into());
        }
        if src.is_empty() {
            return Err("empty source path".into());
        }
        let meta = fs::metadata(src).map_err(|_| format!("source not a file: {src}"))?;
        if meta.is_dir() {
            return Err(format!("source not a file: {src}"));
        }
        let dir = stage_wall_dir(&wall);
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let dst = dir.join(format!("layer-{:02}.png", next_manual_index(&dir)));
        copy_file(Path::new(src), &dst)?;
        self.schedule_stage();
        Ok(dst.to_string_lossy().into_owned())
    }

    pub fn stage_cut_layer(self: &Arc<Self>, src: &str) -> Result<String, String> {
        let wall = self.current_wall();
        if wall.is_empty() {
            return Err("no active wallpaper".into());
        }
        if src.is_empty() {
            return Err("empty source path".into());
        }
        let meta = fs::metadata(src).map_err(|_| format!("source not a file: {src}"))?;
        if meta.is_dir() {
            return Err(format!("source not a file: {src}"));
        }
        let dir = stage_wall_dir(&wall);
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let dst = dir.join(format!("layer-{:02}.png", next_manual_index(&dir)));
        let dst_s = dst.to_string_lossy().into_owned();
        let q = stage_config();
        let host = self.clone();
        let src_s = src.to_string();
        let dst_for_thread = dst_s.clone();
        thread::spawn(move || {
            host.busy.store(true, Ordering::SeqCst);
            reset_stage_progress();
            write_stage_progress(&serde_json::json!({"phase": "cut", "model": q.model}));
            host.publish_stage();
            match host.engine_cut(&src_s, &dst_for_thread, &q) {
                Err(e) => {
                    write_stage_progress(
                        &serde_json::json!({"phase": "error", "error": e}),
                    );
                    log_stage(&format!("cut-layer {}", stage_stem(&wall)), Some(&e));
                }
                Ok(()) => {
                    write_stage_progress(&serde_json::json!({"phase": "done"}));
                }
            }
            host.busy.store(false, Ordering::SeqCst);
            host.schedule_stage();
        });
        Ok(dst_s)
    }

    pub fn stage_remove_layer(&self, index_arg: &str) -> Result<(), String> {
        let wall = self.current_wall();
        if wall.is_empty() {
            return Err("no active wallpaper".into());
        }
        let index: i32 = index_arg
            .parse()
            .map_err(|_| format!("bad index: {index_arg}"))?;
        if index == 0 {
            return Err("cannot remove the subject".into());
        }
        let reg = load_stage_walls();
        let mut e = reg.walls.get(&wall).cloned().unwrap_or_default();
        e.layers = derive_layers(&wall, &e.layers);
        if index < 0 || index as usize >= e.layers.len() {
            return Err(format!("layer index out of range: {index}"));
        }
        let out = e.layers[index as usize].out.clone();
        let clean = Path::new(&out).to_path_buf();
        let dir = stage_wall_dir(&wall);
        let parent_ok = clean.parent().map(|p| p == dir.as_path()).unwrap_or(false);
        let name = clean
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        if !parent_ok || !manual_layer_re().is_match(&name) {
            return Err(format!("not a manual layer: {out}"));
        }
        fs::remove_file(&clean).map_err(|e| e.to_string())?;
        self.schedule_stage();
        Ok(())
    }

    pub fn stage_clear(&self) {
        let wall = self.current_wall();
        if !wall.is_empty() {
            let dir = stage_wall_dir(&wall);
            for n in ["subject.png", "background.png", ".index.json"] {
                let _ = fs::remove_file(dir.join(n));
            }
        }
        self.schedule_stage();
    }
}

fn is_video_path(p: &str) -> bool {
    let ext = Path::new(p)
        .extension()
        .map(|s| format!(".{}", s.to_string_lossy().to_lowercase()))
        .unwrap_or_default();
    matches!(ext.as_str(), ".mp4" | ".webm" | ".mkv" | ".mov")
}

fn same_wall_sources(a: &WallpaperFrame, b: &WallpaperFrame) -> bool {
    if a.default_entry.path != b.default_entry.path
        || a.default_entry.live != b.default_entry.live
    {
        return false;
    }
    if a.outputs.len() != b.outputs.len() {
        return false;
    }
    for (name, ae) in &a.outputs {
        match b.outputs.get(name) {
            Some(be) if ae.path == be.path && ae.live == be.live => {}
            _ => return false,
        }
    }
    true
}

fn missing_depth(f: &WallpaperFrame) -> bool {
    if !f.default_entry.path.is_empty()
        && !f.default_entry.live
        && f.default_entry.depth.is_empty()
    {
        return true;
    }
    f.outputs.values().any(|e| {
        !e.path.is_empty() && !e.live && e.depth.is_empty()
    })
}

// --- migration -------------------------------------------------------------

#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
struct StageWallV1 {
    effect: String,
    mode: String,
    scene: Vec<String>,
    layers: Vec<Map<String, Value>>,
}

#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
struct StageWallsV1 {
    current: String,
    walls: BTreeMap<String, StageWallV1>,
}

#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
struct LegacyDepthWalls {
    walls: BTreeMap<String, bool>,
}

#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(default)]
struct LegacyParallaxLayer {
    out: String,
    rev: i64,
    label: String,
    depth: f32,
    area: f32,
}

#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
struct LegacyParallaxWall {
    enabled: bool,
    mode: String,
    scene: Vec<String>,
}

#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
struct LegacyParallaxWalls {
    walls: BTreeMap<String, LegacyParallaxWall>,
    layers: BTreeMap<String, Vec<LegacyParallaxLayer>>,
}

pub fn legacy_depth_walls_path() -> PathBuf {
    util::state_dir().join("toren").join("depth-walls.json")
}

pub fn legacy_depth_dir() -> PathBuf {
    util::home_dir().join("Pictures").join("Depth")
}

pub fn legacy_parallax_dir() -> PathBuf {
    util::home_dir().join("Pictures").join("Parallax")
}

pub fn legacy_layers_path() -> PathBuf {
    legacy_parallax_dir().join("layers.pz")
}

fn load_legacy_depth_walls() -> BTreeMap<String, bool> {
    let Ok(b) = fs::read(legacy_depth_walls_path()) else {
        return BTreeMap::new();
    };
    let Ok(dw) = serde_json::from_slice::<LegacyDepthWalls>(&b) else {
        return BTreeMap::new();
    };
    dw.walls
}

fn load_legacy_parallax_walls() -> LegacyParallaxWalls {
    let Ok(b) = fs::read(legacy_layers_path()) else {
        return LegacyParallaxWalls::default();
    };
    serde_json::from_slice::<LegacyParallaxWalls>(&b).unwrap_or_default()
}

pub fn stage_migration_marker() -> PathBuf {
    util::state_dir()
        .join("toren")
        .join("migrations")
        .join("toren-stage-v2")
}

pub fn migrate_stage() {
    let marker = stage_migration_marker();
    if is_file_path(&marker) {
        return;
    }
    if let Err(e) = migrate_stage_registry() {
        log_stage("migrate registry", Some(&e));
        return;
    }
    migrate_stage_settings();
    if let Some(parent) = marker.parent() {
        if let Err(e) = fs::create_dir_all(parent) {
            log_stage("migrate marker dir", Some(&e.to_string()));
            return;
        }
    }
    if let Err(e) = fs::write(&marker, b"toren-stage v2 migration complete\n") {
        log_stage("migrate marker", Some(&e.to_string()));
    }
}

fn migrate_stage_registry() -> Result<(), String> {
    let mut raw = StageWallsV1::default();
    if let Ok(b) = fs::read(stage_walls_path()) {
        if let Ok(parsed) = serde_json::from_slice::<StageWallsV1>(&b) {
            raw = parsed;
        }
    }
    let mut claimed: BTreeSet<String> = BTreeSet::new();
    for path in raw.walls.keys() {
        claimed.insert(path.clone());
    }
    let mut out = StageWalls {
        current: raw.current.clone(),
        walls: BTreeMap::new(),
    };
    migrate_legacy_registry(&mut out, &claimed);
    for (path, w) in &raw.walls {
        out.walls
            .insert(path.clone(), fold_stage_wall_v1(path, w));
    }
    save_stage_walls(&out)
}

fn migrate_legacy_registry(out: &mut StageWalls, claimed: &BTreeSet<String>) {
    let depth_walls = load_legacy_depth_walls();
    let lp = load_legacy_parallax_walls();
    for (path, w) in &lp.walls {
        if !w.enabled || claimed.contains(path) {
            continue;
        }
        let layers = migrate_parallax_folder(
            path,
            w,
            lp.layers.get(path).cloned().unwrap_or_default(),
        );
        let mut e = out.walls.get(path).cloned().unwrap_or_default();
        e.effect = STAGE_EFFECT_PARALLAX.into();
        if !layers.is_empty() {
            e.layers = layers;
        }
        out.walls.insert(path.clone(), e);
    }
    for (path, on) in &depth_walls {
        if !*on || claimed.contains(path) {
            continue;
        }
        migrate_depth_png(path);
        let mut e = out.walls.get(path).cloned().unwrap_or_default();
        if e.effect.is_empty() || e.effect == STAGE_EFFECT_OFF {
            e.effect = STAGE_EFFECT_DEPTH.into();
        }
        if e.layers.is_empty() {
            e.layers = vec![new_subject_layer(&stage_subject_out(path))];
        }
        out.walls.insert(path.clone(), e);
    }
}

fn migrate_parallax_folder(
    path: &str,
    w: &LegacyParallaxWall,
    layers: Vec<LegacyParallaxLayer>,
) -> Vec<StageLayer> {
    let stem = stage_stem(path);
    let src = legacy_parallax_dir().join(&stem);
    let dst = stage_wall_dir(path);
    if is_dir_path(&src) && !is_dir_path(&dst) {
        if let Some(parent) = dst.parent() {
            if let Err(e) = fs::create_dir_all(parent) {
                log_stage(&format!("migrate parallax mkdir {stem}"), Some(&e.to_string()));
            } else if let Err(e) = fs::rename(&src, &dst) {
                log_stage(&format!("migrate move parallax {stem}"), Some(&e.to_string()));
            }
        }
    }
    let auto = w.mode.is_empty() || w.mode == "auto";
    if auto {
        let l1 = dst.join("layer-01.png");
        let sp = dst.join("subject.png");
        if is_file_path(&l1) && !is_file_path(&sp) {
            if let Err(e) = fs::rename(&l1, &sp) {
                log_stage(&format!("migrate rename subject {stem}"), Some(&e.to_string()));
            }
        }
    }
    let front = scene_front(&w.scene, layers.len());
    let mut v2: Vec<StageLayer> = Vec::with_capacity(layers.len() + 1);
    let mut has_subject = false;
    for (i, ol) in layers.iter().enumerate() {
        let mut base = Path::new(&ol.out)
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        if auto && base == "layer-01.png" {
            base = "subject.png".into();
        }
        let mut nl = StageLayer {
            out: dst.join(&base).to_string_lossy().into_owned(),
            label: ol.label.clone(),
            enabled: true,
            front: false,
            depth: ol.depth as f64,
        };
        if base == "subject.png" {
            nl.label = "Subject".into();
            has_subject = true;
        } else if nl.label.is_empty() {
            nl.label = format!("Layer {}", i + 1);
        }
        if i < front.len() {
            nl.front = front[i];
        }
        if nl.depth == 0.0 {
            nl.depth = 0.5;
        }
        v2.push(nl);
    }
    if !has_subject {
        v2.insert(0, new_subject_layer(&stage_subject_out(path)));
    }
    v2
}

fn migrate_depth_png(path: &str) {
    let stem = stage_stem(path);
    let src = legacy_depth_dir().join(format!("{stem}-depth.png"));
    if !is_file_path(&src) {
        return;
    }
    let dst = stage_subject_out(path);
    if is_file_path(Path::new(&dst)) {
        log_stage(
            &format!("migrate depth {stem}: subject already present, left in place"),
            None,
        );
        return;
    }
    if let Some(parent) = Path::new(&dst).parent() {
        if let Err(e) = fs::create_dir_all(parent) {
            log_stage(&format!("migrate depth mkdir {stem}"), Some(&e.to_string()));
            return;
        }
    }
    if let Err(e) = fs::rename(&src, &dst) {
        log_stage(&format!("migrate move depth {stem}"), Some(&e.to_string()));
    }
}

fn fold_stage_wall_v1(path: &str, w: &StageWallV1) -> StageWall {
    let mut eff = if w.effect == "subject" {
        STAGE_EFFECT_DEPTH.to_string()
    } else {
        w.effect.clone()
    };
    if eff != STAGE_EFFECT_DEPTH && eff != STAGE_EFFECT_PARALLAX {
        eff = STAGE_EFFECT_OFF.into();
    }
    let front = if !w.scene.is_empty() {
        Some(scene_front(&w.scene, w.layers.len()))
    } else {
        None
    };
    let mut layers: Vec<StageLayer> = Vec::with_capacity(w.layers.len() + 1);
    let mut has_subject = false;
    for (i, l) in w.layers.iter().enumerate() {
        let mut nl = StageLayer {
            out: as_string(l.get("out")),
            label: as_string(l.get("label")),
            enabled: as_bool(l.get("enabled"), true),
            front: false,
            depth: layer_depth_v1(l),
        };
        if nl.label.is_empty() {
            nl.label = format!("Layer {}", i + 1);
        }
        if let Some(f) = &front {
            if i < f.len() {
                nl.front = f[i];
            }
        } else if let Some(v) = l.get("front").and_then(|v| v.as_bool()) {
            nl.front = v;
        }
        let base = Path::new(&nl.out)
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        if base == "subject.png" {
            has_subject = true;
        }
        layers.push(nl);
    }
    if !has_subject && eff != STAGE_EFFECT_OFF {
        layers.insert(0, new_subject_layer(&stage_subject_out(path)));
    }
    StageWall {
        effect: eff,
        layers,
    }
}

fn scene_front(scene: &[String], n: usize) -> Vec<bool> {
    let mut front = vec![false; n];
    let first_widget = scene.iter().position(|t| t.starts_with("widget:"));
    let Some(first_widget) = first_widget else {
        return front;
    };
    for (i, tok) in scene.iter().enumerate() {
        if i <= first_widget || !tok.starts_with("layer:") {
            continue;
        }
        let Ok(mut idx) = tok.trim_start_matches("layer:").parse::<i32>() else {
            continue;
        };
        idx -= 1;
        if idx >= 0 && (idx as usize) < n {
            front[idx as usize] = true;
        }
    }
    front
}

fn layer_depth_v1(l: &Map<String, Value>) -> f64 {
    if let Some(v) = l.get("depthFactor").and_then(|v| v.as_f64()) {
        return v;
    }
    if let Some(v) = l.get("depth").and_then(|v| v.as_f64()) {
        return v;
    }
    0.5
}

fn as_string(v: Option<&Value>) -> String {
    v.and_then(|v| v.as_str()).unwrap_or("").to_string()
}

fn as_bool(v: Option<&Value>, def: bool) -> bool {
    v.and_then(|v| v.as_bool()).unwrap_or(def)
}

fn stage_motion_amount(motion: Option<&Value>) -> String {
    let Some(m) = motion.and_then(|v| v.as_object()) else {
        return "normal".into();
    };
    if let Some(false) = m.get("mouse").and_then(|v| v.as_bool()) {
        return "subtle".into();
    }
    if let Some(sens) = m.get("sensitivity").and_then(|v| v.as_f64()) {
        if sens >= 1.5 {
            return "strong".into();
        }
    }
    "normal".into()
}

fn migrate_stage_settings() {
    let dir = util::toren_config_dir();
    if dir.as_os_str().is_empty() {
        return;
    }
    let path = dir.join("stage.json");
    if let Ok(b) = fs::read(&path) {
        let Ok(Value::Object(m)) = serde_json::from_slice::<Value>(&b) else {
            return;
        };
        let motion = m.get("motion").and_then(|v| v.as_object());
        if !stage_settings_is_v1(&m, motion) {
            return;
        }
        if let Err(e) = write_json_file_atomic(&path, &settings_to_v2(&m)) {
            log_stage("migrate settings", Some(&e));
        }
        return;
    }
    let Some(legacy) = load_legacy_stage_settings(&dir) else {
        return;
    };
    if let Err(e) = write_json_file_atomic(&path, &settings_to_v2(&legacy)) {
        log_stage("migrate settings", Some(&e));
    }
}

fn settings_to_v2(m: &Map<String, Value>) -> Map<String, Value> {
    let mut quality = first_string(m.get("quality"), "");
    if quality != "draft" && quality != "standard" && quality != "fine" {
        let mut model = m
            .get("model")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let matting = m
            .get("alphaMatting")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        if !model.is_empty() || matting {
            if model.is_empty() {
                model = "u2netp".into();
            }
            quality = quality_tier_for_model(&model, matting).into();
        } else {
            quality = "draft".into();
        }
    }
    let motion_val = m.get("motion");
    let motion_obj = motion_val.and_then(|v| v.as_object());
    let mut motion_out = Map::new();
    motion_out.insert(
        "amount".into(),
        Value::String(stage_motion_amount(motion_val)),
    );
    motion_out.insert(
        "idle".into(),
        Value::String(first_string(
            motion_obj.and_then(|o| o.get("idle")),
            "none",
        )),
    );
    motion_out.insert(
        "music".into(),
        Value::Bool(as_bool(motion_obj.and_then(|o| o.get("music")), false)),
    );
    let mut out = Map::new();
    out.insert("quality".into(), Value::String(quality));
    out.insert(
        "edge".into(),
        Value::from(first_number(m.get("feather"), 0.15)),
    );
    out.insert(
        "shadow".into(),
        Value::from(first_number(m.get("shadow"), 0.0)),
    );
    out.insert(
        "shadowAngle".into(),
        Value::from(first_number(m.get("shadowAngle"), 90.0)),
    );
    out.insert("motion".into(), Value::Object(motion_out));
    out.insert(
        "front".into(),
        Value::Array(first_list(m.get("front"))),
    );
    out
}

fn load_legacy_stage_settings(dir: &Path) -> Option<Map<String, Value>> {
    let scalar_proto: [(&str, Value); 5] = [
        ("feather", Value::from(0.0)),
        ("shadow", Value::from(0.0)),
        ("shadowAngle", Value::from(0.0)),
        ("front", Value::Array(vec![])),
        ("motion", Value::Object(Map::new())),
    ];
    let mut result = Map::new();
    let mut found = false;
    let mut best_tier = String::new();
    for name in ["parallax.json", "depth.json"] {
        let Ok(b) = fs::read(dir.join(name)) else {
            continue;
        };
        let Ok(Value::Object(mm)) = serde_json::from_slice::<Value>(&b) else {
            continue;
        };
        found = true;
        for (k, proto) in &scalar_proto {
            if let Some(v) = mm.get(*k) {
                if same_json_kind(v, proto) {
                    result.insert((*k).to_string(), v.clone());
                }
            }
        }
        let mut model = mm
            .get("model")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let has_matting = mm.contains_key("alphaMatting");
        if !model.is_empty() || has_matting {
            let matting = mm
                .get("alphaMatting")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            if model.is_empty() {
                model = "u2netp".into();
            }
            let tier = quality_tier_for_model(&model, matting);
            if quality_rank(tier) > quality_rank(&best_tier) {
                best_tier = tier.to_string();
            }
        }
    }
    if !found {
        return None;
    }
    if !best_tier.is_empty() {
        result.insert("quality".into(), Value::String(best_tier));
    }
    Some(result)
}

fn quality_rank(t: &str) -> i32 {
    match t {
        "fine" => 2,
        "standard" => 1,
        _ => 0,
    }
}

pub fn quality_tier_for_model(model: &str, matting: bool) -> &'static str {
    if model == "birefnet-general-lite" {
        "fine"
    } else if matting {
        "standard"
    } else {
        "draft"
    }
}

fn same_json_kind(v: &Value, def: &Value) -> bool {
    matches!(
        (v, def),
        (Value::Number(_), Value::Number(_))
            | (Value::Bool(_), Value::Bool(_))
            | (Value::String(_), Value::String(_))
            | (Value::Array(_), Value::Array(_))
            | (Value::Object(_), Value::Object(_))
    )
}

fn stage_settings_is_v1(m: &Map<String, Value>, motion: Option<&Map<String, Value>>) -> bool {
    for k in ["feather", "lift", "preset"] {
        if m.contains_key(k) {
            return true;
        }
    }
    if let Some(motion) = motion {
        for k in ["mouse", "sensitivity", "range", "wallpaper"] {
            if motion.contains_key(k) {
                return true;
            }
        }
    }
    false
}

fn first_string(v: Option<&Value>, def: &str) -> String {
    match v.and_then(|v| v.as_str()) {
        Some(s) if !s.is_empty() => s.to_string(),
        _ => def.to_string(),
    }
}

fn first_number(v: Option<&Value>, def: f64) -> f64 {
    v.and_then(|v| v.as_f64()).unwrap_or(def)
}

fn first_list(v: Option<&Value>) -> Vec<Value> {
    match v {
        Some(Value::Array(a)) => a.clone(),
        _ => vec![],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{isolated_env, lock, temp_dir, write_file};
    use std::sync::mpsc;
    use std::time::{Duration, SystemTime};

    fn stage_home(_env: &crate::testutil::EnvGuard) -> PathBuf {
        util::home_dir()
    }

    fn write_stage_stub(env: &mut crate::testutil::EnvGuard) -> PathBuf {
        let dir = temp_dir();
        let logf = dir.join("calls.log");
        let bin = dir.join("toren-stage-stub");
        const SCRIPT: &str = r#"#!/usr/bin/env bash
echo "$*" >> "$STAGE_STUB_LOG"
cmd="${1:-}"; shift || true
case "$cmd" in
  check)
    if [[ -n "${STAGE_STUB_MISSING:-}" ]]; then echo missing; exit 1; fi
    echo available; exit 0 ;;
  models)
    echo '[{"id":"u2netp","tier":"draft","label":"Draft","installed":true}]'; exit 0 ;;
  cut)
    out="$2"
    if [[ -n "${STAGE_STUB_SLEEP:-}" ]]; then sleep "$STAGE_STUB_SLEEP"; fi
    if [[ -n "${STAGE_STUB_CUT_FAIL:-}" ]]; then echo "cut failed" >&2; exit 1; fi
    mkdir -p "$(dirname "$out")"; printf 'SUBJECTPNG' > "$out"; echo "$out"; exit 0 ;;
  inpaint)
    out="$3"
    if [[ -n "${STAGE_STUB_INPAINT_FAIL:-}" ]]; then echo "inpaint failed" >&2; exit 1; fi
    mkdir -p "$(dirname "$out")"; printf 'BGPNG' > "$out"; echo "$out"; exit 0 ;;
esac
exit 0
"#;
        use std::os::unix::fs::PermissionsExt;
        fs::create_dir_all(&dir).unwrap();
        fs::write(&bin, SCRIPT).unwrap();
        fs::set_permissions(&bin, fs::Permissions::from_mode(0o755)).unwrap();
        env.set("ASURA_STAGE_ENGINE", &bin);
        env.set("STAGE_STUB_LOG", &logf);
        logf
    }

    fn count_calls(logf: &Path, verb: &str) -> usize {
        let Ok(b) = fs::read_to_string(logf) else {
            return 0;
        };
        b.lines()
            .filter(|line| {
                line.split_whitespace()
                    .next()
                    .map(|f| f == verb)
                    .unwrap_or(false)
            })
            .count()
    }

    fn set_mtime(path: &Path, t: SystemTime) {
        let f = fs::File::open(path).unwrap();
        f.set_times(fs::FileTimes::new().set_modified(t)).unwrap();
    }

    fn env_with_home() -> (crate::testutil::EnvGuard, PathBuf) {
        let env = isolated_env();
        let home = stage_home(&env);
        (env, home)
    }

    #[test]
    fn test_stage_walls_round_trip() {
        let _g = lock();
        let (_env, home) = env_with_home();
        let wall = home.join("w.png");
        let wall_s = wall.to_string_lossy().into_owned();
        let mut reg = StageWalls {
            current: wall_s.clone(),
            walls: BTreeMap::new(),
        };
        reg.walls.insert(
            wall_s.clone(),
            StageWall {
                effect: STAGE_EFFECT_PARALLAX.into(),
                layers: vec![
                    StageLayer {
                        out: "/a/subject.png".into(),
                        label: "Subject".into(),
                        enabled: true,
                        front: true,
                        depth: 0.5,
                    },
                    StageLayer {
                        out: "/a/layer-02.png".into(),
                        label: "Layer 2".into(),
                        enabled: false,
                        front: false,
                        depth: 0.9,
                    },
                ],
            },
        );
        save_stage_walls(&reg).unwrap();
        let got = load_stage_walls();
        assert_eq!(got.current, wall_s);
        let w = got.walls.get(&wall_s).unwrap();
        assert_eq!(w.effect, STAGE_EFFECT_PARALLAX);
        assert_eq!(w.layers.len(), 2);
        assert_eq!(w.layers[0].label, "Subject");
        assert!(w.layers[0].enabled && w.layers[0].front);
        assert_eq!(w.layers[0].depth, 0.5);
        assert!(!w.layers[1].enabled && !w.layers[1].front);
        assert_eq!(w.layers[1].depth, 0.9);
        let raw = fs::read_to_string(stage_walls_path()).unwrap();
        for gone in ["\"mode\"", "\"scene\"", "opacity", "feather"] {
            assert!(!raw.contains(gone), "v2 registry still carries {gone}: {raw}");
        }
        fs::write(stage_walls_path(), b"{not json").unwrap();
        let norm = load_stage_walls();
        assert!(norm.walls.is_empty());
    }

    #[test]
    fn test_stage_switch_reuses_without_generating() {
        let _g = lock();
        let (mut env, home) = env_with_home();
        let logf = write_stage_stub(&mut env);
        let wall = home.join("w.png");
        let wall_s = wall.to_string_lossy().into_owned();
        write_file(&wall, "wp");
        let subj = stage_subject_out(&wall_s);
        write_file(Path::new(&subj), "SUBJECT");
        let old = SystemTime::now() - Duration::from_secs(3600);
        set_mtime(&wall, old);
        set_mtime(Path::new(&subj), old + Duration::from_secs(1800));
        let mut reg = StageWalls::default();
        reg.walls.insert(
            wall_s.clone(),
            StageWall {
                effect: STAGE_EFFECT_DEPTH.into(),
                ..Default::default()
            },
        );
        save_stage_walls(&reg).unwrap();
        let host = StageHost::new();
        host.show_wall(&wall_s);
        host.reconcile_stage(false, false);
        let got = count_calls(&logf, "cut")
            + count_calls(&logf, "inpaint")
            + count_calls(&logf, "check");
        assert_eq!(got, 0, "a switch made engine calls");
        let frame = host.build_stage_frame();
        assert_eq!(frame.walls.get(&wall_s).unwrap().subject, subj);
    }

    #[test]
    fn test_stage_set_effect_depth() {
        let _g = lock();
        let (mut env, home) = env_with_home();
        let logf = write_stage_stub(&mut env);
        let (tx, rx) = mpsc::channel::<String>();
        let host = Arc::new(StageHost::new());
        host.set_depth_publish(Arc::new(move |slot, source, out| {
            let _ = tx.send(format!(
                "depth set {{\"screen\":\"{slot}\",\"source\":\"{source}\",\"out\":\"{out}\"}}"
            ));
        }));
        let wall = home.join("w.png");
        let wall_s = wall.to_string_lossy().into_owned();
        write_file(&wall, "wp");
        host.show_wall(&wall_s);
        host.stage_set_effect(STAGE_EFFECT_DEPTH);
        host.reconcile_stage(host.take_force(), host.take_gen());
        assert_eq!(count_calls(&logf, "cut"), 1);
        let subj = stage_subject_out(&wall_s);
        assert!(Path::new(&subj).is_file());
        let frame = host.build_stage_frame();
        let w = frame.walls.get(&wall_s).unwrap();
        assert_eq!(w.effect, STAGE_EFFECT_DEPTH);
        assert_eq!(w.subject, subj);
        assert_eq!(w.layers.first().map(|l| l.label.as_str()), Some("Subject"));
        let got = rx.recv_timeout(Duration::from_secs(2)).unwrap();
        let body = got.strip_prefix("depth set ").unwrap();
        assert!(body.contains(&subj), "fold = {got}");
    }

    #[test]
    fn test_stage_set_effect_parallax() {
        let _g = lock();
        let (mut env, home) = env_with_home();
        let logf = write_stage_stub(&mut env);
        let wall = home.join("w.png");
        let wall_s = wall.to_string_lossy().into_owned();
        write_file(&wall, "wp");
        let host = StageHost::new();
        host.show_wall(&wall_s);
        host.stage_set_effect(STAGE_EFFECT_PARALLAX);
        host.reconcile_stage(host.take_force(), host.take_gen());
        assert_eq!(count_calls(&logf, "cut"), 1);
        assert_eq!(count_calls(&logf, "inpaint"), 1);
        let subj = stage_subject_out(&wall_s);
        let bg = stage_background_out(&wall_s);
        assert!(Path::new(&subj).is_file() && Path::new(&bg).is_file());
        let frame = host.build_stage_frame();
        let w = frame.walls.get(&wall_s).unwrap();
        assert_eq!(w.effect, STAGE_EFFECT_PARALLAX);
        assert_eq!(w.subject, subj);
        assert_eq!(w.background, bg);
    }

    #[test]
    fn test_stage_effect_switch_never_recuts() {
        let _g = lock();
        let (mut env, home) = env_with_home();
        let logf = write_stage_stub(&mut env);
        let wall = home.join("w.png");
        let wall_s = wall.to_string_lossy().into_owned();
        write_file(&wall, "wp");
        let host = StageHost::new();
        host.show_wall(&wall_s);
        let apply = |eff: &str| {
            host.stage_set_effect(eff);
            host.reconcile_stage(host.take_force(), host.take_gen());
        };
        apply(STAGE_EFFECT_PARALLAX);
        apply(STAGE_EFFECT_DEPTH);
        assert_eq!(count_calls(&logf, "cut"), 1);
        assert_eq!(count_calls(&logf, "inpaint"), 1);
        apply(STAGE_EFFECT_PARALLAX);
        apply(STAGE_EFFECT_DEPTH);
        assert_eq!(count_calls(&logf, "cut"), 1);
        assert_eq!(count_calls(&logf, "inpaint"), 1);
    }

    #[test]
    fn test_stage_cancel_signals_child() {
        let _g = lock();
        let (mut env, home) = env_with_home();
        write_stage_stub(&mut env);
        env.set("STAGE_STUB_SLEEP", "5");
        let wall = home.join("w.png");
        let wall_s = wall.to_string_lossy().into_owned();
        write_file(&wall, "wp");
        let mut reg = StageWalls::default();
        reg.walls.insert(
            wall_s.clone(),
            StageWall {
                effect: STAGE_EFFECT_DEPTH.into(),
                ..Default::default()
            },
        );
        save_stage_walls(&reg).unwrap();
        let host = Arc::new(StageHost::new());
        host.show_wall(&wall_s);
        let (tx, rx) = mpsc::channel();
        let h2 = host.clone();
        thread::spawn(move || {
            h2.reconcile_stage(false, true);
            let _ = tx.send(());
        });
        let deadline = Instant::now() + Duration::from_secs(4);
        while STAGE_CUT_PID.load(Ordering::SeqCst) == 0 {
            assert!(Instant::now() < deadline, "cut child never started");
            thread::sleep(Duration::from_millis(10));
        }
        stage_cancel();
        rx.recv_timeout(Duration::from_secs(4))
            .expect("reconcile did not return after cancel");
        assert_eq!(STAGE_CUT_PID.load(Ordering::SeqCst), 0);
        assert!(!Path::new(&stage_subject_out(&wall_s)).is_file());
    }

    #[test]
    fn test_stage_quality_tiers() {
        let cases = [
            ("draft", "u2netp", false),
            ("standard", "u2netp", true),
            ("fine", "birefnet-general-lite", true),
            ("", "u2netp", false),
        ];
        for (tier, model, matting) in cases {
            let got = stage_quality_for(tier);
            assert_eq!((got.model.as_str(), got.matting), (model, matting));
        }
    }

    #[test]
    fn test_stage_engine_bin_seam() {
        let _g = lock();
        let mut env = crate::testutil::EnvGuard::new(&["ASURA_STAGE_ENGINE", "ASURA_SHELL_DIR"]);
        env.set("ASURA_STAGE_ENGINE", "/opt/toren-stage");
        assert_eq!(stage_engine_bin(), "/opt/toren-stage");
        env.remove("ASURA_STAGE_ENGINE");
        env.set("ASURA_SHELL_DIR", "/dev/null");
        assert_eq!(stage_engine_bin(), "toren-stage");
    }

    #[test]
    fn test_stage_manual_layers() {
        let _g = lock();
        let (_env, home) = env_with_home();
        let wall = home.join("w.png");
        let wall_s = wall.to_string_lossy().into_owned();
        let dir = stage_wall_dir(&wall_s);
        fs::create_dir_all(&dir).unwrap();
        for name in [
            "layer-03.png",
            "layer-01.png",
            "layer-02.png",
            "subject.png",
            "notes.txt",
            "layer-1.png",
        ] {
            write_file(&dir.join(name), name);
        }
        let layers = manual_layers(&wall_s);
        assert_eq!(layers.len(), 3);
        let want_label = ["Layer 1", "Layer 2", "Layer 3"];
        let want_suffix = ["layer-01.png", "layer-02.png", "layer-03.png"];
        for (i, l) in layers.iter().enumerate() {
            assert_eq!(l.label, want_label[i]);
            assert!(l.out.ends_with(want_suffix[i]));
            assert!(l.enabled && !l.front);
        }
    }

    #[test]
    fn test_stage_add_layer_numbering() {
        let _g = lock();
        let (_env, home) = env_with_home();
        let wall = home.join("w.png");
        let wall_s = wall.to_string_lossy().into_owned();
        write_file(&wall, "wp");
        let src = home.join("extra.png");
        write_file(&src, "X");
        let host = StageHost::new();
        host.show_wall(&wall_s);
        let dir = stage_wall_dir(&wall_s);
        fs::create_dir_all(&dir).unwrap();
        write_file(&dir.join("layer-03.png"), "L3");
        let p1 = host.stage_add_layer(&src.to_string_lossy()).unwrap();
        assert_eq!(
            Path::new(&p1).file_name().unwrap().to_string_lossy(),
            "layer-04.png"
        );
        let p2 = host.stage_add_layer(&src.to_string_lossy()).unwrap();
        assert_eq!(
            Path::new(&p2).file_name().unwrap().to_string_lossy(),
            "layer-05.png"
        );
    }

    #[test]
    fn test_stage_remove_layer_rejects_subject() {
        let _g = lock();
        let (_env, home) = env_with_home();
        let wall = home.join("w.png");
        let wall_s = wall.to_string_lossy().into_owned();
        write_file(&wall, "wp");
        let mut reg = StageWalls::default();
        reg.walls.insert(
            wall_s.clone(),
            StageWall {
                effect: STAGE_EFFECT_DEPTH.into(),
                ..Default::default()
            },
        );
        save_stage_walls(&reg).unwrap();
        let host = StageHost::new();
        host.show_wall(&wall_s);
        assert!(host.stage_remove_layer("0").is_err());
        let dir = stage_wall_dir(&wall_s);
        fs::create_dir_all(&dir).unwrap();
        let layer = dir.join("layer-01.png");
        write_file(&layer, "L1");
        host.stage_remove_layer("1").unwrap();
        assert!(!layer.is_file());
    }

    #[test]
    fn test_stage_registry_migration_v1_to_v2() {
        let _g = lock();
        let (_env, home) = env_with_home();
        fs::create_dir_all(util::state_dir().join("toren")).unwrap();
        let wp_a = home.join("a.png");
        let wp_b = home.join("b.png");
        let wp_a_s = wp_a.to_string_lossy().into_owned();
        let wp_b_s = wp_b.to_string_lossy().into_owned();
        write_file(&wp_a, "A");
        write_file(&wp_b, "B");
        let subj_a = stage_subject_out(&wp_a_s);
        let lay_a2 = stage_wall_dir(&wp_a_s).join("layer-02.png");
        let lay_b1 = stage_wall_dir(&wp_b_s).join("layer-01.png");
        let v1 = format!(
            r#"{{
      "current": "{}",
      "walls": {{
        "{}": {{
          "effect": "subject",
          "mode": "auto",
          "scene": ["wallpaper", "layer:1", "widget:clock", "layer:2"],
          "layers": [
            {{"out":"{}","label":"Subject","depthFactor":0.3,"opacity":0.8,"enabled":true}},
            {{"out":"{}","label":"Layer 2","depthFactor":0.7,"feather":0.1}}
          ]
        }},
        "{}": {{
          "effect": "parallax",
          "mode": "manual",
          "layers": [
            {{"out":"{}","label":"Layer 1","depthFactor":0.4}}
          ]
        }}
      }}
    }}"#,
            wp_a_s,
            wp_a_s,
            subj_a,
            lay_a2.to_string_lossy(),
            wp_b_s,
            lay_b1.to_string_lossy()
        );
        write_file(&stage_walls_path(), v1);
        migrate_stage();
        let reg = load_stage_walls();
        let a = reg.walls.get(&wp_a_s).unwrap();
        assert_eq!(a.effect, STAGE_EFFECT_DEPTH);
        assert_eq!(a.layers.len(), 2);
        assert!(!a.layers[0].front);
        assert!(a.layers[1].front);
        assert_eq!(a.layers[0].depth, 0.3);
        assert_eq!(a.layers[1].depth, 0.7);
        let raw = fs::read_to_string(stage_walls_path()).unwrap();
        for gone in ["depthFactor", "opacity", "feather", "\"mode\"", "\"scene\""] {
            assert!(!raw.contains(gone), "v2 registry carries {gone}: {raw}");
        }
        let b = reg.walls.get(&wp_b_s).unwrap();
        assert_eq!(b.effect, STAGE_EFFECT_PARALLAX);
        assert_eq!(b.layers.len(), 2);
        assert_eq!(
            Path::new(&b.layers[0].out).file_name().unwrap().to_string_lossy(),
            "subject.png"
        );
        assert_eq!(b.layers[0].label, "Subject");
        assert_eq!(
            Path::new(&b.layers[1].out).file_name().unwrap().to_string_lossy(),
            "layer-01.png"
        );
        assert!(stage_migration_marker().is_file());
        let before = fs::read(stage_walls_path()).unwrap();
        migrate_stage();
        let after = fs::read(stage_walls_path()).unwrap();
        assert_eq!(before, after);
    }

    #[test]
    fn test_stage_settings_fold_v1_to_v2() {
        let _g = lock();
        let (_env, home) = env_with_home();
        let cfg = util::toren_config_dir();
        fs::create_dir_all(&cfg).unwrap();
        let path = cfg.join("stage.json");
        write_file(
            &path,
            r#"{"quality":"fine","feather":0.2,"lift":1,"shadow":0.3,"shadowAngle":45,"motion":{"mouse":false,"sensitivity":2,"range":0.3,"wallpaper":0.2},"preset":"deep","front":["clock"]}"#,
        );
        migrate_stage_settings();
        let b = fs::read(&path).unwrap();
        let got: Map<String, Value> = serde_json::from_slice(&b).unwrap();
        assert_eq!(got.get("edge").and_then(|v| v.as_f64()), Some(0.2));
        assert_eq!(got.get("quality").and_then(|v| v.as_str()), Some("fine"));
        assert_eq!(got.get("shadow").and_then(|v| v.as_f64()), Some(0.3));
        for gone in ["feather", "lift", "preset"] {
            assert!(!got.contains_key(gone));
        }
        let motion = got.get("motion").and_then(|v| v.as_object()).unwrap();
        assert_eq!(motion.get("amount").and_then(|v| v.as_str()), Some("subtle"));
        assert_eq!(motion.get("idle").and_then(|v| v.as_str()), Some("none"));
        assert_eq!(motion.get("music").and_then(|v| v.as_bool()), Some(false));
        for gone in ["mouse", "sensitivity", "range", "wallpaper"] {
            assert!(!motion.contains_key(gone));
        }
        let front = got.get("front").and_then(|v| v.as_array()).unwrap();
        assert_eq!(front, &vec![Value::String("clock".into())]);
        let v2 = r#"{"quality":"draft","edge":0.1,"shadow":0,"shadowAngle":90,"motion":{"amount":"strong","idle":"float","music":true},"front":[]}"#;
        write_file(&path, v2);
        migrate_stage_settings();
        let after = fs::read_to_string(&path).unwrap();
        assert_eq!(after, v2);
        let _ = home;
    }

    #[test]
    fn test_stage_wallpaper_frame_wake() {
        let _g = lock();
        let (_env, _home) = env_with_home();
        let host = StageHost::new();
        host.consume_wallpaper_frames(
            "{\"default\":{\"path\":\"/w/a.png\"},\"outputs\":{}}\n",
        );
        assert!(host.take_wake(), "a new wallpaper did not wake the stage worker");
        host.consume_wallpaper_frames(
            "{\"default\":{\"path\":\"/w/a.png\",\"depth\":\"/d/a-subject.png\"},\"outputs\":{}}\n",
        );
        assert!(!host.take_wake(), "our own subject fold woke the worker again");
        host.consume_wallpaper_frames(
            "{\"default\":{\"path\":\"/w/a.png\"},\"outputs\":{}}\n",
        );
        assert!(host.take_wake(), "a re-set dropping the subject fold did not wake");
        host.consume_wallpaper_frames(
            "{\"default\":{\"path\":\"/w/a.png\",\"live\":true},\"outputs\":{}}\n",
        );
        assert!(host.take_wake(), "a live claim did not wake the worker");
    }

    #[test]
    fn test_stage_legacy_migration_v2() {
        let _g = lock();
        let (_env, home) = env_with_home();
        fs::create_dir_all(util::state_dir().join("toren")).unwrap();
        let cfg = util::toren_config_dir();
        fs::create_dir_all(&cfg).unwrap();
        let wp_a = home.join("walls").join("a.png");
        let wp_b = home.join("walls").join("b.png");
        let wp_a_s = wp_a.to_string_lossy().into_owned();
        let wp_b_s = wp_b.to_string_lossy().into_owned();
        fs::create_dir_all(wp_a.parent().unwrap()).unwrap();
        write_file(&wp_a, "A");
        write_file(&wp_b, "B");
        write_file(
            &legacy_depth_walls_path(),
            format!("{{\"current\":true,\"walls\":{{\"{wp_a_s}\":true}}}}"),
        );
        let depth_png = legacy_depth_dir().join("a-depth.png");
        fs::create_dir_all(depth_png.parent().unwrap()).unwrap();
        write_file(&depth_png, "OLDCUT");
        let pb_dir = legacy_parallax_dir().join("b");
        fs::create_dir_all(&pb_dir).unwrap();
        write_file(&pb_dir.join("layer-01.png"), "OLDSUBJECT");
        write_file(&pb_dir.join("layer-02.png"), "OLDLAYER2");
        write_file(&pb_dir.join("background.png"), "OLDBG");
        let mut lp = LegacyParallaxWalls::default();
        let mut par_wall = LegacyParallaxWall::default();
        par_wall.enabled = true;
        par_wall.mode = "auto".into();
        par_wall.scene = vec![
            "wallpaper".into(),
            "layer:1".into(),
            "widget:clock".into(),
            "layer:2".into(),
        ];
        lp.walls.insert(wp_b_s.clone(), par_wall);
        lp.layers.insert(
            wp_b_s.clone(),
            vec![
                LegacyParallaxLayer {
                    out: pb_dir.join("layer-01.png").to_string_lossy().into_owned(),
                    rev: 1,
                    label: "subject".into(),
                    depth: 0.5,
                    area: 0.0,
                },
                LegacyParallaxLayer {
                    out: pb_dir.join("layer-02.png").to_string_lossy().into_owned(),
                    rev: 2,
                    label: "Layer 2".into(),
                    depth: 0.7,
                    area: 0.0,
                },
            ],
        );
        write_file(&legacy_layers_path(), serde_json::to_vec(&lp).unwrap());
        write_file(
            &cfg.join("depth.json"),
            r#"{"model":"u2netp","alphaMatting":false,"front":["clock"]}"#,
        );
        write_file(
            &cfg.join("parallax.json"),
            r#"{"mode":"auto","model":"birefnet-general-lite","alphaMatting":true}"#,
        );
        migrate_stage();
        let reg = load_stage_walls();
        let a = reg.walls.get(&wp_a_s).unwrap();
        assert_eq!(a.effect, STAGE_EFFECT_DEPTH);
        assert_eq!(
            Path::new(&a.layers[0].out).file_name().unwrap().to_string_lossy(),
            "subject.png"
        );
        assert_eq!(a.layers[0].label, "Subject");
        let b = reg.walls.get(&wp_b_s).unwrap();
        assert_eq!(b.effect, STAGE_EFFECT_PARALLAX);
        assert_eq!(b.layers.len(), 2);
        assert_eq!(
            Path::new(&b.layers[0].out).file_name().unwrap().to_string_lossy(),
            "subject.png"
        );
        assert_eq!(b.layers[0].label, "Subject");
        assert_eq!(b.layers[0].depth, 0.5);
        assert_eq!(
            Path::new(&b.layers[1].out).file_name().unwrap().to_string_lossy(),
            "layer-02.png"
        );
        assert!(!b.layers[0].front);
        assert!(b.layers[1].front);
        assert!(Path::new(&stage_subject_out(&wp_a_s)).is_file());
        assert!(!depth_png.is_file());
        assert!(Path::new(&stage_subject_out(&wp_b_s)).is_file());
        assert!(Path::new(&stage_background_out(&wp_b_s)).is_file());
        assert!(stage_wall_dir(&wp_b_s).join("layer-02.png").is_file());
        assert!(!pb_dir.is_dir());
        let sb = fs::read(cfg.join("stage.json")).unwrap();
        let settings: Map<String, Value> = serde_json::from_slice(&sb).unwrap();
        assert_eq!(settings.get("quality").and_then(|v| v.as_str()), Some("fine"));
        assert!(settings.contains_key("edge"));
        for gone in ["feather", "lift", "preset", "model"] {
            assert!(!settings.contains_key(gone), "v2 stage.json carries {gone}");
        }
        let front = settings.get("front").and_then(|v| v.as_array()).unwrap();
        assert_eq!(front, &vec![Value::String("clock".into())]);
        assert!(stage_migration_marker().is_file());
        let before = fs::read(stage_walls_path()).unwrap();
        migrate_stage();
        let after = fs::read(stage_walls_path()).unwrap();
        assert_eq!(before, after);
    }

    #[test]
    fn test_stage_legacy_settings_fold_v2() {
        let _g = lock();
        let (_env, _home) = env_with_home();
        let cfg = util::toren_config_dir();
        fs::create_dir_all(&cfg).unwrap();
        write_file(
            &cfg.join("parallax.json"),
            r#"{"feather":[0],"lift":[0],"shadow":[0],"shadowAngle":[331],"model":"u2netp"}"#,
        );
        write_file(
            &cfg.join("depth.json"),
            r#"{"feather":0.15,"lift":1,"shadow":0.85,"model":"birefnet-general-lite","alphaMatting":true}"#,
        );
        migrate_stage_settings();
        let b = fs::read(cfg.join("stage.json")).unwrap();
        let got: Map<String, Value> = serde_json::from_slice(&b).unwrap();
        assert_eq!(got.get("shadow").and_then(|v| v.as_f64()), Some(0.85));
        assert_eq!(got.get("edge").and_then(|v| v.as_f64()), Some(0.15));
        assert_eq!(got.get("quality").and_then(|v| v.as_str()), Some("fine"));
        assert!(!got.get("shadowAngle").map(|v| v.is_array()).unwrap_or(false));
        assert!(!got.contains_key("feather"));
    }
}
