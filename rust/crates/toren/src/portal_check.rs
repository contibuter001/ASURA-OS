//! Inline portal resolve, registration, unit, and interface checks.
//! Copied from toren-portal so this crate does not add a lockfile dependency.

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

fn join_root(root: &str, path: &str) -> PathBuf {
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

struct Required {
    section: &'static str,
    backend: &'static str,
}

fn required() -> &'static [Required] {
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

fn check_backends(config: &Config) -> Vec<String> {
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

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Registration {
    pub name: String,
    pub path: String,
    pub target: String,
    pub sanctioned: bool,
}

struct RegistrationStatic {
    name: &'static str,
    path: &'static str,
    target: &'static str,
    sanctioned: bool,
}

const REGISTRATIONS: &[RegistrationStatic] = &[
    RegistrationStatic {
        name: "session file",
        path: "/usr/share/wayland-sessions/toren.desktop",
        target: "/usr/share/toren/session/toren.desktop",
        sanctioned: true,
    },
    RegistrationStatic {
        name: "portal preference",
        path: "/usr/share/xdg-desktop-portal/asura-portals.conf",
        target: "/usr/share/toren/session/asura-portals.conf",
        sanctioned: true,
    },
    RegistrationStatic {
        name: "shell schema",
        path: "/usr/share/glib-2.0/schemas/org.toren.shell.gschema.xml",
        target: "",
        sanctioned: true,
    },
    RegistrationStatic {
        name: "desktop schema",
        path: "/usr/share/glib-2.0/schemas/org.toren.desktop.gschema.xml",
        target: "",
        sanctioned: true,
    },
];

#[derive(Clone, Debug, Default)]
pub struct RegistrationEnv {
    pub root: String,
}

impl RegistrationEnv {
    fn path(&self, absolute: &str) -> PathBuf {
        join_root(&self.root, absolute)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RegistrationFinding {
    pub name: String,
    pub path: String,
    pub reason: String,
    pub installed: bool,
}

const UNIT_REGISTRATION_DIR: &str = "/usr/lib/systemd/user/";

pub fn check_registrations(env: &RegistrationEnv) -> Vec<RegistrationFinding> {
    let mut findings = Vec::new();

    for registration in REGISTRATIONS {
        if !registration.sanctioned {
            findings.push(RegistrationFinding {
                name: registration.name.to_string(),
                path: registration.path.to_string(),
                reason: "this path is outside /usr/share/toren/ and /etc/toren/ and is not on the sanctioned list in docs/architecture.md"
                    .to_string(),
                installed: false,
            });
            continue;
        }

        let registered = env.path(registration.path);
        if fs::metadata(&registered).is_err() {
            findings.push(RegistrationFinding {
                name: registration.name.to_string(),
                path: registration.path.to_string(),
                reason: "not installed; the package that should write it did not".to_string(),
                installed: false,
            });
            continue;
        }

        if registration.target.is_empty() {
            continue;
        }

        let target = env.path(registration.target);
        if fs::metadata(&target).is_err() {
            findings.push(RegistrationFinding {
                name: registration.name.to_string(),
                path: registration.path.to_string(),
                reason: format!("registered, but {} does not exist", registration.target),
                installed: true,
            });
        }
    }

    for name in shipped_units(env) {
        let path = format!("{UNIT_REGISTRATION_DIR}{name}");
        if fs::metadata(env.path(&path)).is_err() {
            findings.push(RegistrationFinding {
                name: name.clone(),
                path,
                reason: "not installed; the package that should write it did not".to_string(),
                installed: false,
            });
        }
    }

    findings
}

fn shipped_units(env: &RegistrationEnv) -> Vec<String> {
    let mut known = std::collections::HashSet::new();
    for registration in REGISTRATIONS {
        if !registration.target.is_empty() {
            if let Some(base) = Path::new(registration.target).file_name() {
                known.insert(base.to_string_lossy().into_owned());
            }
        }
    }
    let entries = match fs::read_dir(env.path("/usr/share/toren/units")) {
        Ok(entries) => entries,
        Err(_) => return Vec::new(),
    };
    let mut names = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if (name.ends_with(".service") || name.ends_with(".target")) && !known.contains(&name) {
            names.push(name);
        }
    }
    names
}

pub fn registrations() -> Vec<Registration> {
    REGISTRATIONS
        .iter()
        .map(|r| Registration {
            name: r.name.to_string(),
            path: r.path.to_string(),
            target: r.target.to_string(),
            sanctioned: r.sanctioned,
        })
        .collect()
}

pub fn exec_start_target(root: &str, unit_path: &str) -> (String, bool) {
    let path = join_root(root, unit_path);
    let Ok(data) = fs::read_to_string(&path) else {
        return (String::new(), false);
    };

    for line in data.split('\n') {
        let line = line.trim();
        let Some(value) = line.strip_prefix("ExecStart=") else {
            continue;
        };
        let value = value.trim();
        if let Some(first) = value.split_whitespace().next() {
            return (
                first
                    .trim_start_matches(['@', '-', ':', '+', '!'])
                    .to_string(),
                true,
            );
        }
    }
    (String::new(), false)
}

pub fn check_units(env: &RegistrationEnv) -> Vec<RegistrationFinding> {
    let mut findings = Vec::new();

    let mut units = Vec::new();
    for name in shipped_units(env) {
        if name.ends_with(".service") {
            units.push((name.clone(), format!("/usr/share/toren/units/{name}")));
        }
    }

    for (name, path) in units {
        let (target, found) = exec_start_target(&env.root, &path);
        if !found {
            findings.push(RegistrationFinding {
                name,
                path,
                reason: "no ExecStart= line, so there is nothing to run".to_string(),
                installed: false,
            });
            continue;
        }

        if fs::metadata(env.path(&target)).is_err() {
            findings.push(RegistrationFinding {
                name,
                path,
                reason: format!("ExecStart points at {target}, which does not exist"),
                installed: true,
            });
        }
    }

    findings.extend(check_directory(
        env,
        "shell configuration",
        "/usr/share/toren/shell",
    ));
    findings.extend(check_directory(
        env,
        "desktop shell",
        "/usr/share/toren/shell-desktop",
    ));

    findings
}

fn check_directory(env: &RegistrationEnv, name: &str, absolute: &str) -> Vec<RegistrationFinding> {
    match fs::metadata(env.path(absolute)) {
        Err(_) => vec![RegistrationFinding {
            name: name.to_string(),
            path: absolute.to_string(),
            reason: "does not exist".to_string(),
            installed: false,
        }],
        Ok(info) if !info.is_dir() => vec![RegistrationFinding {
            name: name.to_string(),
            path: absolute.to_string(),
            reason: "exists but is not a directory".to_string(),
            installed: false,
        }],
        Ok(_) => Vec::new(),
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct InterfaceFinding {
    pub interface: String,
    pub backend: String,
    pub reason: String,
}

const BACKEND_DIR: &str = "/usr/share/xdg-desktop-portal/backends";
const BACKEND_DIRS: &[&str] = &["/usr/share/xdg-desktop-portal/portals", BACKEND_DIR];

pub fn check_interfaces(env: &Env, config: Option<&Config>) -> Vec<InterfaceFinding> {
    let Some(config) = config else {
        return Vec::new();
    };

    let mut findings = Vec::new();
    let mut named = Vec::new();
    if let Some(preferred) = config.sections.get("preferred") {
        for key in preferred.keys() {
            if key.contains(".impl.portal.") {
                named.push(key.clone());
            }
        }
    }
    for section in config.sections.keys() {
        if section != "default" && section != "preferred" {
            named.push(section.clone());
        }
    }
    named.sort();
    named.dedup();

    for section in named {
        let (backend, ok) = config.backend(&section);
        if !ok || backend.is_empty() {
            continue;
        }

        let impl_name = canonical_interface(&section);

        let mut body = None;
        for dir in BACKEND_DIRS {
            let path = join_root(&env.root, dir).join(format!("{backend}.portal"));
            if let Ok(data) = fs::read_to_string(&path) {
                body = Some(data);
                break;
            }
        }
        let Some(body) = body else {
            findings.push(InterfaceFinding {
                interface: impl_name.clone(),
                backend: backend.clone(),
                reason: format!(
                    "named backend {backend:?} is not installed; nothing implements {impl_name}"
                ),
            });
            continue;
        };

        let mut matched = declares_interface(&body, &impl_name);
        if !matched && impl_name == "org.freedesktop.impl.portal.OpenURI" {
            matched = declares_interface(&body, "org.freedesktop.impl.portal.AppChooser");
        }

        if !matched {
            findings.push(InterfaceFinding {
                interface: impl_name.clone(),
                backend: backend.clone(),
                reason: format!(
                    "{backend} is installed but does not implement {impl_name}; the dispatcher finds no backend for it and exports nothing"
                ),
            });
        }
    }

    findings
}

fn canonical_interface(section: &str) -> String {
    section.replacen("org.gnome.impl.portal.", "org.freedesktop.impl.portal.", 1)
}

fn declares_interface(portal_file: &str, impl_name: &str) -> bool {
    for line in portal_file.split('\n') {
        let trimmed = line.trim();
        let Some(value) = trimmed.strip_prefix("Interfaces=") else {
            continue;
        };
        for entry in value.split(';') {
            if entry.trim() == impl_name {
                return true;
            }
        }
    }
    false
}
