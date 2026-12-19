//! Apply a config import: backup, ingest binds/rules, and layer user-includes.

use crate::desktop::{apply_desktop, desktop_store_path, generated_config_writes};
use crate::error::{err, Result};
use crate::import::{
    find_config, toren_shipped, ApplyResult, Decisions, ImportManifest, ManifestFile, ShippedInfo,
};
use crate::import_parse::{parse_hyprland, scan_generic, ImportBind};
use crate::import_types::{Keybind, WindowRule};
use crate::util::{atomic_write, child_map, config_home, look_path, must_json, read_json_map};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

struct PendingWrite {
    path: PathBuf,
    content: Vec<u8>,
    conf_check: bool,
}

#[derive(Clone, Debug, Default)]
struct ConflictChoice {
    mode: String,
    remap: String,
}

struct BindPlan {
    keep: Vec<ImportBind>,
    unbinds: Vec<String>,
}

fn backups_dir() -> PathBuf {
    config_home().join("toren").join("import-backups")
}

pub fn apply_import(dec: &Decisions) -> Result<ApplyResult> {
    if dec.source.trim().is_empty() {
        return Err(err("decisions.source is empty"));
    }
    let ts = local_stamp();
    let mut res = ApplyResult {
        ts: ts.clone(),
        backup_dir: backups_dir().join(&ts).display().to_string(),
        ..ApplyResult::default()
    };

    let mut resolve = HashMap::new();
    for (norm, raw) in &dec.conflicts {
        resolve.insert(norm.clone(), parse_choice(raw));
    }

    let mut writes: Vec<PendingWrite> = Vec::new();
    let mut ing_binds: Vec<Keybind> = Vec::new();
    let mut ing_rules: Vec<WindowRule> = Vec::new();
    let mut ing_unbinds: Vec<String> = Vec::new();
    let mut binds = 0;
    let mut rules = 0;
    let mut unbinds = 0;
    let mut unresolved = Vec::new();

    if included(dec, "hyprland") {
        if let Some(hpath) = find_config(&dec.source, "hypr", "hyprland.conf") {
            let b = fs::read_to_string(&hpath).unwrap_or_default();
            let (_, hs) = parse_hyprland(&b);
            let plan = plan_binds(&hs.binds, &toren_shipped(), &resolve);

            let mut user_conf = Vec::new();
            for kb in &plan.keep {
                if kb.ingestable {
                    ing_binds.push(Keybind {
                        keys: kb.combo.clone(),
                        action: kb.action.clone(),
                        value: kb.value.clone(),
                        release: false,
                    });
                    binds += 1;
                    continue;
                }
                if native_bind_ok(&kb.native) {
                    user_conf.push(kb.native.clone());
                } else {
                    user_conf.push(port_by_hand(kb));
                    unresolved.push(kb.raw.clone());
                }
            }
            ing_unbinds.extend(plan.unbinds.iter().cloned());
            unbinds += plan.unbinds.len() as i32;

            for r in &hs.rules {
                ing_rules.push(r.rule.clone());
                rules += 1;
            }
            for rl in &hs.raws {
                if !rl.conf.is_empty() {
                    user_conf.push(rl.conf.clone());
                } else {
                    user_conf.push(comment_preserve(&rl.raw));
                }
            }
            if !user_conf.is_empty() {
                let target = toren_hubd_wm::hypr_config_dir().join("user.conf");
                let body = format!(
                    "{}{}\n",
                    header_comment("#", &ts, &dec.source),
                    user_conf.join("\n")
                );
                let content = upsert_block(&read_file_or(&target), &ts, &body, "#");
                writes.push(PendingWrite {
                    path: target,
                    content: content.as_bytes().to_vec(),
                    conf_check: true,
                });
                writes.push(PendingWrite {
                    path: toren_hubd_wm::user_edits_hypr_dir().join("user.conf"),
                    content: content.into_bytes(),
                    conf_check: false,
                });
            }
        }
    }

    if included(dec, "kitty") {
        if let Some(p) = find_config(&dec.source, "kitty", "kitty.conf") {
            let body = format!(
                "{}{}",
                header_comment("#", &ts, &dec.source),
                ensure_trailing_nl(&read_file_or(&p))
            );
            writes.push(layer_write("kitty", "user.conf", "#", &ts, &body));
        }
    }
    if included(dec, "fish") {
        if let Some(p) = find_config(&dec.source, "fish", "config.fish") {
            let dir = Path::new(&p)
                .parent()
                .map(|d| d.display().to_string())
                .unwrap_or_default();
            let body = format!(
                "{}{}",
                header_comment("#", &ts, &dec.source),
                fish_body(&dir, &p)
            );
            writes.push(layer_write("fish", "user.fish", "#", &ts, &body));
        }
    }
    if included(dec, "fastfetch") {
        if let Some(p) = find_config(&dec.source, "fastfetch", "config.jsonc") {
            let body = format!(
                "{}{}",
                header_comment("//", &ts, &dec.source),
                ensure_trailing_nl(&read_file_or(&p))
            );
            writes.push(layer_write("fastfetch", "user.jsonc", "//", &ts, &body));
        }
    }
    for ga in scan_generic(&dec.source) {
        if !included(dec, &ga.id) {
            continue;
        }
        let mut parts = Vec::new();
        for it in &ga.items {
            parts.push(format!(
                "# --- {} ---\n{}",
                it.raw,
                ensure_trailing_nl(&read_file_or(Path::new(&ga.path).join(&it.raw)))
            ));
        }
        let body = format!(
            "{}{}",
            header_comment("#", &ts, &dec.source),
            parts.join("")
        );
        writes.push(layer_write(&ga.id, "user.conf", "#", &ts, &body));
    }

    let ingested = binds > 0 || rules > 0 || unbinds > 0;
    if ingested {
        let mut ns = read_json_map(desktop_store_path());
        append_desktop_section(&mut ns, "keybinds", &ing_binds);
        append_desktop_section(&mut ns, "windowRules", &ing_rules);
        append_desktop_section(&mut ns, "unbinds", &ing_unbinds);
        writes.push(PendingWrite {
            path: desktop_store_path(),
            content: must_json(&Value::Object(ns)),
            conf_check: false,
        });
        for w in generated_config_writes() {
            writes.push(PendingWrite {
                path: w.path,
                content: w.content,
                conf_check: false,
            });
        }
    }

    let man = backup(Path::new(&res.backup_dir), &ts, &writes)?;
    for w in &writes {
        if w.conf_check && !conf_content_ok(&w.content) {
            return Err(err(format!(
                "generated config for {} failed validation",
                w.path.display()
            )));
        }
    }
    for w in &writes {
        if let Err(e) = atomic_write(&w.path, &w.content, 0o644) {
            rollback(&man);
            return Err(err(format!(
                "write {}: {e} (rolled back)",
                w.path.display()
            )));
        }
    }
    if ingested {
        let _ = apply_desktop();
    }

    res.files_written = rel_paths(&write_paths(&writes));
    res.binds_ingested = binds;
    res.rules_ingested = rules;
    res.unbinds = unbinds;
    res.unresolved = unresolved;
    Ok(res)
}

fn append_desktop_section<T: serde::Serialize>(
    ns: &mut serde_json::Map<String, Value>,
    key: &str,
    items: &[T],
) {
    let add: Vec<Value> = match serde_json::to_value(items) {
        Ok(Value::Array(a)) => a,
        _ => return,
    };
    if add.is_empty() {
        return;
    }
    let d = child_map(ns, "desktop");
    let mut cur = match d.get(key) {
        Some(Value::Array(a)) => a.clone(),
        _ => Vec::new(),
    };
    cur.extend(add);
    d.insert(key.to_string(), Value::Array(cur));
}

fn plan_binds(
    binds: &[ImportBind],
    shipped: &BTreeMap<String, ShippedInfo>,
    resolve: &HashMap<String, ConflictChoice>,
) -> BindPlan {
    let mut kind: HashMap<String, String> = HashMap::new();
    let mut first_of: HashMap<String, usize> = HashMap::new();
    let mut shipped_winner: HashMap<String, usize> = HashMap::new();
    let mut dup_first: HashMap<String, usize> = HashMap::new();
    let mut dup_second: HashMap<String, usize> = HashMap::new();
    for (i, b) in binds.iter().enumerate() {
        let n = &b.norm;
        if n.is_empty() || kind.get(n).map(|s| !s.is_empty()).unwrap_or(false) {
            continue;
        }
        if shipped.contains_key(n) {
            kind.insert(n.clone(), "shipped".into());
            shipped_winner.insert(n.clone(), i);
            continue;
        }
        if let Some(fi) = first_of.get(n).copied() {
            kind.insert(n.clone(), "duplicate".into());
            dup_first.insert(n.clone(), fi);
            dup_second.insert(n.clone(), i);
            continue;
        }
        first_of.insert(n.clone(), i);
    }

    let mut plan = BindPlan {
        keep: Vec::new(),
        unbinds: Vec::new(),
    };
    let mut unbound = HashSet::new();
    for (i, b) in binds.iter().enumerate() {
        let n = &b.norm;
        let ch = resolve.get(n).cloned().unwrap_or_default();
        match kind.get(n).map(|s| s.as_str()).unwrap_or("") {
            "shipped" => {
                if shipped_winner.get(n).copied() != Some(i) {
                    continue;
                }
                match ch.mode.as_str() {
                    "mine" => {
                        plan.keep.push(b.clone());
                        if bind_applies(b) {
                            if let Some(si) = shipped.get(n) {
                                if unbound.insert(n.clone()) {
                                    plan.unbinds.push(si.combo.clone());
                                }
                            }
                        }
                    }
                    "remap" => plan.keep.push(remap_bind(b, &ch.remap)),
                    _ => {}
                }
            }
            "duplicate" => match ch.mode.as_str() {
                "mine" => {
                    if dup_second.get(n).copied() == Some(i) {
                        plan.keep.push(b.clone());
                    }
                }
                "remap" => {
                    if dup_first.get(n).copied() == Some(i) {
                        plan.keep.push(b.clone());
                    } else if dup_second.get(n).copied() == Some(i) {
                        plan.keep.push(remap_bind(b, &ch.remap));
                    }
                }
                _ => {
                    if dup_first.get(n).copied() == Some(i) {
                        plan.keep.push(b.clone());
                    }
                }
            },
            _ => plan.keep.push(b.clone()),
        }
    }
    plan
}

fn remap_bind(b: &ImportBind, combo: &str) -> ImportBind {
    let mut b = b.clone();
    b.combo = combo.to_string();
    b.norm = crate::import::norm_combo(combo);
    b
}

fn parse_choice(raw: &Value) -> ConflictChoice {
    if let Some(s) = raw.as_str() {
        return ConflictChoice {
            mode: s.to_string(),
            remap: String::new(),
        };
    }
    if let Some(remap) = raw.get("remap").and_then(|v| v.as_str()) {
        if !remap.is_empty() {
            return ConflictChoice {
                mode: "remap".into(),
                remap: remap.to_string(),
            };
        }
    }
    ConflictChoice::default()
}

fn backup(dir: &Path, ts: &str, writes: &[PendingWrite]) -> Result<ImportManifest> {
    fs::create_dir_all(dir)?;
    snapshot_best_effort(ts);
    let mut man = ImportManifest {
        ts: ts.to_string(),
        ..ImportManifest::default()
    };
    for (i, w) in writes.iter().enumerate() {
        let mut mf = ManifestFile {
            path: w.path.display().to_string(),
            backup: String::new(),
        };
        if let Ok(data) = fs::read(&w.path) {
            let bp = dir.join(format!(
                "{:03}-{}",
                i,
                w.path
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("file")
            ));
            fs::write(&bp, data)?;
            mf.backup = bp.display().to_string();
        }
        man.files.push(mf);
    }
    let mb = serde_json::to_vec_pretty(&man)?;
    fs::write(dir.join("manifest.json"), mb)?;
    Ok(man)
}

fn rollback(man: &ImportManifest) {
    for f in &man.files {
        if !f.backup.is_empty() {
            if let Ok(data) = fs::read(&f.backup) {
                let _ = atomic_write(&f.path, &data, 0o644);
            }
            continue;
        }
        let _ = fs::remove_file(&f.path);
    }
}

fn snapshot_best_effort(ts: &str) {
    if look_path("snapper").is_none() {
        return;
    }
    let _ = Command::new("snapper")
        .args([
            "-c",
            "root",
            "create",
            "-c",
            "number",
            "-d",
            &format!("toren config import {ts}"),
        ])
        .status();
    let _ = Command::new("snapper")
        .args(["-c", "root", "cleanup", "number"])
        .status();
}

fn layer_write(app: &str, name: &str, prefix: &str, ts: &str, body: &str) -> PendingWrite {
    let target = config_home().join(app).join(name);
    PendingWrite {
        path: target.clone(),
        content: upsert_block(&read_file_or(&target), ts, body, prefix).into_bytes(),
        conf_check: false,
    }
}

fn upsert_block(existing: &str, ts: &str, body: &str, prefix: &str) -> String {
    let cleaned = remove_import_block(existing, prefix);
    let block = format!("{prefix} >>> toren-import {ts} >>>\n{body}{prefix} <<< toren-import <<<\n");
    if cleaned.trim().is_empty() {
        return block;
    }
    let mut cleaned = cleaned;
    if !cleaned.ends_with('\n') {
        cleaned.push('\n');
    }
    cleaned + &block
}

fn remove_import_block(s: &str, prefix: &str) -> String {
    let mut out = Vec::new();
    let mut in_block = false;
    for l in s.split('\n') {
        let t = l.trim();
        if t.starts_with(&format!("{prefix} >>> toren-import ")) {
            in_block = true;
            continue;
        }
        if in_block && t.starts_with(&format!("{prefix} <<< toren-import")) {
            in_block = false;
            continue;
        }
        if !in_block {
            out.push(l);
        }
    }
    out.join("\n")
}

fn header_comment(prefix: &str, ts: &str, source: &str) -> String {
    format!("{prefix} imported {ts} from {source}\n")
}

fn comment_preserve(raw: &str) -> String {
    format!("# toren-import: {raw}")
}

fn known_hyprland_dispatchers() -> HashSet<&'static str> {
    [
        "exec",
        "execr",
        "pass",
        "killactive",
        "closewindow",
        "workspace",
        "movetoworkspace",
        "movetoworkspacesilent",
        "togglefloating",
        "fullscreen",
        "fullscreenstate",
        "fakefullscreen",
        "dpms",
        "pin",
        "movefocus",
        "movewindow",
        "swapwindow",
        "centerwindow",
        "resizeactive",
        "moveactive",
        "resizewindowpixel",
        "movewindowpixel",
        "cyclenext",
        "swapnext",
        "tagwindow",
        "focuswindow",
        "focusmonitor",
        "movecursortocorner",
        "movecursor",
        "splitratio",
        "toggleopaque",
        "movecurrentworkspacetomonitor",
        "focusworkspaceoncurrentmonitor",
        "swapactiveworkspaces",
        "bringactivetotop",
        "alterzorder",
        "togglegroup",
        "changegroupactive",
        "moveintogroup",
        "moveoutofgroup",
        "lockgroups",
        "lockactivegroup",
        "movewindoworgroup",
        "setignoregrouplock",
        "global",
        "submap",
        "sendshortcut",
        "event",
        "togglespecialworkspace",
        "renameworkspace",
        "exit",
        "forcerendererreload",
    ]
    .into_iter()
    .collect()
}

fn parse_dispatcher_from_line(line: &str) -> String {
    let parts: Vec<&str> = line.split(',').collect();
    if parts.len() >= 3 {
        parts[2].trim().to_string()
    } else {
        String::new()
    }
}

fn bind_applies(b: &ImportBind) -> bool {
    b.ingestable || native_bind_ok(&b.native)
}

pub fn native_bind_ok(line: &str) -> bool {
    if line.trim().is_empty() {
        return false;
    }
    if look_path("Hyprland").is_some() {
        return conf_content_ok(format!("{line}\n").as_bytes());
    }
    let disp = parse_dispatcher_from_line(line).to_ascii_lowercase();
    known_hyprland_dispatchers().contains(disp.as_str())
}

fn port_by_hand(b: &ImportBind) -> String {
    format!(
        "# toren-import (port by hand: {}): {}",
        b.dispatcher, b.raw
    )
}

fn fish_body(dir: &str, config_path: &str) -> String {
    let mut parts = vec![format!(
        "# --- config.fish ---\n{}",
        ensure_trailing_nl(&read_file_or(config_path))
    )];
    for sub in ["functions", "conf.d"] {
        let mut names = Vec::new();
        if let Ok(entries) = fs::read_dir(Path::new(dir).join(sub)) {
            for e in entries.flatten() {
                if !e.path().is_dir() {
                    names.push(e.file_name().to_string_lossy().into_owned());
                }
            }
        }
        names.sort();
        for name in names {
            parts.push(format!(
                "# --- {sub}/{name} ---\n{}",
                ensure_trailing_nl(&read_file_or(Path::new(dir).join(sub).join(&name)))
            ));
        }
    }
    parts.join("")
}

fn included(dec: &Decisions, id: &str) -> bool {
    dec.apps.get(id).map(|a| a.include).unwrap_or(false)
}

fn read_file_or(path: impl AsRef<Path>) -> String {
    fs::read_to_string(path).unwrap_or_default()
}

fn ensure_trailing_nl(s: &str) -> String {
    if s.is_empty() || s.ends_with('\n') {
        s.to_string()
    } else {
        format!("{s}\n")
    }
}

fn write_paths(writes: &[PendingWrite]) -> Vec<String> {
    writes.iter().map(|w| w.path.display().to_string()).collect()
}

pub fn rel_paths(paths: &[String]) -> Vec<String> {
    let base = config_home();
    let mut set = HashSet::new();
    for p in paths {
        let r = Path::new(p)
            .strip_prefix(&base)
            .map(|r| r.display().to_string())
            .unwrap_or_else(|_| p.clone());
        set.insert(r);
    }
    let mut out: Vec<String> = set.into_iter().collect();
    out.sort();
    out
}

pub fn conf_content_ok(b: &[u8]) -> bool {
    if String::from_utf8_lossy(b).trim().is_empty() {
        return false;
    }
    let Some(bin) = look_path("Hyprland") else {
        return true;
    };
    let tmp = std::env::temp_dir().join(format!(
        "toren-import-{}-{}.conf",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    if fs::write(&tmp, b).is_err() {
        return true;
    }
    let out = Command::new(&bin)
        .args(["--verify-config", "-c"])
        .arg(&tmp)
        .output();
    let _ = fs::remove_file(&tmp);
    match out {
        Ok(o) => String::from_utf8_lossy(&o.stdout).contains("config ok")
            || String::from_utf8_lossy(&o.stderr).contains("config ok"),
        Err(_) => false,
    }
}

fn local_stamp() -> String {
    unsafe {
        let t = libc::time(std::ptr::null_mut());
        let mut tm: libc::tm = std::mem::zeroed();
        libc::localtime_r(&t, &mut tm);
        format!(
            "{:04}{:02}{:02}-{:02}{:02}{:02}",
            tm.tm_year + 1900,
            tm.tm_mon + 1,
            tm.tm_mday,
            tm.tm_hour,
            tm.tm_min,
            tm.tm_sec
        )
    }
}
