use crate::desktop::{apply_live, desktop_store_path, set_hypr_sections, with_desktop_lock};
use crate::error::{err, Result};
use crate::util::{print_json, read_json_map};
use serde_json::{json, Map, Value};

fn autostart_list() -> Vec<Value> {
    let ns = read_json_map(desktop_store_path());
    if let Some(Value::Object(d)) = ns.get("desktop") {
        if let Some(Value::Array(a)) = d.get("autostart") {
            return a.clone();
        }
    }
    if let Some(Value::Object(wm)) = ns.get("wm") {
        for sub in wm.values() {
            if let Value::Object(m) = sub {
                if let Some(Value::Array(a)) = m.get("autostart") {
                    return a.clone();
                }
            }
        }
    }
    Vec::new()
}

pub fn run_autostart(args: &[String]) -> Result<()> {
    if args.is_empty() || args[0] == "list" {
        return list_autostart();
    }
    match args[0].as_str() {
        "add" => {
            if args.len() < 2 {
                return Err(err("autostart add needs <command>"));
            }
            add_autostart(&args[1..].join(" "))
        }
        "remove" | "rm" => {
            if args.len() < 2 {
                return Err(err("autostart remove needs <index>"));
            }
            let idx: i32 = args[1]
                .parse()
                .map_err(|e| err(format!("invalid autostart index {:?}: {e}", args[1])))?;
            remove_autostart(idx)
        }
        other => Err(err(format!("unknown autostart subcommand {other:?}"))),
    }
}

fn list_autostart() -> Result<()> {
    print_json(&autostart_list())
}

pub fn add_autostart(cmd: &str) -> Result<()> {
    let cmd = cmd.trim();
    if cmd.is_empty() {
        return Err(err("autostart command cannot be empty"));
    }
    with_desktop_lock(|| {
        let mut list = autostart_list();
        list.push(json!({"command": cmd}));
        let mut sections = Map::new();
        sections.insert("autostart".into(), Value::Array(list));
        set_hypr_sections(sections)?;
        apply_live()?;
        print_json(&json!({"status": "added", "command": cmd}))
    })
}

pub fn remove_autostart(index: i32) -> Result<()> {
    with_desktop_lock(|| {
        let mut list = autostart_list();
        if index < 0 || index as usize >= list.len() {
            return Err(err(format!(
                "autostart index {index} out of range (total {})",
                list.len()
            )));
        }
        let removed = list.remove(index as usize);
        let mut sections = Map::new();
        sections.insert("autostart".into(), Value::Array(list));
        set_hypr_sections(sections)?;
        apply_live()?;
        print_json(&json!({
            "status": "removed",
            "index": index,
            "removed": removed,
        }))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::TestEnv;

    fn commands() -> Vec<String> {
        autostart_list()
            .into_iter()
            .filter_map(|v| v.get("command").and_then(|c| c.as_str()).map(|s| s.to_string()))
            .collect()
    }

    #[test]
    fn test_autostart_add_and_remove() {
        let _env = TestEnv::new();
        assert_eq!(commands().len(), 0);
        add_autostart("nm-applet --indicator").unwrap();
        assert_eq!(commands(), vec!["nm-applet --indicator"]);
        assert!(add_autostart("   ").is_err());
        add_autostart("blueman-applet").unwrap();
        assert_eq!(commands().len(), 2);
        remove_autostart(0).unwrap();
        assert_eq!(commands(), vec!["blueman-applet"]);
    }
}
