//! Built-in desktop pieces exposed as plugins.

use std::env;
use std::fs;
use std::path::Path;

#[derive(Clone, Debug)]
pub struct PluginBuiltin {
    pub id: &'static str,
    pub name: &'static str,
    pub version: &'static str,
    pub hosts: &'static [&'static str],
}

pub const PLUGIN_BUILTIN_LIST: &[PluginBuiltin] = &[
    PluginBuiltin { id: "toren-bar-ii", name: "Toren Bar (classic)", version: "1.0.0", hosts: &["slot:bar"] },
    PluginBuiltin { id: "toren-bar-waffle", name: "Toren Bar (waffle)", version: "1.0.0", hosts: &["slot:bar"] },
    PluginBuiltin { id: "toren-background-ii", name: "Toren Background (classic)", version: "1.0.0", hosts: &["slot:background"] },
    PluginBuiltin { id: "toren-background-waffle", name: "Toren Background (waffle)", version: "1.0.0", hosts: &["slot:background"] },
    PluginBuiltin { id: "toren-lock-ii", name: "Toren Lock (classic)", version: "1.0.0", hosts: &["slot:lock"] },
    PluginBuiltin { id: "toren-lock-waffle", name: "Toren Lock (waffle)", version: "1.0.0", hosts: &["slot:lock"] },
    PluginBuiltin { id: "toren-launcher-ii", name: "Toren Launcher (classic)", version: "1.0.0", hosts: &["slot:launcher"] },
    PluginBuiltin { id: "toren-launcher-waffle", name: "Toren Launcher (waffle)", version: "1.0.0", hosts: &["slot:launcher"] },
    PluginBuiltin { id: "toren-notifications-ii", name: "Toren Notifications (classic)", version: "1.0.0", hosts: &["slot:notifications"] },
    PluginBuiltin { id: "toren-notifications-waffle", name: "Toren Notifications (waffle)", version: "1.0.0", hosts: &["slot:notifications"] },
    PluginBuiltin { id: "toren-osd-ii", name: "Toren OSD (classic)", version: "1.0.0", hosts: &["slot:osd"] },
    PluginBuiltin { id: "toren-osd-waffle", name: "Toren OSD (waffle)", version: "1.0.0", hosts: &["slot:osd"] },
    PluginBuiltin { id: "toren-session-ii", name: "Toren Session (classic)", version: "1.0.0", hosts: &["slot:session"] },
    PluginBuiltin { id: "toren-session-waffle", name: "Toren Session (waffle)", version: "1.0.0", hosts: &["slot:session"] },
    PluginBuiltin { id: "toren-action-center-waffle", name: "Waffle Action Center", version: "1.0.0", hosts: &["panel"] },
    PluginBuiltin { id: "toren-calendar-ii", name: "Calendar Popup", version: "1.0.0", hosts: &["panel"] },
    PluginBuiltin { id: "toren-cheatsheet", name: "Cheatsheet", version: "1.0.0", hosts: &["panel", "overlay"] },
    PluginBuiltin { id: "toren-dock", name: "Dock", version: "1.0.0", hosts: &["panel"] },
    PluginBuiltin { id: "toren-media-controls-ii", name: "Media Controls", version: "1.0.0", hosts: &["panel"] },
    PluginBuiltin { id: "toren-notification-center-waffle", name: "Waffle Notification Center", version: "1.0.0", hosts: &["panel"] },
    PluginBuiltin { id: "toren-on-screen-keyboard", name: "On-Screen Keyboard", version: "1.0.0", hosts: &["panel", "overlay"] },
    PluginBuiltin { id: "toren-overlay", name: "Overlay", version: "1.0.0", hosts: &["overlay"] },
    PluginBuiltin { id: "toren-polkit-ii", name: "Polkit", version: "1.0.0", hosts: &["panel"] },
    PluginBuiltin { id: "toren-polkit-waffle", name: "Waffle Polkit", version: "1.0.0", hosts: &["panel"] },
    PluginBuiltin { id: "toren-region-selector-ii", name: "Region Selector", version: "1.0.0", hosts: &["overlay"] },
    PluginBuiltin { id: "toren-screen-corners-ii", name: "Screen Corners", version: "1.0.0", hosts: &["overlay"] },
    PluginBuiltin { id: "toren-screen-snip-waffle", name: "Screen Snip", version: "1.0.0", hosts: &["overlay"] },
    PluginBuiltin { id: "toren-screen-translator", name: "Screen Translator", version: "1.0.0", hosts: &["panel", "overlay"] },
    PluginBuiltin { id: "toren-sidebar-right", name: "Sidebar Right", version: "1.0.0", hosts: &["panel"] },
    PluginBuiltin { id: "toren-task-view-waffle", name: "Waffle Task View", version: "1.0.0", hosts: &["panel"] },
    PluginBuiltin { id: "toren-wallpaper-selector", name: "Wallpaper Selector", version: "1.0.0", hosts: &["panel"] },
];

pub fn plugin_builtin_by_id(id: &str) -> Option<&'static PluginBuiltin> {
    PLUGIN_BUILTIN_LIST.iter().find(|b| b.id == id)
}

pub fn plugin_builtin_root() -> String {
    if let Ok(dir) = env::var("TOREN_BUILTIN_PLUGINS_DIR") {
        if !dir.is_empty() {
            return dir;
        }
    }
    if let Ok(dir) = env::var("ASURA_BUILTIN_PLUGINS_DIR") {
        if !dir.is_empty() {
            return dir;
        }
    }
    if Path::new("/usr/share/toren/shell-desktop/plugins").is_dir() {
        return "/usr/share/toren/shell-desktop/plugins".into();
    }
    if let Ok(mut dir) = env::current_dir() {
        for _ in 0..8 {
            let candidate = dir.join("shell-desktop/plugins");
            if candidate.is_dir() {
                return candidate.to_string_lossy().into();
            }
            if !dir.pop() {
                break;
            }
        }
    }
    let checkout = crate::helpers::checkout_root().join("shell-desktop/plugins");
    if checkout.is_dir() {
        return checkout.to_string_lossy().into();
    }
    let _ = fs::metadata("/");
    "/usr/share/toren/shell-desktop/plugins".into()
}
