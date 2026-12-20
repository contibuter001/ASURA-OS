use crate::interfaces::{canonical_interface, declares_interface};
use crate::portal::{check_backends, parse, required, Config};
use crate::registrations::REGISTRATIONS;
use crate::{
    check_interfaces, check_registrations, check_units, config_file, exec_start_target, resolve,
    Env, RegistrationEnv, EXPECTED_DESKTOP, SOURCE_NONE, SOURCE_SYSTEM, SOURCE_USER_CONFIG,
};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

const GOOD_CONFIG: &str = "[preferred]
default=hyprland;gtk;
org.freedesktop.impl.portal.ScreenCast=hyprland;
org.freedesktop.impl.portal.Screenshot=hyprland;
org.freedesktop.impl.portal.FileChooser=gtk;
org.freedesktop.impl.portal.OpenURI=gtk;
org.freedesktop.impl.portal.Print=gtk;
org.freedesktop.impl.portal.Secret=gnome-keyring;
org.freedesktop.impl.portal.Access=gtk;
";

const BACKEND_DIR: &str = "root/usr/share/xdg-desktop-portal/backends";

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new() -> Self {
        let n = TEMP_COUNTER.fetch_add(1, Ordering::SeqCst);
        let path = std::env::temp_dir().join(format!(
            "toren-portal-{}-{}-{}",
            std::process::id(),
            n,
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&path).unwrap();
        Self { path }
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

struct Machine {
    tmp: TempDir,
    desktop: String,
}

impl Machine {
    fn new() -> Self {
        Self {
            tmp: TempDir::new(),
            desktop: EXPECTED_DESKTOP.to_string(),
        }
    }

    fn home(&self) -> &Path {
        &self.tmp.path
    }

    fn env(&self) -> Env {
        Env {
            xdg_config_home: self.home().join(".config").to_string_lossy().into(),
            home: self.home().to_string_lossy().into(),
            current_desktop: self.desktop.clone(),
            root: self.home().join("root").to_string_lossy().into(),
        }
    }

    fn write_shipped_backends(&self) {
        self.write_backend(
            "hyprland",
            "org.freedesktop.portal.impl.portal.Hyprland",
            "org.freedesktop.impl.portal.ScreenCast;org.freedesktop.impl.portal.Screenshot;",
        );
        self.write_backend(
            "gtk",
            "org.freedesktop.portal.impl.portal.Gtk",
            "org.freedesktop.impl.portal.Access;org.freedesktop.impl.portal.FileChooser;org.freedesktop.impl.portal.OpenURI;org.freedesktop.impl.portal.Print;",
        );
        self.write_backend(
            "gnome-keyring",
            "org.freedesktop.secrets",
            "org.freedesktop.impl.portal.Secret;",
        );
    }

    fn write_backend(&self, name: &str, bus_name: &str, interfaces: &str) {
        let dir = self.home().join(BACKEND_DIR);
        fs::create_dir_all(&dir).unwrap();
        let body = format!("[portal]\nDBusName={bus_name}\nInterfaces={interfaces}\n");
        fs::write(dir.join(format!("{name}.portal")), body).unwrap();
    }

    fn write_user(&self, body: &str) {
        self.write_user_named(&config_file(&self.desktop), body);
    }

    fn write_user_named(&self, name: &str, body: &str) {
        let dir = self.home().join(".config/xdg-desktop-portal");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join(name), body).unwrap();
    }

    fn write_at(&self, relative: &str, body: &str) {
        let path = self.home().join(relative);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, body).unwrap();
    }
}

fn must_parse(body: &str) -> Config {
    parse(body).unwrap()
}

fn write_file(path: &Path, body: &str) {
    fs::write(path, body).unwrap();
}

fn mkdir_all(path: &Path) {
    fs::create_dir_all(path).unwrap();
}

const UNIT_BODY: &str = "[Unit]
Description=test

[Service]
Type=exec
ExecStart=/usr/share/toren/shell/toren-shell
";

fn installed_tree() -> (TempDir, RegistrationEnv) {
    let tmp = TempDir::new();
    let root = &tmp.path;
    for registration in REGISTRATIONS {
        mkdir_all(root.join(registration.path.trim_start_matches('/')).parent().unwrap());
        write_file(
            &root.join(registration.path.trim_start_matches('/')),
            "[Desktop Entry]\n",
        );
        if registration.target.is_empty() {
            continue;
        }
        mkdir_all(
            root.join(registration.target.trim_start_matches('/'))
                .parent()
                .unwrap(),
        );
        write_file(
            &root.join(registration.target.trim_start_matches('/')),
            UNIT_BODY,
        );
    }
    mkdir_all(&root.join("usr/share/toren/shell"));
    mkdir_all(&root.join("usr/share/toren/shell-desktop"));
    mkdir_all(&root.join("usr/share/toren/portal"));
    let env = RegistrationEnv {
        root: root.to_string_lossy().into(),
    };
    (tmp, env)
}

#[test]
fn canonical_interface_translation() {
    let got = canonical_interface("org.gnome.impl.portal.Secret");
    assert_eq!(got, "org.freedesktop.impl.portal.Secret");
    let got = canonical_interface("org.freedesktop.impl.portal.FileChooser");
    assert_eq!(got, "org.freedesktop.impl.portal.FileChooser");
}

#[test]
fn camera_is_not_a_backend_interface() {
    for want in required() {
        assert!(
            !want.section.contains("Camera"),
            "{} is in the required-backend list",
            want.section
        );
    }
    let mut found = false;
    for want in required() {
        if want.section == "org.freedesktop.impl.portal.Access" {
            found = true;
            assert_eq!(want.backend, "gtk");
        }
    }
    assert!(found, "Access is not required");
}

#[test]
fn config_file_derivation() {
    let tests = [
        ("ASURA", "asura-portals.conf"),
        ("asura", "asura-portals.conf"),
        ("ASURA", "asura-portals.conf"),
        (" ASURA ", "asura-portals.conf"),
        ("GNOME", "gnome-portals.conf"),
        ("", "-portals.conf"),
    ];
    for (desktop, want) in tests {
        assert_eq!(config_file(desktop), want, "ConfigFile({desktop:?})");
    }
}

#[test]
fn correct_session_resolves_cleanly() {
    let m = Machine::new();
    m.write_user(GOOD_CONFIG);
    m.write_shipped_backends();
    let resolution = resolve(&m.env());
    assert_eq!(resolution.source, SOURCE_USER_CONFIG);
    assert!(
        resolution.problems.is_empty(),
        "a correct machine reported problems: {:?}",
        resolution.problems
    );
    assert!(
        resolution.notices.is_empty(),
        "a correct machine reported notices: {:?}",
        resolution.notices
    );
}

#[test]
fn wrong_desktop_identity_is_the_root_cause() {
    for desktop in ["", "GNOME", "ubuntu:GNOME"] {
        let mut m = Machine::new();
        m.write_user_named(&config_file(EXPECTED_DESKTOP), GOOD_CONFIG);
        m.desktop = desktop.to_string();
        let resolution = resolve(&m.env());
        assert!(
            !resolution.problems.is_empty(),
            "desktop {desktop:?} produced no problem"
        );
        assert!(
            resolution.problems[0].contains("XDG_CURRENT_DESKTOP"),
            "desktop {desktop:?}: the first problem is not the identity: {:?}",
            resolution.problems[0]
        );
        assert!(
            resolution.source == SOURCE_SYSTEM || resolution.source == SOURCE_NONE,
            "desktop {desktop:?}: source = {:?}",
            resolution.source
        );
    }
}

#[test]
fn lowercase_identity_finds_the_file_but_is_still_wrong() {
    let mut m = Machine::new();
    m.write_user(GOOD_CONFIG);
    m.desktop = "asura".to_string();
    let resolution = resolve(&m.env());
    assert_eq!(resolution.source, SOURCE_USER_CONFIG);
    assert!(
        resolution
            .problems
            .iter()
            .any(|p| p.contains("XDG_CURRENT_DESKTOP")),
        "the wrong identity was not reported: {:?}",
        resolution.problems
    );
}

#[test]
fn stale_gnome_preference_is_named() {
    let m = Machine::new();
    m.write_user(&GOOD_CONFIG.replace("default=hyprland;gtk;", "default=gnome;"));
    let resolution = resolve(&m.env());
    let named = resolution
        .problems
        .iter()
        .filter(|p| p.contains("stale preference"))
        .count();
    assert!(
        named > 0,
        "a stale use=gnome was not named as such: {:?}",
        resolution.problems
    );
}

#[test]
fn missing_sections_are_reported() {
    let m = Machine::new();
    m.write_user("[default]\nuse=hyprland;\n");
    let resolution = resolve(&m.env());
    assert!(
        resolution.problems.len() >= 5,
        "an almost-empty configuration produced {} problem(s): {:?}",
        resolution.problems.len(),
        resolution.problems
    );
}

#[test]
fn interface_named_to_a_backend_that_cannot_serve_it() {
    let m = Machine::new();
    m.write_user(&GOOD_CONFIG.replace(
        "org.freedesktop.impl.portal.Secret=gnome-keyring;",
        "org.freedesktop.impl.portal.Secret=gtk;",
    ));
    m.write_backend(
        "hyprland",
        "org.freedesktop.portal.impl.portal.Hyprland",
        "org.freedesktop.impl.portal.ScreenCast;org.freedesktop.impl.portal.Screenshot;",
    );
    m.write_backend(
        "gtk",
        "org.freedesktop.portal.impl.portal.Gtk",
        "org.freedesktop.impl.portal.Access;org.freedesktop.impl.portal.FileChooser;org.freedesktop.impl.portal.OpenURI;org.freedesktop.impl.portal.Print;",
    );
    let resolution = resolve(&m.env());
    assert!(
        resolution.problems.iter().any(|p| p.contains("Secret")),
        "Secret named a backend that cannot serve it: {:?}",
        resolution.problems
    );
}

#[test]
fn backend_not_installed_is_reported() {
    let m = Machine::new();
    m.write_user(GOOD_CONFIG);
    let resolution = resolve(&m.env());
    assert!(
        !resolution.problems.is_empty(),
        "named backends that are not installed were not reported"
    );
    assert!(
        resolution
            .problems
            .iter()
            .any(|p| p.contains("not installed")),
        "a missing backend was not named as missing: {:?}",
        resolution.problems
    );
}

#[test]
fn backend_implementing_every_interface_is_clean() {
    let m = Machine::new();
    m.write_user(GOOD_CONFIG);
    m.write_shipped_backends();
    let findings = check_interfaces(&m.env(), Some(&must_parse(GOOD_CONFIG)));
    assert!(
        findings.is_empty(),
        "a correct configuration reported findings: {findings:?}"
    );
}

#[test]
fn interface_matching_is_not_substring() {
    let portal_file = "[portal]\nInterfaces=org.freedesktop.impl.portal.NotificationFilter;\n";
    assert!(!declares_interface(
        portal_file,
        "org.freedesktop.impl.portal.Notification"
    ));
    assert!(declares_interface(
        portal_file,
        "org.freedesktop.impl.portal.NotificationFilter"
    ));
}

#[test]
fn no_configuration_at_all() {
    let m = Machine::new();
    let resolution = resolve(&m.env());
    assert_eq!(resolution.source, SOURCE_NONE);
    assert!(!resolution.problems.is_empty());
}

#[test]
fn parse_handles_comments_and_spacing() {
    let config = parse(
        "# a comment\n; another\n\n  [preferred]  \n  default = hyprland ;\norg.freedesktop.impl.portal.Print=gtk;\n",
    )
    .unwrap();
    let (backend, ok) = config.backend("default");
    assert!(ok && backend == "hyprland", "default backend = {backend:?}, {ok}");
    let (backend, ok) = config.backend("org.freedesktop.impl.portal.Print");
    assert!(ok && backend == "gtk", "Print backend = {backend:?}, {ok}");
    let (_, ok) = config.backend("org.gnome.impl.portal.Nothing");
    assert!(!ok, "an absent section reported a backend");
}

#[test]
fn backend_trims_the_list_semicolon() {
    let config = parse("[preferred]\ndefault=hyprland;\n").unwrap();
    let (backend, _) = config.backend("default");
    assert_eq!(backend, "hyprland");
}

#[test]
fn configuration_locations() {
    struct Case {
        name: &'static str,
        write: fn(&Machine),
        want_source: &'static str,
    }
    let tests = [
        Case {
            name: "the file the package ships",
            write: |m| {
                m.write_at(
                    "root/usr/share/xdg-desktop-portal/asura-portals.conf",
                    GOOD_CONFIG,
                )
            },
            want_source: SOURCE_SYSTEM,
        },
        Case {
            name: "the file adoption writes",
            write: |m| m.write_user_named("portals.conf", GOOD_CONFIG),
            want_source: SOURCE_USER_CONFIG,
        },
        Case {
            name: "the system configuration directory",
            write: |m| m.write_at("root/etc/xdg/xdg-desktop-portal/portals.conf", GOOD_CONFIG),
            want_source: SOURCE_SYSTEM,
        },
        Case {
            name: "nothing at all",
            write: |_| {},
            want_source: SOURCE_NONE,
        },
    ];

    for tc in tests {
        let m = Machine::new();
        (tc.write)(&m);
        let resolution = resolve(&m.env());
        assert_eq!(
            resolution.source, tc.want_source,
            "{}: source = {:?}, want {:?} (path {:?})",
            tc.name, resolution.source, tc.want_source, resolution.config_path
        );
        if tc.want_source != SOURCE_NONE {
            assert!(
                resolution.config.is_some(),
                "{}: a source was reported with no configuration behind it",
                tc.name
            );
            assert!(
                !resolution.config_path.is_empty(),
                "{}: a source was reported without naming the file it came from",
                tc.name
            );
        }
        if !resolution.config_path.is_empty() {
            assert!(
                resolution
                    .config_path
                    .starts_with(m.home().to_string_lossy().as_ref()),
                "{}: read {:?}, which is outside the fixture",
                tc.name,
                resolution.config_path
            );
        }
    }
}

#[test]
fn shipped_portal_config_satisfies_the_check() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../session/asura-portals.conf");
    let body = fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let config = parse(&body).unwrap();
    let problems = check_backends(&config);
    assert!(
        problems.is_empty(),
        "session/asura-portals.conf fails doctor: {problems:?}"
    );
}

#[test]
fn preferred_group_is_read() {
    let config = parse(
        "[preferred]\ndefault=hyprland;gtk;\norg.freedesktop.impl.portal.FileChooser=gtk;\n",
    )
    .unwrap();
    let (got, ok) = config.backend("default");
    assert!(ok && got == "hyprland", "default = {got:?}, {ok}");
    let (got, ok) = config.backend("org.freedesktop.impl.portal.FileChooser");
    assert!(ok && got == "gtk", "FileChooser = {got:?}, {ok}");
}

#[test]
fn every_registration_is_sanctioned() {
    let allowed = [
        "/usr/share/wayland-sessions/toren.desktop",
        "/usr/share/xdg-desktop-portal/asura-portals.conf",
        "/usr/share/glib-2.0/schemas/org.toren.shell.gschema.xml",
        "/usr/share/glib-2.0/schemas/org.toren.desktop.gschema.xml",
    ];
    for registration in REGISTRATIONS {
        assert!(
            registration.sanctioned,
            "{} is not marked sanctioned",
            registration.path
        );
        assert!(
            allowed.contains(&registration.path),
            "{} is not on the sanctioned list in architecture.md",
            registration.path
        );
        if !registration.target.is_empty() {
            assert!(
                registration.target.starts_with("/usr/share/toren/"),
                "{} points at {}",
                registration.path,
                registration.target
            );
        }
    }
}

#[test]
fn check_registrations_passes_on_a_complete_tree() {
    let (_tmp, env) = installed_tree();
    let findings = check_registrations(&env);
    assert!(
        findings.is_empty(),
        "a complete tree reported findings: {findings:?}"
    );
}

#[test]
fn missing_registration_is_named() {
    let (_tmp, env) = installed_tree();
    fs::remove_file(Path::new(&env.root).join("usr/share/wayland-sessions/toren.desktop")).unwrap();
    let findings = check_registrations(&env);
    assert!(!findings.is_empty(), "a missing registration was not reported");
    assert!(
        !findings[0].installed,
        "a missing registration was reported as installed"
    );
    assert!(findings[0].reason.contains("not installed"));
}

#[test]
fn registration_with_missing_target_is_named() {
    let (_tmp, env) = installed_tree();
    fs::remove_file(Path::new(&env.root).join("usr/share/toren/session/asura-portals.conf")).unwrap();
    let findings = check_registrations(&env);
    let found = findings.iter().any(|finding| {
        if finding.path == "/usr/share/xdg-desktop-portal/asura-portals.conf" {
            assert!(
                finding.installed,
                "a registration whose target is missing was reported as not installed"
            );
            true
        } else {
            false
        }
    });
    assert!(
        found,
        "a registration pointing at nothing was not reported: {findings:?}"
    );
}

#[test]
fn exec_start_target_is_extracted() {
    let tmp = TempDir::new();
    let unit = tmp.path.join("x.service");
    let body = "[Unit]\nDescription=x\n\n[Service]\nType=exec\nExecStart=/usr/share/toren/shell/toren-shell\nRestart=on-failure\n";
    fs::write(&unit, body).unwrap();
    let (target, ok) = exec_start_target("", unit.to_str().unwrap());
    assert!(ok && target == "/usr/share/toren/shell/toren-shell");

    let empty = tmp.path.join("empty.service");
    fs::write(&empty, "[Unit]\nDescription=x\n").unwrap();
    let (_, ok) = exec_start_target("", empty.to_str().unwrap());
    assert!(!ok, "a unit with no ExecStart reported one");
}

#[test]
fn unit_pointing_at_nothing_is_found() {
    let (_tmp, env) = installed_tree();
    mkdir_all(&Path::new(&env.root).join("usr/share/toren/units"));
    write_file(
        &Path::new(&env.root).join("usr/share/toren/units/toren-extra.service"),
        "[Service]\nExecStart=/usr/bin/toren-extra\n",
    );
    let findings = check_units(&env);
    assert!(
        !findings.is_empty(),
        "units pointing at binaries that do not exist were not found"
    );
    for finding in findings {
        assert!(
            finding.reason.contains("does not exist"),
            "{}: reason = {:?}",
            finding.name,
            finding.reason
        );
    }
}

#[test]
fn units_pass_when_their_binaries_exist() {
    let (_tmp, env) = installed_tree();
    for binary in ["/usr/bin/quickshell", "/usr/libexec/xdg-desktop-portal"] {
        let path = Path::new(&env.root).join(binary.trim_start_matches('/'));
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, "#!/bin/sh\n").unwrap();
    }
    let findings = check_units(&env);
    assert!(
        findings.is_empty(),
        "a complete unit tree reported findings: {findings:?}"
    );
}

#[test]
fn shipped_units_beyond_the_closed_list_are_checked() {
    let (_tmp, env) = installed_tree();
    mkdir_all(&Path::new(&env.root).join("usr/share/toren/units"));
    write_file(
        &Path::new(&env.root).join("usr/share/toren/units/torend.service"),
        "[Service]\nExecStart=-/usr/bin/toren-shell daemon\n",
    );

    let mut reasons = std::collections::HashMap::<String, String>::new();
    for finding in check_registrations(&env)
        .into_iter()
        .chain(check_units(&env))
    {
        reasons
            .entry(finding.name)
            .and_modify(|s| {
                s.push_str(&finding.reason);
                s.push(';');
            })
            .or_insert_with(|| format!("{};", finding.reason));
    }
    let got = reasons.get("torend.service").cloned().unwrap_or_default();
    assert!(
        got.contains("not installed")
            && got.contains("/usr/bin/toren-shell, which does not exist"),
        "the new unit was not checked in both ways: {got:?}"
    );

    mkdir_all(&Path::new(&env.root).join("usr/lib/systemd/user"));
    write_file(
        &Path::new(&env.root).join("usr/lib/systemd/user/torend.service"),
        "[Unit]\n",
    );
    mkdir_all(&Path::new(&env.root).join("usr/bin"));
    write_file(
        &Path::new(&env.root).join("usr/bin/toren-shell"),
        "#!/bin/sh\n",
    );
    for finding in check_registrations(&env) {
        assert_ne!(finding.name, "torend.service", "a registered unit is still reported");
    }
    for finding in check_units(&env) {
        assert_ne!(
            finding.name, "torend.service",
            "a unit whose binary exists is still reported"
        );
    }
}
