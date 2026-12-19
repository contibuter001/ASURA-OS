use crate::desktop::{apply_live, desktop_store_path, set_hypr_sections, with_desktop_lock};
use crate::error::{err, Result};
use crate::util::{print_json, read_json_map};
use regex::Regex;
use serde::Serialize;
use serde_json::{json, Map, Value};
use std::sync::OnceLock;

fn valid_env_key() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^[A-Za-z_][A-Za-z0-9_]*$").unwrap())
}

fn risky_env_vars(key: &str) -> Option<&'static str> {
    match key {
        "LD_PRELOAD" => Some(
            "Modifying LD_PRELOAD injects libraries into every process and can break login or system utilities.",
        ),
        "LD_LIBRARY_PATH" => Some(
            "Modifying LD_LIBRARY_PATH can cause ABI incompatibilities and crash graphical sessions.",
        ),
        "PATH" => Some(
            "Altering PATH can hide core system binaries and prevent the desktop shell from launching.",
        ),
        "PYTHONPATH" => Some(
            "Modifying PYTHONPATH can break system python scripts including theme tools.",
        ),
        "SHELL" => Some(
            "Setting an invalid SHELL can prevent terminal emulators and subshells from opening.",
        ),
        "SUDO_COMMAND" => Some(
            "Overriding sudo environment variables can alter privilege escalation behavior.",
        ),
        "IFS" => Some("Changing Internal Field Separator breaks standard shell script parsing."),
        _ => None,
    }
}

#[derive(Serialize)]
struct EnvInfo {
    key: String,
    value: String,
    risky: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    warning: String,
}

pub fn check_risky_env(key: &str) -> (bool, String) {
    let upper = key.trim().to_ascii_uppercase();
    if let Some(warn) = risky_env_vars(&upper) {
        (true, warn.to_string())
    } else {
        (false, String::new())
    }
}

fn env_list() -> Vec<(String, String)> {
    let ns = read_json_map(desktop_store_path());
    let mut out = Vec::new();
    let mut take = |arr: &Vec<Value>| {
        for e in arr {
            let key = e.get("key").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let value = e.get("value").and_then(|v| v.as_str()).unwrap_or("").to_string();
            out.push((key, value));
        }
    };
    if let Some(Value::Object(d)) = ns.get("desktop") {
        if let Some(Value::Array(a)) = d.get("env") {
            take(a);
            return out;
        }
    }
    out
}

pub fn run_env(args: &[String]) -> Result<()> {
    if args.is_empty() || args[0] == "list" {
        return list_env();
    }
    match args[0].as_str() {
        "check" => {
            if args.len() < 2 {
                return Err(err("env check needs <key>"));
            }
            let (risky, warn) = check_risky_env(&args[1]);
            print_json(&json!({"key": args[1], "risky": risky, "warning": warn}))
        }
        "set" => {
            if args.len() < 3 {
                return Err(err("env set needs <key> <value>"));
            }
            set_env_var(&args[1], &args[2..].join(" "))
        }
        "remove" | "rm" => {
            if args.len() < 2 {
                return Err(err("env remove needs <key>"));
            }
            remove_env_var(&args[1])
        }
        other => Err(err(format!("unknown env subcommand {other:?}"))),
    }
}

fn list_env() -> Result<()> {
    let mut out = Vec::new();
    for (key, value) in env_list() {
        let (risky, warning) = check_risky_env(&key);
        out.push(EnvInfo {
            key,
            value,
            risky,
            warning,
        });
    }
    print_json(&out)
}

pub fn set_env_var(key: &str, val: &str) -> Result<()> {
    let key = key.trim();
    if !valid_env_key().is_match(key) {
        return Err(err(format!(
            "invalid environment variable name {key:?} (must be alphanumeric/underscore starting with letter/underscore)"
        )));
    }
    with_desktop_lock(|| {
        let mut list = env_list();
        let mut found = false;
        for (k, v) in &mut list {
            if k == key {
                *v = val.to_string();
                found = true;
                break;
            }
        }
        if !found {
            list.push((key.to_string(), val.to_string()));
        }
        let arr: Vec<Value> = list
            .iter()
            .map(|(k, v)| json!({"key": k, "value": v}))
            .collect();
        let mut sections = Map::new();
        sections.insert("env".into(), Value::Array(arr));
        set_hypr_sections(sections)?;
        apply_live()?;
        let (risky, warning) = check_risky_env(key);
        print_json(&json!({
            "status": "saved",
            "key": key,
            "value": val,
            "risky": risky,
            "warning": warning,
        }))
    })
}

pub fn remove_env_var(key: &str) -> Result<()> {
    let key = key.trim().to_string();
    with_desktop_lock(|| {
        let mut list = env_list();
        let idx = list.iter().position(|(k, _)| k == &key);
        let Some(idx) = idx else {
            return Err(err(format!("environment variable {key:?} not found")));
        };
        list.remove(idx);
        let arr: Vec<Value> = list
            .iter()
            .map(|(k, v)| json!({"key": k, "value": v}))
            .collect();
        let mut sections = Map::new();
        sections.insert("env".into(), Value::Array(arr));
        set_hypr_sections(sections)?;
        apply_live()?;
        print_json(&json!({"status": "removed", "key": key}))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::TestEnv;
    use std::fs;
    use toren_hubd_wm::session_env_path;

    #[test]
    fn test_env_set_remove_and_risky() {
        let _env = TestEnv::new();
        let (risky, warn) = check_risky_env("LD_PRELOAD");
        assert!(risky && !warn.is_empty());
        assert!(check_risky_env("PATH").0);
        assert!(!check_risky_env("MOZ_ENABLE_WAYLAND").0);

        set_env_var("MOZ_ENABLE_WAYLAND", "1").unwrap();
        let list = env_list();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0], ("MOZ_ENABLE_WAYLAND".into(), "1".into()));

        let b = fs::read_to_string(session_env_path()).unwrap();
        assert!(b.contains(r#"MOZ_ENABLE_WAYLAND="1""#), "session env missing MOZ_ENABLE_WAYLAND: {b}");

        set_env_var("LD_PRELOAD", "/opt/libtest.so").unwrap();
        assert!(set_env_var("BAD-KEY", "val").is_err());
        remove_env_var("MOZ_ENABLE_WAYLAND").unwrap();
        let list = env_list();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].0, "LD_PRELOAD");
    }
}
