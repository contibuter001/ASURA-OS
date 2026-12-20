//! Night-light backend: pushed `nightlight` state, intents through the helper
//! script, and an inotify-backed watcher over the state directory.

use crate::daemon::Daemon;
use crate::nightlight_schedule::SchedInner;
use crate::statestream::StateTopic;
use serde::Deserialize;
use serde_json::{json, Value};
use std::ffi::CString;
use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use toren_wm::Client;

pub use crate::nightlight_schedule::{
    ERR_NIGHTLIGHT_SCHEDULE, NL_DEFAULT_MARGIN_MIN, NL_DEFAULT_TEMP, NL_SCHED_OFF, NL_SCHED_SUN,
    NL_TICK_EVERY,
};

pub const ERR_NIGHTLIGHT_UNAVAILABLE: &str = "night light is not available on this desktop";

struct StopFds {
    r: i32,
    w: i32,
}

pub struct NightlightState {
    pub topic: Option<Arc<StateTopic>>,
    pub wmc: Option<Arc<Client>>,
    pub state_dir: PathBuf,
    pub temp_file: PathBuf,
    pub sched_file: PathBuf,
    process: Mutex<String>,
    pub(crate) sched: Mutex<SchedInner>,
    stop_flag: AtomicBool,
    stop_fds: Mutex<StopFds>,
    stop_gate: Mutex<()>,
    threads: Mutex<Vec<JoinHandle<()>>>,
    ready: Mutex<bool>,
    ready_cv: Condvar,
}

fn make_stop_pipe() -> (i32, i32) {
    let mut fds = [-1i32; 2];
    let rc = unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC | libc::O_NONBLOCK) };
    if rc == 0 {
        (fds[0], fds[1])
    } else {
        (-1, -1)
    }
}

impl NightlightState {
    pub fn new() -> Self {
        Self::new_with(
            None,
            None,
            PathBuf::new(),
            PathBuf::new(),
            PathBuf::new(),
        )
    }

    pub fn new_with(
        topic: Option<Arc<StateTopic>>,
        wmc: Option<Arc<Client>>,
        state_dir: PathBuf,
        temp_file: PathBuf,
        sched_file: PathBuf,
    ) -> Self {
        let (r, w) = make_stop_pipe();
        Self {
            topic,
            wmc,
            state_dir,
            temp_file,
            sched_file,
            process: Mutex::new(String::new()),
            sched: Mutex::new(SchedInner::default()),
            stop_flag: AtomicBool::new(false),
            stop_fds: Mutex::new(StopFds { r, w }),
            stop_gate: Mutex::new(()),
            threads: Mutex::new(Vec::new()),
            ready: Mutex::new(false),
            ready_cv: Condvar::new(),
        }
    }

    pub fn stopped(&self) -> bool {
        self.stop_flag.load(Ordering::SeqCst)
    }

    /// Sleep up to `dur`, returning true if the state was stopped meanwhile.
    pub(crate) fn wait_for_stop(&self, dur: Duration) -> bool {
        let deadline = Instant::now() + dur;
        loop {
            if self.stopped() {
                return true;
            }
            let now = Instant::now();
            if now >= deadline {
                return false;
            }
            let step = (deadline - now).min(Duration::from_millis(50));
            thread::sleep(step);
        }
    }

    fn mark_ready(&self) {
        let mut g = self.ready.lock().unwrap();
        *g = true;
        self.ready_cv.notify_all();
    }

    pub fn wait_ready(&self) {
        let mut g = self.ready.lock().unwrap();
        while !*g {
            g = self.ready_cv.wait(g).unwrap();
        }
    }

    fn signal_stop(&self) {
        self.stop_flag.store(true, Ordering::SeqCst);
        if let Ok(g) = self.stop_fds.lock() {
            if g.w >= 0 {
                let b = 1u8;
                unsafe {
                    libc::write(g.w, &b as *const u8 as *const libc::c_void, 1);
                }
            }
        }
        self.mark_ready();
    }

    /// Signal the watcher and schedule loops to exit and wait for both threads.
    pub fn stop(&self) {
        let _gate = self.stop_gate.lock().unwrap();
        self.signal_stop();
        let handles: Vec<JoinHandle<()>> = {
            let mut g = self.threads.lock().unwrap();
            std::mem::take(&mut *g)
        };
        for h in handles {
            let _ = h.join();
        }
        let mut g = self.stop_fds.lock().unwrap();
        if g.r >= 0 {
            unsafe {
                libc::close(g.r);
            }
            g.r = -1;
        }
        if g.w >= 0 {
            unsafe {
                libc::close(g.w);
            }
            g.w = -1;
        }
    }

    pub(crate) fn spawn_worker<F>(self: &Arc<Self>, f: F)
    where
        F: FnOnce(Arc<Self>) + Send + 'static,
    {
        let me = self.clone();
        let handle = thread::spawn(move || f(me));
        self.threads.lock().unwrap().push(handle);
    }

    pub fn spawn_watch(self: &Arc<Self>) {
        self.spawn_worker(|n| n.watch_loop());
    }

    /// Start the watcher and block until the initial state frame is published.
    pub fn start_watch(self: &Arc<Self>) {
        self.spawn_watch();
        self.wait_ready();
    }

    pub fn spawn_schedule(self: &Arc<Self>) {
        self.spawn_worker(|n| n.run_schedule());
    }

    /// Resolve the provider's night-light process name from caps, caching it
    /// once non-empty. While empty it re-asks on every call.
    pub fn backend(&self) -> String {
        let mut g = self.process.lock().unwrap();
        if !g.is_empty() {
            return g.clone();
        }
        if let Some(wmc) = &self.wmc {
            if let Ok(caps) = wmc.caps() {
                *g = caps.night_light_process;
            }
        }
        g.clone()
    }

    /// Run a user intent through the helper script, then publish the fresh
    /// backend state even when the script errors.
    pub fn intent<A: IntoIntentArgs>(&self, args: A) -> Result<(), String> {
        let args = args.into_args();
        if self.backend().is_empty() {
            self.publish(false);
            return Err(ERR_NIGHTLIGHT_UNAVAILABLE.into());
        }
        let err = self.run(&args);
        self.publish(self.running());
        err
    }

    fn run(&self, args: &[String]) -> Result<(), String> {
        let Some(bin) = find_executable("toren-cmd-nightlight") else {
            return Err("toren-cmd-nightlight: not found in PATH".into());
        };
        let mut cmd = Command::new(bin);
        cmd.args(args);
        unsafe {
            cmd.pre_exec(|| {
                if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL) != 0 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
        let out = cmd.output().map_err(|e| e.to_string())?;
        if out.status.success() {
            return Ok(());
        }
        let mut combined = String::from_utf8_lossy(&out.stdout).into_owned();
        combined.push_str(&String::from_utf8_lossy(&out.stderr));
        let combined = combined.trim();
        let err = format!("exit status {}", out.status);
        eprintln!(
            "toren-shell: nightlight {:?}: {}: {}",
            args, err, combined
        );
        Err(err)
    }

    fn watch_loop(&self) {
        let fd = unsafe { libc::inotify_init1(libc::IN_CLOEXEC | libc::IN_NONBLOCK) };
        if fd < 0 {
            let on = self.running();
            let temp = self.saved_temp();
            self.publish(on);
            self.mark_ready();
            self.loop_no_watch(on, temp);
            return;
        }
        if !self.state_dir.as_os_str().is_empty() {
            let _ = fs::create_dir_all(&self.state_dir);
            match CString::new(self.state_dir.as_os_str().as_bytes()) {
                Ok(cpath) => {
                    let rc = unsafe {
                        libc::inotify_add_watch(
                            fd,
                            cpath.as_ptr(),
                            libc::IN_CLOSE_WRITE
                                | libc::IN_CREATE
                                | libc::IN_DELETE
                                | libc::IN_MOVED_TO,
                        )
                    };
                    if rc < 0 {
                        eprintln!(
                            "toren-shell: nightlight watch failed: {}",
                            std::io::Error::last_os_error()
                        );
                    }
                }
                Err(_) => {
                    eprintln!("toren-shell: nightlight watch failed: state dir contains NUL");
                }
            }
        }

        let mut on = self.running();
        let mut temp = self.saved_temp();
        self.publish(on);
        self.mark_ready();

        let mut buf = [0u8; 4096];
        loop {
            if self.stopped() {
                break;
            }
            let stop_r = self.stop_fds.lock().unwrap().r;
            let mut pfds = [
                libc::pollfd {
                    fd,
                    events: libc::POLLIN | libc::POLLERR,
                    revents: 0,
                },
                libc::pollfd {
                    fd: stop_r,
                    events: libc::POLLIN | libc::POLLERR,
                    revents: 0,
                },
            ];
            let nfds = if stop_r >= 0 { 2 } else { 1 };
            let nready = unsafe { libc::poll(pfds.as_mut_ptr(), nfds as libc::nfds_t, 5000) };
            if nready < 0 {
                let err = std::io::Error::last_os_error();
                if err.raw_os_error() == Some(libc::EINTR) {
                    continue;
                }
                break;
            }
            if self.stopped() {
                break;
            }
            if nfds > 1 && pfds[1].revents != 0 {
                break;
            }
            loop {
                let n = unsafe {
                    libc::read(fd, buf.as_mut_ptr() as *mut libc::c_void, buf.len())
                };
                if n <= 0 {
                    break;
                }
            }
            let next = if nready > 0 && pfds[0].revents != 0 {
                self.settle()
            } else {
                self.running()
            };
            let next_temp = self.saved_temp();
            if next != on || next_temp != temp {
                on = next;
                temp = next_temp;
                self.publish(on);
            }
        }
        unsafe {
            libc::close(fd);
        }
    }

    fn loop_no_watch(&self, mut on: bool, mut temp: i32) {
        loop {
            if self.wait_for_stop(Duration::from_secs(5)) {
                return;
            }
            let next = self.running();
            let next_temp = self.saved_temp();
            if next != on || next_temp != temp {
                on = next;
                temp = next_temp;
                self.publish(on);
            }
        }
    }

    fn settle(&self) -> bool {
        let want = self.marker_enabled();
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            let got = self.running();
            if got == want || Instant::now() >= deadline {
                return got;
            }
            if self.stopped() {
                return got;
            }
            if self.wait_for_stop(Duration::from_millis(100)) {
                return self.running();
            }
        }
    }

    pub fn marker_enabled(&self) -> bool {
        if self.state_dir.as_os_str().is_empty() {
            return false;
        }
        self.state_dir.join("toren-nightlight-enabled").exists()
    }

    pub fn publish(&self, on: bool) {
        let Some(topic) = &self.topic else {
            return;
        };
        let (schedule, margin) = {
            let g = self.sched.lock().unwrap();
            (g.mode.clone(), g.margin_min)
        };
        let frame = json!({
            "on": on,
            "temperature": self.saved_temp(),
            "schedule": schedule,
            "marginMin": margin,
        });
        if let Ok(b) = serde_json::to_vec(&frame) {
            topic.publish(b);
        }
    }

    pub fn saved_temp(&self) -> i32 {
        let Ok(b) = fs::read_to_string(&self.temp_file) else {
            return NL_DEFAULT_TEMP;
        };
        match b.trim().parse::<i32>() {
            Ok(v) if v > 0 => v,
            _ => NL_DEFAULT_TEMP,
        }
    }

    /// Scan /proc for the provider's night-light backend process.
    pub fn running(&self) -> bool {
        let proc = self.backend();
        if proc.is_empty() {
            return false;
        }
        let Ok(ents) = fs::read_dir("/proc") else {
            return false;
        };
        for e in ents.flatten() {
            let name = e.file_name();
            let name = name.to_string_lossy();
            if proc_comm_is(&name, &proc) {
                return true;
            }
        }
        false
    }
}

impl Default for NightlightState {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for NightlightState {
    fn drop(&mut self) {
        self.stop();
    }
}

pub trait IntoIntentArgs {
    fn into_args(self) -> Vec<String>;
}

impl IntoIntentArgs for &str {
    fn into_args(self) -> Vec<String> {
        vec![self.to_string()]
    }
}

impl IntoIntentArgs for String {
    fn into_args(self) -> Vec<String> {
        vec![self]
    }
}

impl IntoIntentArgs for &String {
    fn into_args(self) -> Vec<String> {
        vec![self.clone()]
    }
}

impl<const N: usize> IntoIntentArgs for &[&str; N] {
    fn into_args(self) -> Vec<String> {
        self.iter().map(|s| (*s).to_string()).collect()
    }
}

impl<const N: usize> IntoIntentArgs for [&str; N] {
    fn into_args(self) -> Vec<String> {
        self.iter().map(|s| (*s).to_string()).collect()
    }
}

impl IntoIntentArgs for &[&str] {
    fn into_args(self) -> Vec<String> {
        self.iter().map(|s| (*s).to_string()).collect()
    }
}

impl IntoIntentArgs for Vec<&str> {
    fn into_args(self) -> Vec<String> {
        self.into_iter().map(|s| s.to_string()).collect()
    }
}

impl IntoIntentArgs for Vec<String> {
    fn into_args(self) -> Vec<String> {
        self
    }
}

impl IntoIntentArgs for &[String] {
    fn into_args(self) -> Vec<String> {
        self.to_vec()
    }
}

impl<const N: usize> IntoIntentArgs for &[String; N] {
    fn into_args(self) -> Vec<String> {
        self.to_vec()
    }
}

impl<const N: usize> IntoIntentArgs for [String; N] {
    fn into_args(self) -> Vec<String> {
        self.into_iter().collect()
    }
}

fn find_executable(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path) {
        let dir = if dir.as_os_str().is_empty() {
            PathBuf::from(".")
        } else {
            dir
        };
        let p = dir.join(name);
        if is_executable_file(&p) {
            return Some(p);
        }
    }
    None
}

fn is_executable_file(p: &Path) -> bool {
    let Ok(md) = fs::metadata(p) else {
        return false;
    };
    md.is_file() && (md.permissions().mode() & 0o111 != 0)
}

/// Report whether the pid's comm equals `name` and the process is alive (not
/// zombie or dead). Non-numeric pids are skipped.
pub fn proc_comm_is<P: AsRef<str>, N: AsRef<str>>(pid: P, name: N) -> bool {
    let pid = pid.as_ref();
    let name = name.as_ref();
    if pid.is_empty() || !pid.bytes().all(|b| b.is_ascii_digit()) {
        return false;
    }
    let base = format!("/proc/{pid}");
    let Ok(comm) = fs::read_to_string(format!("{base}/comm")) else {
        return false;
    };
    if comm.trim() != name {
        return false;
    }
    let Ok(stat) = fs::read(format!("{base}/stat")) else {
        return false;
    };
    let Some(idx) = stat.iter().rposition(|&b| b == b')') else {
        return false;
    };
    if idx + 2 >= stat.len() {
        return false;
    }
    let state = stat[idx + 2];
    state != b'Z' && state != b'X'
}

pub fn nightlight_paths() -> (PathBuf, PathBuf) {
    let base = match std::env::var_os("XDG_STATE_HOME") {
        Some(v) if !v.is_empty() => PathBuf::from(v),
        _ => match std::env::var_os("HOME") {
            Some(h) if !h.is_empty() => PathBuf::from(h).join(".local/state"),
            _ => return (PathBuf::new(), PathBuf::new()),
        },
    };
    let temp = base.join("toren-nightlight");
    (base, temp)
}

pub struct NightlightHandle {
    pub state: Arc<NightlightState>,
}

impl NightlightHandle {
    pub fn stop(&self) {
        self.state.stop();
    }

    pub fn state(&self) -> &Arc<NightlightState> {
        &self.state
    }
}

impl Drop for NightlightHandle {
    fn drop(&mut self) {
        self.state.stop();
    }
}

#[derive(Deserialize, Default)]
struct SetArgs {
    #[serde(default)]
    on: Option<bool>,
    #[serde(default)]
    temperature: Option<i32>,
    #[serde(default)]
    schedule: Option<String>,
    #[serde(default, rename = "marginMin")]
    margin_min: Option<i32>,
}

fn handle_set(n: &Arc<NightlightState>, raw: Value) -> Result<Value, String> {
    let a: SetArgs = if raw.is_null() {
        SetArgs::default()
    } else if raw.is_object() {
        serde_json::from_value(raw).map_err(|e| e.to_string())?
    } else {
        return Err("nightlight.set: arguments must be a JSON object".into());
    };
    if let Some(mode) = a.schedule {
        n.set_schedule(&mode, a.margin_min)?;
        n.tick_schedule();
        n.publish(n.running());
        if a.on.is_none() {
            return Ok(json!({"ok": true, "schedule": n.schedule_mode()}));
        }
    }
    if let Some(on) = a.on {
        if on {
            if let Some(temp) = a.temperature.filter(|t| *t > 0) {
                n.intent(vec!["on".to_string(), temp.to_string()])?;
            } else {
                n.intent("on")?;
            }
        } else {
            n.intent("off")?;
        }
        return Ok(Value::Null);
    }
    Ok(json!({"ok": true, "schedule": n.schedule_mode()}))
}

/// Register the `nightlight` topic and its `nightlight.toggle` /
/// `nightlight.set` call handlers against an already-created state.
pub fn register_callbacks(d: &Arc<Daemon>, n: Arc<NightlightState>) {
    let nt = n.clone();
    d.register_call(
        "nightlight.toggle",
        Arc::new(move |_raw: Value| {
            nt.intent("toggle")?;
            Ok(Value::Null)
        }),
    );
    let ns = n;
    d.register_call(
        "nightlight.set",
        Arc::new(move |raw: Value| handle_set(&ns, raw)),
    );
}

/// Register the nightlight topic/handlers and start the watcher and schedule
/// loops. Returns a handle whose `stop()` joins both loops.
pub fn start(d: &Arc<Daemon>) -> Option<Arc<NightlightHandle>> {
    let (dir, temp) = nightlight_paths();
    let sched = dir.join("toren-nightlight-schedule.json");
    let n = Arc::new(NightlightState::new_with(
        Some(d.register_topic("nightlight")),
        d.wmc.clone(),
        dir.clone(),
        temp,
        sched,
    ));
    n.load_schedule();
    register_callbacks(d, n.clone());
    let handle = Arc::new(NightlightHandle { state: n.clone() });
    if dir.as_os_str().is_empty() {
        n.publish(n.running());
        return Some(handle);
    }
    n.spawn_watch();
    n.spawn_schedule();
    n.wait_ready();
    Some(handle)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::statestream::TopicSubscriber;
    use crate::testutil::{temp_dir, test_lock};
    use std::ffi::OsString;
    use std::os::unix::fs::PermissionsExt;
    use std::process::{Child, Stdio};

    fn have_python3() -> bool {
        find_executable("python3").is_some()
    }

    fn write_exec(path: &Path, content: &str) {
        fs::write(path, content).unwrap();
        let mut p = fs::metadata(path).unwrap().permissions();
        p.set_mode(0o755);
        fs::set_permissions(path, p).unwrap();
    }

    struct EnvGuard {
        key: &'static str,
        old: Option<OsString>,
    }

    impl EnvGuard {
        fn set(key: &'static str, val: impl AsRef<std::ffi::OsStr>) -> Self {
            let old = std::env::var_os(key);
            std::env::set_var(key, val);
            Self { key, old }
        }
    }

    impl Drop for EnvGuard {
        fn drop(&mut self) {
            match self.old.take() {
                Some(v) => std::env::set_var(self.key, v),
                None => std::env::remove_var(self.key),
            }
        }
    }

    fn prepend_path(bin: &Path) -> EnvGuard {
        let old = std::env::var_os("PATH").unwrap_or_default();
        let mut paths = vec![bin.to_path_buf()];
        paths.extend(std::env::split_paths(&old));
        let joined = std::env::join_paths(paths).unwrap();
        EnvGuard::set("PATH", joined)
    }

    struct ShimOff {
        shim: PathBuf,
    }

    impl Drop for ShimOff {
        fn drop(&mut self) {
            let _ = Command::new(&self.shim).arg("off").output();
        }
    }

    struct StateStop(Arc<NightlightState>);

    impl Drop for StateStop {
        fn drop(&mut self) {
            self.0.stop();
        }
    }

    struct ChildGuard(Child);

    impl Drop for ChildGuard {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    #[derive(Debug)]
    struct NlFrame {
        on: bool,
        temperature: i32,
        raw: String,
    }

    fn frame_on(b: &[u8]) -> NlFrame {
        let v: Value = serde_json::from_slice(b).unwrap();
        NlFrame {
            on: v["on"].as_bool().unwrap(),
            temperature: v["temperature"].as_i64().unwrap() as i32,
            raw: String::from_utf8_lossy(b).trim().to_string(),
        }
    }

    fn wait_for_frame(
        sub: &TopicSubscriber,
        want: impl Fn(&NlFrame) -> bool,
        desc: &str,
    ) -> NlFrame {
        let deadline = Instant::now() + Duration::from_secs(8);
        loop {
            let now = Instant::now();
            if now >= deadline {
                panic!("no frame with {desc} within 8s");
            }
            match sub.recv_timeout(deadline - now) {
                Some(b) => {
                    let f = frame_on(&b);
                    if want(&f) {
                        return f;
                    }
                }
                None => panic!("no frame with {desc} within 8s"),
            }
        }
    }

    #[test]
    fn nightlight_saved_temp() {
        let _g = test_lock();
        let dir = temp_dir();
        let temp_file = dir.join("toren-nightlight");
        let n = NightlightState::new_with(
            None,
            None,
            dir.clone(),
            temp_file.clone(),
            dir.join("toren-nightlight-schedule.json"),
        );
        assert_eq!(n.saved_temp(), NL_DEFAULT_TEMP);
        fs::write(&temp_file, "3500\n").unwrap();
        assert_eq!(n.saved_temp(), 3500);
        fs::write(&temp_file, "not-a-temp").unwrap();
        assert_eq!(n.saved_temp(), NL_DEFAULT_TEMP);
        fs::write(&temp_file, "0").unwrap();
        assert_eq!(n.saved_temp(), NL_DEFAULT_TEMP);
    }

    #[test]
    fn nightlight_frame_shape() {
        let _g = test_lock();
        let dir = temp_dir();
        let topic = StateTopic::new_state();
        let sub = topic.subscribe();
        let temp_file = dir.join("toren-nightlight");
        let n = NightlightState::new_with(
            Some(topic.clone()),
            None,
            dir.clone(),
            temp_file.clone(),
            dir.join("toren-nightlight-schedule.json"),
        );
        fs::write(&temp_file, "4200\n").unwrap();
        n.publish(true);
        let frame = sub.recv_timeout(Duration::from_secs(1)).unwrap();
        let got = frame_on(&frame);
        assert!(got.on);
        assert_eq!(got.temperature, 4200);
        topic.unsubscribe(&sub);
    }

    #[test]
    fn nightlight_registration() {
        let _g = test_lock();
        let state = temp_dir();
        let _xdg = EnvGuard::set("XDG_STATE_HOME", &state);
        let d = Arc::new(Daemon::new(Some(Arc::new(Client::open_named(
            "does-not-exist",
        )))));
        let handle = start(&d).expect("nightlight start");
        assert!(d.topic("nightlight").is_some());
        for m in ["nightlight.toggle", "nightlight.set"] {
            assert!(d.call_handler(m).is_some(), "call {m} not registered");
        }
        let topic = d.topic("nightlight").unwrap();
        let sub = topic.subscribe();
        let frame = sub
            .recv_timeout(Duration::from_secs(2))
            .expect("startup frame");
        let raw = String::from_utf8_lossy(&frame);
        assert!(raw.contains("\"on\":false"), "startup frame: {raw}");
        assert!(
            raw.contains("\"temperature\":4000"),
            "startup frame: {raw}"
        );
        topic.unsubscribe(&sub);
        handle.stop();
    }

    #[test]
    fn nightlight_proc_comm_is_self() {
        let _g = test_lock();
        let self_pid = std::process::id().to_string();
        assert!(!proc_comm_is(&self_pid, "hyprsunset"));
        let comm = fs::read_to_string("/proc/self/comm").unwrap();
        let comm = comm.trim();
        assert!(proc_comm_is(&self_pid, comm));
        assert!(!proc_comm_is("nope", "x"));
    }

    // A fake backend provider/shim environment: a provider that names the
    // backend in caps and a PATH-shimmed toren-cmd-nightlight that starts/stops
    // a renamed python3 process and writes the marker and temp files.
    struct NlFake {
        state: PathBuf,
        marker: PathBuf,
        temp: PathBuf,
        backend: String,
        shim: PathBuf,
        _env: EnvGuard,
    }

    impl Drop for NlFake {
        fn drop(&mut self) {
            let _ = Command::new(&self.shim).arg("off").output();
        }
    }

    const FAKE_BACKEND_PY: &str =
        "import ctypes, sys, time; ctypes.CDLL(None).prctl(15, sys.argv[1].encode(), 0, 0, 0); time.sleep(600)";

    fn build_nl_fake(backend: &str, caps_fail_first: bool) -> NlFake {
        let state = temp_dir();
        let bin = temp_dir();
        let fake = bin.join(backend);

        let fail = if caps_fail_first { "1" } else { "0" };
        let provider = bin.join("toren-wm-testwm");
        let count = state.join("caps-count");
        let prov_script = r#"#!/usr/bin/env bash
set -u
[[ "${1:-}" == caps ]] || exit 0
if [[ "@FAIL@" == 1 ]]; then
  n=$(cat "@COUNT@" 2>/dev/null || echo 0)
  printf '%s\n' "$((n + 1))" >"@COUNT@"
  if (( n == 0 )); then echo "provider still coming up" >&2; exit 1; fi
fi
printf '%s' '{"name":"testwm","supports":["nightLight"],"nightLightProcess":"@BACKEND@"}'
"#
        .replace("@FAIL@", fail)
        .replace("@COUNT@", count.to_str().unwrap())
        .replace("@BACKEND@", backend);
        write_exec(&provider, &prov_script);

        let pid = state.join("fake.pid");
        let marker = state.join("toren-nightlight-enabled");
        let temp = state.join("toren-nightlight");
        let shim = bin.join("toren-cmd-nightlight");
        let shim_script = r#"#!/usr/bin/env bash
set -u
pid="@PID@"; marker="@MARKER@"; temp="@TEMP@"; fake="@FAKE@"; name="@NAME@"
up() { pgrep -x "$name" >/dev/null 2>&1; }
case "${1:-toggle}" in
  on|toggle)
    printf '%s\n' "${2:-4000}" >"$temp"
    : >"$marker"
    up && exit 0
    sleep 0.3
    setsid python3 -c 'import ctypes, sys, time; ctypes.CDLL(None).prctl(15, sys.argv[1].encode(), 0, 0, 0); time.sleep(600)' "$(basename "$fake")" >/dev/null 2>&1 </dev/null & echo $! >"$pid"
    for _ in $(seq 1 200); do up && break; sleep 0.01; done
    ;;
  off)
    [[ -f $pid ]] && kill "$(cat "$pid")" 2>/dev/null
    rm -f "$pid" "$marker"
    ;;
esac
exit 0
"#
        .replace("@PID@", pid.to_str().unwrap())
        .replace("@MARKER@", marker.to_str().unwrap())
        .replace("@TEMP@", temp.to_str().unwrap())
        .replace("@FAKE@", fake.to_str().unwrap())
        .replace("@NAME@", backend);
        write_exec(&shim, &shim_script);

        let env = prepend_path(&bin);
        NlFake {
            state,
            marker,
            temp,
            backend: backend.to_string(),
            shim,
            _env: env,
        }
    }

    #[test]
    fn nightlight_watcher_end_to_end() {
        let _g = test_lock();
        if !have_python3() {
            return;
        }
        const BACKEND: &str = "nlfakelight";
        let state = temp_dir();
        let _xdg = EnvGuard::set("XDG_STATE_HOME", &state);
        let bin = temp_dir();
        let fake = bin.join(BACKEND);

        let provider = bin.join("toren-wm-testwm");
        let prov_script = r#"#!/usr/bin/env bash
[[ "$1" == caps ]] && printf '%s' '{"name":"testwm","supports":["nightLight"],"workspaceModel":"dynamic","nightLightProcess":"nlfakelight"}'
exit 0
"#;
        write_exec(&provider, prov_script);

        let pid_file = state.join("fake.pid");
        let marker = state.join("toren-nightlight-enabled");
        let temp_file = state.join("toren-nightlight");
        let shim = bin.join("toren-cmd-nightlight");
        let script = r#"#!/usr/bin/env bash
set -u
pid="@PID@"; marker="@MARKER@"; temp="@TEMP@"; fake="@FAKE@"
running() { [[ -f $pid ]] && kill -0 "$(cat "$pid")" 2>/dev/null; }
case "${1:-toggle}" in
  on)
    printf '%s\n' "${2:-4000}" >"$temp"; : >"$marker"
    running && exit 0
    setsid python3 -c 'import ctypes, sys, time; ctypes.CDLL(None).prctl(15, sys.argv[1].encode(), 0, 0, 0); time.sleep(600)' "$(basename "$fake")" >/dev/null 2>&1 </dev/null & echo $! >"$pid"
    ;;
  off)
    running && kill "$(cat "$pid")" 2>/dev/null
    rm -f "$pid" "$marker"
    ;;
  toggle)
    if running; then "$0" off; else "$0" on "$(cat "$temp" 2>/dev/null || echo 4000)"; fi
    ;;
esac
exit 0
"#
        .replace("@PID@", pid_file.to_str().unwrap())
        .replace("@MARKER@", marker.to_str().unwrap())
        .replace("@TEMP@", temp_file.to_str().unwrap())
        .replace("@FAKE@", fake.to_str().unwrap());
        write_exec(&shim, &script);

        let _path = prepend_path(&bin);
        let _shim_off = ShimOff { shim: shim.clone() };
        let d = Arc::new(Daemon::new(Some(Arc::new(Client::open_named("testwm")))));
        let handle = start(&d).expect("nightlight start");
        let topic = d.topic("nightlight").unwrap();
        let sub = topic.subscribe();

        let first = frame_on(&sub.recv_timeout(Duration::from_secs(2)).unwrap());
        assert!(!first.on, "startup frame should be off: {}", first.raw);

        let handler = d.call_handler("nightlight.toggle").unwrap();
        handler(json!({})).expect("toggle on");
        let got = wait_for_frame(&sub, |f| f.on, "on:true");
        assert_eq!(got.temperature, 4000, "after toggle: {}", got.raw);

        let set = d.call_handler("nightlight.set").unwrap();
        set(json!({"on": true, "temperature": 3500})).expect("set temp");
        let got = wait_for_frame(
            &sub,
            |f| f.on && f.temperature == 3500,
            "on:true temperature:3500",
        );
        assert!(got.on);
        assert_eq!(got.temperature, 3500);

        handler(json!({})).expect("toggle off");
        let got = wait_for_frame(&sub, |f| !f.on, "on:false");
        assert!(!got.on);
        topic.unsubscribe(&sub);
        handle.stop();
    }

    #[test]
    fn nightlight_intent_publishes_truth_after_spawn() {
        let _g = test_lock();
        if !have_python3() {
            return;
        }
        let f = build_nl_fake("nlfakeintent", false);
        let topic = StateTopic::new_state();
        let sub = topic.subscribe();
        let n = NightlightState::new_with(
            Some(topic.clone()),
            Some(Arc::new(Client::open_named("testwm"))),
            f.state.clone(),
            f.temp.clone(),
            f.state.join("toren-nightlight-schedule.json"),
        );
        n.intent(&["on", "4200"]).expect("intent on");
        let got = wait_for_frame(&sub, |fr| fr.on, "on:true");
        assert_eq!(got.temperature, 4200, "intent frame: {}", got.raw);
        topic.unsubscribe(&sub);
    }

    #[test]
    fn nightlight_watcher_settles_marker_before_backend() {
        let _g = test_lock();
        if !have_python3() {
            return;
        }
        let f = build_nl_fake("nlfakewatch", false);
        let topic = StateTopic::new_state();
        let sub = topic.subscribe();
        let n = Arc::new(NightlightState::new_with(
            Some(topic.clone()),
            Some(Arc::new(Client::open_named("testwm"))),
            f.state.clone(),
            f.temp.clone(),
            f.state.join("toren-nightlight-schedule.json"),
        ));
        let _stop = StateStop(n.clone());
        n.start_watch();

        let first = wait_for_frame(&sub, |_| true, "startup");
        assert!(!first.on, "startup frame should be off: {}", first.raw);

        fs::write(&f.temp, "4600\n").unwrap();
        let marker_at = Instant::now();
        fs::write(&f.marker, b"").unwrap();
        thread::sleep(Duration::from_millis(50));
        let back = Command::new("python3")
            .arg("-c")
            .arg(FAKE_BACKEND_PY)
            .arg(&f.backend)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("start late backend");
        let _child = ChildGuard(back);

        let got = wait_for_frame(&sub, |fr| fr.on, "on:true");
        assert_eq!(got.temperature, 4600, "settled frame: {}", got.raw);
        assert!(
            marker_at.elapsed() <= Duration::from_millis(3500),
            "watcher took {:?} to settle to on, want the settle not the 5s poll",
            marker_at.elapsed()
        );
        topic.unsubscribe(&sub);
    }

    #[test]
    fn nightlight_lazy_backend_name() {
        let _g = test_lock();
        if !have_python3() {
            return;
        }
        let f = build_nl_fake("nlfakelazy", true);
        let topic = StateTopic::new_state();
        let sub = topic.subscribe();
        let n = NightlightState::new_with(
            Some(topic.clone()),
            Some(Arc::new(Client::open_named("testwm"))),
            f.state.clone(),
            f.temp.clone(),
            f.state.join("toren-nightlight-schedule.json"),
        );

        let err = n.intent("on").unwrap_err();
        assert_eq!(err, ERR_NIGHTLIGHT_UNAVAILABLE);
        let got = wait_for_frame(&sub, |_| true, "off");
        assert!(!got.on, "frame after refused intent should be off: {}", got.raw);

        n.intent(&["on", "4000"]).expect("second intent");
        let got = wait_for_frame(&sub, |fr| fr.on, "on:true");
        assert!(got.on, "frame after working intent should be on: {}", got.raw);
        topic.unsubscribe(&sub);
    }
}
