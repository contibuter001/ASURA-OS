use crate::desktop::{apply_live, desktop_client, desktop_store_path, set_hypr_sections, with_desktop_lock};
use crate::error::{err, Result};
use crate::util::{print_json, read_json_map};
use serde::Serialize;
use serde_json::{json, Map, Value};
use toren_hubd_wm::{display_keys, norm_chord, BindRow, BIND_CUSTOM};

#[derive(Clone, Debug, Serialize)]
pub struct Bind {
    #[serde(flatten)]
    pub row: BindRow,
    pub desc: String,
    pub combo: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct Category {
    pub name: String,
    pub binds: Vec<Bind>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Legend {
    pub categories: Vec<Category>,
}

pub fn run_keybinds(args: &[String]) -> Result<()> {
    if args.is_empty() || args[0] == "list" {
        return print_json(&keybinds());
    }
    match args[0].as_str() {
        "add" => {
            if args.len() < 3 {
                return Err(err("keybinds add needs <chord> <command> [label]"));
            }
            let mut label = args[1].clone();
            if args.len() >= 4 {
                label = args[3].clone();
            }
            add_custom_keybind(&args[1], &args[2], &label)
        }
        "remove" | "rm" => {
            if args.len() < 2 {
                return Err(err("keybinds remove needs <chord>"));
            }
            remove_custom_keybind(&args[1])
        }
        other => Err(err(format!("unknown keybinds subcommand {other:?}"))),
    }
}

fn custom_keybinds() -> Vec<(String, String, String)> {
    let ns = read_json_map(desktop_store_path());
    let mut out = Vec::new();
    let mut take = |arr: &Vec<Value>| {
        for k in arr {
            out.push((
                k.get("keys").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                k.get("action").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                k.get("value").and_then(|v| v.as_str()).unwrap_or("").to_string(),
            ));
        }
    };
    if let Some(Value::Object(d)) = ns.get("desktop") {
        if let Some(Value::Array(a)) = d.get("keybinds") {
            take(a);
        }
    }
    out
}

pub fn keybinds() -> Legend {
    let mut l = Legend {
        categories: Vec::new(),
    };
    let Ok(rows) = desktop_client().binds() else {
        return l;
    };
    let mut at = std::collections::HashMap::new();
    for r in rows {
        let i = if let Some(&i) = at.get(&r.category) {
            i
        } else {
            let i = l.categories.len();
            at.insert(r.category.clone(), i);
            l.categories.push(Category {
                name: r.category.clone(),
                binds: Vec::new(),
            });
            i
        };
        l.categories[i].binds.push(Bind {
            desc: r.label.clone(),
            combo: r.default.clone(),
            row: r,
        });
    }
    let custom = custom_keybinds();
    if !custom.is_empty() {
        let mut custom_binds = Vec::new();
        for (keys, _action, value) in custom {
            let chord = norm_chord(&keys);
            custom_binds.push(Bind {
                row: BindRow {
                    id: format!("custom-{chord}"),
                    category: "Custom Shortcuts".into(),
                    label: value.clone(),
                    hint: String::new(),
                    keys: display_keys(&chord),
                    default: chord.clone(),
                    chord: chord.clone(),
                    kind: BIND_CUSTOM.into(),
                    rebindable: true,
                    locked: false,
                    unhonored: String::new(),
                },
                desc: value,
                combo: chord,
            });
        }
        if !custom_binds.is_empty() {
            l.categories.push(Category {
                name: "Custom Shortcuts".into(),
                binds: custom_binds,
            });
        }
    }
    l
}

pub fn add_custom_keybind(keys: &str, command: &str, _label: &str) -> Result<()> {
    with_desktop_lock(|| {
        let chord = norm_chord(keys);
        let mut list = custom_keybinds();
        let mut found = false;
        for item in &mut list {
            if norm_chord(&item.0) == chord {
                item.1 = "exec".into();
                item.2 = command.to_string();
                found = true;
                break;
            }
        }
        if !found {
            list.push((chord.clone(), "exec".into(), command.to_string()));
        }
        let arr: Vec<Value> = list
            .iter()
            .map(|(k, a, v)| json!({"keys": k, "action": a, "value": v}))
            .collect();
        let mut sections = Map::new();
        sections.insert("keybinds".into(), Value::Array(arr));
        set_hypr_sections(sections)?;
        apply_live()?;
        print_json(&json!({"status": "added", "chord": chord, "command": command}))
    })
}

pub fn remove_custom_keybind(keys: &str) -> Result<()> {
    with_desktop_lock(|| {
        let chord = norm_chord(keys);
        let kept: Vec<Value> = custom_keybinds()
            .into_iter()
            .filter(|(k, _, _)| norm_chord(k) != chord)
            .map(|(k, a, v)| json!({"keys": k, "action": a, "value": v}))
            .collect();
        let mut sections = Map::new();
        sections.insert("keybinds".into(), Value::Array(kept));
        set_hypr_sections(sections)?;
        apply_live()?;
        print_json(&json!({"status": "removed", "chord": chord}))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::TestEnv;
    use std::fs;

    const TEST_CATALOGUE: &str = r#"{
  "categories": [{"id":"windows","label":"Windows"},{"id":"apps","label":"Apps"}],
  "binds": [
    {"id":"close","category":"windows","label":"Close window","chord":"SUPER + Q","kind":"wm","action":"killactive"},
    {"id":"terminal","category":"apps","label":"Terminal","hint":"Open a terminal","chord":"SUPER + Return","kind":"app","action":"ghostty"},
    {"id":"fullscreen","category":"windows","label":"Fullscreen","chord":"SUPER + F","kind":"wm","action":"fullscreen","argument":"0"},
    {"id":"volume-up","category":"apps","label":"Volume up","chord":"XF86AudioRaiseVolume","kind":"app","action":"toren-volume"}
  ]
}"#;

    fn stub_catalogue(env: &mut TestEnv, catalogue: &str, store: &str) {
        let path = env.root.join("binds.json");
        fs::write(&path, catalogue).unwrap();
        env.set("ASURA_BINDS_JSON", path.to_str().unwrap());
        let runtime = env.root.to_string_lossy().into_owned();
        env.set("XDG_RUNTIME_DIR", &runtime);
        env.unset("HYPRLAND_INSTANCE_SIGNATURE");
        if !store.is_empty() {
            fs::create_dir_all(env.config.join("toren")).unwrap();
            fs::write(env.config.join("toren").join("desktop.json"), store).unwrap();
        }
    }

    fn cat_by_name<'a>(l: &'a Legend, name: &str) -> Option<&'a Category> {
        l.categories.iter().find(|c| c.name == name)
    }

    #[test]
    fn test_keybinds_groups_rows_in_arrival_order() {
        let mut env = TestEnv::new();
        stub_catalogue(
            &mut env,
            TEST_CATALOGUE,
            r#"{"desktop":{"keybindRebinds":{"SUPER + Return":"SUPER + X"}}}"#,
        );
        let l = keybinds();
        let want = ["Windows", "Apps"];
        assert_eq!(l.categories.len(), want.len());
        for (i, n) in want.iter().enumerate() {
            assert_eq!(l.categories[i].name, *n);
        }
        let win = cat_by_name(&l, "Windows").unwrap();
        assert_eq!(win.binds.len(), 2);
        assert_eq!(win.binds[0].row.id, "close");
        assert_eq!(win.binds[1].row.id, "fullscreen");
        assert_eq!(win.binds[0].desc, "Close window");
        assert_eq!(win.binds[0].combo, "SUPER + Q");
        let apps = cat_by_name(&l, "Apps").unwrap();
        assert_eq!(apps.binds.len(), 2);
        let term = &apps.binds[0];
        assert_eq!(term.combo, "SUPER + Return");
        assert_eq!(term.row.chord, "SUPER + X");
        assert_eq!(term.row.hint, "Open a terminal");
        assert!(term.row.rebindable && !term.row.locked);
        let vol = &apps.binds[1];
        assert!(!vol.row.rebindable && vol.row.locked);
    }

    #[test]
    fn test_keybinds_json_shape() {
        let mut env = TestEnv::new();
        stub_catalogue(&mut env, TEST_CATALOGUE, "");
        let raw = serde_json::to_vec(&keybinds()).unwrap();
        let got: Value = serde_json::from_slice(&raw).unwrap();
        let cats = got["categories"].as_array().unwrap();
        assert_eq!(cats.len(), 2);
        let b = cats[0]["binds"][0].as_object().unwrap();
        for field in [
            "keys", "combo", "desc", "rebindable", "id", "kind", "locked", "default", "chord",
            "label", "category",
        ] {
            assert!(b.contains_key(field), "missing {field}: {got}");
        }
    }

    #[test]
    fn test_keybinds_empty_without_catalogue() {
        let mut env = TestEnv::new();
        let missing = env.root.join("missing.json");
        env.set("ASURA_BINDS_JSON", missing.to_str().unwrap());
        let l = keybinds();
        assert!(l.categories.is_empty());
        let raw = serde_json::to_string(&l).unwrap();
        assert!(raw.contains("\"categories\":[]"));
    }

    #[test]
    fn test_custom_keybinds_add_and_remove() {
        let mut env = TestEnv::new();
        stub_catalogue(&mut env, TEST_CATALOGUE, r#"{"desktop":{}}"#);
        let l = keybinds();
        assert!(!l.categories.is_empty());
        run_keybinds(&[
            "add".into(),
            "SUPER + Shift + T".into(),
            "alacritty".into(),
            "Custom Terminal".into(),
        ])
        .unwrap();
        let l_after = keybinds();
        let custom = cat_by_name(&l_after, "Custom Shortcuts").unwrap();
        assert_eq!(custom.binds.len(), 1);
        assert_eq!(custom.binds[0].combo, "SUPER + SHIFT + T");
        assert_eq!(custom.binds[0].desc, "alacritty");
        assert!(!custom.binds[0].row.locked);
        run_keybinds(&["remove".into(), "SUPER + Shift + T".into()]).unwrap();
        let l_rm = keybinds();
        if let Some(c) = cat_by_name(&l_rm, "Custom Shortcuts") {
            assert!(c.binds.is_empty());
        }
    }
}
