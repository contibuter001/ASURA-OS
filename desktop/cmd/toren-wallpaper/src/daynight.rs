use crate::config::{load_json, resolve_path, wall_config_dir};
use crate::verbs::type_of;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

// dayNightConfig mirrors the picker's daynight block in config.json. The daemon
// reads it straight from the wall-ui file so the GUI's Save is the only writer.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct DayNightConfig {
    #[serde(default)]
    #[allow(dead_code)]
    pub enabled: bool,
    #[serde(default, rename = "dayDir")]
    pub day_dir: String,
    #[serde(default, rename = "nightDir")]
    pub night_dir: String,
    #[serde(default, rename = "rotateIntervalMinutes")]
    pub interval: i64,
    #[serde(default, rename = "noRepeatWithinDay")]
    pub no_repeat: Option<bool>,
}

#[derive(Default, Deserialize)]
struct WallConfig {
    #[serde(default)]
    daynight: Option<DayNightConfig>,
}

// dayNightFromWall reads the daynight block from the picker's config.json.
// Absent or malformed yields a disabled config.
pub fn day_night_from_wall() -> DayNightConfig {
    let data: WallConfig = load_json(&wall_config_dir().join("config.json"));
    data.daynight.unwrap_or_default()
}

// shellSocketPath is toren-shell's control socket, where the weather topic lives.
pub fn shell_socket_path() -> PathBuf {
    let dir = std::env::var_os("XDG_RUNTIME_DIR")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/tmp"));
    dir.join("toren-shell.sock")
}

// isDay reports whether it is currently daytime, taken from the shell daemon's
// weather topic rather than a second geolocation/sunrise call. The topic is a
// state stream, so a subscribe replays the current frame immediately; the first
// frame's current.isDay is the answer. Any failure (no shell daemon, no weather
// yet) returns the caller's fallback so rotation never stalls on a missing
// network source.
pub fn is_day(fallback: bool) -> bool {
    let Ok(mut conn) = UnixStream::connect(shell_socket_path()) else {
        return fallback;
    };
    let _ = conn.set_read_timeout(Some(Duration::from_secs(2)));
    let _ = conn.set_write_timeout(Some(Duration::from_secs(2)));
    if conn.write_all(b"subscribe weather\n").is_err() {
        return fallback;
    }
    for line in BufReader::new(conn).lines() {
        let Ok(line) = line else { break };
        if let Ok(frame) = serde_json::from_str::<Value>(line.trim()) {
            if let Some(day) = frame.pointer("/current/isDay").and_then(Value::as_bool) {
                return day;
            }
        }
    }
    fallback
}

#[derive(Default)]
pub struct DayNightRotation {
    pub day_dir: PathBuf,
    pub night_dir: PathBuf,
    pub no_repeat: bool,
    pub day_key: String,
    shown: HashMap<String, HashSet<String>>,
    pub forced: String,
    interval: i64,
    stop_tx: Option<mpsc::Sender<()>>,
}

impl DayNightRotation {
    pub fn start_config(&mut self, c: DayNightConfig) {
        self.day_dir = resolve_path(&c.day_dir);
        self.night_dir = resolve_path(&c.night_dir);
        self.no_repeat = c.no_repeat.unwrap_or(true);
        self.shown.clear();
        self.day_key.clear();
        self.forced.clear();
        self.interval = if c.interval < 1 { 1 } else { c.interval };
    }

    // start begins rotating between the two pools. intervalMinutes floors to 1;
    // a missing pool is not fatal (that phase simply has nothing to show until
    // the user fills it). tick applies the chosen clip; isDayFn is injectable
    // for tests.
    pub fn start(
        shared: &Arc<Mutex<Self>>,
        cfg: DayNightConfig,
        tick: impl Fn(String) + Send + 'static,
        is_day_fn: Option<Box<dyn Fn(bool) -> bool + Send>>,
    ) {
        let (tx, rx) = mpsc::channel::<()>();
        {
            let mut r = shared.lock().unwrap();
            r.stop();
            r.start_config(cfg);
            r.stop_tx = Some(tx);
        }
        let minutes = shared.lock().unwrap().interval.max(1) as u64;
        let interval = Duration::from_secs(minutes * 60);
        let shared = Arc::clone(shared);
        let is_day_fn = is_day_fn.unwrap_or_else(|| Box::new(is_day));
        thread::spawn(move || {
            // one immediate pass so enabling takes effect without waiting a full
            // interval, then the steady tick.
            if let Some(p) = DayNightRotation::pick_at(&shared, &*is_day_fn) {
                tick(p);
            }
            loop {
                match rx.recv_timeout(interval) {
                    Ok(()) => continue,
                    Err(mpsc::RecvTimeoutError::Timeout) => {
                        if let Some(p) = DayNightRotation::pick_at(&shared, &*is_day_fn) {
                            tick(p);
                        }
                    }
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                }
            }
        });
    }

    // pickAt resolves the current phase (honouring a manual override) and picks.
    fn pick_at(shared: &Arc<Mutex<Self>>, is_day_fn: &dyn Fn(bool) -> bool) -> Option<String> {
        let forced = shared.lock().unwrap().forced.clone();
        let day = match forced.as_str() {
            "day" => true,
            "night" => false,
            _ => is_day_fn(true),
        };
        let picked = shared.lock().unwrap().pick(day);
        if picked.is_empty() {
            None
        } else {
            Some(picked)
        }
    }

    // pick returns a clip from the active pool that has not been shown today,
    // resetting the day's set once the pool is exhausted. videoFiles lists the
    // pool; an empty pool yields "".
    pub fn pick(&mut self, day: bool) -> String {
        let dir = if day { &self.day_dir } else { &self.night_dir };
        let clips = video_files(dir);
        if clips.is_empty() {
            return String::new();
        }
        if !self.no_repeat {
            return clips[random_index(clips.len())].display().to_string();
        }
        let today = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs()
            / 86400;
        let key = today.to_string();
        if self.day_key != key {
            self.day_key = key;
            self.shown.clear();
        }
        let pool = dir.display().to_string();
        let seen = self.shown.entry(pool).or_default();
        let unseen: Vec<_> = clips
            .iter()
            .filter(|p| !seen.contains(&p.display().to_string()))
            .collect();
        let pick = if unseen.is_empty() {
            // whole pool shown today: refill and start the next pass.
            seen.clear();
            &clips[random_index(clips.len())]
        } else {
            unseen[random_index(unseen.len())]
        };
        let s = pick.display().to_string();
        seen.insert(s.clone());
        s
    }

    pub fn stop(&mut self) {
        self.stop_tx = None;
    }

    pub fn running(&self) -> bool {
        self.stop_tx.is_some()
    }

    // force pins the active phase for manual testing; "" returns to real sunrise.
    pub fn force(&mut self, phase: &str) {
        self.forced = if phase == "day" || phase == "night" {
            phase.to_string()
        } else {
            String::new()
        };
    }

    pub fn status(&self) -> Value {
        if !self.running() {
            return json!({"running": false});
        }
        let mut shown_today = serde_json::Map::new();
        for (pool, seen) in &self.shown {
            let name = Path::new(pool)
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| pool.clone());
            shown_today.insert(name, json!(seen.len()));
        }
        json!({
            "running": true,
            "interval": self.interval,
            "dayDir": self.day_dir.display().to_string(),
            "nightDir": self.night_dir.display().to_string(),
            "no_repeat": self.no_repeat,
            "forced": self.forced,
            "shown_today": shown_today,
        })
    }
}

// videoFiles lists the media files directly in dir (not recursive), sorted-ish
// by readdir order; only the extensions the picker treats as video are kept.
pub fn video_files(dir: &Path) -> Vec<PathBuf> {
    let Ok(rd) = fs::read_dir(dir) else {
        return vec![];
    };
    let mut out: Vec<_> = rd
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file() && type_of(&p.to_string_lossy()) == "video")
        .collect();
    out.sort();
    out
}

fn random_index(n: usize) -> usize {
    if n <= 1 {
        return 0;
    }
    let seed = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos() as usize;
    seed % n
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_dir(label: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!(
            "toren-{label}-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn no_repeat_cycles_and_empty_pool() {
        let d = temp_dir("daynight");
        for n in ["a.mp4", "b.mp4", "c.mp4"] {
            fs::write(d.join(n), b"x").unwrap();
        }
        let mut r = DayNightRotation::default();
        r.day_dir = d.clone();
        r.night_dir = d.clone();
        r.no_repeat = true;
        let mut seen = HashSet::new();
        for _ in 0..3 {
            seen.insert(
                Path::new(&r.pick(true))
                    .file_name()
                    .unwrap()
                    .to_string_lossy()
                    .to_string(),
            );
        }
        assert_eq!(seen.len(), 3);
        assert!(!r.pick(true).is_empty());
        r.no_repeat = false;
        assert!(!r.pick(true).is_empty());
        r.day_dir = d.join("missing");
        assert_eq!(r.pick(true), "");
        let _ = fs::remove_dir_all(d);
    }

    #[test]
    fn pick_with_no_repeat_disabled_and_empty_pool() {
        let dir = temp_dir("daynight-disabled");
        fs::write(dir.join("only.mp4"), b"x").unwrap();
        let mut r = DayNightRotation::default();
        r.day_dir = dir.clone();
        r.night_dir = dir.clone();
        r.no_repeat = false;
        assert!(!r.pick(true).is_empty());
        assert!(!r.pick(true).is_empty());
        r.day_dir = dir.join("missing");
        assert_eq!(r.pick(true), "");
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn start_config_resolves_paths_and_resets_state() {
        let dir = temp_dir("daynight-config");
        fs::write(dir.join("a.mp4"), b"x").unwrap();
        let cfg = DayNightConfig {
            enabled: true,
            day_dir: dir.display().to_string(),
            night_dir: dir.join("night").display().to_string(),
            interval: 15,
            no_repeat: Some(false),
        };
        assert!(cfg.enabled);
        assert_eq!(cfg.interval, 15);
        let mut r = DayNightRotation::default();
        r.day_key = "old".into();
        r.forced = "day".into();
        r.start_config(cfg);
        assert_eq!(r.day_dir, dir);
        assert_eq!(r.night_dir, dir.join("night"));
        assert!(!r.no_repeat);
        assert_eq!(r.day_key, "");
        assert_eq!(r.forced, "");
        assert!(r.pick(true).starts_with(dir.to_string_lossy().as_ref()));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn config_from_wall_reads_picker_block_and_defaults() {
        let _lock = crate::TEST_ENV_LOCK.lock().unwrap();
        let root = temp_dir("daynight-wallcfg");
        let wall_cfg = root.join("wall");
        fs::create_dir_all(&wall_cfg).unwrap();
        fs::write(
            wall_cfg.join("config.json"),
            json!({
                "daynight": {
                    "enabled": true,
                    "dayDir": "~/day",
                    "nightDir": "/srv/night",
                    "rotateIntervalMinutes": 15,
                    "noRepeatWithinDay": false
                }
            })
            .to_string(),
        )
        .unwrap();
        let _env = crate::TestEnv::set("ASURA_WALLPAPER_WALL_CONFIG", &wall_cfg);
        let cfg = day_night_from_wall();
        assert!(cfg.enabled);
        assert_eq!(cfg.day_dir, "~/day");
        assert_eq!(cfg.night_dir, "/srv/night");
        assert_eq!(cfg.interval, 15);
        assert_eq!(cfg.no_repeat, Some(false));

        fs::write(wall_cfg.join("config.json"), "{bad json").unwrap();
        let bad = day_night_from_wall();
        assert!(!bad.enabled);
        assert_eq!(bad.day_dir, "");
        assert_eq!(bad.interval, 0);
        assert_eq!(bad.no_repeat, None);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn start_runs_immediate_pass_and_status_tracks_state() {
        let root = temp_dir("daynight-start");
        let day_dir = root.join("dayp");
        let night_dir = root.join("nightp");
        fs::create_dir_all(&day_dir).unwrap();
        fs::create_dir_all(&night_dir).unwrap();
        let day_clip = day_dir.join("d.mp4");
        let night_clip = night_dir.join("n.mp4");
        fs::write(&day_clip, b"x").unwrap();
        fs::write(&night_clip, b"x").unwrap();

        let shared = Arc::new(Mutex::new(DayNightRotation::default()));
        let (tx, rx) = mpsc::channel();
        let cfg = DayNightConfig {
            enabled: true,
            day_dir: day_dir.display().to_string(),
            night_dir: night_dir.display().to_string(),
            interval: 15,
            no_repeat: Some(true),
        };
        DayNightRotation::start(
            &shared,
            cfg,
            move |p| {
                let _ = tx.send(p);
            },
            Some(Box::new(|_| true)),
        );
        let picked = rx.recv_timeout(Duration::from_secs(3)).unwrap();
        assert_eq!(picked, day_clip.display().to_string());
        let st = shared.lock().unwrap().status();
        assert_eq!(st["running"], json!(true));
        assert_eq!(st["interval"], json!(15));
        assert_eq!(st["dayDir"], json!(day_dir.display().to_string()));
        assert_eq!(st["nightDir"], json!(night_dir.display().to_string()));
        assert_eq!(st["no_repeat"], json!(true));
        assert_eq!(st["forced"], json!(""));
        assert_eq!(st["shown_today"]["dayp"], json!(1));

        {
            let mut r = shared.lock().unwrap();
            r.force("night");
            assert_eq!(r.status()["forced"], json!("night"));
            r.force("bogus");
            assert_eq!(r.status()["forced"], json!(""));
            r.stop();
            assert_eq!(r.status(), json!({"running": false}));
        }
        let _ = night_clip;
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn pick_at_honours_forced_phase() {
        let root = temp_dir("daynight-forced");
        let day_dir = root.join("day");
        let night_dir = root.join("night");
        fs::create_dir_all(&day_dir).unwrap();
        fs::create_dir_all(&night_dir).unwrap();
        fs::write(day_dir.join("d.mp4"), b"x").unwrap();
        fs::write(night_dir.join("n.mp4"), b"x").unwrap();
        let shared = Arc::new(Mutex::new(DayNightRotation::default()));
        {
            let mut r = shared.lock().unwrap();
            r.day_dir = day_dir.clone();
            r.night_dir = night_dir.clone();
            r.forced = "night".into();
        }
        let p = DayNightRotation::pick_at(&shared, &|_| panic!("forced phase must not query isDay")).unwrap();
        assert!(p.starts_with(night_dir.to_string_lossy().as_ref()));
        shared.lock().unwrap().forced = "day".into();
        let p = DayNightRotation::pick_at(&shared, &|_| panic!("forced phase must not query isDay")).unwrap();
        assert!(p.starts_with(day_dir.to_string_lossy().as_ref()));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn is_day_reads_shell_weather_and_falls_back() {
        let _lock = crate::TEST_ENV_LOCK.lock().unwrap();
        let root = temp_dir("daynight-shell");
        let _env = crate::TestEnv::set("XDG_RUNTIME_DIR", &root);
        let sock = shell_socket_path();
        let listener = std::os::unix::net::UnixListener::bind(&sock).unwrap();
        let handle = thread::spawn(move || {
            let (mut conn, _) = listener.accept().unwrap();
            let mut line = String::new();
            let mut reader = BufReader::new(conn.try_clone().unwrap());
            reader.read_line(&mut line).unwrap();
            assert_eq!(line.trim(), "subscribe weather");
            conn.write_all(b"not-json\n").unwrap();
            conn.write_all(b"{\"current\":{\"isDay\":false}}\n").unwrap();
            conn.write_all(b"{\"current\":{\"isDay\":true}}\n").unwrap();
            conn.flush().unwrap();
            drop(conn);
        });
        assert!(!is_day(true));
        handle.join().unwrap();
        let _ = fs::remove_file(&sock);
        assert!(is_day(true));
        assert!(!is_day(false));
        let _ = fs::remove_dir_all(root);
    }
}
