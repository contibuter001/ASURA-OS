//! `toren clipboard` — talk to the shell daemon's clipboard history.

use std::env;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::Duration;

use serde_json::{json, Value};

use crate::helpers::{EXIT_FAIL, EXIT_OK, EXIT_USAGE};
use crate::usage::CLIPBOARD_USAGE;

pub fn toren_clipboard(args: &[String]) -> i32 {
    let mut json_out = false;
    let mut pos = Vec::new();
    for a in args {
        if a == "--json" {
            json_out = true;
            continue;
        }
        if a == "-h" || a == "--help" || a == "help" {
            print!("{CLIPBOARD_USAGE}");
            return EXIT_OK;
        }
        pos.push(a.clone());
    }
    if pos.is_empty() {
        eprint!("{CLIPBOARD_USAGE}");
        return EXIT_USAGE;
    }
    match pos[0].as_str() {
        "list" => {
            let mut entries: Vec<Value> = Vec::new();
            if let Err(err) = shell_daemon_call("clipboard.list", None, Some(&mut entries)) {
                eprintln!("toren clipboard: {err}");
                return EXIT_FAIL;
            }
            if json_out {
                return print_json(&entries);
            }
            if entries.is_empty() {
                println!("Clipboard history is empty.");
                return EXIT_OK;
            }
            for e in &entries {
                let id = e.get("id").map(value_display).unwrap_or_default();
                let kind = e.get("kind").map(value_display).unwrap_or_default();
                let star = if e.get("starred").and_then(|v| v.as_bool()).unwrap_or(false) {
                    " *"
                } else {
                    ""
                };
                let mut preview = e
                    .get("preview")
                    .map(value_display)
                    .unwrap_or_default()
                    .trim()
                    .to_string();
                if kind == "image" {
                    preview = format!(
                        "[image {}]",
                        e.get("mime").map(value_display).unwrap_or_default()
                    );
                } else if preview.is_empty() {
                    preview = format!("[{kind}]");
                }
                preview = preview.replace('\n', " ");
                let runes: Vec<char> = preview.chars().collect();
                if runes.len() > 80 {
                    preview = runes[..80].iter().collect::<String>() + "…";
                }
                println!("{id}{star}\t{preview}");
            }
            EXIT_OK
        }
        "clear" => {
            if let Err(err) = shell_daemon_call::<Vec<Value>>("clipboard.clear", None, None) {
                eprintln!("toren clipboard: {err}");
                return EXIT_FAIL;
            }
            if json_out {
                return print_json(&json!({"ok": true}));
            }
            println!("Clipboard history cleared (pinned entries kept).");
            EXIT_OK
        }
        "pin" | "unpin" => {
            if pos.len() < 2 {
                eprintln!("toren clipboard {}: needs an entry id", pos[0]);
                return EXIT_USAGE;
            }
            let Ok(id) = pos[1].parse::<u64>() else {
                eprintln!("toren clipboard {}: bad id {:?}", pos[0], pos[1]);
                return EXIT_USAGE;
            };
            let starred = pos[0] == "pin";
            if let Err(err) = shell_daemon_call::<Vec<Value>>(
                "clipboard.star",
                Some(json!({"entry": id, "starred": starred})),
                None,
            ) {
                eprintln!("toren clipboard: {err}");
                return EXIT_FAIL;
            }
            if json_out {
                return print_json(&json!({"ok": true, "id": id, "starred": starred}));
            }
            if starred {
                println!("Pinned.");
            } else {
                println!("Unpinned.");
            }
            EXIT_OK
        }
        "delete" => {
            if pos.len() < 2 {
                eprintln!("toren clipboard delete: needs an entry id");
                return EXIT_USAGE;
            }
            let Ok(id) = pos[1].parse::<u64>() else {
                eprintln!("toren clipboard delete: bad id {:?}", pos[1]);
                return EXIT_USAGE;
            };
            if let Err(err) =
                shell_daemon_call::<Vec<Value>>("clipboard.delete", Some(json!({"entry": id})), None)
            {
                eprintln!("toren clipboard: {err}");
                return EXIT_FAIL;
            }
            if json_out {
                return print_json(&json!({"ok": true, "id": id}));
            }
            println!("Deleted.");
            EXIT_OK
        }
        other => {
            eprintln!("toren clipboard: unknown command {other:?}\n");
            eprint!("{CLIPBOARD_USAGE}");
            EXIT_USAGE
        }
    }
}

fn value_display(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        other => other.to_string().trim_matches('"').to_string(),
    }
}

fn print_json(v: &impl serde::Serialize) -> i32 {
    match serde_json::to_string(v) {
        Ok(body) => {
            println!("{body}");
            EXIT_OK
        }
        Err(err) => {
            eprintln!("toren clipboard: {err}");
            EXIT_FAIL
        }
    }
}

pub fn shell_daemon_call<T: serde::de::DeserializeOwned>(
    method: &str,
    args: Option<Value>,
    out: Option<&mut T>,
) -> Result<(), String> {
    let base = env::var("XDG_RUNTIME_DIR").unwrap_or_else(|_| env::temp_dir().to_string_lossy().into());
    let path = Path::new(&base).join("toren-shell.sock");
    let mut conn = UnixStream::connect(&path)
        .map_err(|_| "the shell daemon is not answering; is the Toren session running?".to_string())?;
    let _ = conn.set_read_timeout(Some(Duration::from_secs(3)));
    let _ = conn.set_write_timeout(Some(Duration::from_secs(3)));
    let mut line = format!("call {method}");
    if let Some(args) = args {
        line.push(' ');
        line.push_str(&serde_json::to_string(&args).map_err(|e| e.to_string())?);
    }
    line.push('\n');
    conn.write_all(line.as_bytes()).map_err(|e| e.to_string())?;
    let mut reader = BufReader::new(conn);
    let mut reply = String::new();
    reader.read_line(&mut reply).map_err(|e| e.to_string())?;
    let resp: Value = serde_json::from_str(reply.trim()).map_err(|_| "unreadable daemon reply".to_string())?;
    if !resp.get("ok").and_then(|v| v.as_bool()).unwrap_or(false) {
        let err = resp
            .get("error")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .unwrap_or("the daemon refused the request");
        return Err(err.to_string());
    }
    if let (Some(out), Some(result)) = (out, resp.get("result")) {
        if !result.is_null() {
            *out = serde_json::from_value(result.clone()).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}
