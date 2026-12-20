use crate::paths::toren_config_dir;
use std::fs;
use std::path::PathBuf;

pub fn perf_path() -> PathBuf {
    let dir = toren_config_dir();
    if dir.as_os_str().is_empty() {
        return PathBuf::new();
    }
    dir.join("performance.json")
}

pub fn perf_flag_default(key: &str, def: bool) -> bool {
    let path = perf_path();
    if path.as_os_str().is_empty() {
        return def;
    }
    let Ok(b) = fs::read(&path) else {
        return def;
    };
    let Ok(v) = serde_json::from_slice::<serde_json::Value>(&b) else {
        return def;
    };
    v.get(key).and_then(|x| x.as_bool()).unwrap_or(def)
}
