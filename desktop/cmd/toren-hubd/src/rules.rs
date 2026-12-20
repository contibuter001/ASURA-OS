use crate::desktop::{apply_live, desktop_store_path, set_hypr_sections, with_desktop_lock};
use crate::error::{err, Result};
use crate::util::{print_json, read_json_map};
use serde_json::{json, Map, Value};

fn window_rules() -> Vec<Value> {
    let ns = read_json_map(desktop_store_path());
    if let Some(Value::Object(d)) = ns.get("desktop") {
        if let Some(Value::Array(a)) = d.get("windowRules") {
            return a.clone();
        }
    }
    Vec::new()
}

pub fn run_rules(args: &[String]) -> Result<()> {
    if args.is_empty() || args[0] == "list" {
        return list_rules();
    }
    match args[0].as_str() {
        "add" => {
            if args.len() < 3 {
                return Err(err("rules add needs <class> <action> [value]"));
            }
            let val = args.get(3).cloned().unwrap_or_default();
            add_rule(&args[1], &args[2], &val)
        }
        "remove" | "rm" => {
            if args.len() < 2 {
                return Err(err("rules remove needs <index>"));
            }
            let idx: i32 = args[1]
                .parse()
                .map_err(|e| err(format!("invalid rule index {:?}: {e}", args[1])))?;
            remove_rule(idx)
        }
        other => Err(err(format!("unknown rules subcommand {other:?}"))),
    }
}

fn list_rules() -> Result<()> {
    print_json(&window_rules())
}

pub fn add_rule(class: &str, action: &str, value: &str) -> Result<()> {
    let class = class.trim();
    let action = action.trim().to_ascii_lowercase();
    let value = value.trim();
    if class.is_empty() {
        return Err(err("window rule requires an app class"));
    }
    const VALID: &[&str] = &[
        "float",
        "tile",
        "size",
        "workspace",
        "opacity",
        "pin",
        "fullscreen",
        "center",
        "noblur",
        "blur",
        "noborder",
        "noshadow",
        "norounding",
        "nodim",
        "noanim",
        "opaque",
        "xray",
        "idleinhibit",
    ];
    if !VALID.contains(&action.as_str()) {
        return Err(err(format!("unsupported window rule action {action:?}")));
    }
    with_desktop_lock(|| {
        let mut list = window_rules();
        let rule = json!({"class": class, "action": action, "value": value});
        list.push(rule.clone());
        let mut sections = Map::new();
        sections.insert("windowRules".into(), Value::Array(list.clone()));
        set_hypr_sections(sections)?;
        apply_live()?;
        if let Err(e) = toren_hubd_wm::check_config_errors() {
            list.pop();
            let mut sections = Map::new();
            sections.insert("windowRules".into(), Value::Array(list));
            let _ = set_hypr_sections(sections);
            let _ = apply_live();
            return Err(err(format!("window rule rejected by Hyprland: {e}")));
        }
        print_json(&json!({"status": "added", "rule": rule}))
    })
}

pub fn remove_rule(index: i32) -> Result<()> {
    with_desktop_lock(|| {
        let mut list = window_rules();
        if index < 0 || index as usize >= list.len() {
            return Err(err(format!(
                "rule index {index} out of range (total {})",
                list.len()
            )));
        }
        let removed = list.remove(index as usize);
        let mut sections = Map::new();
        sections.insert("windowRules".into(), Value::Array(list));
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

    fn classes() -> Vec<String> {
        window_rules()
            .into_iter()
            .filter_map(|v| v.get("class").and_then(|c| c.as_str()).map(|s| s.to_string()))
            .collect()
    }

    #[test]
    fn test_rules_add_and_remove() {
        let _env = TestEnv::new();
        assert_eq!(classes().len(), 0);
        add_rule("Spotify", "float", "").unwrap();
        let list = window_rules();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0]["class"], "Spotify");
        assert_eq!(list[0]["action"], "float");
        add_rule("Gimp", "opacity", "0.9").unwrap();
        assert_eq!(window_rules().len(), 2);
        assert!(add_rule("BadApp", "invalidaction", "").is_err());
        assert!(add_rule("", "float", "").is_err());
        remove_rule(0).unwrap();
        assert_eq!(classes(), vec!["Gimp"]);
        assert!(remove_rule(99).is_err());
    }
}
