//! Config import: scan, apply, and undo a migrating user's existing dotfiles.

use crate::error::{err, Result};
use crate::import_apply::apply_import;
use crate::import_parse::{scan_fastfetch, scan_fish, scan_generic, scan_hyprland, scan_kitty};
use crate::import_undo::undo_import;
use crate::util::print_json;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ScanResult {
    pub source: String,
    pub apps: Vec<ScanApp>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ScanApp {
    pub id: String,
    pub name: String,
    pub present: bool,
    pub path: String,
    pub tier: String,
    pub summary: String,
    pub items: Vec<ScanItem>,
    pub conflicts: Vec<ScanConflict>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ScanItem {
    pub kind: String,
    pub raw: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub combo: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub dispatcher: String,
    pub ingestable: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ScanConflict {
    pub combo: String,
    pub norm: String,
    pub toren: ConflictToren,
    pub mine: ConflictMine,
    pub kind: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ConflictToren {
    pub action: String,
    pub desc: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ConflictMine {
    pub raw: String,
    pub desc: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct Decisions {
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub apps: BTreeMap<String, AppDecision>,
    #[serde(default)]
    pub conflicts: BTreeMap<String, Value>,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct AppDecision {
    #[serde(default)]
    pub include: bool,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct ApplyResult {
    pub ts: String,
    #[serde(rename = "backupDir")]
    pub backup_dir: String,
    #[serde(rename = "filesWritten")]
    pub files_written: Vec<String>,
    #[serde(rename = "bindsIngested")]
    pub binds_ingested: i32,
    #[serde(rename = "rulesIngested")]
    pub rules_ingested: i32,
    pub unbinds: i32,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub unresolved: Vec<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct UndoResult {
    pub ts: String,
    pub restored: Vec<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ImportManifest {
    pub ts: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub snapshot: String,
    pub files: Vec<ManifestFile>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ManifestFile {
    pub path: String,
    pub backup: String,
}

#[derive(Clone, Debug, Default)]
pub struct ShippedInfo {
    pub combo: String,
    pub action: String,
    pub desc: String,
}

pub fn run_import(args: &[String]) -> Result<()> {
    if args.is_empty() {
        return Err(err("import needs scan|apply|undo"));
    }
    match args[0].as_str() {
        "scan" => {
            if args.len() < 2 {
                return Err(err("import scan needs a path or url"));
            }
            let src = resolve_source(&args[1])?;
            print_json(&scan_source(&src))
        }
        "apply" => {
            if args.len() < 2 {
                return Err(err("import apply needs a decisions file or -"));
            }
            let dec = read_decisions(&args[1])?;
            let res = apply_import(&dec)?;
            print_json(&res)
        }
        "undo" => {
            let ts = args.get(1).map(|s| s.as_str()).unwrap_or("");
            let res = undo_import(ts)?;
            print_json(&res)
        }
        other => Err(err(format!("unknown import subcommand: {other}"))),
    }
}

fn resolve_source(arg: &str) -> Result<String> {
    if is_git_url(arg) {
        let dir = std::env::temp_dir().join(format!(
            "toren-import-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        fs::create_dir_all(&dir)?;
        let status = Command::new("git")
            .args(["clone", "--depth", "1", arg])
            .arg(&dir)
            .stderr(std::process::Stdio::inherit())
            .status()?;
        if !status.success() {
            return Err(err(format!("clone {arg}: git exited {status}")));
        }
        return Ok(dir.display().to_string());
    }
    let abs = fs::canonicalize(arg).unwrap_or_else(|_| {
        let p = PathBuf::from(arg);
        if p.is_absolute() {
            p
        } else {
            std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")).join(p)
        }
    });
    if !abs.exists() {
        return Err(err(format!("source not found: {}", abs.display())));
    }
    Ok(abs.display().to_string())
}

fn is_git_url(s: &str) -> bool {
    s.contains("://") || s.starts_with("git@") || s.ends_with(".git")
}

fn read_decisions(arg: &str) -> Result<Decisions> {
    let b = if arg == "-" {
        let mut buf = Vec::new();
        io::stdin().read_to_end(&mut buf)?;
        buf
    } else {
        fs::read(arg)?
    };
    serde_json::from_slice(&b).map_err(|e| err(format!("parse decisions: {e}")))
}

pub fn scan_source(source: &str) -> ScanResult {
    let mut res = ScanResult {
        source: source.to_string(),
        apps: Vec::new(),
    };
    if let Some(a) = scan_hyprland(source) {
        res.apps.push(a);
    }
    if let Some(a) = scan_kitty(source) {
        res.apps.push(a);
    }
    if let Some(a) = scan_fish(source) {
        res.apps.push(a);
    }
    if let Some(a) = scan_fastfetch(source) {
        res.apps.push(a);
    }
    res.apps.extend(scan_generic(source));
    res
}

pub fn find_config(source: &str, dir: &str, file: &str) -> Option<String> {
    for cand in [
        Path::new(source).join(dir).join(file),
        Path::new(source).join(".config").join(dir).join(file),
        Path::new(source).join(file),
    ] {
        if cand.is_file() {
            return Some(cand.display().to_string());
        }
    }
    None
}

pub fn norm_combo(combo: &str) -> String {
    let mut toks: Vec<String> = combo
        .split('+')
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .map(norm_token)
        .collect();
    toks.sort();
    toks.join("+")
}

fn norm_token(t: &str) -> String {
    match t.to_ascii_uppercase().as_str() {
        "SUPER" | "MOD" | "MAINMOD" | "WIN" | "META" | "LOGO" | "SUPER_L" | "SUPER_R" => {
            "super".into()
        }
        "CTRL" | "CONTROL" | "CONTROL_L" | "CONTROL_R" => "ctrl".into(),
        "ALT" | "MOD1" | "ALT_L" | "ALT_R" => "alt".into(),
        "SHIFT" | "SHIFT_L" | "SHIFT_R" => "shift".into(),
        _ => t.to_ascii_lowercase(),
    }
}

pub fn toren_shipped() -> BTreeMap<String, ShippedInfo> {
    let mut out = BTreeMap::new();
    let Ok(cat) = toren_hubd_wm::load_catalogue() else {
        return out;
    };
    for c in cat {
        let mut action = "exec".to_string();
        if c.kind == toren_hubd_wm::BIND_WM {
            action = "dispatch".into();
            match c.action.as_str() {
                "killactive" => action = "close".into(),
                "fullscreen" | "togglefloating" | "workspace" | "movefocus" | "movewindow" => {
                    action = c.action.clone();
                }
                _ => {}
            }
        }
        for combo in c.expand() {
            let n = norm_combo(&combo);
            if !n.is_empty() {
                out.entry(n).or_insert(ShippedInfo {
                    combo,
                    action: action.clone(),
                    desc: c.label.clone(),
                });
            }
        }
    }
    out
}

pub fn describe_exec(cmd: &str) -> String {
    if let Some(rest) = cmd.strip_prefix("toren-app ") {
        return rest.to_string();
    }
    if cmd == "kitty" {
        return "terminal".into();
    }
    if cmd == "nautilus" {
        return "files".into();
    }
    if cmd == "chromium" {
        return "browser".into();
    }
    if cmd.contains("hyprpicker") {
        return "pick a color".into();
    }
    if cmd.contains("set-volume") && cmd.contains("%+") {
        return "volume up".into();
    }
    if cmd.contains("set-volume") {
        return "volume down".into();
    }
    if cmd.contains("set-mute") {
        return "mute toggle".into();
    }
    if cmd.contains("play-pause") {
        return "play / pause".into();
    }
    if cmd.contains("playerctl next") {
        return "next track".into();
    }
    if cmd.contains("playerctl previous") {
        return "previous track".into();
    }
    cmd.to_string()
}

pub fn capitalize(s: &str) -> String {
    let mut chars = s.chars();
    match chars.next() {
        None => String::new(),
        Some(c) => c.to_uppercase().collect::<String>() + chars.as_str(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop::desktop_store_path;
    use crate::import_apply::{apply_import, conf_content_ok, native_bind_ok};
    use crate::import_parse::parse_hyprland;
    use crate::import_undo::undo_import;
    use crate::testutil::TestEnv;
    use crate::util::{config_home, read_json_map};
    use std::collections::BTreeMap;
    use std::fs;
    use std::path::Path;

    const FX_BINDS: &str = r#"{"categories":[{"id":"w","label":"Windows"},{"id":"a","label":"Apps"}],"binds":[
 {"id":"close","category":"w","label":"Close window","chord":"SUPER + Q","kind":"wm","action":"killactive"},
 {"id":"fullscreen","category":"w","label":"Fullscreen","chord":"SUPER + F","kind":"wm","action":"fullscreen","argument":"0"},
 {"id":"terminal","category":"a","label":"Terminal","chord":"SUPER + Return","kind":"app","action":"toren-app terminal"}]}"#;

    const FX_HYPR: &str = r#"$mainMod = SUPER

# apps
bind = $mainMod, Q, exec, foot           # shadows Toren's close
bind = $mainMod SHIFT, E, exec, thunar   # clean
bind = $mainMod, T, togglefloating       # ingestable dispatcher
bind = $mainMod, G, exec, gimp           # duplicate 1
bind = $mainMod, G, exec, inkscape       # duplicate 2
bind = $mainMod, X, movetoworkspace, 3   # non-ingestable, native
bind = $mainMod, Z, somethingweird       # non-ingestable, rejected by Hyprland

# window rules
windowrule = float, ^(pavucontrol)$
windowrulev2 = opacity 0.9, class:^(Alacritty)$

# raw settings
env = GTK_THEME, Adwaita-dark
exec-once = swww init
monitor = eDP-1, 1920x1080@60, 0x0, 1
general {
    gaps_in = 3
}
"#;

    const FX_KITTY: &str = r#"# kitty
font_family JetBrains Mono
font_size 12
background_opacity 0.9
"#;

    const FX_FISH: &str = r#"# fish
set -gx EDITOR nvim
alias ll 'ls -la'
"#;

    const FX_FASTFETCH: &str = r#"{
  // fastfetch
  "logo": { "source": "arch" },
  "modules": ["title", "os"]
}
"#;

    fn must_write(path: impl AsRef<Path>, content: &str) {
        let path = path.as_ref();
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir).unwrap();
        }
        fs::write(path, content).unwrap();
    }

    fn import_home() -> TestEnv {
        let mut env = TestEnv::new();
        let catalogue = env.root.join("binds.json");
        must_write(&catalogue, FX_BINDS);
        env.set("ASURA_BINDS_JSON", catalogue.to_str().unwrap());
        env.unset("HYPRLAND_INSTANCE_SIGNATURE");
        must_write(
            config_home().join("toren").join("hyprland").join("user.conf"),
            "# user overrides\n",
        );
        must_write(config_home().join("kitty").join("user.conf"), "# kitty user\n");
        env
    }

    fn import_source(env: &TestEnv) -> String {
        let src = env.root.join("dotfiles");
        must_write(src.join("hypr").join("hyprland.conf"), FX_HYPR);
        must_write(src.join("kitty").join("kitty.conf"), FX_KITTY);
        must_write(src.join("fish").join("config.fish"), FX_FISH);
        must_write(src.join("fastfetch").join("config.jsonc"), FX_FASTFETCH);
        src.display().to_string()
    }

    fn find_app<'a>(r: &'a ScanResult, id: &str) -> Option<&'a ScanApp> {
        r.apps.iter().find(|a| a.id == id)
    }

    fn find_conflict<'a>(a: &'a ScanApp, norm: &str) -> Option<&'a ScanConflict> {
        a.conflicts.iter().find(|c| c.norm == norm)
    }

    fn all_apps() -> BTreeMap<String, AppDecision> {
        BTreeMap::from([
            ("hyprland".into(), AppDecision { include: true }),
            ("kitty".into(), AppDecision { include: true }),
            ("fish".into(), AppDecision { include: true }),
            ("fastfetch".into(), AppDecision { include: true }),
        ])
    }

    fn snapshot_tree(root: &Path) -> BTreeMap<String, String> {
        let mut m = BTreeMap::new();
        fn walk(root: &Path, dir: &Path, m: &mut BTreeMap<String, String>) {
            let Ok(entries) = fs::read_dir(dir) else {
                return;
            };
            for e in entries.flatten() {
                let p = e.path();
                if p.is_dir() {
                    walk(root, &p, m);
                    continue;
                }
                if p.to_string_lossy().contains("import-backups") {
                    continue;
                }
                if let Ok(b) = fs::read(&p) {
                    if let Ok(rel) = p.strip_prefix(root) {
                        m.insert(rel.display().to_string(), String::from_utf8_lossy(&b).into_owned());
                    }
                }
            }
        }
        walk(root, root, &mut m);
        m
    }

    fn source_with_hypr(env: &TestEnv, conf: &str) -> String {
        let src = env.root.join("hypr-only");
        must_write(src.join("hypr").join("hyprland.conf"), conf);
        src.display().to_string()
    }

    #[test]
    fn test_scan_result_model() {
        let env = import_home();
        let src = import_source(&env);
        let r = scan_source(&src);
        for id in ["hyprland", "kitty", "fish", "fastfetch"] {
            assert!(find_app(&r, id).is_some(), "app {id} not detected");
        }
        assert_eq!(r.apps.len(), 4, "{:?}", r.apps);
        let h = find_app(&r, "hyprland").unwrap();
        assert_eq!(h.tier, "deep");
        let binds = h.items.iter().filter(|it| it.kind == "bind").count();
        let rules = h.items.iter().filter(|it| it.kind == "windowrule").count();
        assert_eq!((binds, rules), (7, 2));
        assert_eq!(h.conflicts.len(), 2, "{:?}", h.conflicts);

        let shadow = find_conflict(h, "q+super").unwrap();
        assert_eq!(shadow.kind, "shipped");
        assert_eq!(shadow.toren.action, "close");
        assert!(shadow.mine.raw.contains("exec, foot"));
        assert_eq!(shadow.combo, "SUPER + Q");

        let dup = find_conflict(h, "g+super").unwrap();
        assert_eq!(dup.kind, "duplicate");
        assert!(dup.mine.raw.contains("inkscape"));

        let mut saw_raw = false;
        for it in &h.items {
            if it.kind == "bind" && it.raw.contains("movetoworkspace") {
                saw_raw = true;
                assert!(!it.ingestable);
            }
        }
        assert!(saw_raw);

        let k = find_app(&r, "kitty").unwrap();
        assert_eq!(k.tier, "layer");
        assert_eq!(k.items.len(), 3);
        assert_eq!(find_app(&r, "fish").unwrap().tier, "layer");
        assert_eq!(find_app(&r, "fastfetch").unwrap().tier, "layer");
    }

    #[test]
    fn test_scan_idempotent() {
        let env = import_home();
        let src = import_source(&env);
        let a = serde_json::to_vec(&scan_source(&src)).unwrap();
        let b = serde_json::to_vec(&scan_source(&src)).unwrap();
        assert_eq!(a, b);
    }

    #[test]
    fn test_apply_ingests_and_unbinds() {
        let env = import_home();
        let src = import_source(&env);
        let mut conflicts = BTreeMap::new();
        conflicts.insert("q+super".into(), Value::String("mine".into()));
        conflicts.insert("g+super".into(), Value::String("toren".into()));
        let dec = Decisions {
            source: src,
            apps: all_apps(),
            conflicts,
        };
        let res = apply_import(&dec).unwrap();
        assert_eq!(res.binds_ingested, 4);
        assert_eq!(res.rules_ingested, 2);
        assert_eq!(res.unbinds, 1);

        let m = read_json_map(desktop_store_path());
        let d = m.get("desktop").cloned().unwrap_or(Value::Null);
        let s = serde_json::to_string(&d).unwrap();
        for want in [
            r#""keys":"SUPER + Q""#,
            r#""value":"foot""#,
            r#""keys":"SUPER + SHIFT + E""#,
            r#""value":"thunar""#,
            r#""action":"togglefloating""#,
            r#""keys":"SUPER + G""#,
            r#""value":"gimp""#,
            r#""SUPER + Q""#,
            "pavucontrol",
            r#""action":"opacity""#,
        ] {
            assert!(s.contains(want), "store missing {want}:\n{s}");
        }
        assert!(!s.contains("inkscape"));

        let ul = fs::read(toren_hubd_wm::hypr_config_dir().join("user.conf")).unwrap();
        let u = String::from_utf8_lossy(&ul);
        assert!(u.contains(&format!("# >>> toren-import {} >>>", res.ts)));
        assert!(u.contains("# <<< toren-import <<<"));
        for want in [
            "env = GTK_THEME, Adwaita-dark",
            "exec-once = swww init",
            "monitor = eDP-1, 1920x1080@60, 0x0, 1",
            "bind = SUPER, X, movetoworkspace, 3",
            "general:gaps_in = 3",
            "# toren-import (port by hand: somethingweird): bind = $mainMod, Z, somethingweird",
        ] {
            assert!(u.contains(want), "user.conf missing {want}:\n{u}");
        }
        let ov = fs::read_to_string(toren_hubd_wm::user_edits_hypr_dir().join("user.conf")).unwrap();
        assert_eq!(ov, u);
        assert_eq!(res.unresolved.len(), 1);
        assert!(res.unresolved[0].contains("somethingweird"));
        assert!(conf_content_ok(&ul));

        let kitty = fs::read_to_string(config_home().join("kitty").join("user.conf")).unwrap();
        assert!(kitty.contains("font_family JetBrains Mono"));
        assert!(kitty.contains("# >>> toren-import "));
        let _ = env;
    }

    #[test]
    fn test_apply_undo_round_trip() {
        let env = import_home();
        let src = import_source(&env);
        let cfg = config_home();
        let before = snapshot_tree(&cfg);
        let mut conflicts = BTreeMap::new();
        conflicts.insert("q+super".into(), Value::String("mine".into()));
        let dec = Decisions {
            source: src,
            apps: all_apps(),
            conflicts,
        };
        let res = apply_import(&dec).unwrap();
        let after_apply = snapshot_tree(&cfg);
        assert_ne!(before, after_apply);
        let undo = undo_import("").unwrap();
        assert_eq!(undo.ts, res.ts);
        let after = snapshot_tree(&cfg);
        if before != after {
            for (k, v) in &before {
                if after.get(k) != Some(v) {
                    panic!(
                        "file {k:?} not restored:\nbefore={v:?}\nafter={:?}",
                        after.get(k)
                    );
                }
            }
            for k in after.keys() {
                if !before.contains_key(k) {
                    panic!("file {k:?} left behind after undo");
                }
            }
        }
    }

    #[test]
    fn test_norm_combo() {
        let cases = [
            ("SUPER + Q", "q+super"),
            ("Q + SUPER", "q+super"),
            ("SUPER + SHIFT + E", "e+shift+super"),
            ("CTRL + ALT + Del", "alt+ctrl+del"),
        ];
        for (inp, want) in cases {
            assert_eq!(norm_combo(inp), want, "{inp}");
        }
    }

    #[test]
    fn test_apply_default_keeps_toren() {
        let env = import_home();
        let src = import_source(&env);
        let dec = Decisions {
            source: src,
            apps: BTreeMap::from([("hyprland".into(), AppDecision { include: true })]),
            conflicts: BTreeMap::new(),
        };
        let res = apply_import(&dec).unwrap();
        assert_eq!(res.unbinds, 0);
        let d = read_json_map(desktop_store_path())
            .get("desktop")
            .cloned()
            .unwrap_or(Value::Null);
        let blob = serde_json::to_string(&d).unwrap();
        assert!(!blob.contains(r#""value":"foot""#));
        let _ = env;
    }

    #[test]
    fn test_flatten_settings() {
        let (_, hs) = parse_hyprland(
            "general {\n    gaps_in = 6\n    border_size = 3\n}\n\
decoration {\n    col.active_border = rgb(ff0000)\n    blur {\n        enabled = true\n    }\n}\n",
        );
        let joined = hs
            .raws
            .iter()
            .map(|rl| rl.conf.clone())
            .collect::<Vec<_>>()
            .join("\n");
        for want in [
            "general:gaps_in = 6",
            "general:border_size = 3",
            "decoration:col.active_border = rgb(ff0000)",
            "decoration:blur:enabled = true",
        ] {
            assert!(joined.contains(want), "missing {want} in:\n{joined}");
        }
    }

    #[test]
    fn test_native_binds() {
        let (_, hs) = parse_hyprland(
            "$m = SUPER\nbind = $m SHIFT, right, movewindow, r\nbindl = , XF86AudioMute, exec, mute\n",
        );
        assert_eq!(hs.binds.len(), 2);
        assert_eq!(hs.binds[0].native, "bind = SUPER SHIFT, right, movewindow, r");
        assert_eq!(hs.binds[1].native, "bindl = , XF86AudioMute, exec, mute");
        if crate::util::look_path("Hyprland").is_some() {
            assert!(!native_bind_ok("bind = SUPER, Y, somethingweird, 1"));
        }
    }

    #[test]
    fn test_apply_mine_unknown_dispatcher_no_unbind() {
        let env = import_home();
        let src = source_with_hypr(&env, "$mainMod = SUPER\nbind = $mainMod, Q, somethingweird\n");
        let mut conflicts = BTreeMap::new();
        conflicts.insert("q+super".into(), Value::String("mine".into()));
        let dec = Decisions {
            source: src,
            apps: BTreeMap::from([("hyprland".into(), AppDecision { include: true })]),
            conflicts,
        };
        let res = apply_import(&dec).unwrap();
        assert_eq!(res.unbinds, 0);
        assert_eq!(res.unresolved.len(), 1);
        if let Ok(store) = fs::read_to_string(desktop_store_path()) {
            assert!(!store.contains("unbinds"), "{store}");
        }
        let u = fs::read_to_string(toren_hubd_wm::hypr_config_dir().join("user.conf")).unwrap();
        assert!(u.contains("port by hand: somethingweird"), "{u}");
    }
}
