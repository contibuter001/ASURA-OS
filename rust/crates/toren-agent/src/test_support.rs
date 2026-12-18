use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

pub struct TempDir { path: PathBuf }

impl TempDir {
    pub fn new() -> Self {
        static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        for _ in 0..100 {
            let id = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!("toren-agent-test-{}-{id}", std::process::id()));
            match fs::create_dir(&path) {
                Ok(()) => return Self { path },
                Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(err) => panic!("create test directory {}: {err}", path.display()),
            }
        }
        panic!("could not create a unique test directory");
    }

    pub fn path(&self) -> &Path { &self.path }
}

impl Drop for TempDir {
    fn drop(&mut self) { let _ = fs::remove_dir_all(&self.path); }
}

pub struct EnvGuard { name: &'static str, previous: Option<OsString> }

impl EnvGuard {
    pub fn set(name: &'static str, value: impl AsRef<std::ffi::OsStr>) -> Self {
        let previous = std::env::var_os(name);
        std::env::set_var(name, value);
        Self { name, previous }
    }
}

impl Drop for EnvGuard {
    fn drop(&mut self) {
        if let Some(value) = &self.previous { std::env::set_var(self.name, value); }
        else { std::env::remove_var(self.name); }
    }
}

static SERIAL: Mutex<()> = Mutex::new(());

pub fn serial() -> MutexGuard<'static, ()> { SERIAL.lock().unwrap_or_else(|err| err.into_inner()) }

#[derive(Clone)]
enum AssistantReply { Echo, Fixed(String), Error(String) }

static ASSISTANT_REPLY: Mutex<Option<AssistantReply>> = Mutex::new(None);
static LAST_PROMPT: Mutex<String> = Mutex::new(String::new());

fn test_assistant(prompt: &str) -> Result<String, String> {
    *LAST_PROMPT.lock().unwrap_or_else(|err| err.into_inner()) = prompt.to_string();
    match ASSISTANT_REPLY.lock().unwrap_or_else(|err| err.into_inner()).clone() {
        Some(AssistantReply::Echo) => Ok(format!("opened: {prompt}")),
        Some(AssistantReply::Fixed(reply)) => Ok(reply),
        Some(AssistantReply::Error(err)) => Err(err),
        None => Err("assistant test stub is not configured".to_string()),
    }
}

pub fn stub_assistant(reply: Result<(), String>) {
    let mode = match reply {
        Ok(()) => AssistantReply::Echo,
        Err(err) => AssistantReply::Error(err),
    };
    *ASSISTANT_REPLY.lock().unwrap_or_else(|err| err.into_inner()) = Some(mode);
    crate::handoff::set_assistant_override(Some(test_assistant));
}

pub fn set_assistant_fixed(reply: impl Into<String>) {
    *ASSISTANT_REPLY.lock().unwrap_or_else(|err| err.into_inner()) = Some(AssistantReply::Fixed(reply.into()));
    crate::handoff::set_assistant_override(Some(test_assistant));
}

pub fn last_prompt() -> String { LAST_PROMPT.lock().unwrap_or_else(|err| err.into_inner()).clone() }

pub fn clear_last_prompt() { LAST_PROMPT.lock().unwrap_or_else(|err| err.into_inner()).clear(); }

pub fn reset_assistant() {
    crate::handoff::set_assistant_override(None);
    *ASSISTANT_REPLY.lock().unwrap_or_else(|err| err.into_inner()) = None;
    LAST_PROMPT.lock().unwrap_or_else(|err| err.into_inner()).clear();
}

pub fn setup_test_env(legacy: bool) -> (TempDir, TempDir, Vec<EnvGuard>) {
    let home = TempDir::new();
    let skills_root = TempDir::new();
    let home_str = home.path().to_string_lossy().into_owned();
    let root_str = skills_root.path().to_string_lossy().into_owned();
    let mut guards = vec![
        EnvGuard::set("HOME", &home_str),
        EnvGuard::set("XDG_CONFIG_HOME", home.path().join(".config").as_os_str()),
    ];
    if legacy {
        guards.push(EnvGuard::set("TOREN_SKILLS_DIR", ""));
        guards.push(EnvGuard::set("ASURA_SKILLS_DIR", &root_str));
    } else {
        guards.push(EnvGuard::set("TOREN_SKILLS_DIR", &root_str));
        guards.push(EnvGuard::set("ASURA_SKILLS_DIR", ""));
    }
    for name in crate::wire::SKILL_NAMES {
        let dir = skills_root.path().join(name);
        fs::create_dir_all(&dir).expect("create skill test directory");
        let body = format!("---\nname: {name}\ndescription: Toren skill {name}\n---\n# {name}\n");
        fs::write(dir.join("SKILL.md"), body).expect("write skill test header");
    }
    (home, skills_root, guards)
}

pub struct AssistantReset;
impl AssistantReset { pub fn new() -> Self { Self } }
impl Drop for AssistantReset { fn drop(&mut self) { reset_assistant(); } }

