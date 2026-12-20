use crate::error::{err, Result};
use crate::util::print_json;
use serde::Serialize;
use std::process::Command;

#[derive(Serialize)]
struct SnapshotEntry {
    id: String,
    date: String,
    reason: String,
    path: String,
}

pub fn run_updates(args: &[String]) -> Result<()> {
    if args.is_empty() || args[0] == "status" {
        return updates_status();
    }
    match args[0].as_str() {
        "check" => updates_check(),
        "channel" => {
            if args.len() < 2 {
                return get_channel();
            }
            if args[1] == "get" {
                return get_channel();
            }
            if args[1] == "set" {
                if args.len() < 3 {
                    return Err(err("updates channel set needs <stable|unstable>"));
                }
                return set_channel(&args[2]);
            }
            Err(err("updates channel needs get|set"))
        }
        "snapshots" => list_snapshots(),
        other => Err(err(format!("unknown updates subcommand {other:?}"))),
    }
}

pub fn updates_status() -> Result<()> {
    let mut channel = "unstable".to_string();
    if let Ok(out) = Command::new("toren").args(["channel", "get"]).output() {
        if out.status.success() {
            channel = String::from_utf8_lossy(&out.stdout).trim().to_string();
        }
    }
    print_json(&serde_json::json!({"channel": channel}))
}

fn updates_check() -> Result<()> {
    let out = Command::new("toren")
        .args(["update", "--check"])
        .output()
        .ok();
    let text = out
        .map(|o| {
            let mut b = o.stdout;
            b.extend_from_slice(&o.stderr);
            String::from_utf8_lossy(&b).trim().to_string()
        })
        .unwrap_or_default();
    print_json(&serde_json::json!({"output": text}))
}

fn get_channel() -> Result<()> {
    let out = Command::new("toren")
        .args(["channel", "get"])
        .output()
        .map_err(|e| err(format!("toren channel get failed: {e}")))?;
    if !out.status.success() {
        return Err(err(format!("toren channel get failed: {}", out.status)));
    }
    print_json(&serde_json::json!({
        "channel": String::from_utf8_lossy(&out.stdout).trim()
    }))
}

fn set_channel(ch: &str) -> Result<()> {
    let out = Command::new("toren")
        .args(["channel", "set", ch])
        .output()
        .map_err(|e| err(format!("toren channel set {ch} failed: {e}")))?;
    if !out.status.success() {
        let mut combined = out.stdout;
        combined.extend_from_slice(&out.stderr);
        return Err(err(format!(
            "toren channel set {ch} failed: {}: {}",
            out.status,
            String::from_utf8_lossy(&combined).trim()
        )));
    }
    print_json(&serde_json::json!({"status": "set", "channel": ch}))
}

pub fn list_snapshots() -> Result<()> {
    let mut entries = Vec::new();
    if let Ok(out) = Command::new("toren").args(["snapshot", "list"]).output() {
        if out.status.success() {
            for l in String::from_utf8_lossy(&out.stdout).lines() {
                let l = l.trim();
                if l.is_empty() || l.starts_with("ID") || l.starts_with("--") {
                    continue;
                }
                let fields: Vec<&str> = l.split_whitespace().collect();
                if fields.len() >= 3 {
                    entries.push(SnapshotEntry {
                        id: fields[0].into(),
                        date: fields[1].into(),
                        reason: fields[2].into(),
                        path: fields[3..].join(" "),
                    });
                }
            }
        }
    }
    print_json(&entries)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::TestEnv;

    #[test]
    fn test_updates_status() {
        let mut env = TestEnv::new();
        let empty_bin = env.root.join("empty-bin");
        std::fs::create_dir_all(&empty_bin).unwrap();
        env.set("PATH", empty_bin.to_str().unwrap());
        updates_status().unwrap();
        list_snapshots().unwrap();
    }
}
