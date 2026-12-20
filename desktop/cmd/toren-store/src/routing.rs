use crate::helpers::{run_command, Context};
use std::collections::HashSet;
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::Duration;

/// storeSections are the valid window sections `toren-store open` accepts.
fn store_sections() -> HashSet<&'static str> {
    [
        "discover",
        "library",
        "apps",
        "rices",
        "lockscreens",
        "barstyles",
        "fastfetch",
        "plugins",
        "bundles",
        "decors",
        "launcher-images",
        "fastfetch-emblems",
        "toren-tunes-skins",
        "themes",
        "colorschemes",
    ]
    .into_iter()
    .collect()
}

pub fn store_section(section: &str) -> bool {
    store_sections().contains(section)
}

/// settingsSection maps a Store category to the Hub page that applies or
/// manages it. The lockscreen and app-launcher pages are only for editing
/// config, not for applying a store install, and the flat-image categories
/// (decors, launcher images) have no page at all, so none of them appear here
/// and none shows an "open in settings" action.
pub fn settings_section(category: &str) -> Option<&'static str> {
    match category {
        "rices" => Some("appearance"),
        "themes" => Some("appearance"),
        "plugins" => Some("addons"),
        "bundles" => Some("addons"),
        "barstyles" => Some("bar-studio"),
        "fastfetch" => Some("fastfetch"),
        _ => None,
    }
}

pub fn has_settings_section(category: &str) -> bool {
    settings_section(category).is_some()
}

/// storeEntry is the window's entry file and storeWrapper the script that
/// starts it; the wrapper holds the single-instance lock. The wrapper is a
/// variable only so the test can point it at a stand-in.
pub const STORE_ENTRY: &str = "/usr/share/toren/shell/store.qml";
pub const STORE_WRAPPER: &str = "/usr/share/toren/session/toren-store";

static STORE_WRAPPER_OVERRIDE: Mutex<Option<String>> = Mutex::new(None);

pub fn store_wrapper_default() -> String {
    STORE_WRAPPER.to_string()
}

pub fn store_wrapper() -> String {
    let guard = STORE_WRAPPER_OVERRIDE
        .lock()
        .unwrap_or_else(|poison| poison.into_inner());
    match guard.as_ref() {
        Some(value) => value.clone(),
        None => store_wrapper_default(),
    }
}

/// Points open's wrapper at a stand-in, returning the previous override.
pub fn set_store_wrapper(path: impl Into<String>) -> Option<String> {
    let mut guard = STORE_WRAPPER_OVERRIDE
        .lock()
        .unwrap_or_else(|poison| poison.into_inner());
    guard.replace(path.into())
}

pub fn clear_store_wrapper() {
    let mut guard = STORE_WRAPPER_OVERRIDE
        .lock()
        .unwrap_or_else(|poison| poison.into_inner());
    *guard = None;
}

pub fn run_open<S: AsRef<str>>(args: &[S]) -> Result<(), String> {
    if args.len() != 1 || !store_section(args[0].as_ref()) {
        return Err("open needs a valid section".to_string());
    }
    let section = args[0].as_ref();
    let wrapper = store_wrapper();
    let spawned = Command::new(&wrapper)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    if let Err(err) = spawned {
        return Err(format!("start the store window: {}", err));
    }

    // The window needs a moment before its IPC target answers; a second
    // instance exits at the lock and the call reaches the first.
    let ctx = Context::new();
    let mut last = String::new();
    for _attempt in 0..30 {
        let ipc_args = ["ipc", "--path", STORE_ENTRY, "call", "nav", "open", section];
        match run_command(&ctx, "quickshell", &ipc_args, false) {
            Ok(_) => return Ok(()),
            Err(err) => last = err.message,
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Err(format!("open section {:?}: {}", section, last))
}

/// runSettings opens Toren Settings on the page that manages a category. The
/// daemon owns the Hub window, so this asks it instead of starting one.
pub fn run_settings<S: AsRef<str>>(args: &[S]) -> Result<(), String> {
    if args.is_empty() || args.len() > 2 {
        return Err("settings needs <category> [id]".to_string());
    }
    let category = args[0].as_ref();
    let Some(section) = settings_section(category) else {
        return Err(format!("unknown settings category {:?}", category));
    };
    let ctx = Context::new();
    run_command(&ctx, "toren-shell", &["hub", "open", section], false)
        .map(|_| ())
        .map_err(|err| err.message)
}
