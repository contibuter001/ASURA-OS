use crate::catalog::Provider;
use crate::helpers::{emit_stage, have, run_command, scan_lines, trimmed_output, Context};
use crate::model::{Category, Item, SourceState};
use crate::provider_flatpak::{
    flatpak_install, flatpak_installed, flatpak_remove, flatpak_search, is_flatpak_id,
    SEED_APPS_FLATPAK,
};
use regex::Regex;
use std::collections::HashMap;
use std::sync::LazyLock;

pub struct XbpsSeed {
    pub pkg: &'static str,
    pub title: &'static str,
}

/// seedAppsXbps is the curated Discover shelf for Toren OS.
pub const SEED_APPS_XBPS: &[XbpsSeed] = &[
    XbpsSeed {
        pkg: "vlc",
        title: "VLC",
    },
    XbpsSeed {
        pkg: "mpv",
        title: "mpv",
    },
    XbpsSeed {
        pkg: "gimp",
        title: "GIMP",
    },
    XbpsSeed {
        pkg: "inkscape",
        title: "Inkscape",
    },
    XbpsSeed {
        pkg: "krita",
        title: "Krita",
    },
    XbpsSeed {
        pkg: "blender",
        title: "Blender",
    },
    XbpsSeed {
        pkg: "darktable",
        title: "darktable",
    },
    XbpsSeed {
        pkg: "obs",
        title: "OBS Studio",
    },
    XbpsSeed {
        pkg: "kdenlive",
        title: "Kdenlive",
    },
    XbpsSeed {
        pkg: "audacity",
        title: "Audacity",
    },
    XbpsSeed {
        pkg: "handbrake",
        title: "HandBrake",
    },
    XbpsSeed {
        pkg: "easyeffects",
        title: "EasyEffects",
    },
    XbpsSeed {
        pkg: "pavucontrol",
        title: "Volume Control",
    },
    XbpsSeed {
        pkg: "libreoffice",
        title: "LibreOffice",
    },
    XbpsSeed {
        pkg: "keepassxc",
        title: "KeePassXC",
    },
    XbpsSeed {
        pkg: "syncthing",
        title: "Syncthing",
    },
    XbpsSeed {
        pkg: "transmission-gtk",
        title: "Transmission",
    },
    XbpsSeed {
        pkg: "qutebrowser",
        title: "qutebrowser",
    },
    XbpsSeed {
        pkg: "zed",
        title: "Zed Editor",
    },
    XbpsSeed {
        pkg: "git",
        title: "Git",
    },
    XbpsSeed {
        pkg: "lazygit",
        title: "lazygit",
    },
    XbpsSeed {
        pkg: "tmux",
        title: "tmux",
    },
    XbpsSeed {
        pkg: "btop",
        title: "btop",
    },
    XbpsSeed {
        pkg: "htop",
        title: "htop",
    },
    XbpsSeed {
        pkg: "ripgrep",
        title: "ripgrep",
    },
    XbpsSeed {
        pkg: "fzf",
        title: "fzf",
    },
    XbpsSeed {
        pkg: "gparted",
        title: "GParted",
    },
    XbpsSeed {
        pkg: "steam",
        title: "Steam",
    },
    XbpsSeed {
        pkg: "lutris",
        title: "Lutris",
    },
    XbpsSeed {
        pkg: "ghostty",
        title: "Ghostty Terminal",
    },
    XbpsSeed {
        pkg: "fastfetch",
        title: "Fastfetch",
    },
];

static XBPS_PKG_NAME_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[a-zA-Z0-9][a-zA-Z0-9+._-]+$").unwrap());

pub fn xbps_pkg_name() -> &'static Regex {
    &XBPS_PKG_NAME_RE
}

pub struct XbpsProvider;

impl XbpsProvider {
    pub fn new() -> Self {
        XbpsProvider
    }

    pub fn search(&self, ctx: &Context, query: &str) -> Result<Vec<Item>, String> {
        let query = query.trim();
        if query.is_empty() {
            return Ok(Vec::new());
        }
        let Ok(out) = run_command(ctx, "xbps-query", &["-Rs", query], true) else {
            return Ok(Vec::new());
        };
        let installed = xbps_installed(ctx).unwrap_or_default();

        let mut items = Vec::new();
        for line in scan_lines(&out.stdout) {
            let line = line.trim();
            if line.is_empty() {
                continue;
            }
            let fields: Vec<&str> = line.split_whitespace().collect();
            if fields.len() < 2 {
                continue;
            }
            // Format: [-] pkgname-version summary
            let pkg_and_ver = fields[1];
            let Some(dash_idx) = pkg_and_ver.rfind('-') else {
                continue;
            };
            if dash_idx == 0 {
                continue;
            }
            let pkg_name = &pkg_and_ver[..dash_idx];
            let ver = &pkg_and_ver[dash_idx + 1..];
            let summary = if fields.len() > 2 {
                fields[2..].join(" ")
            } else {
                String::new()
            };
            let inst_ver = installed.get(pkg_name).cloned().unwrap_or_default();
            items.push(Item {
                id: pkg_name.to_string(),
                category: "apps".to_string(),
                name: pkg_name.to_string(),
                summary,
                version: ver.to_string(),
                installed: !inst_ver.is_empty(),
                installed_version: inst_ver,
                ..Item::default()
            });
        }
        items.extend(flatpak_search(ctx, query, &flatpak_installed(ctx)));
        let mut items = rank_xbps_search(items, &query.to_lowercase());
        if items.len() > 60 {
            items.truncate(60);
        }
        Ok(items)
    }
}

impl Default for XbpsProvider {
    fn default() -> Self {
        XbpsProvider::new()
    }
}

impl Provider for XbpsProvider {
    fn category(&self) -> Category {
        Category {
            id: "apps".to_string(),
            name: "Apps".to_string(),
            group: "find".to_string(),
            description: "Native packages from Toren Linux repositories, managed with XBPS."
                .to_string(),
            ..Category::default()
        }
    }

    fn load(&self, ctx: &Context, _refresh: bool) -> (Vec<Item>, SourceState, Option<String>) {
        if !have("xbps-query") {
            return (
                Vec::new(),
                SourceState::default(),
                Some("xbps is not available on this machine".to_string()),
            );
        }
        let installed = match xbps_installed(ctx) {
            Ok(installed) => installed,
            Err(err) => return (Vec::new(), SourceState::default(), Some(err)),
        };

        let mut items = Vec::with_capacity(SEED_APPS_XBPS.len());
        for seed in SEED_APPS_XBPS {
            let (info, ok) = xbps_package_show(ctx, seed.pkg);
            let inst_ver = installed.get(seed.pkg).cloned().unwrap_or_default();
            let is_inst = !inst_ver.is_empty();
            if !ok && !is_inst {
                continue;
            }
            let name = seed.title.to_string();
            let mut summary = info.summary.clone();
            if summary.is_empty() && is_inst {
                summary = "Installed system package".to_string();
            }
            items.push(Item {
                id: seed.pkg.to_string(),
                category: "apps".to_string(),
                name,
                summary,
                description: info.desc.clone(),
                version: info.version.clone(),
                installed_version: inst_ver,
                upstream: info.homepage.clone(),
                installed: is_inst,
                ..Item::default()
            });
        }
        if have("flatpak") {
            let fp_installed = flatpak_installed(ctx);
            for fp in SEED_APPS_FLATPAK {
                let inst_ver = fp_installed.get(fp.id).cloned().unwrap_or_default();
                items.push(Item {
                    id: fp.id.to_string(),
                    category: "apps".to_string(),
                    name: fp.title.to_string(),
                    summary: fp.summary.to_string(),
                    installed: !inst_ver.is_empty(),
                    installed_version: inst_ver.clone(),
                    ..Item::default()
                });
            }
        }
        items.sort_by(|a, b| a.name.cmp(&b.name));
        (items, SourceState::default(), None)
    }

    fn install(&self, ctx: &Context, id: &str) -> Result<(), String> {
        if is_flatpak_id(id) {
            return flatpak_install(ctx, id);
        }
        if !xbps_pkg_name().is_match(id) {
            return Err(format!("invalid package name {:?}", id));
        }
        run_xbps_transaction(ctx, "INSTALLING", &["xbps-install", "-y", id], "install")
    }

    fn remove(&self, ctx: &Context, id: &str) -> Result<(), String> {
        if is_flatpak_id(id) {
            return flatpak_remove(ctx, id);
        }
        if !xbps_pkg_name().is_match(id) {
            return Err(format!("invalid package name {:?}", id));
        }
        run_xbps_transaction(ctx, "REMOVING", &["xbps-remove", "-y", id], "remove")
    }
}

/// rankXbpsSearch ranks package search hits: an exact name first, then a
/// prefix match, then a substring match, breaking ties by shorter name.
pub fn rank_xbps_search(items: Vec<Item>, joined: &str) -> Vec<Item> {
    fn score(name: &str, joined: &str) -> i32 {
        let n = name.to_lowercase();
        if n == joined {
            3
        } else if n.starts_with(joined) {
            2
        } else if n.contains(joined) {
            1
        } else {
            0
        }
    }
    let mut items = items;
    items.sort_by(|a, b| {
        let a_score = score(&a.id, joined);
        let b_score = score(&b.id, joined);
        if a_score != b_score {
            b_score.cmp(&a_score)
        } else {
            a.id.len().cmp(&b.id.len())
        }
    });
    items
}

/// runXbpsTransaction honours the store's progress contract -- one
/// {"stage","percent"} JSON line on stdout per step -- and the polkit outcome
/// the window reports. pkexec runs xbps directly and the store brackets the
/// transaction with AUTHORIZING/INSTALLING lines. A declined prompt ends
/// pkexec with 126 or 127.
pub fn run_xbps_transaction(
    ctx: &Context,
    working: &str,
    xbps_args: &[&str],
    verb: &str,
) -> Result<(), String> {
    emit_stage("AUTHORIZING", -1);
    let failure = match run_command(ctx, "pkexec", xbps_args, true) {
        Ok(_) => {
            emit_stage(working, 100);
            return Ok(());
        }
        Err(failure) => failure,
    };
    if failure.exit_code == Some(126) || failure.exit_code == Some(127) {
        return Err(
            "authorization was declined, or no authentication agent is running to ask for it"
                .to_string(),
        );
    }
    let msg = trimmed_output(&failure.output);
    if !msg.is_empty() {
        Err(format!("{} failed: {}", verb, msg))
    } else {
        Err(format!("{} failed: {}", verb, failure.message))
    }
}

#[derive(Debug, Clone, Default)]
pub struct XbpsPkgInfo {
    pub version: String,
    pub summary: String,
    pub desc: String,
    pub homepage: String,
}

pub fn xbps_installed(ctx: &Context) -> Result<HashMap<String, String>, String> {
    let out = run_command(ctx, "xbps-query", &["-l"], true).map_err(|err| err.message)?;
    let mut res = HashMap::new();
    for line in scan_lines(&out.stdout) {
        let fields: Vec<&str> = line.split_whitespace().collect();
        if fields.len() >= 2 && fields[0].starts_with("ii") {
            let pkg_and_ver = fields[1];
            if let Some(idx) = pkg_and_ver.rfind('-') {
                if idx > 0 {
                    res.insert(
                        pkg_and_ver[..idx].to_string(),
                        pkg_and_ver[idx + 1..].to_string(),
                    );
                }
            }
        }
    }
    Ok(res)
}

pub fn xbps_package_show(ctx: &Context, pkg: &str) -> (XbpsPkgInfo, bool) {
    let Ok(out) = run_command(ctx, "xbps-query", &["-S", pkg], true) else {
        return (XbpsPkgInfo::default(), false);
    };
    let mut info = XbpsPkgInfo::default();
    for line in scan_lines(&out.stdout) {
        if let Some(colon) = line.find(':') {
            if colon == 0 {
                continue;
            }
            let key = line[..colon].trim();
            let val = line[colon + 1..].trim();
            match key {
                "pkgver" => {
                    if let Some(idx) = val.rfind('-') {
                        if idx > 0 {
                            info.version = val[idx + 1..].to_string();
                        } else {
                            info.version = val.to_string();
                        }
                    } else {
                        info.version = val.to_string();
                    }
                }
                "short_desc" => info.summary = val.to_string(),
                "homepage" => info.homepage = val.to_string(),
                _ => {}
            }
        }
    }
    (info, true)
}
