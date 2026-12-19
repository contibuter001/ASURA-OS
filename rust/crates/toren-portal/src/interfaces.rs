use crate::portal::{join_root, Config, Env};
use std::fs;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct InterfaceFinding {
    pub interface: String,
    pub backend: String,
    pub reason: String,
}

const BACKEND_DIR: &str = "/usr/share/xdg-desktop-portal/backends";

const BACKEND_DIRS: &[&str] = &[
    "/usr/share/xdg-desktop-portal/portals",
    BACKEND_DIR,
];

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

pub(crate) fn canonical_interface(section: &str) -> String {
    section.replacen("org.gnome.impl.portal.", "org.freedesktop.impl.portal.", 1)
}

pub(crate) fn declares_interface(portal_file: &str, impl_name: &str) -> bool {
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
