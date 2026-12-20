//! login1 sleep/wake guard.
//!
//! Holds delay inhibitors, locks the session before suspend, and reasserts
//! output power after wake. Inhibitors, session inspection, the locker, and
//! output-power actions are injectable so tests never touch logind or the
//! live compositor.

use std::collections::HashMap;
use std::env;
use std::fs::{self, File, OpenOptions};
use std::os::unix::io::AsRawFd;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, RwLock};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

pub const LOGIN1_BUS: &str = "org.freedesktop.login1";
pub const LOGIN1_PATH: &str = "/org/freedesktop/login1";
pub const LOGIN1_INTERFACE: &str = "org.freedesktop.login1.Manager";
pub const LOGIN1_SESSION_INTERFACE: &str = "org.freedesktop.login1.Session";
pub const PROPERTIES_INTERFACE: &str = "org.freedesktop.DBus.Properties";

pub const WAKE_HOLD: Duration = Duration::from_secs(15);
pub const WAKE_STEP: Duration = Duration::from_secs(1);
pub const WAKE_ACTION_WAIT: Duration = Duration::from_millis(750);
pub const SLEEP_GUARD_RETRY: Duration = Duration::from_secs(2);
pub const LOGIN1_CALL_WAIT: Duration = Duration::from_secs(2);
pub const SLEEP_RECONNECT_STEP: Duration = Duration::from_millis(100);
pub const DEFAULT_LOCK_WAIT: Duration = Duration::from_secs(3);

pub const ERR_LOGIN1_OWNER_RESTART: &str = "login1 D-Bus owner changed";
pub const ERR_LOGIN1_SIGNAL_LOST: &str = "login1 signal stream ended";

static LOCK_WAIT_MS: AtomicU64 = AtomicU64::new(3000);

pub fn lock_wait() -> Duration {
    Duration::from_millis(LOCK_WAIT_MS.load(Ordering::SeqCst))
}

pub fn set_lock_wait(d: Duration) {
    LOCK_WAIT_MS.store(d.as_millis() as u64, Ordering::SeqCst);
}

/// Injectable sleep inhibitor (delay or hard block).
pub trait SleepInhibitor: Send + Sync {
    fn acquire(&self, timeout: Duration) -> Result<(), String>;
    fn release(&self);
    fn held(&self) -> bool;
}

pub trait SleepDelay: SleepInhibitor {
    fn limit(&self) -> Duration;
}

pub fn lock_budget(limit: Duration) -> Duration {
    if limit.is_zero() {
        return lock_wait();
    }
    let mut headroom = limit / 5;
    if headroom < Duration::from_secs(1) {
        headroom = Duration::from_secs(1);
    }
    if headroom > limit / 2 {
        headroom = limit / 2;
    }
    let mut budget = limit.saturating_sub(headroom);
    if budget > Duration::from_secs(12) {
        budget = Duration::from_secs(12);
    }
    budget
}

pub fn valid_session_id(id: &str) -> bool {
    if id.is_empty() {
        return false;
    }
    id.chars().all(|r| {
        r.is_ascii_alphanumeric() || r == '_' || r == '.' || r == '-'
    })
}

pub fn valid_suspend_token(token: &str) -> bool {
    if token.is_empty() || token.len() > 96 {
        return false;
    }
    token
        .chars()
        .all(|r| r.is_ascii_alphanumeric() || r == '-' || r == '_' || r == '.')
}

pub fn graphical_login1_user_session(session_type: &str, session_class: &str) -> bool {
    session_type == "wayland" && (session_class == "user" || session_class == "user-early")
}

#[derive(Clone, Debug, Default)]
pub struct Login1SessionInfo {
    pub id: String,
    pub uid: u32,
    pub user: String,
    pub seat: String,
    pub path: String,
}

pub fn select_graphical_login1_session<F>(
    uid: u32,
    env_session_id: &str,
    sessions: &[Login1SessionInfo],
    mut inspect: F,
) -> Result<(String, String, bool), String>
where
    F: FnMut(&str) -> Result<(bool, bool), String>,
{
    if !env_session_id.is_empty() {
        if !valid_session_id(env_session_id) {
            return Err(format!("invalid XDG_SESSION_ID {env_session_id:?}"));
        }
        for session in sessions {
            if session.id != env_session_id {
                continue;
            }
            if session.uid != uid {
                return Err(format!(
                    "XDG_SESSION_ID {env_session_id} belongs to uid {}",
                    session.uid
                ));
            }
            let (graphical, active) = inspect(&session.path)
                .map_err(|e| format!("inspect XDG_SESSION_ID {env_session_id}: {e}"))?;
            if graphical {
                return Ok((env_session_id.to_owned(), session.path.clone(), active));
            }
            break;
        }
    }
    let mut inactive: Option<&Login1SessionInfo> = None;
    for session in sessions {
        if session.uid != uid || !valid_session_id(&session.id) {
            continue;
        }
        let Ok((graphical, active)) = inspect(&session.path) else {
            continue;
        };
        if !graphical {
            continue;
        }
        if active {
            return Ok((session.id.clone(), session.path.clone(), true));
        }
        if inactive.is_none() {
            inactive = Some(session);
        }
    }
    if let Some(session) = inactive {
        return Ok((session.id.clone(), session.path.clone(), false));
    }
    Err(format!("no login1 graphical session for uid {uid}"))
}

#[derive(Clone, Debug)]
pub enum SleepSignal {
    PrepareForSleep(bool),
    SessionActive { path: String, active: bool },
    NameOwnerChanged {
        name: String,
        old_owner: String,
        new_owner: String,
    },
    Other,
}

pub fn login1_owner_changed(sig: &SleepSignal) -> bool {
    matches!(
        sig,
        SleepSignal::NameOwnerChanged { name, old_owner, new_owner }
            if name == LOGIN1_BUS && old_owner != new_owner
    )
}

pub fn session_active_change(sig: &SleepSignal, path: &str) -> Option<bool> {
    match sig {
        SleepSignal::SessionActive { path: p, active } if p == path => Some(*active),
        _ => None,
    }
}

type LockFn = Arc<dyn Fn(SystemTime) -> Result<(), String> + Send + Sync>;
type WakeFn = Arc<dyn Fn(Arc<AtomicBool>) + Send + Sync>;
type SuspendFn = Arc<dyn Fn() -> Result<(), String> + Send + Sync>;
type ActiveFn = Arc<dyn Fn() -> Result<bool, String> + Send + Sync>;
type OffsetFn = Arc<dyn Fn() -> Duration + Send + Sync>;
type NowFn = Arc<dyn Fn() -> SystemTime + Send + Sync>;
type LogFn = Arc<dyn Fn(&str) + Send + Sync>;

pub struct SleepCycle {
    pub delay: Arc<dyn SleepDelay>,
    pub block: Arc<dyn SleepInhibitor>,
    pub lock: LockFn,
    pub wake: Option<WakeFn>,
    pub lighting: Option<WakeFn>,
    pub suspend: Option<SuspendFn>,
    pub active_check: Option<ActiveFn>,
    pub suspend_offset: Option<OffsetFn>,
    pub now: NowFn,
    pub logf: LogFn,
    pub retry_protect: Option<Sender<()>>,
    pub retry_needed: Arc<AtomicBool>,
    pub disconnected: Option<Mutex<Receiver<()>>>,
    pub session_path: String,
    active_mu: RwLock<ActiveState>,
    suspend_mu: Mutex<()>,
    wake_mu: Mutex<Option<Arc<AtomicBool>>>,
}

#[derive(Default)]
struct ActiveState {
    session_bound: bool,
    active: bool,
    inactive_secured: bool,
    sleeping: bool,
    last_wake_offset: Duration,
}

impl SleepCycle {
    pub fn new(delay: Arc<dyn SleepDelay>, block: Arc<dyn SleepInhibitor>) -> Self {
        Self {
            delay,
            block,
            lock: Arc::new(|_| Ok(())),
            wake: None,
            lighting: None,
            suspend: None,
            active_check: None,
            suspend_offset: None,
            now: Arc::new(SystemTime::now),
            logf: Arc::new(|_| {}),
            retry_protect: None,
            retry_needed: Arc::new(AtomicBool::new(false)),
            disconnected: None,
            session_path: String::new(),
            active_mu: RwLock::new(ActiveState::default()),
            suspend_mu: Mutex::new(()),
            wake_mu: Mutex::new(None),
        }
    }

    pub fn session_active(&self) -> bool {
        let g = self.active_mu.read().unwrap();
        !g.session_bound || g.active
    }

    pub fn set_session_active(&self, active: bool) {
        {
            let mut g = self.active_mu.write().unwrap();
            let changed = !g.session_bound || g.active != active;
            g.session_bound = true;
            g.active = active;
            if active || changed {
                g.inactive_secured = false;
            }
        }
        if !active {
            self.stop_wake();
        }
    }

    pub fn inactive_session_secured(&self) -> bool {
        let g = self.active_mu.read().unwrap();
        g.session_bound && !g.active && g.inactive_secured
    }

    pub fn set_sleeping(&self, sleeping: bool) {
        self.active_mu.write().unwrap().sleeping = sleeping;
    }

    pub fn sleep_in_progress(&self) -> bool {
        self.active_mu.read().unwrap().sleeping
    }

    pub fn mark_wake_offset(&self) {
        let Some(offset) = &self.suspend_offset else {
            return;
        };
        self.active_mu.write().unwrap().last_wake_offset = offset();
    }

    pub fn suspend_since_last_wake(&self) -> bool {
        let Some(offset) = &self.suspend_offset else {
            return false;
        };
        let current = offset();
        let previous = self.active_mu.read().unwrap().last_wake_offset;
        current.saturating_sub(previous) > Duration::from_millis(20)
    }

    pub fn stop_wake(&self) {
        if let Some(flag) = self.wake_mu.lock().unwrap().take() {
            flag.store(true, Ordering::SeqCst);
        }
    }

    pub fn start_wake(&self) {
        self.stop_wake();
        let cancel = Arc::new(AtomicBool::new(false));
        *self.wake_mu.lock().unwrap() = Some(Arc::clone(&cancel));
        if let Some(wake) = &self.wake {
            let wake = Arc::clone(wake);
            let cancel = Arc::clone(&cancel);
            thread::spawn(move || wake(cancel));
        }
        if let Some(lighting) = &self.lighting {
            let lighting = Arc::clone(lighting);
            thread::spawn(move || lighting(cancel));
        }
    }

    pub fn confirm_session_active(&self) -> Result<(), String> {
        if !self.session_active() {
            return Err("graphical session is not active".into());
        }
        let Some(check) = &self.active_check else {
            return Ok(());
        };
        let active = check().map_err(|e| format!("read graphical session state: {e}"))?;
        if !active {
            self.set_session_active(false);
            return Err("graphical session is not active".into());
        }
        Ok(())
    }

    pub fn protected(&self) -> bool {
        self.block.held() && self.delay.held()
    }

    pub fn ready(&self) -> bool {
        if self.session_active() {
            self.protected()
        } else {
            self.delay.held() && !self.block.held() && self.inactive_session_secured()
        }
    }

    pub fn protect(&self) -> bool {
        let _g = self.suspend_mu.lock().unwrap();
        self.protect_locked()
    }

    fn protect_locked(&self) -> bool {
        let active = self.session_active();
        if let Err(err) = self.block.acquire(LOGIN1_CALL_WAIT) {
            (self.logf)(&format!(
                "toren-shell: sleep block inhibitor unavailable: {err}"
            ));
            return false;
        }
        if let Err(err) = self.delay.acquire(LOGIN1_CALL_WAIT) {
            (self.logf)(&format!(
                "toren-shell: sleep delay inhibitor unavailable: {err}"
            ));
            return false;
        }
        if self.session_active() != active {
            return self.protect_locked();
        }
        if active {
            return self.protected();
        }
        let deadline = (self.now)() + lock_budget(self.delay.limit());
        if let Err(err) = (self.lock)(deadline) {
            (self.logf)(&format!(
                "toren-shell: inactive session lock is not compositor-secure; retaining sleep block: {err}"
            ));
            return false;
        }
        {
            let mut g = self.active_mu.write().unwrap();
            if !g.session_bound || g.active {
                drop(g);
                return self.protect_locked();
            }
            g.inactive_secured = true;
        }
        self.block.release();
        self.ready()
    }

    pub fn request_protection_retry(&self) {
        self.retry_needed.store(true, Ordering::SeqCst);
        if let Some(tx) = &self.retry_protect {
            let _ = tx.send(());
        }
    }

    pub fn handle(&self, sleeping: bool) -> bool {
        let _g = self.suspend_mu.lock().unwrap();
        self.handle_locked(sleeping)
    }

    fn handle_locked(&self, sleeping: bool) -> bool {
        if sleeping {
            self.stop_wake();
            self.set_sleeping(true);
            let deadline = (self.now)() + lock_budget(self.delay.limit());
            if let Err(err) = (self.lock)(deadline) {
                if let Err(block_err) = self.block.acquire(LOGIN1_CALL_WAIT) {
                    (self.logf)(&format!(
                        "toren-shell: suspend lock was not compositor-secure and sleep block recovery failed: {err} (block: {block_err})"
                    ));
                } else {
                    (self.logf)(&format!(
                        "toren-shell: suspend lock was not compositor-secure; retaining delay and block inhibitors: {err}"
                    ));
                }
                return false;
            }
            self.delay.release();
            self.block.release();
            (self.logf)("toren-shell: suspend lock is compositor-secure");
            return true;
        }
        self.set_sleeping(false);
        self.mark_wake_offset();
        if self.session_active() {
            self.start_wake();
        } else {
            self.stop_wake();
        }
        self.protect_locked()
    }

    pub fn request_suspend(&self) -> Result<(), String> {
        self.request_suspend_cancelled(&AtomicBool::new(false))
    }

    pub fn request_suspend_cancelled(&self, cancelled: &AtomicBool) -> Result<(), String> {
        let _g = self.suspend_mu.lock().unwrap();
        if cancelled.load(Ordering::SeqCst) {
            return Err("cancelled".into());
        }
        if !self.session_active() {
            return Err("graphical session is not active".into());
        }
        if !self.protected() {
            return Err("sleep guard is not ready".into());
        }
        let deadline = (self.now)() + lock_budget(self.delay.limit());
        if let Err(err) = (self.lock)(deadline) {
            return Err(format!("session lock is not compositor-secure: {err}"));
        }
        if cancelled.load(Ordering::SeqCst) {
            return Err("cancelled".into());
        }
        if !self.protected() {
            return Err("sleep protection was lost while locking".into());
        }
        self.confirm_session_active()?;
        if cancelled.load(Ordering::SeqCst) {
            return Err("cancelled".into());
        }
        self.block.release();
        let suspend = self
            .suspend
            .as_ref()
            .ok_or_else(|| "suspend callback missing".to_string())?;
        if let Err(err) = suspend() {
            if !self.protect_locked() {
                (self.logf)("toren-shell: suspend failed and sleep protection could not be restored");
                self.request_protection_retry();
            }
            return Err(format!("request suspend: {err}"));
        }
        Ok(())
    }
}

pub fn run_sleep_signals(
    sigs: &Receiver<SleepSignal>,
    quit: &Receiver<()>,
    cycle: &SleepCycle,
    initial_protected: bool,
    retry_after: Duration,
) -> Result<(), String> {
    let mut retry_at: Option<Instant> = None;
    if !initial_protected {
        retry_at = Some(Instant::now() + retry_after);
    }
    loop {
        if let Some(disconnected) = &cycle.disconnected {
            if let Ok(rx) = disconnected.lock() {
                match rx.try_recv() {
                    Ok(()) | Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                        return Err(ERR_LOGIN1_SIGNAL_LOST.into());
                    }
                    Err(std::sync::mpsc::TryRecvError::Empty) => {}
                }
            }
        }
        if quit.try_recv().is_ok() {
            return Ok(());
        }
        if cycle.retry_needed.swap(false, Ordering::SeqCst) && retry_at.is_none() {
            retry_at = Some(Instant::now() + retry_after);
        }
        if let Some(at) = retry_at {
            if Instant::now() >= at {
                if !cycle.protect() {
                    retry_at = Some(Instant::now() + retry_after);
                    continue;
                }
                (cycle.logf)("toren-shell: sleep protection restored");
                retry_at = None;
            }
        }
        match sigs.recv_timeout(Duration::from_millis(5)) {
            Ok(sig) => {
                if login1_owner_changed(&sig) {
                    cycle.delay.release();
                    cycle.block.release();
                    return Err(ERR_LOGIN1_OWNER_RESTART.into());
                }
                if let Some(active) = session_active_change(&sig, &cycle.session_path) {
                    cycle.set_session_active(active);
                    if cycle.protect() {
                        retry_at = None;
                    } else {
                        retry_at = Some(Instant::now() + retry_after);
                    }
                    continue;
                }
                if let SleepSignal::PrepareForSleep(sleeping) = sig {
                    if sleeping {
                        retry_at = None;
                        cycle.handle(true);
                        continue;
                    }
                    if cycle.handle(false) {
                        retry_at = None;
                    } else {
                        retry_at = Some(Instant::now() + retry_after);
                    }
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => {
                return Err(ERR_LOGIN1_SIGNAL_LOST.into());
            }
        }
    }
}

pub fn sleep_ready_reply(cycle: Option<&SleepCycle>, args: &[&str]) -> String {
    if !args.is_empty() {
        return "err sleep-ready: takes no arguments".into();
    }
    match cycle {
        Some(c) if c.ready() => "ok".into(),
        _ => "err sleep-ready: guard is not ready".into(),
    }
}

/// Suspend-request registry matching the daemon's token map.
pub struct SuspendRegistry {
    inner: Mutex<HashMap<String, Option<Arc<AtomicBool>>>>,
}

impl SuspendRegistry {
    pub fn new() -> Self {
        Self {
            inner: Mutex::new(HashMap::new()),
        }
    }

    pub fn start(&self, token: &str) -> Result<Arc<AtomicBool>, String> {
        if !valid_suspend_token(token) {
            return Err("invalid transaction token".into());
        }
        let mut g = self.inner.lock().unwrap();
        if let Some(pending) = g.get(token) {
            if pending.is_none() {
                g.remove(token);
                return Err("cancelled".into());
            }
            return Err("transaction is already active".into());
        }
        let flag = Arc::new(AtomicBool::new(false));
        g.insert(token.to_owned(), Some(Arc::clone(&flag)));
        Ok(flag)
    }

    pub fn finish(&self, token: &str, request: &Arc<AtomicBool>) {
        let mut g = self.inner.lock().unwrap();
        if let Some(Some(current)) = g.get(token) {
            if Arc::ptr_eq(current, request) {
                g.remove(token);
            }
        }
        request.store(true, Ordering::SeqCst);
    }

    pub fn cancel(&self, token: &str) -> Result<(), String> {
        if !valid_suspend_token(token) {
            return Err("invalid transaction token".into());
        }
        let mut g = self.inner.lock().unwrap();
        if let Some(pending) = g.get(token) {
            if let Some(flag) = pending {
                flag.store(true, Ordering::SeqCst);
            }
            return Ok(());
        }
        g.insert(token.to_owned(), None);
        Ok(())
    }
}

impl Default for SuspendRegistry {
    fn default() -> Self {
        Self::new()
    }
}

pub fn output_state_paths(runtime_dir: &Path) -> (PathBuf, PathBuf) {
    let dir = runtime_dir.join("toren-idle-output");
    (dir.join("lock"), dir.join("generation"))
}

pub fn with_output_state_lock<T, F>(runtime_dir: &Path, f: F) -> Result<T, String>
where
    F: FnOnce(&Path) -> Result<T, String>,
{
    let (lock_path, generation_path) = output_state_paths(runtime_dir);
    fs::create_dir_all(lock_path.parent().unwrap()).map_err(|e| e.to_string())?;
    let lock_file = OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .open(&lock_path)
        .map_err(|e| e.to_string())?;
    flock_exclusive(&lock_file)?;
    let result = f(&generation_path);
    let _ = flock_unlock(&lock_file);
    result
}

fn flock_exclusive(file: &File) -> Result<(), String> {
    let rc = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX) };
    if rc == 0 {
        Ok(())
    } else {
        Err("flock failed".into())
    }
}

fn flock_unlock(file: &File) -> Result<(), String> {
    let rc = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_UN) };
    if rc == 0 {
        Ok(())
    } else {
        Err("flock unlock failed".into())
    }
}

pub fn read_output_generation(path: &Path) -> String {
    fs::read_to_string(path)
        .map(|s| s.trim().to_string())
        .unwrap_or_default()
}

pub trait OutputPower: Send + Sync {
    fn has_output_power(&self) -> bool;
    fn set_output_on(&self, timeout: Duration) -> Result<(), String>;
}

pub fn hold_awake(
    runtime_dir: &Path,
    power: &dyn OutputPower,
    quit: &AtomicBool,
    cancel: &AtomicBool,
    hold: Duration,
    step: Duration,
    action_wait: Duration,
) {
    if !power.has_output_power() {
        return;
    }
    let generation = match with_output_state_lock(runtime_dir, |path| Ok(read_output_generation(path)))
    {
        Ok(g) => g,
        Err(err) => {
            eprintln!("toren-shell: open output transition state: {err}");
            return;
        }
    };
    let deadline = Instant::now() + hold;
    let mut succeeded = false;
    loop {
        if quit.load(Ordering::SeqCst) || cancel.load(Ordering::SeqCst) {
            return;
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            break;
        }
        let mut cancelled = false;
        let result = with_output_state_lock(runtime_dir, |path| {
            if read_output_generation(path) != generation {
                cancelled = true;
                return Ok(());
            }
            let attempt_wait = remaining.min(action_wait);
            match power.set_output_on(attempt_wait) {
                Ok(()) => {
                    succeeded = true;
                    Ok(())
                }
                Err(e) => Err(e),
            }
        });
        if cancelled || cancel.load(Ordering::SeqCst) || quit.load(Ordering::SeqCst) {
            return;
        }
        if let Err(err) = result {
            eprintln!("toren-shell: wake output power: {err}");
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            break;
        }
        let pause = step.min(remaining);
        let slice = Duration::from_millis(10);
        let mut waited = Duration::ZERO;
        while waited < pause {
            if quit.load(Ordering::SeqCst) || cancel.load(Ordering::SeqCst) {
                return;
            }
            thread::sleep(slice.min(pause - waited));
            waited += slice;
        }
    }
    if !succeeded {
        return;
    }
    let _ = with_output_state_lock(runtime_dir, |path| {
        if read_output_generation(path) == generation {
            let _ = fs::remove_file(path);
        }
        Ok(())
    });
}

pub fn apply_wake_lighting(cancel: &AtomicBool) {
    if cancel.load(Ordering::SeqCst) {
        return;
    }
    if which("toren-hubd").is_none() {
        return;
    }
    let _ = std::process::Command::new("toren-hubd")
        .args(["lighting", "apply"])
        .status();
}

fn which(name: &str) -> Option<PathBuf> {
    let path = env::var_os("PATH")?;
    for dir in env::split_paths(&path) {
        let candidate = dir.join(name);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

pub fn system_suspend_offset() -> Duration {
    unsafe {
        let mut boot = libc::timespec {
            tv_sec: 0,
            tv_nsec: 0,
        };
        let mut mono = libc::timespec {
            tv_sec: 0,
            tv_nsec: 0,
        };
        if libc::clock_gettime(libc::CLOCK_BOOTTIME, &mut boot) != 0
            || libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut mono) != 0
        {
            return Duration::ZERO;
        }
        let boot_ns = boot.tv_sec as i128 * 1_000_000_000 + boot.tv_nsec as i128;
        let mono_ns = mono.tv_sec as i128 * 1_000_000_000 + mono.tv_nsec as i128;
        let delta = boot_ns - mono_ns;
        if delta <= 0 {
            Duration::ZERO
        } else {
            Duration::from_nanos(delta as u64)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;
    use std::sync::mpsc;

    struct FakeInhibitor {
        name: String,
        events: Option<Sender<String>>,
        held_state: Mutex<bool>,
        fail_for: Mutex<i32>,
        attempts: Mutex<i32>,
        wait: Option<Mutex<Receiver<()>>>,
        max: Duration,
    }

    impl FakeInhibitor {
        fn new(name: &str, held: bool) -> Arc<Self> {
            Arc::new(Self {
                name: name.into(),
                events: None,
                held_state: Mutex::new(held),
                fail_for: Mutex::new(0),
                attempts: Mutex::new(0),
                wait: None,
                max: Duration::from_secs(15),
            })
        }

        fn with_events(name: &str, held: bool, events: Sender<String>) -> Arc<Self> {
            Arc::new(Self {
                name: name.into(),
                events: Some(events),
                held_state: Mutex::new(held),
                fail_for: Mutex::new(0),
                attempts: Mutex::new(0),
                wait: None,
                max: Duration::from_secs(15),
            })
        }

        fn attempt_count(&self) -> i32 {
            *self.attempts.lock().unwrap()
        }
    }

    impl SleepInhibitor for FakeInhibitor {
        fn acquire(&self, timeout: Duration) -> Result<(), String> {
            {
                let held = self.held_state.lock().unwrap();
                if *held {
                    return Ok(());
                }
            }
            let attempt = {
                let mut a = self.attempts.lock().unwrap();
                *a += 1;
                *a
            };
            if let Some(tx) = &self.events {
                let _ = tx.send(format!("{}.acquire", self.name));
            }
            if let Some(wait) = &self.wait {
                let rx = wait.lock().unwrap();
                let start = Instant::now();
                loop {
                    if rx.try_recv().is_ok() {
                        break;
                    }
                    if start.elapsed() >= timeout {
                        return Err("timeout".into());
                    }
                    thread::sleep(Duration::from_millis(1));
                }
            }
            if attempt <= *self.fail_for.lock().unwrap() {
                return Err("sleep operation still finishing".into());
            }
            *self.held_state.lock().unwrap() = true;
            Ok(())
        }

        fn release(&self) {
            let mut held = self.held_state.lock().unwrap();
            if !*held {
                return;
            }
            *held = false;
            drop(held);
            if let Some(tx) = &self.events {
                let _ = tx.send(format!("{}.release", self.name));
            }
        }

        fn held(&self) -> bool {
            *self.held_state.lock().unwrap()
        }
    }

    impl SleepDelay for FakeInhibitor {
        fn limit(&self) -> Duration {
            self.max
        }
    }

    fn cycle_with(
        delay: Arc<FakeInhibitor>,
        block: Arc<FakeInhibitor>,
        lock: LockFn,
    ) -> SleepCycle {
        let mut cycle = SleepCycle::new(delay, block);
        cycle.lock = lock;
        cycle.now = Arc::new(SystemTime::now);
        cycle.logf = Arc::new(|_| {});
        cycle
    }

    #[test]
    fn graphical_login1_user_session_excludes_non_user_surfaces() {
        let cases = [
            ("wayland", "user", true),
            ("x11", "user-early", false),
            ("tty", "user", false),
            ("wayland", "greeter", false),
            ("wayland", "lock-screen", false),
            ("wayland", "background", false),
        ];
        for (ty, class, want) in cases {
            assert_eq!(graphical_login1_user_session(ty, class), want);
        }
    }

    #[test]
    fn select_graphical_session_falls_back_from_background() {
        let sessions = vec![
            Login1SessionInfo {
                id: "1".into(),
                uid: 1000,
                user: "toren".into(),
                seat: "seat0".into(),
                path: "/org/freedesktop/login1/session/1".into(),
            },
            Login1SessionInfo {
                id: "c2".into(),
                uid: 1000,
                user: "toren".into(),
                seat: "".into(),
                path: "/org/freedesktop/login1/session/c2".into(),
            },
        ];
        let inspect = |path: &str| -> Result<(bool, bool), String> {
            match path {
                "/org/freedesktop/login1/session/1" => Ok((true, true)),
                "/org/freedesktop/login1/session/c2" => Ok((false, true)),
                _ => Err("unexpected session path".into()),
            }
        };
        let (id, path, active) =
            select_graphical_login1_session(1000, "c2", &sessions, inspect).unwrap();
        assert_eq!(id, "1");
        assert_eq!(path, "/org/freedesktop/login1/session/1");
        assert!(active);
    }

    #[test]
    fn suspend_offset_detects_missed_wake_and_resets() {
        let offset = Arc::new(Mutex::new(Duration::from_secs(3)));
        let offset2 = Arc::clone(&offset);
        let mut cycle = SleepCycle::new(FakeInhibitor::new("delay", true), FakeInhibitor::new("block", true));
        cycle.suspend_offset = Some(Arc::new(move || *offset2.lock().unwrap()));
        cycle.mark_wake_offset();
        assert!(!cycle.suspend_since_last_wake());
        *offset.lock().unwrap() += Duration::from_secs(1);
        assert!(cycle.suspend_since_last_wake());
        cycle.mark_wake_offset();
        assert!(!cycle.suspend_since_last_wake());
    }

    #[test]
    fn lock_budget_reserves_headroom_and_caps_work() {
        let old = lock_wait();
        set_lock_wait(Duration::from_secs(3));
        let cases = [
            (Duration::ZERO, Duration::from_secs(3)),
            (Duration::from_secs(2), Duration::from_secs(1)),
            (Duration::from_secs(5), Duration::from_secs(4)),
            (Duration::from_secs(15), Duration::from_secs(12)),
            (Duration::from_secs(60), Duration::from_secs(12)),
        ];
        for (limit, want) in cases {
            assert_eq!(lock_budget(limit), want, "lock_budget({limit:?})");
        }
        set_lock_wait(old);
    }

    #[test]
    fn sleep_edge_releases_delay_only_after_secure_lock() {
        let (tx, rx) = mpsc::channel();
        let delay = FakeInhibitor::with_events("delay", true, tx.clone());
        let now = SystemTime::UNIX_EPOCH + Duration::from_secs(100);
        let deadline = Arc::new(Mutex::new(None));
        let deadline2 = Arc::clone(&deadline);
        let tx2 = tx.clone();
        let mut cycle = cycle_with(
            delay.clone(),
            FakeInhibitor::new("block", true),
            Arc::new(move |got| {
                *deadline2.lock().unwrap() = Some(got);
                let _ = tx2.send("lock".into());
                Ok(())
            }),
        );
        cycle.now = Arc::new(move || now);
        cycle.wake = Some(Arc::new(|_| {}));
        cycle.lighting = Some(Arc::new(|_| {}));
        assert!(cycle.handle(true));
        assert_eq!(rx.recv().unwrap(), "lock");
        assert_eq!(rx.recv().unwrap(), "delay.release");
        assert_eq!(
            deadline.lock().unwrap().unwrap(),
            now + Duration::from_secs(12)
        );
        assert!(!delay.held());
    }

    #[test]
    fn sleep_edge_retains_delay_when_lock_is_not_secure() {
        let delay = FakeInhibitor::new("delay", true);
        let logged = Arc::new(AtomicBool::new(false));
        let logged2 = Arc::clone(&logged);
        let mut cycle = cycle_with(
            delay.clone(),
            FakeInhibitor::new("block", true),
            Arc::new(|_| Err("not secure".into())),
        );
        cycle.logf = Arc::new(move |_| logged2.store(true, Ordering::SeqCst));
        cycle.wake = Some(Arc::new(|_| {}));
        cycle.lighting = Some(Arc::new(|_| {}));
        assert!(!cycle.handle(true));
        assert!(delay.held());
        assert!(logged.load(Ordering::SeqCst));
    }

    #[test]
    fn suspend_transaction_rejects_lock_failure() {
        let (tx, rx) = mpsc::channel();
        let block = FakeInhibitor::with_events("block", true, tx.clone());
        let delay = FakeInhibitor::new("delay", true);
        let tx2 = tx.clone();
        let tx3 = tx.clone();
        let mut cycle = cycle_with(
            delay.clone(),
            block.clone(),
            Arc::new(move |_| {
                let _ = tx2.send("lock".into());
                Err("qylock crashed".into())
            }),
        );
        cycle.suspend = Some(Arc::new(move || {
            let _ = tx3.send("suspend".into());
            Ok(())
        }));
        assert!(cycle.request_suspend().is_err());
        assert_eq!(rx.recv().unwrap(), "lock");
        assert!(rx.try_recv().is_err());
        assert!(block.held() && delay.held());
    }

    #[test]
    fn cancelled_lid_transaction_never_calls_login1() {
        let lock_started = Arc::new(AtomicBool::new(false));
        let release_lock = Arc::new(AtomicBool::new(false));
        let suspend_calls = Arc::new(AtomicUsize::new(0));
        let ls = Arc::clone(&lock_started);
        let rl = Arc::clone(&release_lock);
        let sc = Arc::clone(&suspend_calls);
        let mut cycle = cycle_with(
            FakeInhibitor::new("delay", true),
            FakeInhibitor::new("block", true),
            Arc::new(move |_| {
                ls.store(true, Ordering::SeqCst);
                while !rl.load(Ordering::SeqCst) {
                    thread::sleep(Duration::from_millis(1));
                }
                Ok(())
            }),
        );
        cycle.suspend = Some(Arc::new(move || {
            sc.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }));
        let cycle = Arc::new(cycle);
        let cancelled = Arc::new(AtomicBool::new(false));
        let cycle2 = Arc::clone(&cycle);
        let cancelled2 = Arc::clone(&cancelled);
        let handle = thread::spawn(move || cycle2.request_suspend_cancelled(&cancelled2));
        while !lock_started.load(Ordering::SeqCst) {
            thread::sleep(Duration::from_millis(1));
        }
        cancelled.store(true, Ordering::SeqCst);
        release_lock.store(true, Ordering::SeqCst);
        let err = handle.join().unwrap().unwrap_err();
        assert_eq!(err, "cancelled");
        assert_eq!(suspend_calls.load(Ordering::SeqCst), 0);
        assert!(cycle.block.held());
    }

    #[test]
    fn suspend_cancellation_tombstone_closes_registration_race() {
        let registry = SuspendRegistry::new();
        registry.cancel("lid-session-123").unwrap();
        assert_eq!(registry.start("lid-session-123").unwrap_err(), "cancelled");
        let req = registry.start("lid-session-123").unwrap();
        registry.cancel("lid-session-123").unwrap();
        assert!(req.load(Ordering::SeqCst));
        registry.finish("lid-session-123", &req);
    }

    #[test]
    fn suspend_transaction_drops_block_after_secure_lock() {
        let (tx, rx) = mpsc::channel();
        let block = FakeInhibitor::with_events("block", true, tx.clone());
        let tx2 = tx.clone();
        let tx3 = tx.clone();
        let mut cycle = cycle_with(
            FakeInhibitor::new("delay", true),
            block.clone(),
            Arc::new(move |_| {
                let _ = tx2.send("lock".into());
                Ok(())
            }),
        );
        cycle.suspend = Some(Arc::new(move || {
            let _ = tx3.send("suspend".into());
            Ok(())
        }));
        cycle.request_suspend().unwrap();
        assert_eq!(rx.recv().unwrap(), "lock");
        assert_eq!(rx.recv().unwrap(), "block.release");
        assert_eq!(rx.recv().unwrap(), "suspend");
        assert!(!block.held());
    }

    #[test]
    fn suspend_transaction_restores_block_when_login1_rejects() {
        let (tx, rx) = mpsc::channel();
        let block = FakeInhibitor::with_events("block", true, tx.clone());
        let tx2 = tx.clone();
        let tx3 = tx.clone();
        let mut cycle = cycle_with(
            FakeInhibitor::new("delay", true),
            block.clone(),
            Arc::new(move |_| {
                let _ = tx2.send("lock".into());
                Ok(())
            }),
        );
        cycle.suspend = Some(Arc::new(move || {
            let _ = tx3.send("suspend".into());
            Err("operation inhibited".into())
        }));
        assert!(cycle.request_suspend().is_err());
        assert_eq!(rx.recv().unwrap(), "lock");
        assert_eq!(rx.recv().unwrap(), "block.release");
        assert_eq!(rx.recv().unwrap(), "suspend");
        assert_eq!(rx.recv().unwrap(), "block.acquire");
        assert!(block.held());
    }

    #[test]
    fn rejected_suspend_retries_failed_block_restore() {
        let block = FakeInhibitor::new("block", true);
        *block.fail_for.lock().unwrap() = 1;
        let (retry_tx, retry_rx) = mpsc::channel();
        let mut cycle = cycle_with(
            FakeInhibitor::new("delay", true),
            block.clone(),
            Arc::new(|_| Ok(())),
        );
        cycle.suspend = Some(Arc::new(|| Err("operation inhibited".into())));
        cycle.retry_protect = Some(retry_tx);
        let cycle = Arc::new(cycle);
        let (sig_tx, sig_rx) = mpsc::channel();
        let (_quit_tx, quit_rx) = mpsc::channel();
        let cycle2 = Arc::clone(&cycle);
        let handle = thread::spawn(move || {
            let _ = run_sleep_signals(&sig_rx, &quit_rx, &cycle2, true, Duration::from_millis(5));
        });
        assert!(cycle.request_suspend().is_err());
        let deadline = Instant::now() + Duration::from_millis(500);
        while !cycle.protected() {
            if Instant::now() > deadline {
                panic!(
                    "sleep block remained down after rejected suspend; attempts={}",
                    block.attempt_count()
                );
            }
            thread::sleep(Duration::from_millis(1));
        }
        assert!(block.attempt_count() >= 2);
        drop(sig_tx);
        drop(retry_rx);
        let _ = handle.join();
    }

    #[test]
    fn suspend_request_rejected_between_failed_protection_and_retry() {
        let block = FakeInhibitor::new("block", false);
        let delay = FakeInhibitor::new("delay", false);
        *delay.fail_for.lock().unwrap() = 1;
        let lock_calls = Arc::new(AtomicUsize::new(0));
        let suspend_calls = Arc::new(AtomicUsize::new(0));
        let lc = Arc::clone(&lock_calls);
        let sc = Arc::clone(&suspend_calls);
        let mut cycle = cycle_with(
            delay.clone(),
            block.clone(),
            Arc::new(move |_| {
                lc.fetch_add(1, Ordering::SeqCst);
                Ok(())
            }),
        );
        cycle.suspend = Some(Arc::new(move || {
            sc.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }));
        assert!(!cycle.protect());
        assert!(block.held() && !delay.held());
        assert!(cycle.request_suspend().is_err());
        assert_eq!(lock_calls.load(Ordering::SeqCst), 0);
        assert_eq!(suspend_calls.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn wake_recovery_starts_before_bounded_inhibitor_acquire_returns() {
        let (wait_tx, wait_rx) = mpsc::channel();
        let (tx, rx) = mpsc::channel();
        let block = Arc::new(FakeInhibitor {
            name: "block".into(),
            events: Some(tx.clone()),
            held_state: Mutex::new(false),
            fail_for: Mutex::new(0),
            attempts: Mutex::new(0),
            wait: Some(Mutex::new(wait_rx)),
            max: Duration::from_secs(15),
        });
        let delay = FakeInhibitor::with_events("delay", false, tx.clone());
        let tx_w = tx.clone();
        let tx_l = tx.clone();
        let mut cycle = cycle_with(delay, block, Arc::new(|_| Ok(())));
        cycle.wake = Some(Arc::new(move |_| {
            let _ = tx_w.send("wake".into());
        }));
        cycle.lighting = Some(Arc::new(move |_| {
            let _ = tx_l.send("lighting".into());
        }));
        let start = Instant::now();
        assert!(!cycle.handle(false));
        assert!(start.elapsed() < Duration::from_millis(2500));
        let mut got_wake = false;
        let mut got_lighting = false;
        let deadline = Instant::now() + Duration::from_secs(1);
        while !(got_wake && got_lighting) {
            if Instant::now() > deadline {
                panic!("wake jobs did not start before bounded acquire returned");
            }
            if let Ok(event) = rx.recv_timeout(Duration::from_millis(20)) {
                if event == "wake" {
                    got_wake = true;
                }
                if event == "lighting" {
                    got_lighting = true;
                }
            }
        }
        let _ = wait_tx.send(());
    }

    #[test]
    fn new_sleep_edge_cancels_wake_generation() {
        let wake_started = Arc::new(AtomicBool::new(false));
        let wake_cancelled = Arc::new(AtomicBool::new(false));
        let lighting_started = Arc::new(AtomicBool::new(false));
        let lighting_cancelled = Arc::new(AtomicBool::new(false));
        let ws = Arc::clone(&wake_started);
        let wc = Arc::clone(&wake_cancelled);
        let ls = Arc::clone(&lighting_started);
        let lc = Arc::clone(&lighting_cancelled);
        let mut cycle = cycle_with(
            FakeInhibitor::new("delay", true),
            FakeInhibitor::new("block", true),
            Arc::new(|_| Ok(())),
        );
        cycle.wake = Some(Arc::new(move |cancel| {
            ws.store(true, Ordering::SeqCst);
            while !cancel.load(Ordering::SeqCst) {
                thread::sleep(Duration::from_millis(1));
            }
            wc.store(true, Ordering::SeqCst);
        }));
        cycle.lighting = Some(Arc::new(move |cancel| {
            ls.store(true, Ordering::SeqCst);
            while !cancel.load(Ordering::SeqCst) {
                thread::sleep(Duration::from_millis(1));
            }
            lc.store(true, Ordering::SeqCst);
        }));
        assert!(cycle.handle(false));
        while !wake_started.load(Ordering::SeqCst) || !lighting_started.load(Ordering::SeqCst) {
            thread::sleep(Duration::from_millis(1));
        }
        assert!(cycle.handle(true));
        let deadline = Instant::now() + Duration::from_secs(1);
        while !wake_cancelled.load(Ordering::SeqCst) || !lighting_cancelled.load(Ordering::SeqCst) {
            if Instant::now() > deadline {
                panic!("wake generation continued into the next sleep");
            }
            thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    fn sleep_signals_retry_protection_after_resume_race() {
        let (tx, rx) = mpsc::channel();
        let block = FakeInhibitor::with_events("block", false, tx.clone());
        let delay = FakeInhibitor::with_events("delay", false, tx.clone());
        *delay.fail_for.lock().unwrap() = 1;
        let tx_w = tx.clone();
        let tx_l = tx.clone();
        let mut cycle = cycle_with(delay.clone(), block, Arc::new(|_| Ok(())));
        cycle.wake = Some(Arc::new(move |_| {
            let _ = tx_w.send("wake".into());
        }));
        cycle.lighting = Some(Arc::new(move |_| {
            let _ = tx_l.send("lighting".into());
        }));
        let cycle = Arc::new(cycle);
        let (sig_tx, sig_rx) = mpsc::channel();
        let (quit_tx, quit_rx) = mpsc::channel();
        let cycle2 = Arc::clone(&cycle);
        let handle = thread::spawn(move || {
            let _ = run_sleep_signals(&sig_rx, &quit_rx, &cycle2, true, Duration::from_millis(5));
        });
        sig_tx
            .send(SleepSignal::PrepareForSleep(false))
            .unwrap();
        let mut wake = 0;
        let mut lighting = 0;
        let deadline = Instant::now() + Duration::from_millis(500);
        while delay.attempt_count() < 2 || !cycle.protected() || wake < 1 || lighting < 1 {
            if Instant::now() > deadline {
                panic!(
                    "resume recovery incomplete delay={} protected={} wake={} lighting={}",
                    delay.attempt_count(),
                    cycle.protected(),
                    wake,
                    lighting
                );
            }
            if let Ok(event) = rx.recv_timeout(Duration::from_millis(10)) {
                if event == "wake" {
                    wake += 1;
                }
                if event == "lighting" {
                    lighting += 1;
                }
            }
        }
        let _ = quit_tx.send(());
        drop(sig_tx);
        let _ = handle.join();
    }

    #[test]
    fn inactive_session_secures_lock_before_releasing_global_block() {
        let block = FakeInhibitor::new("block", true);
        let delay = FakeInhibitor::new("delay", true);
        let lock_calls = Arc::new(AtomicUsize::new(0));
        let suspend_calls = Arc::new(AtomicUsize::new(0));
        let lc = Arc::clone(&lock_calls);
        let sc = Arc::clone(&suspend_calls);
        let mut cycle = cycle_with(
            delay.clone(),
            block.clone(),
            Arc::new(move |_| {
                lc.fetch_add(1, Ordering::SeqCst);
                Ok(())
            }),
        );
        cycle.suspend = Some(Arc::new(move || {
            sc.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }));
        cycle.set_session_active(false);
        assert!(!cycle.ready());
        assert!(cycle.protect());
        assert!(!block.held());
        assert!(delay.held());
        assert!(cycle.request_suspend().is_err());
        assert_eq!(lock_calls.load(Ordering::SeqCst), 1);
        assert_eq!(suspend_calls.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn inactive_session_retains_global_block_when_lock_fails() {
        let block = FakeInhibitor::new("block", true);
        let cycle = cycle_with(
            FakeInhibitor::new("delay", true),
            block.clone(),
            Arc::new(|_| Err("qylock crashed".into())),
        );
        cycle.set_session_active(false);
        assert!(!cycle.protect());
        assert!(block.held());
        assert!(!cycle.ready());
    }

    #[test]
    fn sleep_ready_requires_current_session_protection() {
        let block = FakeInhibitor::new("block", true);
        let delay = FakeInhibitor::new("delay", true);
        let cycle = cycle_with(delay.clone(), block.clone(), Arc::new(|_| Ok(())));
        assert_eq!(sleep_ready_reply(Some(&cycle), &[]), "ok");
        block.release();
        assert!(sleep_ready_reply(Some(&cycle), &[]).starts_with("err sleep-ready"));
        cycle.set_session_active(false);
        assert!(sleep_ready_reply(Some(&cycle), &[]).starts_with("err sleep-ready"));
        assert!(cycle.protect());
        assert_eq!(sleep_ready_reply(Some(&cycle), &[]), "ok");
        delay.release();
        assert!(sleep_ready_reply(Some(&cycle), &[]).starts_with("err sleep-ready"));
    }

    #[test]
    fn login1_owner_loss_invalidates_readiness() {
        let block = FakeInhibitor::new("block", true);
        let delay = FakeInhibitor::new("delay", true);
        let (retry_tx, _retry_rx) = mpsc::channel();
        let mut cycle = cycle_with(delay.clone(), block.clone(), Arc::new(|_| Ok(())));
        cycle.retry_protect = Some(retry_tx);
        let (sig_tx, sig_rx) = mpsc::channel();
        let (_quit_tx, quit_rx) = mpsc::channel();
        sig_tx
            .send(SleepSignal::NameOwnerChanged {
                name: LOGIN1_BUS.into(),
                old_owner: ":1.2".into(),
                new_owner: "".into(),
            })
            .unwrap();
        let err = run_sleep_signals(&sig_rx, &quit_rx, &cycle, true, Duration::from_secs(1))
            .unwrap_err();
        assert_eq!(err, ERR_LOGIN1_OWNER_RESTART);
        assert!(!block.held() && !delay.held() && !cycle.ready());
    }

    #[test]
    fn closed_login1_signal_stream_retains_hard_block() {
        let block = FakeInhibitor::new("block", true);
        let delay = FakeInhibitor::new("delay", true);
        let (retry_tx, _retry_rx) = mpsc::channel();
        let mut cycle = cycle_with(delay.clone(), block.clone(), Arc::new(|_| Ok(())));
        cycle.retry_protect = Some(retry_tx);
        let (sig_tx, sig_rx) = mpsc::channel::<SleepSignal>();
        drop(sig_tx);
        let (_quit_tx, quit_rx) = mpsc::channel();
        let err = run_sleep_signals(&sig_rx, &quit_rx, &cycle, true, Duration::from_secs(1))
            .unwrap_err();
        assert_eq!(err, ERR_LOGIN1_SIGNAL_LOST);
        assert!(block.held() && delay.held());
    }

    #[test]
    fn login1_connection_loss_retains_hard_block() {
        let block = FakeInhibitor::new("block", true);
        let delay = FakeInhibitor::new("delay", true);
        let (disc_tx, disc_rx) = mpsc::channel();
        drop(disc_tx);
        let (retry_tx, _retry_rx) = mpsc::channel();
        let mut cycle = cycle_with(delay.clone(), block.clone(), Arc::new(|_| Ok(())));
        cycle.retry_protect = Some(retry_tx);
        cycle.disconnected = Some(Mutex::new(disc_rx));
        let (_sig_tx, sig_rx) = mpsc::channel();
        let (_quit_tx, quit_rx) = mpsc::channel();
        let err = run_sleep_signals(&sig_rx, &quit_rx, &cycle, true, Duration::from_secs(1))
            .unwrap_err();
        assert_eq!(err, ERR_LOGIN1_SIGNAL_LOST);
        assert!(block.held() && delay.held());
    }

    #[test]
    fn session_activation_reacquires_global_block() {
        let path = "/org/freedesktop/login1/session/test";
        let block = FakeInhibitor::new("block", true);
        let delay = FakeInhibitor::new("delay", true);
        let (retry_tx, _retry_rx) = mpsc::channel();
        let mut cycle = cycle_with(delay.clone(), block.clone(), Arc::new(|_| Ok(())));
        cycle.wake = Some(Arc::new(|_| {}));
        cycle.lighting = Some(Arc::new(|_| {}));
        cycle.retry_protect = Some(retry_tx);
        cycle.session_path = path.into();
        cycle.set_session_active(false);
        assert!(cycle.protect());
        let cycle = Arc::new(cycle);
        let (sig_tx, sig_rx) = mpsc::channel();
        let (quit_tx, quit_rx) = mpsc::channel();
        let cycle2 = Arc::clone(&cycle);
        let handle = thread::spawn(move || {
            let _ = run_sleep_signals(&sig_rx, &quit_rx, &cycle2, true, Duration::from_millis(5));
        });
        sig_tx
            .send(SleepSignal::SessionActive {
                path: path.into(),
                active: true,
            })
            .unwrap();
        let deadline = Instant::now() + Duration::from_millis(500);
        while !cycle.protected() {
            if Instant::now() > deadline {
                panic!("newly active session did not reacquire the global sleep block");
            }
            thread::sleep(Duration::from_millis(1));
        }
        sig_tx
            .send(SleepSignal::SessionActive {
                path: path.into(),
                active: false,
            })
            .unwrap();
        let deadline = Instant::now() + Duration::from_millis(500);
        while block.held() {
            if Instant::now() > deadline {
                panic!("inactive transition retained the global sleep block");
            }
            thread::sleep(Duration::from_millis(1));
        }
        assert!(delay.held());
        let _ = quit_tx.send(());
        drop(sig_tx);
        let _ = handle.join();
    }

    struct FakePower {
        calls: Mutex<Vec<String>>,
        fail_first: AtomicBool,
        hang_first: AtomicBool,
        count: AtomicUsize,
        capable: bool,
    }

    impl FakePower {
        fn new() -> Self {
            Self {
                calls: Mutex::new(Vec::new()),
                fail_first: AtomicBool::new(false),
                hang_first: AtomicBool::new(false),
                count: AtomicUsize::new(0),
                capable: true,
            }
        }
    }

    impl OutputPower for FakePower {
        fn has_output_power(&self) -> bool {
            self.capable
        }
        fn set_output_on(&self, timeout: Duration) -> Result<(), String> {
            let n = self.count.fetch_add(1, Ordering::SeqCst) + 1;
            self.calls.lock().unwrap().push("act output.power on".into());
            if self.hang_first.load(Ordering::SeqCst) && n == 1 {
                thread::sleep(timeout + Duration::from_millis(20));
                return Err("timeout".into());
            }
            if self.fail_first.load(Ordering::SeqCst) && n == 1 {
                return Err("transient".into());
            }
            Ok(())
        }
    }

    fn temp_runtime() -> PathBuf {
        let dir = env::temp_dir().join(format!(
            "toren-sleep-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(SystemTime::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn hold_awake_reasserts_output_power() {
        let runtime = temp_runtime();
        let power = FakePower::new();
        let quit = AtomicBool::new(false);
        let cancel = AtomicBool::new(false);
        hold_awake(
            &runtime,
            &power,
            &quit,
            &cancel,
            Duration::from_millis(250),
            Duration::from_millis(50),
            Duration::from_millis(750),
        );
        let calls = power.calls.lock().unwrap();
        assert!(calls.len() >= 2);
        assert!(calls.iter().all(|c| c == "act output.power on"));
        let _ = fs::remove_dir_all(&runtime);
    }

    #[test]
    fn hold_awake_acts_before_first_step() {
        let runtime = temp_runtime();
        let power = Arc::new(FakePower::new());
        let quit = Arc::new(AtomicBool::new(false));
        let cancel = Arc::new(AtomicBool::new(false));
        let runtime2 = runtime.clone();
        let power2 = Arc::clone(&power);
        let quit2 = Arc::clone(&quit);
        let cancel2 = Arc::clone(&cancel);
        let handle = thread::spawn(move || {
            hold_awake(
                &runtime2,
                power2.as_ref(),
                &quit2,
                &cancel2,
                Duration::from_secs(5),
                Duration::from_secs(5),
                Duration::from_millis(750),
            );
        });
        let deadline = Instant::now() + Duration::from_millis(500);
        while power.calls.lock().unwrap().is_empty() {
            if Instant::now() > deadline {
                quit.store(true, Ordering::SeqCst);
                let _ = handle.join();
                panic!("wake guard waited for the retry interval instead of acting immediately");
            }
            thread::sleep(Duration::from_millis(10));
        }
        quit.store(true, Ordering::SeqCst);
        let _ = handle.join();
        let _ = fs::remove_dir_all(&runtime);
    }

    #[test]
    fn hold_awake_continues_after_transient_provider_error() {
        let runtime = temp_runtime();
        let power = FakePower::new();
        power.fail_first.store(true, Ordering::SeqCst);
        hold_awake(
            &runtime,
            &power,
            &AtomicBool::new(false),
            &AtomicBool::new(false),
            Duration::from_millis(120),
            Duration::from_millis(25),
            Duration::from_millis(750),
        );
        assert!(power.calls.lock().unwrap().len() >= 2);
        let _ = fs::remove_dir_all(&runtime);
    }

    #[test]
    fn hold_awake_times_out_hung_provider_and_retries() {
        let runtime = temp_runtime();
        let power = FakePower::new();
        power.hang_first.store(true, Ordering::SeqCst);
        let start = Instant::now();
        hold_awake(
            &runtime,
            &power,
            &AtomicBool::new(false),
            &AtomicBool::new(false),
            Duration::from_millis(350),
            Duration::from_millis(30),
            Duration::from_millis(60),
        );
        assert!(start.elapsed() < Duration::from_secs(2));
        assert!(power.count.load(Ordering::SeqCst) >= 2);
        let _ = fs::remove_dir_all(&runtime);
    }

    #[test]
    fn hold_awake_stops_without_capability() {
        let runtime = temp_runtime();
        let mut power = FakePower::new();
        power.capable = false;
        hold_awake(
            &runtime,
            &power,
            &AtomicBool::new(false),
            &AtomicBool::new(false),
            Duration::from_millis(150),
            Duration::from_millis(50),
            Duration::from_millis(750),
        );
        assert!(power.calls.lock().unwrap().is_empty());
        let _ = fs::remove_dir_all(&runtime);
    }

    #[test]
    fn hold_awake_honours_quit() {
        let runtime = temp_runtime();
        let power = Arc::new(FakePower::new());
        let quit = Arc::new(AtomicBool::new(false));
        let cancel = Arc::new(AtomicBool::new(false));
        let quit2 = Arc::clone(&quit);
        thread::spawn(move || {
            thread::sleep(Duration::from_millis(120));
            quit2.store(true, Ordering::SeqCst);
        });
        let start = Instant::now();
        hold_awake(
            &runtime,
            power.as_ref(),
            &quit,
            &cancel,
            Duration::from_secs(3600),
            Duration::from_millis(20),
            Duration::from_millis(750),
        );
        assert!(start.elapsed() < Duration::from_secs(5));
        let _ = fs::remove_dir_all(&runtime);
    }

    #[test]
    fn hold_awake_stops_before_overriding_newer_output_off() {
        let runtime = temp_runtime();
        let power = Arc::new(FakePower::new());
        let quit = Arc::new(AtomicBool::new(false));
        let cancel = Arc::new(AtomicBool::new(false));
        let runtime2 = runtime.clone();
        let power2 = Arc::clone(&power);
        let quit2 = Arc::clone(&quit);
        let cancel2 = Arc::clone(&cancel);
        let handle = thread::spawn(move || {
            hold_awake(
                &runtime2,
                power2.as_ref(),
                &quit2,
                &cancel2,
                Duration::from_secs(1),
                Duration::from_millis(40),
                Duration::from_millis(750),
            );
        });
        let deadline = Instant::now() + Duration::from_secs(1);
        while power.calls.lock().unwrap().is_empty() {
            if Instant::now() > deadline {
                panic!("wake retrain never issued its initial output-on");
            }
            thread::sleep(Duration::from_millis(10));
        }
        with_output_state_lock(&runtime, |path| {
            fs::write(path, b"newer-off\n").map_err(|e| e.to_string())
        })
        .unwrap();
        let at_off = power.calls.lock().unwrap().len();
        handle.join().unwrap();
        assert_eq!(power.calls.lock().unwrap().len(), at_off);
        let _ = fs::remove_dir_all(&runtime);
    }
}
