use crate::actions;
use crate::daemon::Daemon;
use crate::hooks;
use crate::paths::shell_root;
use crate::sounds::{play_sound, SOUND_VOLUME_CHANGE};
use std::path::PathBuf;
use std::process::Command;
use std::thread;
use std::time::Duration;
use toren_wm::ACTION_WINDOW_SUMMON;

pub fn parse_bar_edge(args: &[String]) -> Option<(String, String)> {
    if args.len() != 2 {
        return None;
    }
    let edges = ["top", "bottom", "left", "right", "all"];
    let actions = ["toggle", "reveal", "hide"];
    if edges.contains(&args[0].as_str()) && actions.contains(&args[1].as_str()) {
        Some((args[0].clone(), args[1].clone()))
    } else {
        None
    }
}

pub fn audio_argv(sub: &str) -> Option<Vec<&'static str>> {
    match sub {
        "up" => Some(vec![
            "set-volume",
            "-l",
            "1",
            "@DEFAULT_AUDIO_SINK@",
            "5%+",
        ]),
        "down" => Some(vec!["set-volume", "@DEFAULT_AUDIO_SINK@", "5%-"]),
        "mute" => Some(vec!["set-mute", "@DEFAULT_AUDIO_SINK@", "toggle"]),
        _ => None,
    }
}

pub fn brightness_argv(sub: &str) -> Option<Vec<&'static str>> {
    match sub {
        "up" => Some(vec!["+5"]),
        "down" => Some(vec!["-5"]),
        _ => None,
    }
}

impl Daemon {
    pub fn audio(&self, sub: &str) -> String {
        let Some(argv) = audio_argv(sub) else {
            return "err audio: expected up, down, or mute".into();
        };
        play_sound(SOUND_VOLUME_CHANGE);
        match Command::new("wpctl").args(&argv).status() {
            Ok(s) if s.success() => "ok".into(),
            Ok(s) => format!("err audio: {s}"),
            Err(e) => format!("err audio: {e}"),
        }
    }

    pub fn brightness(&self, sub: &str) -> String {
        let Some(argv) = brightness_argv(sub) else {
            return "err brightness: expected up or down".into();
        };
        match Command::new("toren-cmd-brightness").args(&argv).status() {
            Ok(s) if s.success() => "ok".into(),
            Ok(s) => format!("err brightness: {s}"),
            Err(e) => format!("err brightness: {e}"),
        }
    }

    pub fn menu_close(&self) -> String {
        hooks::shell_ipc("closeAllMenus", &[self.active_monitor()])
    }

    pub fn bar_toggle(&self, edge: &str, action: &str) -> String {
        hooks::shell_ipc(
            "setBar",
            &[self.active_monitor(), edge.to_string(), action.to_string()],
        )
    }

    pub fn hub_raise(&self) {
        if let Some(wmc) = &self.wmc {
            let _ = wmc.act(ACTION_WINDOW_SUMMON, &["Toren Settings"]);
        }
    }

    pub fn hub(&self, sub: &str, section: &str) -> String {
        match sub {
            "open" => {
                let section = section.to_string();
                let wmc = self.wmc.clone();
                thread::spawn(move || {
                    if hub_alive() {
                        if !section.is_empty() {
                            hub_nav(&section);
                        }
                        if let Some(wmc) = wmc {
                            let _ = wmc.act(ACTION_WINDOW_SUMMON, &["Toren Settings"]);
                        }
                        return;
                    }
                    let hub_entry = PathBuf::from(shell_root()).join("hub.qml");
                    let lock = PathBuf::from(std::env::var("XDG_RUNTIME_DIR").unwrap_or_default())
                        .join("toren-hub.lock");
                    let mut cmd = Command::new("flock");
                    cmd.args([
                        "-n",
                        "-o",
                        lock.to_str().unwrap_or(""),
                        "quickshell",
                        "-p",
                        hub_entry.to_str().unwrap_or(""),
                    ]);
                    cmd.env_clear();
                    for (k, v) in actions::with_wayland_display(std::env::vars().collect()) {
                        cmd.env(k, v);
                    }
                    if std::env::var("ASURA_SCHEMA_DIR").unwrap_or_default().is_empty() {
                        cmd.env("ASURA_SCHEMA_DIR", "/usr/share/glib-2.0/schemas");
                    }
                    if !section.is_empty() {
                        cmd.env("ASURA_HUB_PAGE", &section);
                    }
                    let mut child = match cmd.spawn() {
                        Ok(c) => c,
                        Err(_) => return,
                    };
                    if !section.is_empty() {
                        for _ in 0..40 {
                            thread::sleep(Duration::from_millis(250));
                            if hub_nav(&section) {
                                break;
                            }
                        }
                    }
                    let _ = child.wait();
                });
                "ok".into()
            }
            "close" => {
                thread::spawn(|| {
                    let _ = hub_ipc(&["hub", "close"]);
                });
                "ok".into()
            }
            _ => "err hub: expected open [section] or close".into(),
        }
    }
}

fn hub_ipc(args: &[&str]) -> bool {
    let path = PathBuf::from(shell_root()).join("hub.qml");
    let mut cmd = Command::new("quickshell");
    cmd.arg("ipc").arg("-p").arg(path).arg("call");
    cmd.args(args);
    cmd.env_clear();
    for (k, v) in actions::with_wayland_display(std::env::vars().collect()) {
        cmd.env(k, v);
    }
    cmd.status().map(|s| s.success()).unwrap_or(false)
}

fn hub_nav(section: &str) -> bool {
    hub_ipc(&["nav", "open", section])
}

fn hub_alive() -> bool {
    hub_ipc(&["nav", "section"])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::actions::menu_id;
    use crate::daemon::Daemon;
    use crate::hooks::{self, LockTiming};
    use crate::testutil::test_lock;
    use std::sync::{Arc, Mutex};

    #[test]
    fn parse_bar_edge_grammar() {
        for edge in ["top", "bottom", "left", "right", "all"] {
            for action in ["toggle", "reveal", "hide"] {
                let got = parse_bar_edge(&[edge.into(), action.into()]).unwrap();
                assert_eq!(got, (edge.to_string(), action.to_string()));
            }
        }
        for args in [
            vec![],
            vec!["left".into()],
            vec!["left".into(), "toggle".into(), "extra".into()],
            vec!["sideways".into(), "toggle".into()],
            vec!["left".into(), "sideways".into()],
            vec!["toggle".into(), "left".into()],
        ] {
            assert!(parse_bar_edge(&args).is_none(), "{args:?}");
        }
    }

    #[test]
    fn audio_argv_table() {
        assert_eq!(
            audio_argv("up").unwrap(),
            vec!["set-volume", "-l", "1", "@DEFAULT_AUDIO_SINK@", "5%+"]
        );
        assert_eq!(
            audio_argv("down").unwrap(),
            vec!["set-volume", "@DEFAULT_AUDIO_SINK@", "5%-"]
        );
        assert_eq!(
            audio_argv("mute").unwrap(),
            vec!["set-mute", "@DEFAULT_AUDIO_SINK@", "toggle"]
        );
        assert!(audio_argv("sideways").is_none());
    }

    #[test]
    fn brightness_argv_table() {
        assert_eq!(brightness_argv("up").unwrap(), vec!["+5"]);
        assert_eq!(brightness_argv("down").unwrap(), vec!["-5"]);
        assert!(brightness_argv("sideways").is_none());
    }

    #[test]
    fn menu_id_catalog() {
        assert_eq!(menu_id("menu quick-settings").as_deref(), Some("quick-settings"));
        assert_eq!(
            menu_id("menu quick-settings#clipboard").as_deref(),
            Some("quick-settings#clipboard")
        );
        for cmd in [
            "menu",
            "menu bogus",
            "menu clock",
            "menu clipboard",
            "menu recording",
            "menu system",
            "menu clock extra",
            "bar clock",
            "clipboard",
            "menu bogus#page",
        ] {
            assert!(menu_id(cmd).is_none(), "{cmd}");
        }
    }

    #[test]
    fn dispatch_control_errors() {
        let d = Daemon::new_for_test();
        let cases = [
            ("menu", "err menu"),
            ("menu bogus", "err menu"),
            ("bar", "err bar"),
            ("bar left", "err bar"),
            ("bar sideways toggle", "err bar"),
            ("bar left sideways", "err bar"),
            ("audio", "err audio"),
            ("audio sideways", "err audio"),
            ("brightness", "err brightness"),
            ("brightness sideways", "err brightness"),
            ("hub", "err hub"),
            ("hub bogus", "err hub"),
            ("lock-quiesce now", "err lock-quiesce"),
            ("sleep-ready", "err sleep-ready"),
            ("sleep-ready now", "err sleep-ready"),
            ("suspend", "err suspend"),
            ("suspend now", "err suspend"),
            ("suspend transaction", "err suspend"),
            ("suspend-cancel", "err suspend-cancel"),
            ("suspend-cancel transaction", "err suspend-cancel"),
            ("suspend-cancel transaction bad/", "err suspend-cancel"),
        ];
        for (cmd, prefix) in cases {
            let got = d.dispatch(cmd);
            assert!(got.starts_with(prefix), "dispatch({cmd:?}) = {got:?}");
        }
    }

    struct LockGuard {
        old_shell: hooks::LockShellFn,
        old_run: hooks::BoolFn,
        old_start: hooks::StartFn,
        old_trun: hooks::BoolFn,
        old_tstart: hooks::StartFn,
        old_timing: LockTiming,
    }

    impl Drop for LockGuard {
        fn drop(&mut self) {
            hooks::set_lock_shell_call(self.old_shell.clone());
            hooks::set_lock_process_running(self.old_run.clone());
            hooks::set_lock_starter(self.old_start.clone());
            hooks::set_toren_lock_running(self.old_trun.clone());
            hooks::set_toren_lock_starter(self.old_tstart.clone());
            hooks::set_lock_timing(self.old_timing);
        }
    }

    fn stub_lock_shell(call: hooks::LockShellFn) -> LockGuard {
        LockGuard {
            old_shell: hooks::set_lock_shell_call(call),
            old_run: hooks::set_lock_process_running(Arc::new(|| false)),
            old_start: hooks::set_lock_starter(Arc::new(|| {
                Err("hyprlock is not available in tests".into())
            })),
            old_trun: hooks::set_toren_lock_running(Arc::new(|| false)),
            old_tstart: hooks::set_toren_lock_starter(Arc::new(|| {
                Err("toren-lock is not installed".into())
            })),
            old_timing: hooks::lock_timing(),
        }
    }

    #[test]
    fn lock_status_hyprlock() {
        let _g = test_lock();
        let _s = stub_lock_shell(Arc::new(|_| Err("no shell".into())));
        let d = Daemon::new_for_test();
        for (running, want) in [(false, "unlocked"), (true, "locked")] {
            hooks::set_lock_process_running(Arc::new(move || running));
            assert_eq!(d.dispatch("lock status"), want);
        }
    }

    #[test]
    fn lock_status_sees_shell_lock() {
        let _g = test_lock();
        let d = Daemon::new_for_test();
        for (locked, want) in [(false, "unlocked"), (true, "locked")] {
            let answer = if locked { "true" } else { "false" };
            let _s = stub_lock_shell(Arc::new(move |verb| {
                assert_eq!(verb, "locked");
                Ok(answer.into())
            }));
            hooks::set_lock_process_running(Arc::new(|| false));
            assert_eq!(d.dispatch("lock status"), want);
        }
    }

    #[test]
    fn lock_starts_hyprlock_once() {
        let _g = test_lock();
        let _s = stub_lock_shell(Arc::new(|_| Err("no shell".into())));
        let mut timing = hooks::lock_timing();
        timing.settle_ms = 0;
        hooks::set_lock_timing(timing);
        let running = Arc::new(Mutex::new(false));
        let starts = Arc::new(Mutex::new(0));
        {
            let running = running.clone();
            hooks::set_lock_process_running(Arc::new(move || *running.lock().unwrap()));
        }
        {
            let running = running.clone();
            let starts = starts.clone();
            hooks::set_lock_starter(Arc::new(move || {
                *starts.lock().unwrap() += 1;
                *running.lock().unwrap() = true;
                Ok(())
            }));
        }
        let d = Daemon::new_for_test();
        for _ in 0..2 {
            assert_eq!(d.dispatch("lock"), "ok");
        }
        assert_eq!(*starts.lock().unwrap(), 1);
        *running.lock().unwrap() = false;
        hooks::set_lock_starter(Arc::new(|| Err("hyprlock is not installed".into())));
        assert_eq!(
            d.dispatch("lock"),
            "err lock: hyprlock is not installed"
        );
    }

    #[test]
    fn lock_uses_toren_lock_first() {
        let _g = test_lock();
        let _s = stub_lock_shell(Arc::new(|verb| {
            panic!("shell lock IPC called with {verb}");
        }));
        let mut timing = hooks::lock_timing();
        timing.settle_ms = 0;
        hooks::set_lock_timing(timing);
        let running = Arc::new(Mutex::new(false));
        let starts = Arc::new(Mutex::new(0));
        {
            let running = running.clone();
            hooks::set_toren_lock_running(Arc::new(move || *running.lock().unwrap()));
        }
        {
            let running = running.clone();
            let starts = starts.clone();
            hooks::set_toren_lock_starter(Arc::new(move || {
                *starts.lock().unwrap() += 1;
                *running.lock().unwrap() = true;
                Ok(())
            }));
        }
        hooks::set_lock_process_running(Arc::new(|| false));
        hooks::set_lock_starter(Arc::new(|| {
            panic!("hyprlock started, want toren-lock only");
        }));
        let d = Daemon::new_for_test();
        assert_eq!(d.dispatch("lock"), "ok");
        assert_eq!(*starts.lock().unwrap(), 1);
        assert_eq!(d.dispatch("lock status"), "locked");
    }

    #[test]
    fn lock_uses_desktop_shell_first() {
        let _g = test_lock();
        let verbs = Arc::new(Mutex::new(Vec::new()));
        let verbs2 = verbs.clone();
        let _s = stub_lock_shell(Arc::new(move |verb| {
            verbs2.lock().unwrap().push(verb.to_string());
            if verb == "locked" {
                Ok("true".into())
            } else {
                Ok(String::new())
            }
        }));
        hooks::set_lock_process_running(Arc::new(|| false));
        let starts = Arc::new(Mutex::new(0));
        {
            let starts = starts.clone();
            hooks::set_lock_starter(Arc::new(move || {
                *starts.lock().unwrap() += 1;
                Ok(())
            }));
        }
        let d = Daemon::new_for_test();
        assert_eq!(d.dispatch("lock"), "ok");
        assert_eq!(*starts.lock().unwrap(), 0);
        assert_eq!(*verbs.lock().unwrap(), vec!["activate", "locked"]);
    }

    #[test]
    fn lock_falls_back_to_hyprlock_when_shell_ipc_errors() {
        let _g = test_lock();
        let _s = stub_lock_shell(Arc::new(|_| Err("quickshell ipc: no instance".into())));
        let mut timing = hooks::lock_timing();
        timing.settle_ms = 0;
        hooks::set_lock_timing(timing);
        let running = Arc::new(Mutex::new(false));
        let starts = Arc::new(Mutex::new(0));
        {
            let running = running.clone();
            hooks::set_lock_process_running(Arc::new(move || *running.lock().unwrap()));
        }
        {
            let running = running.clone();
            let starts = starts.clone();
            hooks::set_lock_starter(Arc::new(move || {
                *starts.lock().unwrap() += 1;
                *running.lock().unwrap() = true;
                Ok(())
            }));
        }
        let d = Daemon::new_for_test();
        assert_eq!(d.dispatch("lock"), "ok");
        assert_eq!(*starts.lock().unwrap(), 1);
    }

    #[test]
    fn lock_falls_back_when_shell_never_reports_locked() {
        let _g = test_lock();
        let _s = stub_lock_shell(Arc::new(|verb| {
            if verb == "locked" {
                Ok("false".into())
            } else {
                Ok(String::new())
            }
        }));
        hooks::set_lock_timing(LockTiming {
            settle_ms: 0,
            wait_ms: 80,
            poll_ms: 5,
            shell_timeout_ms: 50,
        });
        let running = Arc::new(Mutex::new(false));
        let starts = Arc::new(Mutex::new(0));
        {
            let running = running.clone();
            hooks::set_lock_process_running(Arc::new(move || *running.lock().unwrap()));
        }
        {
            let running = running.clone();
            let starts = starts.clone();
            hooks::set_lock_starter(Arc::new(move || {
                *starts.lock().unwrap() += 1;
                *running.lock().unwrap() = true;
                Ok(())
            }));
        }
        crate::actions::ensure_session_locked(std::time::Instant::now() + Duration::from_millis(80))
            .unwrap();
        assert_eq!(*starts.lock().unwrap(), 1);
    }

    #[test]
    fn unavailable_verbs_say_why() {
        let d = Daemon::new_for_test();
        for verb in ["unlock-prepare", "lock-quiesce", "state launcher 1"] {
            let got = d.dispatch(verb);
            let name = verb.split_whitespace().next().unwrap();
            assert!(
                got.starts_with(&format!("err {name}: not available on Toren: ")),
                "{got}"
            );
        }
    }
}
