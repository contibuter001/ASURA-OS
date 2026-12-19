use std::fs;
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard};

static TEST_LOCK: Mutex<()> = Mutex::new(());
static STDOUT_BUF: Mutex<Vec<u8>> = Mutex::new(Vec::new());

fn capture_hook(bytes: &[u8]) {
    STDOUT_BUF
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .extend_from_slice(bytes);
}

pub struct TestEnv {
    _guard: MutexGuard<'static, ()>,
    pub root: PathBuf,
    pub config: PathBuf,
    pub data: PathBuf,
    pub state: PathBuf,
    pub cache: PathBuf,
    saved: Vec<(String, Option<String>)>,
}

impl TestEnv {
    pub fn new() -> Self {
        let guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let n = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "toren-hubd-test-{}-{}",
            std::process::id(),
            n
        ));
        let config = root.join("config");
        let data = root.join("data");
        let state = root.join("state");
        let cache = root.join("cache");
        fs::create_dir_all(&config).unwrap();
        fs::create_dir_all(&data).unwrap();
        fs::create_dir_all(&state).unwrap();
        fs::create_dir_all(&cache).unwrap();
        fs::create_dir_all(root.join("runtime")).unwrap();

        let mut env = Self {
            _guard: guard,
            root: root.clone(),
            config: config.clone(),
            data: data.clone(),
            state: state.clone(),
            cache: cache.clone(),
            saved: Vec::new(),
        };
        env.set("HOME", root.to_str().unwrap());
        env.set("XDG_CONFIG_HOME", config.to_str().unwrap());
        env.set("XDG_DATA_HOME", data.to_str().unwrap());
        env.set("XDG_STATE_HOME", state.to_str().unwrap());
        env.set("XDG_CACHE_HOME", cache.to_str().unwrap());
        env.set("XDG_RUNTIME_DIR", root.join("runtime").to_str().unwrap());
        env.unset("HYPRLAND_INSTANCE_SIGNATURE");
        env.unset("WAYLAND_DISPLAY");
        env
    }

    pub fn set(&mut self, key: &str, value: &str) {
        if !self.saved.iter().any(|(k, _)| k == key) {
            self.saved.push((key.to_string(), std::env::var(key).ok()));
        }
        unsafe { std::env::set_var(key, value) };
    }

    pub fn unset(&mut self, key: &str) {
        if !self.saved.iter().any(|(k, _)| k == key) {
            self.saved.push((key.to_string(), std::env::var(key).ok()));
        }
        unsafe { std::env::remove_var(key) };
    }
}

impl Drop for TestEnv {
    fn drop(&mut self) {
        for (k, v) in self.saved.drain(..).rev() {
            match v {
                Some(val) => unsafe { std::env::set_var(&k, val) },
                None => unsafe { std::env::remove_var(&k) },
            }
        }
        let _ = fs::remove_dir_all(&self.root);
    }
}

pub fn capture_stdout<F: FnOnce()>(f: F) -> String {
    STDOUT_BUF.lock().unwrap_or_else(|e| e.into_inner()).clear();
    crate::util::set_stdout_hook(Some(capture_hook));
    f();
    crate::util::set_stdout_hook(None);
    let buf = STDOUT_BUF.lock().unwrap_or_else(|e| e.into_inner()).clone();
    String::from_utf8_lossy(&buf).into_owned()
}
