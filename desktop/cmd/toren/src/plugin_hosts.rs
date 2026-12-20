//! Manifest host set for plugins.

pub const PLUGIN_KNOWN_HOSTS: &[&str] = &[
    "framePopout",
    "desktopWidget",
    "topbarGlyph",
    "slot:bar",
    "slot:background",
    "slot:lock",
    "slot:launcher",
    "slot:notifications",
    "slot:osd",
    "slot:session",
    "panel",
    "overlay",
];

pub const PLUGIN_SLOT_HOSTS: &[&str] = &[
    "slot:bar",
    "slot:background",
    "slot:lock",
    "slot:launcher",
    "slot:notifications",
    "slot:osd",
    "slot:session",
];

pub fn plugin_known_host(host: &str) -> bool {
    PLUGIN_KNOWN_HOSTS.contains(&host)
}

pub fn plugin_interface_id(host: &str) -> String {
    match host {
        "framePopout" => "framePopout@1".into(),
        "desktopWidget" => "desktopWidget@1".into(),
        "topbarGlyph" => "topbarGlyph@1".into(),
        "panel" => "panel@1".into(),
        "overlay" => "overlay@1".into(),
        other if other.starts_with("slot:") => format!("{}@1", &other[5..]),
        other => format!("{other}@1"),
    }
}

pub fn plugin_host_kinds(host: &str) -> &'static str {
    match host {
        "slot:bar" | "slot:background" | "slot:lock" | "slot:launcher" | "slot:notifications"
        | "slot:osd" | "slot:session" => "slot",
        "panel" => "panel",
        "overlay" => "overlay",
        _ => "legacy",
    }
}

pub fn plugin_slot_name(host: &str) -> &str {
    host.strip_prefix("slot:").unwrap_or(host)
}

pub const PLUGIN_SUPPORTED_INTERFACE_VERSION: &str = "1.0";
