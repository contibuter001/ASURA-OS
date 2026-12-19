use crate::daemonclient::daemon_call;
use crate::error::{err, Result};
use crate::util::print_json;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ClipboardStats {
    #[serde(default)]
    pub items: i32,
    #[serde(default)]
    pub starred: i32,
    #[serde(default)]
    pub bytes: i64,
    #[serde(default, rename = "textBytes")]
    pub text_bytes: i64,
    #[serde(default, rename = "imageBytes")]
    pub image_bytes: i64,
    #[serde(default, rename = "otherBytes")]
    pub other_bytes: i64,
    #[serde(default, rename = "lastPrune", skip_serializing_if = "is_zero")]
    pub last_prune: i64,
}

fn is_zero(v: &i64) -> bool {
    *v == 0
}

pub fn run_clipboard(args: &[String]) -> Result<()> {
    if args.is_empty() {
        return Err(err("clipboard needs stats|prune"));
    }
    match args[0].as_str() {
        "stats" => print_clipboard_stats(),
        "prune" => {
            daemon_call::<serde_json::Value>("clipboard.clear", None, None)?;
            print_clipboard_stats()
        }
        other => Err(err(format!("clipboard: unknown action {other:?}"))),
    }
}

fn print_clipboard_stats() -> Result<()> {
    let mut st = ClipboardStats::default();
    daemon_call("clipboard.stats", None, Some(&mut st))?;
    print_json(&st)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::daemonclient::{daemon_call, decode_call_reply};
    use crate::testutil::{capture_stdout, TestEnv};
    use std::io::{Read, Write};
    use std::os::unix::net::UnixListener;
    use std::sync::mpsc;
    use std::thread;
    use std::time::Duration;

    #[test]
    fn test_daemon_stats_reads_the_report() {
        let env = TestEnv::new();
        let sock = env.root.join("runtime").join("toren-shell.sock");
        let ln = UnixListener::bind(&sock).unwrap();
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || {
            let (mut conn, _) = ln.accept().unwrap();
            let mut buf = [0u8; 128];
            let n = conn.read(&mut buf).unwrap_or(0);
            tx.send(String::from_utf8_lossy(&buf[..n]).trim().to_string())
                .unwrap();
            let _ = conn.write_all(
                br#"{"ok":true,"result":{"items":4,"starred":1,"bytes":300,"textBytes":100,"imageBytes":200,"lastPrune":1700000000}}
"#,
            );
        });
        let mut st = ClipboardStats::default();
        daemon_call("clipboard.stats", None, Some(&mut st)).unwrap();
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)).unwrap(), "call clipboard.stats");
        assert_eq!(
            st,
            ClipboardStats {
                items: 4,
                starred: 1,
                bytes: 300,
                text_bytes: 100,
                image_bytes: 200,
                other_bytes: 0,
                last_prune: 1700000000,
            }
        );
    }

    #[test]
    fn test_daemon_call_surfaces_errors() {
        let mut out = ClipboardStats::default();
        let e = decode_call_reply(
            "clipboard",
            r#"{"ok":false,"error":"unknown method: clipboard.stats"}"#,
            Some(&mut out),
        )
        .unwrap_err();
        assert!(e.to_string().contains("unknown method"));
        decode_call_reply(
            "clipboard",
            r#"{"ok":true,"result":{"items":2,"bytes":10}}"#,
            Some(&mut out),
        )
        .unwrap();
        assert_eq!(out.items, 2);
        assert_eq!(out.bytes, 10);
    }

    #[test]
    fn test_daemon_call_without_daemon() {
        let _env = TestEnv::new();
        assert!(daemon_call::<ClipboardStats>("clipboard.stats", None, None).is_err());
    }

    #[test]
    fn test_clipboard_prune_prints_post_prune_stats() {
        let env = TestEnv::new();
        let sock = env.root.join("runtime").join("toren-shell.sock");
        let ln = UnixListener::bind(&sock).unwrap();
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || {
            let mut seen = Vec::new();
            for i in 0..2 {
                let (mut conn, _) = match ln.accept() {
                    Ok(c) => c,
                    Err(_) => return,
                };
                let mut buf = [0u8; 128];
                let n = conn.read(&mut buf).unwrap_or(0);
                seen.push(String::from_utf8_lossy(&buf[..n]).trim().to_string());
                if i == 0 {
                    let _ = conn.write_all(b"{\"ok\":true}\n");
                } else {
                    let _ = conn.write_all(b"{\"ok\":true,\"result\":{\"items\":3,\"starred\":1,\"bytes\":42}}\n");
                }
            }
            let _ = tx.send(seen);
        });
        let out = capture_stdout(|| {
            run_clipboard(&["prune".into()]).unwrap();
        });
        let st: ClipboardStats = serde_json::from_str(out.trim()).unwrap();
        assert_eq!(st.items, 3);
        assert_eq!(st.bytes, 42);
        let seen = rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(seen, vec!["call clipboard.clear", "call clipboard.stats"]);
    }
}
