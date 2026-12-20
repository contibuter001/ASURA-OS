use std::sync::{Arc, Mutex, OnceLock};

pub type ShellIpcFn = Arc<dyn Fn(&str, &[String]) -> String + Send + Sync>;
pub type LockShellFn = Arc<dyn Fn(&str) -> Result<String, String> + Send + Sync>;
pub type BoolFn = Arc<dyn Fn() -> bool + Send + Sync>;
pub type StartFn = Arc<dyn Fn() -> Result<(), String> + Send + Sync>;

struct Hooks {
    shell_ipc: ShellIpcFn,
    lock_shell_call: LockShellFn,
    lock_process_running: BoolFn,
    lock_starter: StartFn,
    toren_lock_running: BoolFn,
    toren_lock_starter: StartFn,
    reload_cover_begin: Arc<dyn Fn() -> String + Send + Sync>,
}

fn default_hooks() -> Hooks {
    #[cfg(test)]
    {
        Hooks {
            shell_ipc: Arc::new(|_, _| "err quickshell ipc: not available in tests".into()),
            lock_shell_call: Arc::new(|_| Err("no shell in tests".into())),
            lock_process_running: Arc::new(|| false),
            lock_starter: Arc::new(|| Err("hyprlock is not available in tests".into())),
            toren_lock_running: Arc::new(|| false),
            toren_lock_starter: Arc::new(|| Err("toren-lock is not available in tests".into())),
            reload_cover_begin: Arc::new(crate::daemon::reload_cover_begin_default),
        }
    }
    #[cfg(not(test))]
    {
        Hooks {
            shell_ipc: Arc::new(crate::actions::shell_ipc_default),
            lock_shell_call: Arc::new(crate::actions::lock_shell_call_default),
            lock_process_running: Arc::new(crate::actions::hyprlock_running),
            lock_starter: Arc::new(crate::actions::spawn_locker),
            toren_lock_running: Arc::new(crate::actions::toren_lock_process_running),
            toren_lock_starter: Arc::new(crate::actions::spawn_toren_lock),
            reload_cover_begin: Arc::new(crate::daemon::reload_cover_begin_default),
        }
    }
}

fn hooks() -> &'static Mutex<Hooks> {
    static HOOKS: OnceLock<Mutex<Hooks>> = OnceLock::new();
    HOOKS.get_or_init(|| Mutex::new(default_hooks()))
}

pub fn shell_ipc(fn_name: &str, args: &[String]) -> String {
    let f = hooks().lock().unwrap().shell_ipc.clone();
    f(fn_name, args)
}

pub fn set_shell_ipc(f: ShellIpcFn) -> ShellIpcFn {
    let mut h = hooks().lock().unwrap();
    std::mem::replace(&mut h.shell_ipc, f)
}

pub fn lock_shell_call(verb: &str) -> Result<String, String> {
    let f = hooks().lock().unwrap().lock_shell_call.clone();
    f(verb)
}

pub fn set_lock_shell_call(f: LockShellFn) -> LockShellFn {
    let mut h = hooks().lock().unwrap();
    std::mem::replace(&mut h.lock_shell_call, f)
}

pub fn lock_process_running() -> bool {
    let f = hooks().lock().unwrap().lock_process_running.clone();
    f()
}

pub fn set_lock_process_running(f: BoolFn) -> BoolFn {
    let mut h = hooks().lock().unwrap();
    std::mem::replace(&mut h.lock_process_running, f)
}

pub fn lock_starter() -> Result<(), String> {
    let f = hooks().lock().unwrap().lock_starter.clone();
    f()
}

pub fn set_lock_starter(f: StartFn) -> StartFn {
    let mut h = hooks().lock().unwrap();
    std::mem::replace(&mut h.lock_starter, f)
}

pub fn toren_lock_running() -> bool {
    let f = hooks().lock().unwrap().toren_lock_running.clone();
    f()
}

pub fn set_toren_lock_running(f: BoolFn) -> BoolFn {
    let mut h = hooks().lock().unwrap();
    std::mem::replace(&mut h.toren_lock_running, f)
}

pub fn toren_lock_starter() -> Result<(), String> {
    let f = hooks().lock().unwrap().toren_lock_starter.clone();
    f()
}

pub fn set_toren_lock_starter(f: StartFn) -> StartFn {
    let mut h = hooks().lock().unwrap();
    std::mem::replace(&mut h.toren_lock_starter, f)
}

pub fn reload_cover_begin() -> String {
    let f = hooks().lock().unwrap().reload_cover_begin.clone();
    f()
}

pub fn set_reload_cover_begin(f: Arc<dyn Fn() -> String + Send + Sync>) -> Arc<dyn Fn() -> String + Send + Sync> {
    let mut h = hooks().lock().unwrap();
    std::mem::replace(&mut h.reload_cover_begin, f)
}

#[derive(Clone, Copy)]
pub struct LockTiming {
    pub settle_ms: u64,
    pub wait_ms: u64,
    pub poll_ms: u64,
    pub shell_timeout_ms: u64,
}

fn default_timing() -> LockTiming {
    LockTiming {
        settle_ms: 400,
        wait_ms: 3000,
        poll_ms: 50,
        shell_timeout_ms: 500,
    }
}

fn timing() -> &'static Mutex<LockTiming> {
    static T: OnceLock<Mutex<LockTiming>> = OnceLock::new();
    T.get_or_init(|| Mutex::new(default_timing()))
}

pub fn lock_timing() -> LockTiming {
    *timing().lock().unwrap()
}

pub fn set_lock_timing(t: LockTiming) -> LockTiming {
    let mut g = timing().lock().unwrap();
    std::mem::replace(&mut *g, t)
}
