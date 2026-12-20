use crate::daemon::Daemon;
use crate::hooks;
use crate::sounds::look_path;
use serde_json::Value;
use std::io::{BufRead, BufReader};
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::sync::Arc;
use std::thread;
use std::time::Duration;

pub fn voxtype_active(class: &str) -> bool {
    matches!(
        class.trim().to_ascii_lowercase().as_str(),
        "recording" | "transcribing"
    )
}

pub fn parse_voxtype_class(line: &str) -> Option<String> {
    let line = line.trim();
    if !line.starts_with('{') {
        return None;
    }
    let v: Value = serde_json::from_str(line).ok()?;
    if let Some(c) = v.get("class").and_then(|x| x.as_str()) {
        if !c.is_empty() {
            return Some(c.to_string());
        }
    }
    if let Some(c) = v.get("alt").and_then(|x| x.as_str()) {
        if !c.is_empty() {
            return Some(c.to_string());
        }
    }
    None
}

pub fn voice_stop_on_idle(saw_active: bool, class: &str) -> (bool, bool) {
    if voxtype_active(class) {
        return (false, true);
    }
    (saw_active, saw_active)
}

pub fn watch_voice(d: Arc<Daemon>, stop: Arc<std::sync::atomic::AtomicBool>) {
    if look_path("voxtype").is_none() {
        return;
    }
    let mut cmd = Command::new("voxtype");
    cmd.args(["status", "--follow", "--format", "json"])
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    unsafe {
        cmd.pre_exec(|| {
            libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL);
            Ok(())
        });
    }
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(_) => return,
    };
    let stdout = match child.stdout.take() {
        Some(s) => s,
        None => return,
    };
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let reader = BufReader::new(stdout);
        for line in reader.lines().flatten() {
            if let Some(class) = parse_voxtype_class(&line) {
                let _ = tx.send(class);
            }
        }
    });
    let mut saw_active = false;
    loop {
        if d.quit_flag() || stop.load(std::sync::atomic::Ordering::SeqCst) {
            let _ = child.kill();
            let _ = child.wait();
            return;
        }
        match rx.recv_timeout(Duration::from_millis(100)) {
            Ok(class) => {
                let (close_now, next) = voice_stop_on_idle(saw_active, &class);
                saw_active = next;
                if close_now {
                    let _ = child.kill();
                    let _ = child.wait();
                    d.voice_ended();
                    return;
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                let _ = child.wait();
                d.voice_ended();
                return;
            }
        }
    }
}

impl Daemon {
    pub fn voice_ended(&self) {
        {
            let mut g = self.voice.lock().unwrap();
            if !g.on {
                return;
            }
            g.on = false;
            g.stop = None;
        }
        let mon = self.active_monitor();
        let _ = hooks::shell_ipc("closeSurface", &[mon, "voice".into()]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn voice_stop_on_idle_waits_for_active() {
        let cases = [
            ("initial idle ignored", false, "idle", false, false),
            ("recording arms", false, "recording", false, true),
            ("transcribing keeps armed", true, "transcribing", false, true),
            ("idle after active closes", true, idle_class(), true, true),
            ("stopped after active closes", true, "stopped", true, true),
            ("case insensitive", true, "IDLE", true, true),
        ];
        for (name, saw, class, want_close, want_act) in cases {
            let (close_now, next) = voice_stop_on_idle(saw, class);
            assert_eq!((close_now, next), (want_close, want_act), "{name}");
        }
    }

    fn idle_class() -> &'static str {
        "idle"
    }

    #[test]
    fn parse_voxtype_class_cases() {
        let (c, ok) = match parse_voxtype_class(r#"{"text":"🎙️","class":"recording","alt":"recording"}"#) {
            Some(c) => (c, true),
            None => (String::new(), false),
        };
        assert!(ok);
        assert_eq!(c, "recording");
        assert_eq!(
            parse_voxtype_class(r#"{"class":"","alt":"idle"}"#).as_deref(),
            Some("idle")
        );
        for junk in ["", "not json", "[1,2]", r#"{"text":"x"}"#] {
            assert!(parse_voxtype_class(junk).is_none(), "{junk}");
        }
    }
}
