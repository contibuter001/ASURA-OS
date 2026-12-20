use crate::error::{err, Result};
use crate::util::{atomic_write, config_home};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Config {
    #[serde(default)]
    pub ui: UIConfig,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct UIConfig {
    #[serde(default)]
    pub section: String,
    #[serde(default = "default_update_interval")]
    pub update_interval: String,
    #[serde(default)]
    pub advanced: String,
}

fn default_update_interval() -> String {
    "daily".into()
}

impl Default for UIConfig {
    fn default() -> Self {
        Self {
            section: String::new(),
            update_interval: "daily".into(),
            advanced: String::new(),
        }
    }
}

impl Default for Config {
    fn default() -> Self {
        default_config()
    }
}

pub fn default_config() -> Config {
    Config {
        ui: UIConfig {
            section: String::new(),
            update_interval: "daily".into(),
            advanced: String::new(),
        },
    }
}

pub fn config_path() -> PathBuf {
    config_home().join("toren").join("hub.toml")
}

pub fn normalize_section(section: &str) -> String {
    match section {
        "bar" | "frame" | "bar-studio" | "desktop" | "widgets" | "launcher" | "profile"
        | "recording" => "desktop-shell".into(),
        "toren" => "lockscreen".into(),
        other => other.to_string(),
    }
}

pub fn load_config() -> Config {
    let mut c = default_config();
    if let Ok(b) = fs::read(config_path()) {
        match toml::from_str::<Config>(&String::from_utf8_lossy(&b)) {
            Ok(parsed) => c = parsed,
            Err(_) => c = default_config(),
        }
    }
    if c.ui.update_interval.is_empty() {
        c.ui.update_interval = "daily".into();
    }
    let normalized = normalize_section(&c.ui.section);
    if c.ui.section != normalized {
        c.ui.section = normalized;
        let _ = save_config(&c);
    }
    c
}

pub fn save_config(c: &Config) -> Result<()> {
    let body = toml::to_string(c).map_err(|e| err(e.to_string()))?;
    atomic_write(config_path(), body.as_bytes(), 0o644)
}

pub fn config_get(key: &str) -> (String, bool) {
    let c = load_config();
    match key {
        "section" => (c.ui.section, true),
        "update_interval" => (c.ui.update_interval, true),
        "advanced" => (c.ui.advanced, true),
        _ => (String::new(), false),
    }
}

pub fn config_set(key: &str, value: &str) -> Result<()> {
    let mut c = load_config();
    match key {
        "section" => c.ui.section = normalize_section(value),
        "update_interval" => c.ui.update_interval = value.to_string(),
        "advanced" => c.ui.advanced = value.to_string(),
        _ => return Err(err(format!("unknown config key: {key}"))),
    }
    save_config(&c)
}

pub fn run_config(args: &[String]) -> Result<()> {
    if args.is_empty() {
        return Err(err("config needs get|set"));
    }
    match args[0].as_str() {
        "get" => {
            if args.len() < 2 {
                return Err(err("config get needs a key"));
            }
            let (v, ok) = config_get(&args[1]);
            if !ok {
                return Err(err(format!("unknown config key: {}", args[1])));
            }
            crate::util::write_stdout(format!("{v}\n").as_bytes());
            Ok(())
        }
        "set" => {
            if args.len() < 3 {
                return Err(err("config set needs a key and value"));
            }
            config_set(&args[1], &args[2])
        }
        _ => Err(err("config needs get|set")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::TestEnv;

    #[test]
    fn test_config_round_trip() {
        let env = TestEnv::new();
        if load_config().ui.section != "" {
            panic!("default section = {:?}, want empty", load_config().ui.section);
        }
        config_set("section", "appearance").unwrap();
        let (v, ok) = config_get("section");
        assert!(ok);
        assert_eq!(v, "appearance");
        let b = fs::read(env.config.join("toren").join("hub.toml")).unwrap();
        let s = String::from_utf8_lossy(&b);
        assert!(
            s.contains("section = \"appearance\""),
            "toml missing section line:\n{s}"
        );
    }

    #[test]
    fn test_update_interval() {
        let _env = TestEnv::new();
        assert_eq!(load_config().ui.update_interval, "daily");
        config_set("update_interval", "off").unwrap();
        let (v, ok) = config_get("update_interval");
        assert!(ok);
        assert_eq!(v, "off");
    }

    #[test]
    fn test_advanced() {
        let _env = TestEnv::new();
        let (v, ok) = config_get("advanced");
        assert!(ok);
        assert_eq!(v, "");
        config_set("advanced", "1").unwrap();
        let (v, ok) = config_get("advanced");
        assert!(ok);
        assert_eq!(v, "1");
    }

    #[test]
    fn test_config_unknown_key() {
        let _env = TestEnv::new();
        assert!(config_set("nope", "x").is_err());
        assert!(!config_get("nope").1);
    }

    #[test]
    fn test_removed_sections_migrate() {
        for legacy in ["bar", "frame", "bar-studio", "profile"] {
            let env = TestEnv::new();
            let path = env.config.join("toren").join("hub.toml");
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, format!("[ui]\nsection = \"{legacy}\"\n")).unwrap();
            assert_eq!(load_config().ui.section, "desktop-shell");
            let bytes = fs::read(&path).unwrap();
            let s = String::from_utf8_lossy(&bytes);
            assert!(
                s.contains("section = \"desktop-shell\""),
                "legacy section was not persisted as desktop-shell:\n{s}"
            );
        }
    }
}
