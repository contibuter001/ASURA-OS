use crate::error::Result;
use crate::util::{look_path, write_stdout};
use serde::Serialize;
use std::collections::HashMap;
use toren_hubd_wm::{load_catalogue, BIND_APP};

#[derive(Serialize)]
pub struct AppCandidate {
    label: String,
    cmd: String,
    installed: bool,
}

#[derive(Serialize)]
pub struct AppRole {
    role: String,
    label: String,
    fallback: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    combo: String,
    candidates: Vec<AppCandidate>,
}

struct RoleDef {
    role: &'static str,
    label: &'static str,
    fallback: &'static str,
    cands: &'static [(&'static str, &'static str)],
}

const APP_ROLE_DEFS: &[RoleDef] = &[
    RoleDef {
        role: "browser",
        label: "Browser",
        fallback: "chromium",
        cands: &[
            ("Firefox", "firefox"),
            ("Chromium", "chromium"),
            ("Chrome", "google-chrome-stable"),
            ("Brave", "brave"),
            ("Vivaldi", "vivaldi-stable"),
            ("Zen", "zen|zen-browser"),
            ("LibreWolf", "librewolf"),
            ("Qutebrowser", "qutebrowser"),
        ],
    },
    RoleDef {
        role: "terminal",
        label: "Terminal",
        fallback: "ghostty",
        cands: &[
            ("Ghostty", "ghostty"),
            ("Alacritty", "alacritty"),
            ("Foot", "foot"),
            ("WezTerm", "wezterm"),
            ("Konsole", "konsole"),
        ],
    },
    RoleDef {
        role: "editor",
        label: "Editor",
        fallback: "ghostty -e nvim",
        cands: &[
            ("Neovim", "ghostty -e nvim"),
            ("Helix", "ghostty -e hx"),
            ("Vim", "ghostty -e vim"),
            ("VS Code", "code"),
            ("VSCodium", "codium"),
            ("Sublime Text", "subl"),
        ],
    },
    RoleDef {
        role: "files",
        label: "File manager",
        fallback: "toren-yazi",
        cands: &[
            ("Toren Files", "toren-yazi"),
            ("Dolphin", "dolphin"),
            ("Files (Nautilus)", "nautilus"),
            ("Thunar", "thunar"),
            ("PCManFM", "pcmanfm-qt"),
            ("Yazi", "ghostty -e yazi"),
        ],
    },
    RoleDef {
        role: "notes",
        label: "Notes",
        fallback: "",
        cands: &[
            ("Obsidian", "obsidian"),
            ("Logseq", "logseq"),
            ("Joplin", "joplin-desktop"),
            ("Standard Notes", "standard-notes"),
            ("Zettlr", "zettlr"),
        ],
    },
];

pub fn bin_of(cmd: &str) -> String {
    let f: Vec<&str> = cmd.split_whitespace().collect();
    for i in 0..f.len() {
        if f[i] == "-e" && i + 1 < f.len() {
            return f[i + 1].to_string();
        }
    }
    f.first().copied().unwrap_or("").to_string()
}

pub fn resolve_candidate(spec: &str) -> (String, bool) {
    let alts: Vec<&str> = spec.split('|').collect();
    for alt in &alts {
        if look_path(&bin_of(alt)).is_some() {
            return ((*alt).to_string(), true);
        }
    }
    (alts.first().copied().unwrap_or("").to_string(), false)
}

fn role_combos() -> HashMap<String, String> {
    let mut out = HashMap::new();
    let Ok(cat) = load_catalogue() else {
        return out;
    };
    for c in cat {
        if let Some(role) = c.action.trim().strip_prefix("toren-app ") {
            if c.kind == BIND_APP {
                out.insert(role.trim().to_string(), c.chord);
            }
        }
    }
    out
}

pub fn app_roles() -> Vec<AppRole> {
    let combos = role_combos();
    let mut out = Vec::new();
    for d in APP_ROLE_DEFS {
        let mut fallback = d.fallback.to_string();
        if d.role == "browser" {
            let (cmd, ok) = resolve_candidate("zen|zen-browser");
            if ok {
                fallback = cmd;
            }
        }
        if d.role == "editor" {
            let (cmd, ok) = resolve_candidate("ghostty -e nvim|nvim");
            if ok {
                fallback = cmd;
            }
        }
        let mut r = AppRole {
            role: d.role.into(),
            label: d.label.into(),
            fallback,
            combo: combos.get(d.role).cloned().unwrap_or_default(),
            candidates: Vec::new(),
        };
        for c in d.cands {
            let (cmd, installed) = resolve_candidate(c.1);
            r.candidates.push(AppCandidate {
                label: c.0.into(),
                cmd,
                installed,
            });
        }
        out.push(r);
    }
    out
}

pub fn print_apps() -> Result<()> {
    let b = serde_json::to_vec(&app_roles())?;
    write_stdout(&b);
    Ok(())
}
