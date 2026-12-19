use crate::error::{err, Result};
use crate::util::{
    atomic_write, child_map, json_merge, must_json, print_json, read_json_map, toren_config_dir,
    write_json_bytes,
};
use serde_json::{Map, Value};
use std::fs::{self, OpenOptions};
use std::os::unix::io::AsRawFd;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use toren_hubd_wm::{
    resolve_cursor_theme, Client, Unhonored, ACTION_CONFIG_RELOAD, ACTION_CURSOR_SET,
};

static WM_CLIENT: OnceLock<Client> = OnceLock::new();
static WM_SPLIT: OnceLock<(String, std::collections::HashSet<String>)> = OnceLock::new();

pub fn desktop_store_path() -> PathBuf {
    toren_config_dir().join("desktop.json")
}

pub fn desktop_client() -> &'static Client {
    WM_CLIENT.get_or_init(Client::open)
}

pub fn wm_split() -> (String, std::collections::HashSet<String>) {
    WM_SPLIT
        .get_or_init(|| {
            let mut set = std::collections::HashSet::new();
            let mut ns_name = String::new();
            if let Ok(b) = desktop_client().defaults() {
                if let Ok(Value::Object(root)) = serde_json::from_slice::<Value>(&b) {
                    if let Some(Value::Object(wm)) = root.get("wm") {
                        for (name, sections) in wm {
                            ns_name = name.clone();
                            if let Value::Object(map) = sections {
                                for k in map.keys() {
                                    set.insert(k.clone());
                                }
                            }
                        }
                    }
                }
            }
            (ns_name, set)
        })
        .clone()
}

pub fn run_desktop(args: &[String]) -> Result<()> {
    if args.is_empty() {
        return Err(err(
            "desktop needs get|defaults|schema|unhonored|save|preview|restore|set-rebind|cursors|layouts|variants|plugins|scheme|anim-preset",
        ));
    }
    match args[0].as_str() {
        "get" => get_desktop(),
        "defaults" => forward_defaults(),
        "schema" => forward_schema(),
        "unhonored" => forward_unhonored(),
        "save" => {
            if args.len() < 2 {
                return Err(err("desktop save needs a JSON argument"));
            }
            save_desktop(&args[1])
        }
        "preview" => {
            if args.len() < 2 {
                return Err(err("desktop preview needs a JSON argument"));
            }
            preview_desktop(&args[1])
        }
        "restore" => {
            restore_desktop();
            Ok(())
        }
        "set-rebind" => {
            if args.len() < 2 {
                return Err(err("desktop set-rebind needs a default chord"));
            }
            let chosen = args.get(2).cloned().unwrap_or_default();
            set_rebind(&args[1], &chosen)
        }
        "plugins" => plugins_desktop(&args[1..]),
        "cursors" => print_json(&crate::desktop_enum::list_cursor_themes()),
        "layouts" => print_json(&crate::desktop_enum::list_kb_layouts()),
        "variants" => {
            if args.len() < 2 {
                return Err(err("desktop variants needs a layout code"));
            }
            print_json(&crate::desktop_enum::list_kb_variants(&args[1]))
        }
        "scheme" => {
            if args.len() < 2 {
                return print_json(&serde_json::json!({"scheme": crate::schemes::current_scheme()}));
            }
            crate::schemes::apply_scheme(&args[1])
        }
        "toren-theme" => crate::schemes::apply_toren_theme(),
        "theme-apps" => {
            if args.len() < 2 {
                return print_json(
                    &serde_json::json!({"themeApps": crate::schemes::current_theme_apps()}),
                );
            }
            crate::schemes::apply_theme_apps(args[1] == "on" || args[1] == "true")
        }
        "gtk-theme" => {
            if args.len() < 2 {
                return print_json(
                    &serde_json::json!({"gtkTheme": crate::schemes::current_gtk_theme()}),
                );
            }
            crate::schemes::apply_gtk_theme(&args[1])
        }
        "gnome-accent" => {
            if args.len() < 2 {
                return print_json(
                    &serde_json::json!({"gnomeAccent": crate::schemes::current_gnome_accent()}),
                );
            }
            crate::schemes::apply_gnome_accent(args[1] == "on" || args[1] == "true")
        }
        "matugen" => crate::matugen::run_matugen_cmd(&args[1..]),
        "anim-preset" => {
            if args.len() < 2 {
                return print_json(
                    &serde_json::json!({"preset": current_anim_preset()}),
                );
            }
            apply_anim_preset(&args[1])
        }
        other => Err(err(format!("unknown desktop subcommand: {other}"))),
    }
}

pub fn get_desktop() -> Result<()> {
    print_json(&Value::Object(effective_store()))
}

pub fn effective_store() -> Map<String, Value> {
    let mut base = Map::new();
    if let Ok(b) = desktop_client().defaults() {
        if let Ok(Value::Object(m)) = serde_json::from_slice::<Value>(&b) {
            base = m;
        }
    }
    json_merge(&base, &read_json_map(desktop_store_path()))
}

fn forward_defaults() -> Result<()> {
    let b = desktop_client().defaults()?;
    write_json_bytes(&b);
    Ok(())
}

fn forward_schema() -> Result<()> {
    if !desktop_client().available() {
        return print_json(&Vec::<Value>::new());
    }
    let rows = desktop_client().schema()?;
    print_json(&rows)
}

fn forward_unhonored() -> Result<()> {
    if !desktop_client().available() {
        return print_json(&Vec::<Unhonored>::new());
    }
    let path = desktop_store_path();
    let rep = desktop_client().dry_run(path.to_str().unwrap_or(""))?;
    print_json(&rep.unhonored)
}

pub fn save_desktop(raw: &str) -> Result<()> {
    let v: Value = serde_json::from_str(raw).map_err(|e| err(format!("parse desktop JSON: {e}")))?;
    let Value::Object(m) = v else {
        return Err(err("desktop settings must be a JSON object"));
    };
    with_desktop_lock(|| {
        atomic_write(desktop_store_path(), &must_json(&Value::Object(m.clone())), 0o644)?;
        let _ = fs::remove_file(desktop_preview_path());
        apply_live()
    })
}

pub fn preview_desktop(raw: &str) -> Result<()> {
    let v: Value = serde_json::from_str(raw).map_err(|e| err(format!("parse desktop JSON: {e}")))?;
    let Value::Object(m) = v else {
        return Err(err("desktop settings must be a JSON object"));
    };
    let tmp = std::env::temp_dir().join(format!(
        "toren-desktop-preview-{}-{}.json",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::write(&tmp, must_json(&Value::Object(m.clone())))?;
    let preview_res = desktop_client().preview(tmp.to_str().unwrap_or(""));
    let _ = fs::remove_file(&tmp);
    preview_res?;
    let marker = serde_json::json!({"pid": unsafe { libc::getppid() }, "draft": m});
    let _ = fs::create_dir_all(toren_config_dir());
    let _ = fs::write(desktop_preview_path(), serde_json::to_vec(&marker).unwrap_or_default());
    let _ = fs::set_permissions(
        desktop_preview_path(),
        std::os::unix::fs::PermissionsExt::from_mode(0o600),
    );
    Ok(())
}

pub fn desktop_preview_path() -> PathBuf {
    toren_config_dir().join(".desktop-preview.json")
}

pub fn restore_desktop() {
    let _ = fs::remove_file(desktop_preview_path());
    let _ = desktop_client().act(ACTION_CONFIG_RELOAD, &[]);
    set_live_cursor_from_store();
}

pub fn set_rebind(def: &str, chosen: &str) -> Result<()> {
    let def = def.trim();
    let chosen = chosen.trim();
    if def.is_empty() {
        return Err(err("set-rebind: empty default chord"));
    }
    with_desktop_lock(|| {
        let mut m = read_json_map(desktop_store_path());
        {
            let d = child_map(&mut m, "desktop");
            let mut rb = match d.get("keybindRebinds") {
                Some(Value::Object(o)) => o.clone(),
                _ => Map::new(),
            };
            if chosen.is_empty() || chosen == def {
                rb.remove(def);
            } else {
                rb.insert(def.to_string(), Value::String(chosen.to_string()));
            }
            if rb.is_empty() {
                d.remove("keybindRebinds");
            } else {
                d.insert("keybindRebinds".into(), Value::Object(rb));
            }
        }
        atomic_write(desktop_store_path(), &must_json(&Value::Object(m)), 0o644)?;
        apply_desktop()
    })
}

fn plugins_desktop(args: &[String]) -> Result<()> {
    let b = desktop_client().plugins(args)?;
    if !args.is_empty() && args[0] == "remove" {
        #[derive(serde::Deserialize)]
        struct R {
            #[serde(default, rename = "storeKey")]
            store_key: String,
        }
        if let Ok(r) = serde_json::from_slice::<R>(&b) {
            if !r.store_key.is_empty() {
                let _ = with_desktop_lock(|| {
                    let mut m = read_json_map(desktop_store_path());
                    if delete_dotted_path(&mut m, &r.store_key) {
                        atomic_write(desktop_store_path(), &must_json(&Value::Object(m)), 0o644)?;
                        return apply_desktop();
                    }
                    Ok(())
                });
            }
        }
    }
    write_json_bytes(&b);
    Ok(())
}

pub fn apply_desktop() -> Result<()> {
    let path = desktop_store_path();
    let rep = desktop_client().apply(path.to_str().unwrap_or(""))?;
    if rep.reload_needed {
        let _ = desktop_client().act(ACTION_CONFIG_RELOAD, &[]);
    }
    Ok(())
}

pub fn reload_desktop() {
    let _ = desktop_client().act(ACTION_CONFIG_RELOAD, &[]);
}

pub fn apply_live() -> Result<()> {
    apply_desktop()?;
    let _ = desktop_client().plugins(&["sync".into()]);
    set_live_cursor_from_store();
    Ok(())
}

pub fn set_live_cursor(theme: &str, size: i32) {
    if theme.trim().is_empty() {
        return;
    }
    let _ = desktop_client().act(
        ACTION_CURSOR_SET,
        &[theme.to_string(), size.to_string()],
    );
}

pub fn set_live_cursor_from_store() {
    let (theme, size) = effective_cursor();
    set_live_cursor(&theme, size);
}

pub fn effective_cursor() -> (String, i32) {
    let m = effective_store();
    let mut theme = String::new();
    let mut size = 24;
    if let Some(Value::Object(d)) = m.get("desktop") {
        if let Some(Value::Object(c)) = d.get("cursor") {
            if let Some(Value::String(t)) = c.get("theme") {
                theme = t.clone();
            }
            if let Some(Value::Number(n)) = c.get("size") {
                if let Some(f) = n.as_f64() {
                    size = f as i32;
                }
            }
        }
    }
    (resolve_cursor_theme(&theme), size)
}

#[allow(dead_code)]
pub fn static_theme_active() -> bool {
    let Ok(b) = fs::read(crate::util::shell_store_path()) else {
        return false;
    };
    #[derive(serde::Deserialize)]
    struct S {
        #[serde(default)]
        theme: Theme,
    }
    #[derive(Default, serde::Deserialize)]
    struct Theme {
        #[serde(default)]
        theme: String,
    }
    let Ok(s) = serde_json::from_slice::<S>(&b) else {
        return false;
    };
    !matches!(s.theme.theme.as_str(), "" | "Default" | "Wallpaper")
}

pub fn delete_dotted_path(m: &mut Map<String, Value>, path: &str) -> bool {
    let parts: Vec<&str> = path.split('.').collect();
    if parts.is_empty() {
        return false;
    }
    fn walk(cur: &mut Map<String, Value>, parts: &[&str]) -> bool {
        if parts.len() == 1 {
            return cur.remove(parts[0]).is_some();
        }
        match cur.get_mut(parts[0]) {
            Some(Value::Object(next)) => walk(next, &parts[1..]),
            _ => false,
        }
    }
    walk(m, &parts)
}

#[allow(dead_code)]
pub fn read_hypr_sections() -> Map<String, Value> {
    let ns = read_json_map(desktop_store_path());
    let mut flat = Map::new();
    if let Some(Value::Object(d)) = ns.get("desktop") {
        for (k, v) in d {
            flat.insert(k.clone(), v.clone());
        }
    }
    if let Some(Value::Object(w)) = ns.get("wm") {
        for sub in w.values() {
            if let Value::Object(m) = sub {
                for (k, v) in m {
                    flat.insert(k.clone(), v.clone());
                }
            }
        }
    }
    flat
}

pub fn put_hypr_section(ns: &mut Map<String, Value>, section: &str, v: Value) {
    let (name, set) = wm_split();
    if !name.is_empty() && set.contains(section) {
        child_map(child_map(ns, "wm"), &name).insert(section.to_string(), v);
        return;
    }
    child_map(ns, "desktop").insert(section.to_string(), v);
}

#[allow(dead_code)]
pub fn overlay_hypr_sections(src: &Map<String, Value>, allow: Option<&[&str]>) -> Result<()> {
    let mut ns = read_json_map(desktop_store_path());
    match allow {
        None => {
            for (k, v) in src {
                put_hypr_section(&mut ns, k, v.clone());
            }
        }
        Some(keys) => {
            for k in keys {
                if let Some(v) = src.get(*k) {
                    put_hypr_section(&mut ns, k, v.clone());
                }
            }
        }
    }
    atomic_write(desktop_store_path(), &must_json(&Value::Object(ns)), 0o644)
}

pub fn set_hypr_sections(sections: Map<String, Value>) -> Result<()> {
    let mut ns = read_json_map(desktop_store_path());
    for (k, v) in sections {
        put_hypr_section(&mut ns, &k, v);
    }
    atomic_write(desktop_store_path(), &must_json(&Value::Object(ns)), 0o644)
}

pub fn with_desktop_lock<F, T>(f: F) -> Result<T>
where
    F: FnOnce() -> Result<T>,
{
    let _ = fs::create_dir_all(toren_config_dir());
    let path = toren_config_dir().join(".desktop.lock");
    match OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .open(&path)
    {
        Ok(file) => {
            let fd = file.as_raw_fd();
            let locked = unsafe { libc::flock(fd, libc::LOCK_EX) } == 0;
            let result = f();
            if locked {
                unsafe { libc::flock(fd, libc::LOCK_UN) };
            }
            result
        }
        Err(_) => f(),
    }
}

fn current_anim_preset() -> String {
    toren_hubd_wm::current_anim_preset()
}

fn apply_anim_preset(name: &str) -> Result<()> {
    if !toren_hubd_wm::is_anim_preset(name) {
        return Err(err(format!("unknown animation preset {name:?}")));
    }
    atomic_write(
        toren_hubd_wm::anim_preset_path(),
        format!("{name}\n").as_bytes(),
        0o644,
    )?;
    apply_desktop()
}

#[allow(dead_code)]
pub fn fresh_caps() -> Result<toren_hubd_wm::Caps> {
    let d = toren_hubd_wm::detect();
    if d.name.is_empty() {
        return Err(err("no window manager provider available"));
    }
    Ok(Client::open_named(&d.name).caps()?)
}

#[derive(Clone, Debug)]
#[allow(dead_code)]
pub struct PendingWrite {
    pub path: PathBuf,
    pub content: Vec<u8>,
}

#[allow(dead_code)]
pub fn generated_config_writes() -> Vec<PendingWrite> {
    let Ok(caps) = fresh_caps() else {
        return Vec::new();
    };
    let base = crate::util::config_home();
    let mut out = Vec::new();
    for rel in caps.generated_files {
        let path = base.join(rel);
        let data = fs::read(&path).unwrap_or_default();
        out.push(PendingWrite {
            path,
            content: data,
        });
    }
    out
}

#[allow(dead_code)]
pub fn clear_generated_config() {
    toren_hubd_wm::clear_generated();
}

// silence unused import if Mutex isn't needed
#[allow(dead_code)]
fn _mutex_marker() -> Mutex<()> {
    Mutex::new(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::TestEnv;
    use std::fs;

    #[test]
    fn test_desktop_rejects_null_draft() {
        let env = TestEnv::new();
        let empty_path = env.root.join("empty-path");
        fs::create_dir_all(&empty_path).unwrap();
        let mut env = env;
        env.set("PATH", empty_path.to_str().unwrap());
        let saved = r#"{"desktop":{"cursor":{"size":32}}}"#;
        for run in [save_desktop as fn(&str) -> Result<()>, preview_desktop] {
            atomic_write(desktop_store_path(), saved.as_bytes(), 0o600).unwrap();
            let e = run("null").unwrap_err();
            assert!(
                e.to_string().contains("JSON object"),
                "expected an invalid-draft error, got {e}"
            );
            let got = fs::read_to_string(desktop_store_path()).unwrap();
            assert_eq!(got, saved);
        }
    }

    #[test]
    fn test_read_json_map_can_edit_null_store() {
        let _env = TestEnv::new();
        let path = std::env::temp_dir().join(format!(
            "toren-hubd-null-store-{}.json",
            std::process::id()
        ));
        fs::write(&path, b"null").unwrap();
        let mut store = read_json_map(&path);
        child_map(&mut store, "desktop").insert(
            "cursor".into(),
            serde_json::json!({"size": 32}),
        );
        let _ = fs::remove_file(&path);
    }
}
