use crate::daemon::Daemon;
use serde_json::json;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::thread;
use toren_wm::ACTION_SESSION_EXIT;

pub fn session_action_argv(action: &str) -> Option<Vec<&'static str>> {
    match action {
        "reboot" => Some(vec!["loginctl", "reboot"]),
        "shutdown" => Some(vec!["loginctl", "poweroff"]),
        _ => None,
    }
}

pub fn start_session(d: &Daemon) {
    let wmc = d.wmc.clone();
    d.register_call(
        "session.logout",
        Arc::new(move |_| {
            if let Some(wmc) = &wmc {
                if let Err(e) = wmc.act(ACTION_SESSION_EXIT, &[]) {
                    eprintln!("toren-shell: session logout: {e}");
                }
            }
            Ok(json!({"ok": true}))
        }),
    );
    for action in ["reboot", "shutdown"] {
        d.register_call(
            &format!("session.{action}"),
            Arc::new(move |_| {
                run_session_action(action);
                Ok(json!({"ok": true}))
            }),
        );
    }
}

pub fn run_session_action(action: &str) {
    let Some(argv) = session_action_argv(action) else {
        eprintln!("toren-shell: unknown session action {action:?}");
        return;
    };
    let action = action.to_string();
    let mut cmd = Command::new(argv[0]);
    cmd.args(&argv[1..])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    match cmd.spawn() {
        Ok(child) => {
            thread::spawn(move || {
                if let Ok(out) = child.wait_with_output() {
                    if !out.status.success() {
                        eprintln!(
                            "toren-shell: session {action}: {}: {}",
                            out.status,
                            String::from_utf8_lossy(&out.stderr).trim()
                        );
                    }
                }
            });
        }
        Err(e) => eprintln!("toren-shell: session {action}: {e}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::daemon::Daemon;

    #[test]
    fn session_action_argv_table() {
        assert_eq!(
            session_action_argv("reboot").unwrap(),
            vec!["loginctl", "reboot"]
        );
        assert_eq!(
            session_action_argv("shutdown").unwrap(),
            vec!["loginctl", "poweroff"]
        );
        for absent in ["logout", "suspend", "hibernate", "", "poweroff"] {
            assert!(session_action_argv(absent).is_none(), "{absent}");
        }
    }

    #[test]
    fn start_session_registers_calls() {
        let d = Daemon::new_for_test();
        start_session(&d);
        for action in ["logout", "reboot", "shutdown"] {
            assert!(
                d.call_handler(&format!("session.{action}")).is_some(),
                "session.{action} call not registered"
            );
        }
        assert!(d.call_handler("session.suspend").is_none());
    }
}
