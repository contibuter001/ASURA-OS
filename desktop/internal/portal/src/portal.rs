use crate::interfaces::check_interfaces;
use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

pub const EXPECTED_DESKTOP: &str = "ASURA";

pub const SOURCE_USER_CONFIG: &str = "user config";
pub const SOURCE_SYSTEM: &str = "system default";
pub const SOURCE_NONE: &str = "none";

#[derive(Clone, Debug, Default)]
pub struct Config {
    pub sections: HashMap<String, HashMap<String, String>>,
}

impl Config {
    /// Backend named in `use=` for a section, and whether the section said anything.
    pub fn backend(&self, section: &str) -> (String, bool) {
        let first = |list: &str| -> String {
            let trimmed = list.trim();
            trimmed
                .splitn(2, ';')
                .next()
                .unwrap_or("")
                .trim()
                .to_string()
        };
        if let Some(preferred) = self.sections.get("preferred") {
            if let Some(v) = preferred.get(section) {
                let name = first(v);
                if !name.is_empty() {
                    return (name, true);
                }
            }
        }
        let Some(values) = self.sections.get(section) else {
            return (String::new(), false);
        };
        for key in ["use", "default"] {
            if let Some(v) = values.get(key) {
                let name = first(v);
                if !name.is_empty() {
                    return (name, true);
                }
            }
        }
        (String::new(), false)
    }
}

pub fn config_file(current_desktop: &str) -> String {
    format!("{}-portals.conf", current_desktop.trim().to_lowercase())
}

#[derive(Clone, Debug, Default)]
pub struct Resolution {
    pub current_desktop: String,
    pub config_file: String,
    pub source: String,
    pub config: Option<Config>,
    pub config_path: String,
    pub problems: Vec<String>,
    pub notices: Vec<String>,
}

#[derive(Clone, Debug, Default)]
pub struct Env {
    pub xdg_config_home: String,
    pub home: String,
    pub current_desktop: String,
    pub root: String,
}

pub(crate) fn join_root(root: &str, path: &str) -> PathBuf {
    if root.is_empty() {
        return PathBuf::from(path);
    }
    Path::new(root).join(path.trim_start_matches('/'))
}

pub fn resolve(env: &Env) -> Resolution {
    let mut resolution = Resolution {
        current_desktop: env.current_desktop.clone(),
        config_file: config_file(&env.current_desktop),
        source: SOURCE_NONE.to_string(),
        ..Resolution::default()
    };

    let mut config_home = env.xdg_config_home.clone();
    if config_home.is_empty() && !env.home.is_empty() {
        config_home = Path::new(&env.home)
            .join(".config")
            .to_string_lossy()
            .into();
    }

    if env.current_desktop.is_empty() {
        resolution.problems.push(
            "XDG_CURRENT_DESKTOP is not set, so the dispatcher cannot derive a per-desktop configuration name and will use the system default"
                .to_string(),
        );
    } else if env.current_desktop != EXPECTED_DESKTOP {
        resolution.problems.push(format!(
            "XDG_CURRENT_DESKTOP is {:?}, not {:?}. The dispatcher looks for {:?}, so it will not read this session's portal configuration",
            env.current_desktop, EXPECTED_DESKTOP, resolution.config_file
        ));
    }

    let mut candidates: Vec<(PathBuf, &str)> = Vec::new();
    if !config_home.is_empty() {
        candidates.push((
            Path::new(&config_home)
                .join("xdg-desktop-portal")
                .join(&resolution.config_file),
            SOURCE_USER_CONFIG,
        ));
        candidates.push((
            Path::new(&config_home)
                .join("xdg-desktop-portal")
                .join("portals.conf"),
            SOURCE_USER_CONFIG,
        ));
    }
    for system_dir in ["/etc/xdg/xdg-desktop-portal", "/usr/share/xdg-desktop-portal"] {
        candidates.push((
            join_root(&env.root, system_dir).join(&resolution.config_file),
            SOURCE_SYSTEM,
        ));
        candidates.push((
            join_root(&env.root, system_dir).join("portals.conf"),
            SOURCE_SYSTEM,
        ));
    }

    for (path, source) in candidates {
        if let Ok(Some(config)) = parse_file(&path) {
            resolution.source = source.to_string();
            resolution.config = Some(config);
            resolution.config_path = path.to_string_lossy().into();
            break;
        }
    }

    let Some(config) = resolution.config.clone() else {
        resolution.problems.push(
            "no portal configuration was found at all; the dispatcher will use its compiled-in default"
                .to_string(),
        );
        return resolution;
    };

    resolution.problems.extend(check_backends(&config));
    for finding in check_interfaces(env, Some(&config)) {
        resolution.problems.push(finding.reason);
    }
    resolution
}

pub(crate) struct Required {
    pub section: &'static str,
    pub backend: &'static str,
}

pub(crate) fn required() -> &'static [Required] {
    &[
        Required {
            section: "default",
            backend: "hyprland",
        },
        Required {
            section: "org.freedesktop.impl.portal.ScreenCast",
            backend: "hyprland",
        },
        Required {
            section: "org.freedesktop.impl.portal.Screenshot",
            backend: "hyprland",
        },
        Required {
            section: "org.freedesktop.impl.portal.FileChooser",
            backend: "gtk",
        },
        Required {
            section: "org.freedesktop.impl.portal.OpenURI",
            backend: "gtk",
        },
        Required {
            section: "org.freedesktop.impl.portal.Print",
            backend: "gtk",
        },
        Required {
            section: "org.freedesktop.impl.portal.Secret",
            backend: "gnome-keyring",
        },
        Required {
            section: "org.freedesktop.impl.portal.Access",
            backend: "gtk",
        },
    ]
}

pub(crate) fn check_backends(config: &Config) -> Vec<String> {
    let mut problems = Vec::new();
    for want in required() {
        let (mut got, mut present) = config.backend(want.section);
        if !present {
            let alias = want.section.replacen(
                "org.freedesktop.impl.portal.",
                "org.gnome.impl.portal.",
                1,
            );
            let (alias_got, alias_present) = config.backend(&alias);
            got = alias_got;
            present = alias_present;
        }
        if !present {
            problems.push(format!(
                "[{}] names no backend; {} is required",
                want.section, want.backend
            ));
            continue;
        }
        if got != want.backend {
            problems.push(format!(
                "[{}] selects {:?}, not {:?}. A stale preference from a previous desktop produces a dispatcher error rather than a fallback",
                want.section, got, want.backend
            ));
        }
    }
    problems
}

pub fn parse(body: &str) -> io::Result<Config> {
    let mut config = Config {
        sections: HashMap::new(),
    };
    let mut section = "default".to_string();

    for raw in body.split('\n') {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            section = line[1..line.len() - 1].trim().to_string();
            config.sections.entry(section.clone()).or_default();
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        config
            .sections
            .entry(section.clone())
            .or_default()
            .insert(key.trim().to_string(), value.trim().to_string());
    }
    Ok(config)
}

fn parse_file(path: &Path) -> io::Result<Option<Config>> {
    let body = fs::read_to_string(path)?;
    Ok(Some(parse(&body)?))
}
