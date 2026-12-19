//! How Toren's tools drive the session's user services.
//!
//! Ported from `desktop/internal/svcmgr` (Go). In Toren OS on Void Linux, that
//! is `sv(8)` standing in front of the services seeded into `~/.config/service`
//! under turnstile's `runsvdir` / `toren-user-services`.

use std::fs;
use std::path::PathBuf;
use std::sync::Arc;

use toren_runner::{Error, Runner};

/// The service-manager family a [`Manager`] resolves operations against.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Runit,
}

impl Kind {
    /// The family's name.
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Runit => "runit",
        }
    }
}

/// Resolves session-service operations against runit.
pub struct Manager {
    pub kind: Kind,
    run: Arc<dyn Runner + Send + Sync>,
}

impl Manager {
    /// Returns a [`Manager`] for `kind`. `run` is required.
    ///
    /// # Panics
    ///
    /// Panics when `run` is `None`, because a test without a runner would reach
    /// the live session.
    pub fn new(_kind: Kind, run: Option<Arc<dyn Runner + Send + Sync>>) -> Manager {
        let run = run.expect(
            "svcmgr: new needs a runner, as a test without one would reach the live session",
        );
        Manager {
            kind: Kind::Runit,
            run,
        }
    }
}

/// Answers [`Kind::Runit`] on Toren OS.
pub fn detect() -> Kind {
    Kind::Runit
}

/// Maps legacy unit names to the runit service directory name.
fn unit_service(unit: &str) -> Option<&'static str> {
    Some(match unit {
        "toren-shell.service" => "quickshell",
        "torend.service" => "torend",
        "toren-hubd.service" => "toren-hubd",
        "toren-wallpaper.service" => "toren-wallpaper",
        "toren-idle.service" => "toren-idle",
        "toren-palette-bridge.service" => "toren-palette-bridge",
        "toren-portal.service" => "portal",
        _ => return None,
    })
}

/// Maps a unit name to its runit service directory name.
pub fn runit_service_name(unit: &str) -> String {
    if let Some(name) = unit_service(unit) {
        return name.to_string();
    }
    for suffix in [".service", ".target", ".timer", ".socket"] {
        if let Some(stripped) = unit.strip_suffix(suffix) {
            return stripped.to_string();
        }
    }
    unit.to_string()
}

/// Where a user's runit services live (`~/.config/service`).
pub fn services_dir() -> PathBuf {
    if let Ok(dir) = std::env::var("XDG_CONFIG_HOME") {
        if !dir.is_empty() {
            return PathBuf::from(dir).join("service");
        }
    }
    if let Ok(home) = std::env::var("HOME") {
        if !home.is_empty() {
            return PathBuf::from(home).join(".config").join("service");
        }
    }
    PathBuf::from(".config/service")
}

/// The path `sv(8)` must be handed for a unit's service.
pub fn svc_dir_path(unit: &str) -> PathBuf {
    services_dir().join(runit_service_name(unit))
}

/// Trims legacy unit suffixes for system services in `/var/service`.
fn systemctl_unit(unit: &str) -> String {
    for suffix in [".service", ".target", ".timer", ".socket"] {
        if let Some(stripped) = unit.strip_suffix(suffix) {
            return stripped.to_string();
        }
    }
    unit.to_string()
}

impl Manager {
    /// Reports whether a user service is running under runit.
    pub fn active(&self, unit: &str) -> bool {
        let dir = svc_dir_path(unit).to_string_lossy().into_owned();
        match self.run.run("sv", &["status", &dir]) {
            Ok(out) => first_line(&out).starts_with("run:"),
            Err(_) => false,
        }
    }

    /// Reports whether a user service survives the next login (no `down`
    /// marker).
    pub fn enabled(&self, unit: &str) -> bool {
        let dir = svc_dir_path(unit);
        match fs::metadata(&dir) {
            Ok(info) if info.is_dir() => fs::metadata(dir.join("down")).is_err(),
            _ => false,
        }
    }

    /// Enables a service (removes the `down` marker) and starts it (`sv up`).
    pub fn enable_now(&self, unit: &str) -> Result<(), Error> {
        let dir = svc_dir_path(unit);
        if fs::metadata(&dir).is_err() {
            return Err(Error::Other(format!(
                "service directory {} is not seeded",
                dir.display()
            )));
        }
        let _ = fs::remove_file(dir.join("down"));
        let dir = dir.to_string_lossy().into_owned();
        self.run.run("sv", &["up", &dir]).map(|_| ())
    }

    /// Stops a service (`sv down`) and lays the `down` marker.
    pub fn disable_now(&self, unit: &str) -> Result<(), Error> {
        let dir = svc_dir_path(unit);
        if fs::metadata(&dir).is_err() {
            return Err(Error::Other(format!(
                "service directory {} is not seeded",
                dir.display()
            )));
        }
        let dir_string = dir.to_string_lossy().into_owned();
        self.run.run("sv", &["down", &dir_string])?;
        fs::write(dir.join("down"), b"").map_err(Error::from)
    }

    /// Restarts a user service.
    pub fn restart(&self, unit: &str) -> Result<(), Error> {
        let dir = svc_dir_path(unit).to_string_lossy().into_owned();
        self.run.run("sv", &["restart", &dir]).map(|_| ())
    }

    /// Restarts a user service under runit.
    pub fn reload(&self, unit: &str) -> Result<(), Error> {
        self.restart(unit)
    }

    /// Restarts a user service under runit.
    pub fn try_reload_or_restart(&self, unit: &str) -> Result<(), Error> {
        self.restart(unit)
    }

    /// Returns one service's state as a human-readable phrase.
    pub fn summary(&self, unit: &str) -> String {
        let dir = svc_dir_path(unit);
        let dir_string = dir.to_string_lossy().into_owned();
        let out = self.run.run("sv", &["status", &dir_string]).unwrap_or_default();
        let line = first_line(&out);
        if line.is_empty() {
            if fs::metadata(dir.join("run")).is_ok() {
                return "active (running)".to_string();
            }
            return "not installed".to_string();
        }
        let service = runit_service_name(unit);
        if line.starts_with("run: ") {
            "active (running)".to_string()
        } else if line.starts_with("want: ") {
            "active (waiting)".to_string()
        } else if line.starts_with(&format!("down: {service}:")) || line.starts_with("down:") {
            "inactive".to_string()
        } else {
            "inactive".to_string()
        }
    }

    /// Returns the service's PID or an empty string.
    pub fn main_pid(&self, unit: &str) -> String {
        let dir = svc_dir_path(unit).to_string_lossy().into_owned();
        let out = match self.run.run("sv", &["status", &dir]) {
            Ok(out) => out,
            Err(_) => return String::new(),
        };
        let line = first_line(&out);
        if line.starts_with("run:") {
            if let Some((_, rest)) = line.split_once("(pid ") {
                if let Some((pid, _)) = rest.split_once(')') {
                    if !pid.is_empty() {
                        return pid.trim().to_string();
                    }
                }
            }
        }
        String::new()
    }

    /// Publishes a variable to user runit via `turnstile-update-runit-env`.
    pub fn set_user_env(&self, keyval: &str) -> Result<(), Error> {
        self.run
            .run("turnstile-update-runit-env", &[keyval])
            .map(|_| ())
    }

    /// Reports whether a system service under `/var/service` is running.
    pub fn system_active(&self, unit: &str) -> bool {
        let name = systemctl_unit(unit);
        self.run
            .run("sv", &["status", &format!("/var/service/{name}")])
            .is_ok()
    }
}

/// A program's first non-empty output line.
fn first_line(text: &str) -> String {
    for line in text.split('\n') {
        let trimmed = line.trim();
        if !trimmed.is_empty() {
            return trimmed.to_string();
        }
    }
    String::new()
}

/// Returns the argv for a power action or `None` if unsupported.
pub fn power_argv(_kind: Kind, action: &str) -> Option<Vec<String>> {
    match action {
        "reboot" => Some(vec!["loginctl".to_string(), "reboot".to_string()]),
        "poweroff" => Some(vec!["loginctl".to_string(), "poweroff".to_string()]),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::Arc;

    use toren_runner::runnertest::{Answer, Fake};
    use toren_runner::Runner;

    use super::*;

    static COUNTER: AtomicU64 = AtomicU64::new(0);

    /// A temporary directory that removes itself, without pulling in a crate.
    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> Self {
            let unique = format!(
                "toren-svcmgr-{}-{}",
                std::process::id(),
                COUNTER.fetch_add(1, Ordering::SeqCst)
            );
            let path = std::env::temp_dir().join(unique);
            fs::create_dir_all(&path).expect("temp dir");
            TempDir(path)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn fake_manager() -> (Arc<Fake>, Manager, PathBuf, TempDir) {
        let temp = TempDir::new();
        let config = temp.path().join("xdg");
        std::env::set_var("XDG_CONFIG_HOME", &config);
        let svdir = config.join("service");
        fs::create_dir_all(&svdir).expect("service dir");

        let fake = Arc::new(Fake::new());
        let run: Arc<dyn Runner + Send + Sync> = fake.clone();
        let manager = Manager::new(Kind::Runit, Some(run));
        (fake, manager, svdir, temp)
    }

    #[test]
    fn runit_service_name_maps_and_trims() {
        let cases = [
            ("toren-shell.service", "quickshell"),
            ("torend.service", "torend"),
            ("toren-palette-bridge.service", "toren-palette-bridge"),
            ("toren-session.target", "toren-session"),
            ("toren-ai-usage.timer", "toren-ai-usage"),
            ("voxtype.service", "voxtype"),
        ];
        for (unit, want) in cases {
            assert_eq!(runit_service_name(unit), want, "RunitServiceName({unit:?})");
        }
    }

    #[test]
    fn runit_verbs() {
        let (fake, manager, svdir, _temp) = fake_manager();
        let dir = svdir.join("torend");
        fs::create_dir(&dir).expect("torend dir");
        let run = format!("sv status {}", dir.display());

        // ── the answer table, unchanged order = the call order below ───────
        let up = Answer {
            stdout: "run: torend: (pid 901) 33102s\n".to_string(),
            err: None,
        };
        let down = Answer {
            stdout: "down: torend: normally up, got TERM\n".to_string(),
            err: None,
        };
        fake.on(&run, up.clone());
        fake.on(&run, up.clone());
        fake.on(&run, up.clone());
        fake.on(&run, down);

        // ── the up run: no down marker, sv says run ────────────────────────
        assert!(manager.active("torend.service"), "a run: status line is running");
        assert!(manager.enabled("torend.service"), "no down marker is enabled");
        assert_eq!(manager.main_pid("torend.service"), "901");
        assert_eq!(manager.summary("torend.service"), "active (running)");

        // ── the down run: the marker is laid, sv says down ────────────────
        fs::write(dir.join("down"), b"").expect("down marker");
        assert!(
            !manager.active("torend.service"),
            "a down: status line is not running"
        );
        assert!(
            !manager.enabled("torend.service"),
            "a down marker is disabled"
        );
        assert_eq!(manager.summary("torend.service"), "inactive");

        // EnableNow removes the marker and runs sv up.
        fake.on(&format!("sv up {}", dir.display()), Answer::default());
        manager
            .enable_now("torend.service")
            .expect("EnableNow should succeed");
        assert!(
            fs::metadata(dir.join("down")).is_err(),
            "EnableNow left the down marker in place"
        );

        // DisableNow runs sv down and lays the marker back.
        fake.on(&format!("sv down {}", dir.display()), Answer::default());
        manager
            .disable_now("torend.service")
            .expect("DisableNow should succeed");
        assert!(
            fs::metadata(dir.join("down")).is_ok(),
            "DisableNow did not lay the down marker"
        );

        fs::remove_file(dir.join("down")).expect("remove down marker");

        // Every reload-adjacent verb is the same sv restart
        let restart = format!("sv restart {}", dir.display());
        fake.on(&restart, Answer::default());
        fake.on(&restart, Answer::default());
        fake.on(&restart, Answer::default());
        manager.restart("torend.service").expect("Restart");
        manager.reload("torend.service").expect("Reload");
        manager
            .try_reload_or_restart("torend.service")
            .expect("TryReloadOrRestart");

        // An unseeded service is an error to enable and "not installed" to
        // describe
        assert!(
            manager.enable_now("ghost.service").is_err(),
            "EnableNow of an unseeded service should be an error"
        );
        assert_eq!(manager.summary("ghost.service"), "not installed");

        // A supervised dir that sv could not answer still reads from its run
        // marker
        let ghost_dir = svdir.join("ghost");
        fs::create_dir(&ghost_dir).expect("ghost dir");
        fs::write(ghost_dir.join("run"), b"").expect("run marker");
        assert_eq!(manager.summary("ghost.service"), "active (running)");

        // The envdir helper carries the variable under the runit backend.
        fake.on(
            "turnstile-update-runit-env SHELL=/usr/bin/zsh",
            Answer::default(),
        );
        manager
            .set_user_env("SHELL=/usr/bin/zsh")
            .expect("SetUserEnv");

        fake.on(
            "sv status /var/service/asusd",
            Answer {
                stdout: "run: asusd: (pid 611) 902s\n".to_string(),
                err: None,
            },
        );
        assert!(
            manager.system_active("asusd.service"),
            "a run: /var/service line is system-active"
        );
    }

    #[test]
    fn runit_power_argv() {
        assert_eq!(
            power_argv(Kind::Runit, "reboot"),
            Some(vec!["loginctl".to_string(), "reboot".to_string()])
        );
        assert_eq!(
            power_argv(Kind::Runit, "poweroff"),
            Some(vec!["loginctl".to_string(), "poweroff".to_string()])
        );
        assert_eq!(power_argv(Kind::Runit, "suspend"), None);
    }

    #[test]
    #[should_panic]
    fn new_needs_runner() {
        Manager::new(Kind::Runit, None);
    }
}
