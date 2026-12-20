use crate::portal::join_root;
use std::fs;
use std::path::Path;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Registration {
    pub name: String,
    pub path: String,
    pub target: String,
    pub sanctioned: bool,
}

pub(crate) const REGISTRATIONS: &[RegistrationStatic] = &[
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

pub(crate) struct RegistrationStatic {
    pub name: &'static str,
    pub path: &'static str,
    pub target: &'static str,
    pub sanctioned: bool,
}

impl RegistrationStatic {
    fn to_owned_reg(&self) -> Registration {
        Registration {
            name: self.name.to_string(),
            path: self.path.to_string(),
            target: self.target.to_string(),
            sanctioned: self.sanctioned,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct RegistrationEnv {
    pub root: String,
}

impl RegistrationEnv {
    pub(crate) fn path(&self, absolute: &str) -> std::path::PathBuf {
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
    REGISTRATIONS.iter().map(|r| r.to_owned_reg()).collect()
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
            return (first.trim_start_matches(['@', '-', ':', '+', '!']).to_string(), true);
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
