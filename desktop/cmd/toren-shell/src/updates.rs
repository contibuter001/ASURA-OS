use crate::daemon::Daemon;
use crate::paths::{cache_home, toren_config_dir};
use serde_json::json;
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::mpsc;
use std::sync::Arc;
use std::thread;
use std::time::Duration;

pub struct UpdatesState {
    pub topic: Arc<crate::statestream::StateTopic>,
    wake: mpsc::Sender<()>,
}

pub fn start_updates(d: &Daemon) {
    let topic = d.register_topic("updates");
    let (tx, rx) = mpsc::channel();
    let s = Arc::new(UpdatesState {
        topic: topic.clone(),
        wake: tx,
    });
    d.register_call(
        "updates.check",
        Arc::new({
            let s = s.clone();
            move |_| {
                let _ = s.wake.send(());
                Ok(json!({"ok": true}))
            }
        }),
    );
    let quit = d.quit.clone();
    thread::spawn(move || run_updates(s, rx, quit));
}

fn run_updates(
    s: Arc<UpdatesState>,
    rx: mpsc::Receiver<()>,
    quit: Arc<std::sync::atomic::AtomicBool>,
) {
    check(&s);
    loop {
        if quit.load(std::sync::atomic::Ordering::SeqCst) {
            return;
        }
        let d = update_check_interval();
        if d.is_zero() {
            match rx.recv_timeout(Duration::from_millis(200)) {
                Ok(()) => check(&s),
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => return,
            }
            continue;
        }
        match rx.recv_timeout(d) {
            Ok(()) => check(&s),
            Err(mpsc::RecvTimeoutError::Timeout) => check(&s),
            Err(mpsc::RecvTimeoutError::Disconnected) => return,
        }
    }
}

fn check(s: &UpdatesState) {
    let out = Command::new("toren").args(["status", "--json"]).output();
    let Ok(out) = out else {
        return;
    };
    if !out.status.success() || out.stdout.is_empty() {
        return;
    }
    write_update_cache(&out.stdout);
    s.topic.publish(out.stdout);
}

pub fn update_check_interval() -> Duration {
    match read_update_interval().as_str() {
        "off" => Duration::ZERO,
        "hourly" => Duration::from_secs(3600),
        "weekly" => Duration::from_secs(7 * 24 * 3600),
        _ => Duration::from_secs(24 * 3600),
    }
}

pub fn read_update_interval() -> String {
    let Ok(b) = fs::read_to_string(hub_config_path()) else {
        return "daily".into();
    };
    for ln in b.lines() {
        if !ln.contains("update_interval") {
            continue;
        }
        if let Some(i) = ln.find('"') {
            if let Some(j) = ln[i + 1..].find('"') {
                return ln[i + 1..i + 1 + j].to_string();
            }
        }
    }
    "daily".into()
}

pub fn hub_config_path() -> PathBuf {
    toren_config_dir().join("hub.toml")
}

fn write_update_cache(b: &[u8]) {
    let dir = cache_home().join("toren");
    if fs::create_dir_all(&dir).is_err() {
        return;
    }
    let tmp = dir.join("update-status.json.tmp");
    if fs::write(&tmp, b).is_ok() {
        let _ = fs::rename(tmp, dir.join("update-status.json"));
    }
}
