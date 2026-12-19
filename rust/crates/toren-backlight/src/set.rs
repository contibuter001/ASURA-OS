use std::any::Any;
use std::fs::OpenOptions;
use std::io::Write;
use std::rc::Rc;
use std::time::Duration;

use dbus::arg::Variant;
use dbus::blocking::Connection;

use crate::ddc::Ddc;
use crate::error::Error;
use crate::sysfs::{Device, CLASS_DDC};
use crate::unix::{access_writable, look_path, run_combined};

/// A Writer is one route to changing a device's raw value.
pub trait Writer {
    fn name(&self) -> &'static str;
    fn write(&self, d: &Device, raw: i32) -> Result<(), Error>;
    fn as_any(&self) -> &dyn Any;
}

/// Chain tries each writer in order and stops at the first that succeeds.
pub struct Chain {
    writers: Vec<Box<dyn Writer>>,
}

impl Chain {
    pub fn new() -> Self {
        Self {
            writers: Vec::new(),
        }
    }

    pub fn from_writers(writers: Vec<Box<dyn Writer>>) -> Self {
        Self { writers }
    }

    pub fn push(&mut self, writer: Box<dyn Writer>) {
        self.writers.push(writer);
    }

    /// Write returns the name of the route that worked. When none does, the error
    /// lists every route and why it failed, because "permission denied" with no
    /// route attached is exactly the message that cost this the hours it took to find.
    pub fn write(&self, d: &Device, raw: i32) -> Result<String, Error> {
        let mut failures = Vec::new();
        for w in &self.writers {
            match w.write(d, raw) {
                Ok(()) => return Ok(w.name().to_string()),
                Err(err) => failures.push(format!("{}: {err}", w.name())),
            }
        }
        if failures.is_empty() {
            return Err(Error::new("no way to write a brightness is configured"));
        }
        Err(Error::new(failures.join("; ")))
    }
}

impl Default for Chain {
    fn default() -> Self {
        Self::new()
    }
}

/// DefaultChain is the order the user's session should try: logind first, which
/// needs no privileges for the session's owner; brightnessctl, which covers a
/// build that has logind support of its own or a user who is in video; the
/// sysfs file itself, only if it is writable; and finally ddcutil for an
/// external monitor, which has no sysfs brightness file at all.
pub fn default_chain() -> Chain {
    Chain::from_writers(vec![
        Box::new(Logind::default()),
        Box::new(Brightnessctl),
        Box::new(Direct),
        Box::new(Ddc::default()),
    ])
}

/// logindDest is the bus name, and logindSession the object a caller reaches its
/// own session through. "auto" is the caller's session and, for a process that
/// is not in one, the user's graphical session, which is what a systemd --user
/// service such as the shell daemon needs.
pub const LOGIND_DEST: &str = "org.freedesktop.login1";
pub const LOGIND_SESSION: &str = "/org/freedesktop/login1/session/auto";
pub const LOGIND_METHOD: &str = "org.freedesktop.login1.Session.SetBrightness";
const LOGIND_TIMEOUT: Duration = Duration::from_secs(3);

/// One argument of a logind bus call. The brightness value must be a uint32:
/// logind's signature is "ssu".
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BusArg {
    Str(String),
    U32(u32),
}

/// Bus is the one call Logind makes, so a test can stand in for the system bus.
pub trait Bus {
    fn call(
        &self,
        dest: &str,
        path: &str,
        method: &str,
        args: &[BusArg],
    ) -> Result<(), Error>;
    fn close(&self);
}

/// Dial opens the bus. Nil means the real system bus.
pub type DialFn = Rc<dyn Fn() -> Result<Rc<dyn Bus>, Error>>;

struct SystemBus {
    conn: Connection,
}

impl Bus for SystemBus {
    fn call(
        &self,
        dest: &str,
        path: &str,
        method: &str,
        args: &[BusArg],
    ) -> Result<(), Error> {
        let (iface, member) = split_method(method);
        let proxy = self.conn.with_proxy(dest, path, LOGIND_TIMEOUT);
        match args {
            [BusArg::Str(class), BusArg::Str(name), BusArg::U32(value)] => proxy
                .method_call::<(), _, _, _>(iface, member, (class.as_str(), name.as_str(), *value))
                .map_err(dbus_error),
            _ => Err(Error::new("unsupported logind argument list")),
        }
    }

    fn close(&self) {
        // Dropping the connection is the dbus crate's close.
    }
}

fn split_method(method: &str) -> (&str, &str) {
    match method.rsplit_once('.') {
        Some((iface, member)) => (iface, member),
        None => ("", method),
    }
}

fn dbus_error(err: dbus::Error) -> Error {
    if let Some(name) = err.name() {
        Error::dbus(name, err.message().unwrap_or(""))
    } else {
        Error::new(err.to_string())
    }
}

/// Logind writes through systemd-logind: Session.SetBrightness(subsystem, name,
/// value). logind checks that the caller owns the session and that the device is
/// on the session's seat, then does the write as root. Nothing is installed and
/// nobody joins a group, which is the point.
#[derive(Clone, Default)]
pub struct Logind {
    pub dial: Option<DialFn>,
}

impl Logind {
    fn dial_bus(&self) -> Result<Rc<dyn Bus>, Error> {
        if let Some(dial) = &self.dial {
            return dial();
        }
        let conn = Connection::new_system().map_err(|err| {
            Error::unavailable(format!("no system bus ({err})"))
        })?;
        Ok(Rc::new(SystemBus { conn }))
    }
}

impl Writer for Logind {
    fn name(&self) -> &'static str {
        "logind"
    }

    fn write(&self, d: &Device, mut raw: i32) -> Result<(), Error> {
        if d.class == CLASS_DDC {
            return Err(Error::unavailable(
                "logind only writes sysfs backlights and LEDs",
            ));
        }
        let bus = match self.dial_bus() {
            Ok(bus) => bus,
            Err(err) if err.is_unavailable() => return Err(err),
            Err(err) => {
                return Err(Error::unavailable(format!("no system bus ({err})")));
            }
        };
        if raw < 0 {
            raw = 0;
        }
        let result = bus.call(
            LOGIND_DEST,
            LOGIND_SESSION,
            LOGIND_METHOD,
            &[
                BusArg::Str(d.class.clone()),
                BusArg::Str(d.name.clone()),
                BusArg::U32(raw as u32),
            ],
        );
        bus.close();
        explain_logind(result)
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// explainLogind turns the handful of errors logind produces into a sentence that
/// says what to do, and keeps the rest verbatim.
fn explain_logind(result: Result<(), Error>) -> Result<(), Error> {
    let Err(err) = result else {
        return Ok(());
    };
    if let Some(name) = err.dbus_name() {
        match name {
            "org.freedesktop.DBus.Error.ServiceUnknown"
            | "org.freedesktop.DBus.Error.NameHasNoOwner" => {
                return Err(Error::unavailable("systemd-logind is not running"));
            }
            "org.freedesktop.login1.NoSessionForPID" | "org.freedesktop.login1.NoSuchSession" => {
                return Err(Error::unavailable(
                    "this process is not in a login session",
                ));
            }
            "org.freedesktop.DBus.Error.AccessDenied" => {
                let body = err.dbus_body().unwrap_or("");
                return Err(Error::new(format!(
                    "logind refused (the session does not own the device's seat): {body}"
                )));
            }
            _ => {}
        }
    }
    Err(err)
}

/// Brightnessctl shells out to brightnessctl with an absolute raw value. On the
/// archive's build this is the same sysfs write the direct route does, so it only
/// helps when the user is in video or the binary carries its own logind support,
/// but it costs nothing to try and it is what a user would try by hand.
#[derive(Clone, Copy, Debug, Default)]
pub struct Brightnessctl;

impl Writer for Brightnessctl {
    fn name(&self) -> &'static str {
        "brightnessctl"
    }

    fn write(&self, d: &Device, raw: i32) -> Result<(), Error> {
        if d.class == CLASS_DDC {
            return Err(Error::unavailable(
                "brightnessctl only writes sysfs backlights",
            ));
        }
        let Some(bin) = look_path("brightnessctl") else {
            return Err(Error::unavailable("brightnessctl is not installed"));
        };
        let raw_s = raw.to_string();
        run_combined(
            &bin,
            &["-q", "-c", &d.class, "-d", &d.name, "set", &raw_s],
            Duration::from_secs(3),
        )?;
        Ok(())
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// Direct is the last resort: the sysfs attribute, if this process may write it.
#[derive(Clone, Copy, Debug, Default)]
pub struct Direct;

impl Writer for Direct {
    fn name(&self) -> &'static str {
        "sysfs"
    }

    fn write(&self, d: &Device, raw: i32) -> Result<(), Error> {
        if d.class == CLASS_DDC {
            return Err(Error::unavailable(
                "a DDC/CI monitor has no sysfs brightness file",
            ));
        }
        let path = d.file();
        if !access_writable(&path) {
            return Err(Error::unavailable(format!(
                "{path} is not writable by this user"
            )));
        }
        let mut f = OpenOptions::new()
            .write(true)
            .open(&path)
            .map_err(Error::from)?;
        f.write_all(raw.to_string().as_bytes())
            .map_err(Error::from)?;
        Ok(())
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

impl Writer for Ddc {
    fn name(&self) -> &'static str {
        Ddc::name(self)
    }

    fn write(&self, d: &Device, raw: i32) -> Result<(), Error> {
        Ddc::write(self, d, raw)
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// WritableBy names the route a write to this device would take right now, or ""
/// when none is expected to work. It makes no change: logind is probed by asking
/// it to name our session, which succeeds exactly when SetBrightness has a
/// session to act for. It is a prediction for `toren brightness list` and
/// `toren hw status`; the write is the authority.
#[allow(non_snake_case)]
pub fn WritableBy(d: &Device, c: &Chain) -> String {
    for w in &c.writers {
        if let Some(logind) = w.as_any().downcast_ref::<Logind>() {
            if d.class == CLASS_DDC {
                continue;
            }
            if logind_reachable(logind) {
                return logind.name().to_string();
            }
            continue;
        }
        if w.as_any().downcast_ref::<Brightnessctl>().is_some() {
            if d.class == CLASS_DDC {
                continue;
            }
            if look_path("brightnessctl").is_some() && access_writable(&d.file()) {
                return w.name().to_string();
            }
            continue;
        }
        if w.as_any().downcast_ref::<Direct>().is_some() {
            if d.class == CLASS_DDC {
                continue;
            }
            if access_writable(&d.file()) {
                return w.name().to_string();
            }
            continue;
        }
        if let Some(ddc) = w.as_any().downcast_ref::<Ddc>() {
            if d.class != CLASS_DDC || d.bus <= 0 {
                continue;
            }
            if ddc.run.is_some() {
                return ddc.name().to_string();
            }
            if look_path("ddcutil").is_some() {
                return ddc.name().to_string();
            }
        }
    }
    String::new()
}

fn logind_reachable(l: &Logind) -> bool {
    if l.dial.is_some() {
        // A caller that injected a bus is testing; assume it can reach logind.
        return true;
    }
    let Ok(conn) = Connection::new_system() else {
        return false;
    };
    let proxy = conn.with_proxy(LOGIND_DEST, LOGIND_SESSION, LOGIND_TIMEOUT);
    proxy
        .method_call::<(Variant<bool>,), _, _, _>(
            "org.freedesktop.DBus.Properties",
            "Get",
            ("org.freedesktop.login1.Session", "Active"),
        )
        .is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sysfs::{CLASS_BACKLIGHT, CLASS_LEDS, KIND_KEYBOARD, KIND_PANEL};
    use crate::test_support::{dialer, f15, fake_brightnessctl, path_lock, FakeBus, Tree};
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::path::Path;
    use std::rc::Rc;

    #[test]
    fn logind_is_asked_to_write_for_the_session() {
        let bus = FakeBus::new();
        Logind {
            dial: Some(dialer(bus.clone())),
        }
        .write(&f15(), 40000)
        .expect("write");

        let calls = bus.calls.borrow();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].dest, "org.freedesktop.login1");
        assert_eq!(calls[0].path, "/org/freedesktop/login1/session/auto");
        assert_eq!(
            calls[0].method,
            "org.freedesktop.login1.Session.SetBrightness"
        );
        // The value must be a uint32: logind's signature is "ssu".
        assert_eq!(
            calls[0].args,
            vec![
                BusArg::Str("backlight".into()),
                BusArg::Str("intel_backlight".into()),
                BusArg::U32(40000),
            ]
        );
        assert!(*bus.closed.borrow(), "the bus connection was left open");
    }

    #[test]
    fn logind_writes_a_keyboard_through_the_leds_subsystem() {
        let bus = FakeBus::new();
        let kbd = Device {
            class: CLASS_LEDS.to_string(),
            name: "asus::kbd_backlight".to_string(),
            kind: KIND_KEYBOARD.to_string(),
            brightness: 1,
            max: 3,
            ..Device::default()
        };
        Logind {
            dial: Some(dialer(bus.clone())),
        }
        .write(&kbd, 2)
        .expect("write");
        assert_eq!(
            bus.calls.borrow()[0].args,
            vec![
                BusArg::Str("leds".into()),
                BusArg::Str("asus::kbd_backlight".into()),
                BusArg::U32(2),
            ]
        );
    }

    #[test]
    fn logind_errors_say_something_useful() {
        let cases = [
            (
                "logind is not running",
                Error::dbus("org.freedesktop.DBus.Error.ServiceUnknown", ""),
                true,
                "logind is not running",
            ),
            (
                "no owner",
                Error::dbus("org.freedesktop.DBus.Error.NameHasNoOwner", ""),
                true,
                "logind is not running",
            ),
            (
                "not in a session",
                Error::dbus("org.freedesktop.login1.NoSessionForPID", ""),
                true,
                "not in a login session",
            ),
            (
                "wrong seat",
                Error::dbus(
                    "org.freedesktop.DBus.Error.AccessDenied",
                    "Only owner of session may change brightness.",
                ),
                false,
                "refused",
            ),
            ("anything else", Error::new("boom"), false, "boom"),
        ];
        for (name, err, unavailable, contains) in cases {
            let bus = FakeBus::new();
            *bus.err.borrow_mut() = Some(err);
            let got = Logind {
                dial: Some(dialer(bus)),
            }
            .write(&f15(), 1000)
            .expect_err(name);
            assert!(
                got.to_string().contains(contains),
                "{name}: error = {got}, want it to contain {contains:?}"
            );
            assert_eq!(
                got.is_unavailable(),
                unavailable,
                "{name}: Is(ErrUnavailable) = {}, want {unavailable}",
                got.is_unavailable()
            );
        }
    }

    #[test]
    fn logind_with_no_bus_is_unavailable() {
        let err = Logind {
            dial: Some(Rc::new(|| Err(Error::new("no socket")))),
        }
        .write(&f15(), 1)
        .unwrap_err();
        assert!(
            err.is_unavailable(),
            "error = {err}, want ErrUnavailable"
        );
    }

    #[test]
    fn direct_writes_a_writable_attribute() {
        let f = Tree::new();
        let dir = f.backlight("intel_backlight", 100, 1000);
        let d = Device {
            class: CLASS_BACKLIGHT.to_string(),
            name: "intel_backlight".to_string(),
            kind: KIND_PANEL.to_string(),
            max: 1000,
            dir: dir.clone(),
            ..Device::default()
        };

        Direct.write(&d, 640).expect("write");
        let raw = fs::read_to_string(Path::new(&dir).join("brightness")).unwrap();
        assert_eq!(raw.trim(), "640", "brightness = {raw:?}, want 640");
    }

    #[test]
    fn direct_on_a_read_only_attribute_is_unavailable() {
        if unsafe { libc::geteuid() } == 0 {
            eprintln!("root can write a read-only file");
            return;
        }
        let f = Tree::new();
        let dir = f.backlight("intel_backlight", 100, 1000);
        let brightness = Path::new(&dir).join("brightness");
        let mut perms = fs::metadata(&brightness).unwrap().permissions();
        perms.set_mode(0o444);
        fs::set_permissions(&brightness, perms).unwrap();
        let d = Device {
            class: CLASS_BACKLIGHT.to_string(),
            name: "intel_backlight".to_string(),
            kind: KIND_PANEL.to_string(),
            max: 1000,
            dir: dir.clone(),
            ..Device::default()
        };

        let err = Direct.write(&d, 640).unwrap_err();
        assert!(
            err.is_unavailable(),
            "error = {err}, want ErrUnavailable"
        );
        assert!(
            err.to_string().contains("brightness"),
            "the error does not name the file: {err}"
        );
    }

    #[test]
    fn brightnessctl_gets_an_absolute_raw_value() {
        let _guard = path_lock();
        let record = fake_brightnessctl(0);
        Brightnessctl.write(&f15(), 31944).expect("write");
        let raw = fs::read_to_string(&record).unwrap();
        let got: Vec<&str> = raw.split_whitespace().collect();
        let want = [
            "-q",
            "-c",
            "backlight",
            "-d",
            "intel_backlight",
            "set",
            "31944",
        ];
        assert_eq!(got, want, "argv = {got:?}, want {want:?}");
    }

    #[test]
    fn brightnessctl_refusal_carries_its_own_message() {
        let _guard = path_lock();
        fake_brightnessctl(1);
        let err = Brightnessctl.write(&f15(), 100).unwrap_err();
        assert!(
            err.to_string().contains("Permission denied"),
            "error = {err}"
        );
        assert!(
            !err.is_unavailable(),
            "a refusal is not unavailability: brightnessctl ran and was told no"
        );
    }

    #[test]
    fn brightnessctl_missing_is_unavailable() {
        let _guard = path_lock();
        let dir = Tree::new();
        std::env::set_var("PATH", &dir.root);
        let err = Brightnessctl.write(&f15(), 100).unwrap_err();
        assert!(
            err.is_unavailable(),
            "error = {err}, want ErrUnavailable"
        );
    }

    struct Stub {
        name: &'static str,
        err: Option<Error>,
        hits: Rc<std::cell::RefCell<Vec<String>>>,
    }

    impl Writer for Stub {
        fn name(&self) -> &'static str {
            self.name
        }
        fn write(&self, _d: &Device, _raw: i32) -> Result<(), Error> {
            self.hits.borrow_mut().push(self.name.to_string());
            match &self.err {
                Some(err) => Err(err.clone()),
                None => Ok(()),
            }
        }
        fn as_any(&self) -> &dyn Any {
            self
        }
    }

    #[test]
    fn chain_stops_at_the_first_route_that_works() {
        let hits = Rc::new(std::cell::RefCell::new(Vec::new()));
        let chain = Chain::from_writers(vec![
            Box::new(Stub {
                name: "logind",
                err: Some(Error::new("no session")),
                hits: hits.clone(),
            }),
            Box::new(Stub {
                name: "brightnessctl",
                err: None,
                hits: hits.clone(),
            }),
            Box::new(Stub {
                name: "sysfs",
                err: None,
                hits: hits.clone(),
            }),
        ]);
        let route = chain.write(&f15(), 1).expect("write");
        assert_eq!(route, "brightnessctl");
        assert_eq!(*hits.borrow(), vec!["logind", "brightnessctl"]);
    }

    #[test]
    fn chain_failure_names_every_route() {
        let hits = Rc::new(std::cell::RefCell::new(Vec::new()));
        let chain = Chain::from_writers(vec![
            Box::new(Stub {
                name: "logind",
                err: Some(Error::new("not in a login session")),
                hits: hits.clone(),
            }),
            Box::new(Stub {
                name: "sysfs",
                err: Some(Error::new("not writable")),
                hits: hits.clone(),
            }),
        ]);
        let err = chain.write(&f15(), 1).unwrap_err();
        for want in ["logind: not in a login session", "sysfs: not writable"] {
            assert!(
                err.to_string().contains(want),
                "error {err:?} lacks {want:?}"
            );
        }
        assert!(
            Chain::new().write(&f15(), 1).is_err(),
            "an empty chain reported success"
        );
    }

    #[test]
    fn writable_by_names_the_route_without_writing() {
        let _guard = path_lock();
        let f = Tree::new();
        let dir = f.backlight("intel_backlight", 100, 1000);
        let d = Device {
            class: CLASS_BACKLIGHT.to_string(),
            name: "intel_backlight".to_string(),
            kind: KIND_PANEL.to_string(),
            max: 1000,
            dir: dir.clone(),
            ..Device::default()
        };
        let empty = Tree::new();
        std::env::set_var("PATH", &empty.root); // no brightnessctl

        let chain = Chain::from_writers(vec![
            Box::new(Logind {
                dial: Some(dialer(FakeBus::new())),
            }),
            Box::new(Direct),
        ]);
        assert_eq!(WritableBy(&d, &chain), "logind", "with a bus");

        let chain = Chain::from_writers(vec![Box::new(Brightnessctl), Box::new(Direct)]);
        assert_eq!(WritableBy(&d, &chain), "sysfs", "sysfs only");

        if unsafe { libc::geteuid() } != 0 {
            let brightness = Path::new(&dir).join("brightness");
            let mut perms = fs::metadata(&brightness).unwrap().permissions();
            perms.set_mode(0o444);
            fs::set_permissions(&brightness, perms).unwrap();
            let chain = Chain::from_writers(vec![Box::new(Brightnessctl), Box::new(Direct)]);
            assert_eq!(
                WritableBy(&d, &chain),
                "",
                "read-only and nothing else"
            );
        }

        let raw = fs::read_to_string(Path::new(&dir).join("brightness")).unwrap();
        assert_eq!(
            raw.trim(),
            "100",
            "a prediction changed the brightness to {raw:?}"
        );
    }
}
