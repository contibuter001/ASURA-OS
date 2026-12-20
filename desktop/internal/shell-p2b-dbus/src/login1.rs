//! Live logind adapters for the sleep/wake guard: delay inhibitors, session
//! lookup, the Suspend call and the signal stream `run_sleep_signals` reads.
//! The cycle logic itself lives in `sleepwake` and never touches the bus.

use crate::sleepwake::{
    select_graphical_login1_session, Login1SessionInfo, SleepDelay, SleepInhibitor,
    SleepSignal, LOGIN1_BUS, LOGIN1_INTERFACE, LOGIN1_PATH, LOGIN1_SESSION_INTERFACE,
    PROPERTIES_INTERFACE,
};
use dbus::arg::{OwnedFd, PropMap, RefArg, Variant};
use dbus::blocking::SyncConnection;
use dbus::message::MatchRule;
use dbus::Path as DbusPath;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

type AnyVariant = Variant<Box<dyn RefArg>>;

/// One system-bus connection for logind method calls.
pub struct Login1 {
    conn: SyncConnection,
    wait: Duration,
}

impl Login1 {
    pub fn connect(wait: Duration) -> Result<Arc<Self>, String> {
        let conn = SyncConnection::new_system()
            .map_err(|e| format!("connect to the system bus: {e}"))?;
        Ok(Arc::new(Self { conn, wait }))
    }

    fn get(&self, path: &str, iface: &str, name: &str) -> Result<AnyVariant, String> {
        let path = DbusPath::new(path.to_owned()).map_err(|e| e.to_string())?;
        let proxy = self.conn.with_proxy(LOGIN1_BUS, path, self.wait);
        let (v,): (AnyVariant,) = proxy
            .method_call(PROPERTIES_INTERFACE, "Get", (iface, name))
            .map_err(|e| e.to_string())?;
        Ok(v)
    }

    fn get_bool(&self, path: &str, iface: &str, name: &str) -> Result<bool, String> {
        let v = self.get(path, iface, name)?;
        v.0.as_i64()
            .map(|n| n != 0)
            .ok_or_else(|| format!("login1 {name} property is not a boolean"))
    }

    pub fn inhibit(&self, what: &str, who: &str, why: &str, mode: &str) -> Result<OwnedFd, String> {
        let proxy = self.conn.with_proxy(LOGIN1_BUS, LOGIN1_PATH, self.wait);
        let (fd,): (OwnedFd,) = proxy
            .method_call(LOGIN1_INTERFACE, "Inhibit", (what, who, why, mode))
            .map_err(|e| e.to_string())?;
        Ok(fd)
    }

    pub fn inhibit_delay_max(&self) -> Option<Duration> {
        let v = self
            .get(LOGIN1_PATH, LOGIN1_INTERFACE, "InhibitDelayMaxUSec")
            .ok()?;
        v.0.as_u64().map(Duration::from_micros)
    }

    pub fn list_sessions(&self) -> Result<Vec<Login1SessionInfo>, String> {
        let proxy = self.conn.with_proxy(LOGIN1_BUS, LOGIN1_PATH, self.wait);
        let (rows,): (Vec<(String, u32, String, String, DbusPath<'static>)>,) = proxy
            .method_call(LOGIN1_INTERFACE, "ListSessions", ())
            .map_err(|e| e.to_string())?;
        Ok(rows
            .into_iter()
            .map(|(id, uid, user, seat, path)| Login1SessionInfo {
                id,
                uid,
                user,
                seat,
                path: path.to_string(),
            })
            .collect())
    }

    /// (graphical, active) for one session object.
    pub fn inspect_session(&self, path: &str) -> Result<(bool, bool), String> {
        let ty = self.get(path, LOGIN1_SESSION_INTERFACE, "Type")?;
        let Some(ty) = ty.0.as_str().map(str::to_owned) else {
            return Ok((false, false));
        };
        let class = self.get(path, LOGIN1_SESSION_INTERFACE, "Class")?;
        let Some(class) = class.0.as_str().map(str::to_owned) else {
            return Ok((false, false));
        };
        if !crate::sleepwake::graphical_login1_user_session(&ty, &class) {
            return Ok((false, false));
        }
        let active = self.session_active(path)?;
        Ok((true, active))
    }

    pub fn session_active(&self, path: &str) -> Result<bool, String> {
        self.get_bool(path, LOGIN1_SESSION_INTERFACE, "Active")
    }

    /// This user's graphical session: (id, object path, active).
    pub fn own_graphical_session(&self) -> Result<(String, String, bool), String> {
        let sessions = self.list_sessions()?;
        let uid = unsafe { libc::getuid() };
        let env_id = std::env::var("XDG_SESSION_ID").unwrap_or_default();
        select_graphical_login1_session(uid, &env_id, &sessions, |p| self.inspect_session(p))
    }

    pub fn preparing_for_sleep(&self) -> Result<bool, String> {
        self.get_bool(LOGIN1_PATH, LOGIN1_INTERFACE, "PreparingForSleep")
    }

    pub fn suspend(&self) -> Result<(), String> {
        let proxy = self.conn.with_proxy(LOGIN1_BUS, LOGIN1_PATH, self.wait);
        proxy
            .method_call::<(), _, _, _>(LOGIN1_INTERFACE, "Suspend", (false,))
            .map_err(|e| e.to_string())
    }
}

/// A logind `sleep` inhibitor held as an fd; dropping the fd releases it.
pub struct Login1Inhibitor {
    login1: Arc<Login1>,
    fd: Mutex<Option<OwnedFd>>,
    mode: String,
    who: String,
    why: String,
}

impl Login1Inhibitor {
    pub fn new(login1: Arc<Login1>, mode: &str, who: &str, why: &str) -> Self {
        Self {
            login1,
            fd: Mutex::new(None),
            mode: mode.into(),
            who: who.into(),
            why: why.into(),
        }
    }
}

impl SleepInhibitor for Login1Inhibitor {
    fn acquire(&self, _timeout: Duration) -> Result<(), String> {
        let mut g = self.fd.lock().unwrap_or_else(|e| e.into_inner());
        if g.is_some() {
            return Ok(());
        }
        *g = Some(self.login1.inhibit("sleep", &self.who, &self.why, &self.mode)?);
        Ok(())
    }

    fn release(&self) {
        self.fd.lock().unwrap_or_else(|e| e.into_inner()).take();
    }

    fn held(&self) -> bool {
        self.fd.lock().unwrap_or_else(|e| e.into_inner()).is_some()
    }
}

/// The delay inhibitor that also tracks logind's live delay allowance.
pub struct Login1SleepDelay {
    inner: Login1Inhibitor,
    max: Mutex<Duration>,
}

impl Login1SleepDelay {
    pub fn new(login1: Arc<Login1>, who: &str, why: &str) -> Self {
        Self {
            inner: Login1Inhibitor::new(login1, "delay", who, why),
            max: Mutex::new(Duration::ZERO),
        }
    }
}

impl SleepInhibitor for Login1SleepDelay {
    fn acquire(&self, timeout: Duration) -> Result<(), String> {
        self.inner.acquire(timeout)?;
        if let Some(max) = self.inner.login1.inhibit_delay_max() {
            *self.max.lock().unwrap_or_else(|e| e.into_inner()) = max;
        }
        Ok(())
    }

    fn release(&self) {
        self.inner.release()
    }

    fn held(&self) -> bool {
        self.inner.held()
    }
}

impl SleepDelay for Login1SleepDelay {
    fn limit(&self) -> Duration {
        *self.max.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// A running signal stream. `stop` ends the reader thread; `disconnected`
/// fires if the bus connection drops.
pub struct SleepSignalStream {
    pub signals: Receiver<SleepSignal>,
    pub disconnected: Receiver<()>,
    pub stop: Arc<AtomicBool>,
}

/// Subscribe to PrepareForSleep, the session's Active changes and logind
/// owner restarts on a dedicated connection and thread.
pub fn spawn_sleep_signals(session_path: &str) -> Result<SleepSignalStream, String> {
    let (tx, rx) = mpsc::channel::<SleepSignal>();
    let (dtx, drx) = mpsc::channel::<()>();
    let (ready_tx, ready_rx) = mpsc::channel::<Result<(), String>>();
    let stop = Arc::new(AtomicBool::new(false));
    let thread_stop = stop.clone();
    let session_path = session_path.to_owned();
    thread::spawn(move || {
        let setup = || -> Result<SyncConnection, String> {
            let conn = SyncConnection::new_system()
                .map_err(|e| format!("connect to the system bus: {e}"))?;
            // The bus routes on these rules; the local dispatch compares the
            // sender literally (a unique name), so sender stays off the rules.
            let t = tx.clone();
            conn.add_match(
                MatchRule::new_signal(LOGIN1_INTERFACE, "PrepareForSleep").with_path(LOGIN1_PATH),
                move |(sleeping,): (bool,), _, _| t.send(SleepSignal::PrepareForSleep(sleeping)).is_ok(),
            )
            .map_err(|e| format!("install sleep signal match: {e}"))?;
            let t = tx.clone();
            let path = session_path.clone();
            conn.add_match(
                MatchRule::new_signal(PROPERTIES_INTERFACE, "PropertiesChanged")
                    .with_path(DbusPath::new(session_path.clone()).map_err(|e| e.to_string())?),
                move |(iface, changed, _inv): (String, PropMap, Vec<String>), _, _| {
                    if iface != LOGIN1_SESSION_INTERFACE {
                        return true;
                    }
                    let Some(active) = changed.get("Active").and_then(|v| v.0.as_i64()) else {
                        return true;
                    };
                    t.send(SleepSignal::SessionActive {
                        path: path.clone(),
                        active: active != 0,
                    })
                    .is_ok()
                },
            )
            .map_err(|e| format!("install session activity match: {e}"))?;
            let t = tx.clone();
            conn.add_match(
                MatchRule::new_signal("org.freedesktop.DBus", "NameOwnerChanged")
                    .with_path("/org/freedesktop/DBus"),
                move |(name, old_owner, new_owner): (String, String, String), _, _| {
                    if name != LOGIN1_BUS {
                        return true;
                    }
                    t.send(SleepSignal::NameOwnerChanged {
                        name,
                        old_owner,
                        new_owner,
                    })
                    .is_ok()
                },
            )
            .map_err(|e| format!("install login1 owner match: {e}"))?;
            Ok(conn)
        };
        let conn = match setup() {
            Ok(c) => {
                let _ = ready_tx.send(Ok(()));
                c
            }
            Err(e) => {
                let _ = ready_tx.send(Err(e));
                return;
            }
        };
        drop(tx);
        while !thread_stop.load(Ordering::SeqCst) {
            if conn.process(Duration::from_millis(100)).is_err() {
                let _ = dtx.send(());
                return;
            }
        }
    });
    match ready_rx.recv() {
        Ok(Ok(())) => Ok(SleepSignalStream {
            signals: rx,
            disconnected: drx,
            stop,
        }),
        Ok(Err(e)) => Err(e),
        Err(_) => Err("sleep signal thread exited".into()),
    }
}

/// Watch power-profiles-daemon's PropertiesChanged on its own connection and
/// thread, calling `on_change` for each, until `quit` is set.
pub fn watch_properties_changed(
    bus_path: &'static str,
    quit: Arc<AtomicBool>,
    on_change: impl Fn() + Send + 'static,
) -> Result<(), String> {
    let conn = SyncConnection::new_system().map_err(|e| e.to_string())?;
    let (tx, rx) = mpsc::channel::<()>();
    conn.add_match(
        MatchRule::new_signal(PROPERTIES_INTERFACE, "PropertiesChanged").with_path(bus_path),
        move |_: (), _, _| tx.send(()).is_ok(),
    )
    .map_err(|e| e.to_string())?;
    thread::spawn(move || {
        while !quit.load(Ordering::SeqCst) {
            if conn.process(Duration::from_millis(250)).is_err() {
                return;
            }
            while rx.try_recv().is_ok() {
                on_change();
            }
        }
    });
    Ok(())
}
