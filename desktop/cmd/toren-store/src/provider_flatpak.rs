use crate::helpers::{have, run_command, trimmed_output, Context};
use crate::model::Item;
use regex::Regex;
use std::collections::HashMap;
use std::sync::LazyLock;

static FLATPAK_APP_ID_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[A-Za-z0-9_-]+(\.[A-Za-z0-9_-]+){2,}$").unwrap());

pub fn is_flatpak_id(id: &str) -> bool {
    FLATPAK_APP_ID_RE.is_match(id)
}

pub struct FlatpakSeed {
    pub id: &'static str,
    pub title: &'static str,
    pub summary: &'static str,
}

pub const SEED_APPS_FLATPAK: &[FlatpakSeed] = &[
    FlatpakSeed {
        id: "com.discordapp.Discord",
        title: "Discord (Flatpak)",
        summary: "Voice, video, and text chat for communities",
    },
    FlatpakSeed {
        id: "com.spotify.Client",
        title: "Spotify (Flatpak)",
        summary: "Music streaming desktop client",
    },
    FlatpakSeed {
        id: "md.obsidian.Obsidian",
        title: "Obsidian (Flatpak)",
        summary: "Markdown knowledge base and notes",
    },
    FlatpakSeed {
        id: "com.bitwarden.desktop",
        title: "Bitwarden (Flatpak)",
        summary: "Open-source password manager",
    },
    FlatpakSeed {
        id: "org.signal.Signal",
        title: "Signal (Flatpak)",
        summary: "Private encrypted messenger",
    },
    FlatpakSeed {
        id: "com.visualstudio.code",
        title: "VS Code (Flatpak)",
        summary: "Visual Studio Code editor",
    },
];

pub fn flatpak_installed(ctx: &Context) -> HashMap<String, String> {
    let mut res = HashMap::new();
    if !have("flatpak") {
        return res;
    }
    let Ok(output) = run_command(
        ctx,
        "flatpak",
        &["list", "--app", "--columns=application,version"],
        true,
    ) else {
        return res;
    };
    for line in crate::helpers::scan_lines(&output.stdout) {
        let trimmed = line.trim();
        let fields: Vec<&str> = trimmed.split('\t').collect();
        if fields.is_empty() || fields[0].is_empty() {
            continue;
        }
        let mut version = "installed".to_string();
        if fields.len() > 1 && !fields[1].trim().is_empty() {
            version = fields[1].trim().to_string();
        }
        res.insert(fields[0].trim().to_string(), version);
    }
    res
}

pub fn flatpak_search(
    ctx: &Context,
    query: &str,
    installed: &HashMap<String, String>,
) -> Vec<Item> {
    if !have("flatpak") {
        return Vec::new();
    }
    let Ok(output) = run_command(
        ctx,
        "flatpak",
        &[
            "search",
            "--columns=application,name,description,version",
            query,
        ],
        true,
    ) else {
        return Vec::new();
    };
    let mut items = Vec::new();
    for line in crate::helpers::scan_lines(&output.stdout) {
        let fields: Vec<&str> = line.split('\t').collect();
        if fields.len() < 2 {
            continue;
        }
        let app_id = fields[0].trim();
        if !is_flatpak_id(app_id) {
            continue;
        }
        let name = fields[1].trim();
        let desc = if fields.len() > 2 {
            fields[2].trim()
        } else {
            ""
        };
        let version = if fields.len() > 3 {
            fields[3].trim()
        } else {
            ""
        };
        let inst_ver = installed.get(app_id).cloned().unwrap_or_default();
        items.push(Item {
            id: app_id.to_string(),
            category: "apps".to_string(),
            name: format!("{} (Flatpak)", name),
            summary: desc.to_string(),
            version: version.to_string(),
            installed: !inst_ver.is_empty(),
            installed_version: inst_ver,
            ..Item::default()
        });
    }
    items
}

pub fn flatpak_install(ctx: &Context, app_id: &str) -> Result<(), String> {
    if !have("flatpak") {
        return Err("flatpak is not installed".to_string());
    }
    crate::helpers::emit_stage("AUTHORIZING", 10);
    let _ = run_command(
        ctx,
        "flatpak",
        &[
            "remote-add",
            "--user",
            "--if-not-exists",
            "flathub",
            "https://dl.flathub.org/repo/flathub.flatpakrepo",
        ],
        true,
    );
    crate::helpers::emit_stage("INSTALLING", 40);
    match run_command(
        ctx,
        "flatpak",
        &[
            "install",
            "--user",
            "-y",
            "--noninteractive",
            "flathub",
            app_id,
        ],
        true,
    ) {
        Ok(_) => {
            crate::helpers::emit_stage("INSTALLING", 100);
            Ok(())
        }
        Err(failure) => {
            let msg = trimmed_output(&failure.output);
            if !msg.is_empty() {
                Err(format!("flatpak install failed: {}", msg))
            } else {
                Err(format!("flatpak install failed: {}", failure.message))
            }
        }
    }
}

pub fn flatpak_remove(ctx: &Context, app_id: &str) -> Result<(), String> {
    if !have("flatpak") {
        return Err("flatpak is not installed".to_string());
    }
    crate::helpers::emit_stage("REMOVING", 40);
    match run_command(
        ctx,
        "flatpak",
        &["uninstall", "--user", "-y", "--noninteractive", app_id],
        true,
    ) {
        Ok(_) => {
            crate::helpers::emit_stage("REMOVING", 100);
            Ok(())
        }
        Err(failure) => {
            let msg = trimmed_output(&failure.output);
            if !msg.is_empty() {
                Err(format!("flatpak remove failed: {}", msg))
            } else {
                Err(format!("flatpak remove failed: {}", failure.message))
            }
        }
    }
}
