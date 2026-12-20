use crate::error::{err, Result};
use crate::util::{print_json, run_cmd, state_home};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;
use std::process::Command;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct NamedLook {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub wallpaper: String,
    #[serde(default, rename = "wallpaperPath", skip_serializing_if = "String::is_empty")]
    pub wallpaper_path: String,
    #[serde(default)]
    pub mode: String,
    #[serde(default)]
    pub scheme: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub accent: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub yours: bool,
}

pub fn run_look(args: &[String]) -> Result<()> {
    if args.is_empty() || args[0] == "list" {
        return list_looks();
    }
    match args[0].as_str() {
        "set" => {
            if args.len() < 2 {
                return Err(err("look set needs <name>"));
            }
            set_look(&args[1])
        }
        "remove" => {
            if args.len() < 2 {
                return Err(err("look remove needs <name>"));
            }
            remove_look(&args[1])
        }
        "mode" => {
            if args.len() < 2 {
                return get_mode();
            }
            set_mode(&args[1])
        }
        "wallpapers" => list_wallpapers(),
        other => Err(err(format!("unknown look subcommand {other:?}"))),
    }
}

fn user_looks_dir() -> PathBuf {
    crate::util::config_home().join("toren").join("themes")
}

pub fn list_looks() -> Result<()> {
    let home = std::env::var("HOME").unwrap_or_default();
    let mut candidates = vec![
        PathBuf::from("/usr/share/toren/shell-desktop/toren/themes.json"),
        PathBuf::from(&home).join("code/toren/Toren-Linux/shell-desktop/toren/themes.json"),
    ];
    if let Ok(p) = std::env::var("ASURA_THEMES_JSON") {
        if !p.is_empty() {
            candidates = vec![PathBuf::from(p)];
        }
    }
    let mut cat_path = None;
    for c in candidates {
        if c.exists() {
            cat_path = Some(c);
            break;
        }
    }
    let mut looks: Vec<NamedLook> = Vec::new();
    let mut index = std::collections::HashMap::new();
    if let Some(cat) = cat_path {
        if let Ok(b) = fs::read(&cat) {
            #[derive(Deserialize)]
            struct Doc {
                #[serde(default)]
                themes: Vec<NamedLook>,
            }
            if let Ok(doc) = serde_json::from_slice::<Doc>(&b) {
                for mut l in doc.themes {
                    if !l.wallpaper.is_empty() {
                        l.wallpaper_path =
                            format!("/usr/share/toren/backgrounds/{}", l.wallpaper);
                    }
                    index.insert(l.name.clone(), looks.len());
                    looks.push(l);
                }
            }
        }
    }
    let mut matches: Vec<PathBuf> = Vec::new();
    if let Ok(entries) = fs::read_dir(user_looks_dir()) {
        for e in entries.flatten() {
            let p = e.path().join("theme.json");
            if p.is_file() {
                matches.push(p);
            }
        }
    }
    matches.sort();
    for p in matches {
        let Ok(b) = fs::read(&p) else { continue };
        let Ok(mut l) = serde_json::from_slice::<NamedLook>(&b) else {
            continue;
        };
        let dir = p.parent().unwrap_or(p.as_path());
        if l.name.is_empty() {
            l.name = dir.file_name().unwrap_or_default().to_string_lossy().into_owned();
        }
        if l.title.is_empty() {
            l.title = l.name.clone();
        }
        l.yours = true;
        if !l.wallpaper.is_empty() {
            l.wallpaper_path = dir.join(&l.wallpaper).to_string_lossy().into_owned();
        }
        if let Some(&pos) = index.get(&l.name) {
            looks[pos] = l;
        } else {
            index.insert(l.name.clone(), looks.len());
            looks.push(l);
        }
    }
    print_json(&serde_json::json!({
        "looks": looks,
        "current": current_theme_name(),
        "mode": current_mode(),
    }))
}

pub fn current_theme_name() -> String {
    let state_file = state_home().join("toren").join("theme");
    fs::read_to_string(state_file)
        .map(|s| s.trim().to_string())
        .unwrap_or_else(|_| "default".into())
}

pub fn current_mode() -> String {
    let state_file = state_home().join("toren").join("theme-mode");
    fs::read_to_string(state_file)
        .map(|s| s.trim().to_string())
        .unwrap_or_else(|_| "dark".into())
}

fn set_look(name: &str) -> Result<()> {
    let out = Command::new("toren")
        .args(["theme", "set", name])
        .output()
        .map_err(|e| err(format!("toren theme set {name} failed: {e}")))?;
    if !out.status.success() {
        return Err(err(format!(
            "toren theme set {name} failed: {}: {}",
            out.status,
            String::from_utf8_lossy(&out.stdout).trim().to_string()
                + String::from_utf8_lossy(&out.stderr).trim()
        )));
    }
    print_json(&serde_json::json!({"status": "applied", "theme": name}))
}

fn remove_look(name: &str) -> Result<()> {
    let out = Command::new("toren")
        .args(["theme", "remove", name])
        .output()
        .map_err(|e| err(format!("toren theme remove {name} failed: {e}")))?;
    if !out.status.success() {
        return Err(err(format!(
            "toren theme remove {name} failed: {}: {}",
            out.status,
            String::from_utf8_lossy(&out.stdout).trim().to_string()
                + String::from_utf8_lossy(&out.stderr).trim()
        )));
    }
    print_json(&serde_json::json!({"status": "removed", "theme": name}))
}

fn get_mode() -> Result<()> {
    print_json(&serde_json::json!({"mode": current_mode()}))
}

pub fn set_mode(mode: &str) -> Result<()> {
    let mode = mode.trim().to_ascii_lowercase();
    if mode != "dark" && mode != "light" {
        return Err(err("mode must be 'dark' or 'light'"));
    }
    let home = std::env::var("HOME").unwrap_or_default();
    let state_dir = PathBuf::from(home).join(".local/state/toren");
    let _ = fs::create_dir_all(&state_dir);
    fs::write(state_dir.join("theme-mode"), format!("{mode}\n"))?;
    print_json(&serde_json::json!({"status": "applied", "mode": mode}))
}

fn list_wallpapers() -> Result<()> {
    let mut walls = Vec::new();
    let home = std::env::var("HOME").unwrap_or_default();
    let search = [
        PathBuf::from("/usr/share/toren/backgrounds"),
        PathBuf::from(home).join("Pictures/Wallpapers"),
    ];
    for dir in search {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for e in entries.flatten() {
            if e.path().is_dir() {
                continue;
            }
            let ext = e
                .path()
                .extension()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            if matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "webp") {
                walls.push(dir.join(e.file_name()).to_string_lossy().into_owned());
            }
        }
    }
    print_json(&walls)
}

#[allow(dead_code)]
fn _run_cmd() {
    let _ = run_cmd("true", &[]);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{capture_stdout, TestEnv};
    use std::fs;

    #[test]
    fn test_look_mode() {
        let mut env = TestEnv::new();
        let state = env.root.join(".local").join("state");
        fs::create_dir_all(&state).unwrap();
        env.set("XDG_STATE_HOME", state.to_str().unwrap());
        let missing_themes = env.root.join("missing-themes.json");
        env.set("ASURA_THEMES_JSON", missing_themes.to_str().unwrap());
        assert_eq!(current_mode(), "dark");
        set_mode("light").unwrap();
        assert_eq!(current_mode(), "light");
        assert!(set_mode("neon").is_err());

        let look_dir = env.config.join("toren").join("themes").join("custom-look");
        fs::create_dir_all(&look_dir).unwrap();
        fs::write(
            look_dir.join("theme.json"),
            r#"{"name":"custom-look","title":"Custom Look","wallpaper":"pic.png","mode":"dark","scheme":"scheme-tonal-spot"}"#,
        )
        .unwrap();
        let out = capture_stdout(|| {
            list_looks().unwrap();
        });
        let parsed: serde_json::Value = serde_json::from_str(out.trim()).unwrap();
        let looks = parsed["looks"].as_array().unwrap();
        let found = looks.iter().any(|l| {
            l["name"] == "custom-look"
                && l["yours"] == true
                && l["wallpaperPath"] == look_dir.join("pic.png").to_string_lossy().as_ref()
        });
        assert!(found, "expected user look, got {looks:?}");
    }
}
