use crate::desktop::fresh_caps;
use crate::error::{err, Result};
use crate::util::print_json;
use serde::Serialize;
use std::process::Command;
use std::time::Duration;

const SHARE_SCREENCAST_INTERFACE: &str = "org.freedesktop.portal.ScreenCast";

#[derive(Serialize)]
struct ShareStatus {
    contract: i32,
    available: bool,
    probeable: bool,
    backend: String,
    detail: String,
}

fn share_screencast_published() -> (bool, bool) {
    let mut cmd = Command::new("busctl");
    cmd.args([
        "--user",
        "introspect",
        "org.freedesktop.portal.Desktop",
        "/org/freedesktop/portal/desktop",
    ]);
    let child = cmd.stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null()).spawn();
    let Ok(mut child) = child else {
        return (false, false);
    };
    let start = std::time::Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if start.elapsed() > Duration::from_secs(2) => {
                let _ = child.kill();
                return (false, false);
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(20)),
            Err(_) => return (false, false),
        }
    }
    let Ok(out) = child.wait_with_output() else {
        return (false, false);
    };
    if !out.status.success() {
        return (false, false);
    }
    let text = String::from_utf8_lossy(&out.stdout);
    for line in text.lines() {
        for field in line.split_whitespace() {
            if field == SHARE_SCREENCAST_INTERFACE {
                return (true, true);
            }
        }
    }
    (false, true)
}

pub fn run_share(args: &[String]) -> Result<()> {
    if !args.is_empty() && args[0] != "status" {
        return Err(err(format!("unknown share subcommand: {}", args[0])));
    }
    let (exposed, probeable) = share_screencast_published();
    let mut st = ShareStatus {
        contract: 1,
        available: exposed,
        probeable,
        backend: String::new(),
        detail: String::new(),
    };
    if let Ok(caps) = fresh_caps() {
        st.backend = caps.portal_backend;
    }
    st.detail = if !probeable {
        "not running inside a desktop session, so there is nothing to share".into()
    } else if exposed {
        "apps can offer a screen picker".into()
    } else {
        "no app can pick a screen to share; run toren doctor to repair the portal".into()
    };
    print_json(&st)
}
