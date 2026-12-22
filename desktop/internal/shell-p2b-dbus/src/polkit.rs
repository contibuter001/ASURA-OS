//! PolicyKit1 authentication agent.
//!
//! Registers on the system bus, receives BeginAuthentication from polkitd, runs
//! the PAM conversation through the setuid or socket-activated helper, and
//! publishes prompt state on the `polkit` topic. Helper paths and the session
//! bus are injectable so tests never touch live polkit.

use crate::{publish_frame, PublishFn, VariantValue};
use serde::Serialize;
use std::collections::HashMap;
use std::env;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

pub const POLKIT_AUTHORITY_NAME: &str = "org.freedesktop.PolicyKit1";
pub const POLKIT_AUTHORITY_PATH: &str = "/org/freedesktop/PolicyKit1/Authority";
pub const POLKIT_AUTHORITY_IFACE: &str = "org.freedesktop.PolicyKit1.Authority";
pub const POLKIT_AGENT_IFACE: &str = "org.freedesktop.PolicyKit1.AuthenticationAgent";
pub const POLKIT_AGENT_PATH: &str = "/org/freedesktop/PolicyKit1/AuthenticationAgent";
pub const POLKIT_ERROR_FAILED: &str = "org.freedesktop.PolicyKit1.Error.Failed";

pub const POLKIT_MAX_ATTEMPTS: usize = 3;
pub const POLKIT_RETRY_ERROR: &str = "Authentication failed. Try again.";
pub const POLKIT_FAILED: &str = "authentication failed";
pub const POLKIT_CANCELLED: &str = "cancelled by user";
pub const POLKIT_NO_IDENTITY: &str = "no unix-user identity found";

pub const DEFAULT_HELPER_PATH: &str = "/usr/lib/polkit-1/polkit-agent-helper-1";
pub const DEFAULT_HELPER_SOCKET: &str = "/run/polkit/agent-helper.socket";

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct PolkitFrame {
    pub active: bool,
    pub message: String,
    pub info: String,
    pub error: String,
    pub prompt: String,
    pub echo: bool,
    pub fingerprint: String,
}

#[derive(Clone, Debug, Default)]
pub struct PolkitIdentity {
    pub kind: String,
    pub details: HashMap<String, VariantValue>,
}

#[derive(Clone, Debug, Default)]
pub struct PolkitSubject {
    pub kind: String,
    pub details: HashMap<String, VariantValue>,
}

/// Looks up a login name for a uid. Tests inject a fake map.
pub trait UserLookup: Send + Sync {
    fn username_for_uid(&self, uid: u32) -> Option<String>;
}

pub struct PasswdLookup;

impl UserLookup for PasswdLookup {
    fn username_for_uid(&self, uid: u32) -> Option<String> {
        let status = fs::read_to_string("/etc/passwd").ok()?;
        for line in status.lines() {
            let mut parts = line.split(':');
            let name = parts.next()?;
            let _pw = parts.next()?;
            let id = parts.next()?;
            if id.parse::<u32>().ok() == Some(uid) {
                return Some(name.to_owned());
            }
        }
        None
    }
}

struct PromptInner {
    cookie: String,
    resp_tx: mpsc::Sender<String>,
    cancel: Arc<AtomicBool>,
}

pub struct PolkitAgent {
    publisher: Option<PublishFn>,
    lookup: Arc<dyn UserLookup>,
    helper_path: Mutex<PathBuf>,
    helper_socket: Mutex<PathBuf>,
    state: Mutex<PolkitFrame>,
    current: Mutex<Option<PromptInner>>,
    resp_rx: Mutex<Option<mpsc::Receiver<String>>>,
}

impl PolkitAgent {
    pub fn new(publisher: Option<PublishFn>, lookup: Arc<dyn UserLookup>) -> Self {
        Self {
            publisher,
            lookup,
            helper_path: Mutex::new(PathBuf::from(DEFAULT_HELPER_PATH)),
            helper_socket: Mutex::new(PathBuf::from(DEFAULT_HELPER_SOCKET)),
            state: Mutex::new(PolkitFrame::default()),
            current: Mutex::new(None),
            resp_rx: Mutex::new(None),
        }
    }

    pub fn set_helper_path(&self, path: impl Into<PathBuf>) {
        *self.helper_path.lock().unwrap() = path.into();
    }

    pub fn set_helper_socket(&self, path: impl Into<PathBuf>) {
        *self.helper_socket.lock().unwrap() = path.into();
    }

    pub fn helper_path(&self) -> PathBuf {
        self.helper_path.lock().unwrap().clone()
    }

    pub fn helper_socket(&self) -> PathBuf {
        self.helper_socket.lock().unwrap().clone()
    }

    pub fn state(&self) -> PolkitFrame {
        self.state.lock().unwrap().clone()
    }

    pub fn publish(&self) {
        let frame = self.state.lock().unwrap().clone();
        if let Ok(bytes) = serde_json::to_vec(&frame) {
            publish_frame(&self.publisher, bytes);
        }
    }

    pub fn submit(&self, password: &str) {
        let current = self.current.lock().unwrap();
        if let Some(p) = current.as_ref() {
            let _ = p.resp_tx.send(password.to_owned());
        }
    }

    pub fn cancel_current(&self) {
        let current = self.current.lock().unwrap();
        if let Some(p) = current.as_ref() {
            p.cancel.store(true, Ordering::SeqCst);
        }
    }

    pub fn cancel_authentication(&self, cookie: &str) {
        let current = self.current.lock().unwrap();
        if let Some(p) = current.as_ref() {
            if p.cookie == cookie {
                p.cancel.store(true, Ordering::SeqCst);
            }
        }
    }

    fn set_prompt(&self, prompt: String, echo: bool) {
        {
            let mut s = self.state.lock().unwrap();
            s.prompt = prompt;
            s.echo = echo;
        }
        self.publish();
    }

    fn set_error(&self, msg: &str) {
        {
            let mut s = self.state.lock().unwrap();
            s.error = msg.to_owned();
            s.prompt.clear();
        }
        self.publish();
    }

    fn set_info(&self, msg: &str) {
        self.state.lock().unwrap().info = msg.to_owned();
        self.publish();
    }

    fn set_fingerprint(&self, state: &str) {
        self.state.lock().unwrap().fingerprint = state.to_owned();
        self.publish();
    }

    /// BeginAuthentication: pick a unix-user, run up to three helper attempts.
    pub fn begin_authentication(
        &self,
        _action_id: &str,
        message: &str,
        cookie: &str,
        identities: &[PolkitIdentity],
    ) -> Result<(), String> {
        let username = polkit_pick_user(identities, self.lookup.as_ref())
            .ok_or_else(|| POLKIT_NO_IDENTITY.to_string())?;
        let (resp_tx, resp_rx) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        {
            *self.current.lock().unwrap() = Some(PromptInner {
                cookie: cookie.to_owned(),
                resp_tx,
                cancel: Arc::clone(&cancel),
            });
            *self.resp_rx.lock().unwrap() = Some(resp_rx);
            *self.state.lock().unwrap() = PolkitFrame {
                active: true,
                message: message.to_owned(),
                ..PolkitFrame::default()
            };
        }
        self.publish();

        let result = (|| {
            for attempt in 0..POLKIT_MAX_ATTEMPTS {
                let (ok, cancelled, err) = self.converse(&username, cookie, &cancel)?;
                if cancelled {
                    return Err(POLKIT_CANCELLED.to_string());
                }
                if let Some(e) = err {
                    eprintln!("toren-shell: polkit conversation: {e}");
                }
                if ok {
                    return Ok(());
                }
                if attempt < POLKIT_MAX_ATTEMPTS - 1 {
                    self.set_error(POLKIT_RETRY_ERROR);
                }
            }
            Err(POLKIT_FAILED.to_string())
        })();

        {
            let mut current = self.current.lock().unwrap();
            if current.as_ref().map(|p| p.cookie.as_str()) == Some(cookie) {
                *current = None;
                *self.state.lock().unwrap() = PolkitFrame::default();
            }
            *self.resp_rx.lock().unwrap() = None;
        }
        self.publish();
        result
    }

    /// One helper conversation. Returns (gained, cancelled, optional error).
    pub fn converse(
        &self,
        username: &str,
        cookie: &str,
        cancel: &AtomicBool,
    ) -> Result<(bool, bool, Option<String>), String> {
        let mut helper = open_polkit_helper(
            username,
            cookie,
            &self.helper_path(),
            &self.helper_socket(),
        )?;
        let initial = helper.initial.clone();
        helper.write_all(initial.as_bytes()).map_err(|e| e.to_string())?;

        let (line_tx, line_rx) = mpsc::channel();
        let reader = helper.take_reader();
        thread::spawn(move || {
            let mut reader = reader;
            let mut line = String::new();
            loop {
                line.clear();
                match reader.read_line(&mut line) {
                    Ok(0) => break,
                    Ok(_) => {
                        let trimmed = line.trim_end_matches(['\n', '\r']).to_string();
                        if line_tx.send(trimmed).is_err() {
                            break;
                        }
                    }
                    Err(_) => break,
                }
            }
        });

        let mut gained = false;
        let mut awaiting = false;
        self.set_fingerprint("");
        loop {
            if cancel.load(Ordering::SeqCst) {
                helper.stop();
                return Ok((false, true, None));
            }
            match line_rx.recv_timeout(Duration::from_millis(20)) {
                Ok(line) => match classify_helper_line(&line) {
                    HelperLine::PromptOff(msg) => {
                        self.set_prompt(unescape_g_str(&msg), false);
                        awaiting = true;
                    }
                    HelperLine::PromptOn(msg) => {
                        self.set_prompt(unescape_g_str(&msg), true);
                        awaiting = true;
                    }
                    HelperLine::TextInfo(msg) => {
                        let msg = unescape_g_str(&msg);
                        if mentions_finger(&msg) {
                            self.set_fingerprint("scanning");
                        }
                        self.set_info(&msg);
                    }
                    HelperLine::ErrorMsg(msg) => {
                        let msg = unescape_g_str(&msg);
                        if mentions_finger(&msg) {
                            self.set_fingerprint("fail");
                        }
                        self.set_error(&msg);
                    }
                    HelperLine::Success => gained = true,
                    HelperLine::Failure => gained = false,
                    HelperLine::Other(raw) => {
                        eprintln!("toren-shell: polkit helper said {raw:?}");
                        self.set_info(&unescape_g_str(&raw));
                    }
                },
                Err(RecvTimeoutError::Timeout) => {
                    if awaiting {
                        if let Some(rx) = self.resp_rx.lock().unwrap().as_ref() {
                            if let Ok(pw) = rx.try_recv() {
                                awaiting = false;
                                let _ = helper.write_all(format!("{pw}\n").as_bytes());
                            }
                        }
                    }
                }
                Err(RecvTimeoutError::Disconnected) => {
                    helper.stop();
                    return Ok((gained, false, None));
                }
            }
        }
    }
}

enum HelperLine {
    PromptOff(String),
    PromptOn(String),
    TextInfo(String),
    ErrorMsg(String),
    Success,
    Failure,
    Other(String),
}

fn classify_helper_line(line: &str) -> HelperLine {
    if let Some(rest) = line.strip_prefix("PAM_PROMPT_ECHO_OFF ") {
        HelperLine::PromptOff(rest.to_owned())
    } else if let Some(rest) = line.strip_prefix("PAM_PROMPT_ECHO_ON ") {
        HelperLine::PromptOn(rest.to_owned())
    } else if let Some(rest) = line.strip_prefix("PAM_TEXT_INFO ") {
        HelperLine::TextInfo(rest.to_owned())
    } else if let Some(rest) = line.strip_prefix("PAM_ERROR_MSG ") {
        HelperLine::ErrorMsg(rest.to_owned())
    } else if line == "SUCCESS" {
        HelperLine::Success
    } else if line == "FAILURE" {
        HelperLine::Failure
    } else {
        HelperLine::Other(line.to_owned())
    }
}

struct HelperIo {
    writer: Box<dyn Write + Send>,
    reader: Option<BufReader<Box<dyn std::io::Read + Send>>>,
    child: Option<Child>,
    stream: Option<UnixStream>,
    initial: String,
}

impl HelperIo {
    fn take_reader(&mut self) -> BufReader<Box<dyn std::io::Read + Send>> {
        self.reader.take().expect("helper reader")
    }

    fn write_all(&mut self, bytes: &[u8]) -> std::io::Result<()> {
        self.writer.write_all(bytes)?;
        self.writer.flush()
    }

    fn stop(&mut self) {
        if let Some(stream) = self.stream.take() {
            let _ = stream.shutdown(std::net::Shutdown::Both);
        }
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl Drop for HelperIo {
    fn drop(&mut self) {
        self.stop();
    }
}

pub fn polkit_helper_is_setuid(path: &Path) -> bool {
    fs::metadata(path)
        .map(|m| m.permissions().mode() & 0o4000 != 0)
        .unwrap_or(false)
}

pub fn polkit_helper_command(helper: &Path, username: &str, cookie: &str) -> (Vec<String>, String) {
    if polkit_helper_is_setuid(helper) {
        (
            vec![
                helper.to_string_lossy().into_owned(),
                username.to_owned(),
            ],
            format!("{cookie}\n"),
        )
    } else {
        (
            vec![
                helper.to_string_lossy().into_owned(),
                "--socket-activated".into(),
            ],
            format!("{username}\n{cookie}\n"),
        )
    }
}

fn open_polkit_helper(
    username: &str,
    cookie: &str,
    helper_path: &Path,
    helper_socket: &Path,
) -> Result<HelperIo, String> {
    if helper_socket.exists() {
        if let Ok(stream) = UnixStream::connect(helper_socket) {
            let writer = stream.try_clone().map_err(|e| e.to_string())?;
            let reader = stream.try_clone().map_err(|e| e.to_string())?;
            return Ok(HelperIo {
                writer: Box::new(writer),
                reader: Some(BufReader::new(Box::new(reader))),
                child: None,
                stream: Some(stream),
                initial: format!("{username}\n{cookie}\n"),
            });
        }
    }
    let (argv, initial) = polkit_helper_command(helper_path, username, cookie);
    let mut cmd = Command::new(&argv[0]);
    cmd.args(&argv[1..])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = {
        let mut attempts = 0;
        loop {
            match cmd.spawn() {
                Ok(child) => break child,
                Err(e) if e.raw_os_error() == Some(26) && attempts < 10 => {
                    attempts += 1;
                    std::thread::sleep(Duration::from_millis(5));
                }
                Err(e) => return Err(e.to_string()),
            }
        }
    };
    let stdin = child.stdin.take().ok_or("helper stdin")?;
    let stdout = child.stdout.take().ok_or("helper stdout")?;
    Ok(HelperIo {
        writer: Box::new(stdin),
        reader: Some(BufReader::new(Box::new(stdout))),
        child: Some(child),
        stream: None,
        initial,
    })
}

pub fn mentions_finger(msg: &str) -> bool {
    let m = msg.to_ascii_lowercase();
    m.contains("finger") || m.contains("swipe")
}

pub fn unescape_g_str(s: &str) -> String {
    if !s.contains('\\') {
        return s.to_owned();
    }
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let c = bytes[i];
        if c != b'\\' || i + 1 >= bytes.len() {
            out.push(c);
            i += 1;
            continue;
        }
        i += 1;
        match bytes[i] {
            b'n' => out.push(b'\n'),
            b't' => out.push(b'\t'),
            b'r' => out.push(b'\r'),
            b'b' => out.push(0x08),
            b'f' => out.push(0x0c),
            b'v' => out.push(0x0b),
            b'\\' => out.push(b'\\'),
            b'"' => out.push(b'"'),
            n @ b'0'..=b'7' => {
                let mut oct = vec![n];
                while oct.len() < 3 && i + 1 < bytes.len() && (b'0'..=b'7').contains(&bytes[i + 1])
                {
                    i += 1;
                    oct.push(bytes[i]);
                }
                if let Ok(text) = std::str::from_utf8(&oct) {
                    if let Ok(v) = u8::from_str_radix(text, 8) {
                        out.push(v);
                    }
                }
            }
            other => out.push(other),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub fn polkit_pick_user(identities: &[PolkitIdentity], lookup: &dyn UserLookup) -> Option<String> {
    for id in identities {
        if id.kind != "unix-user" {
            continue;
        }
        let Some(uid) = id.details.get("uid").and_then(VariantValue::as_u32) else {
            continue;
        };
        if let Some(name) = lookup.username_for_uid(uid) {
            return Some(name);
        }
    }
    None
}

pub fn polkit_locale() -> String {
    for key in ["LC_ALL", "LC_MESSAGES", "LANG"] {
        if let Ok(v) = env::var(key) {
            if !v.is_empty() {
                return v;
            }
        }
    }
    "en_US.UTF-8".into()
}

pub fn polkit_session_subject(session_id: &str) -> Result<PolkitSubject, String> {
    if session_id.is_empty() {
        return Err("no session id".into());
    }
    let mut details = HashMap::new();
    details.insert(
        "session-id".into(),
        VariantValue::String(session_id.to_owned()),
    );
    Ok(PolkitSubject {
        kind: "unix-session".into(),
        details,
    })
}

/// Whether the daemon should register the live agent. Tests pass the env value
/// rather than mutating process-wide state that could enable a live agent.
pub fn polkit_agent_enabled(flag: Option<&str>) -> bool {
    flag == Some("1")
}

pub fn polkit_call_names() -> &'static [&'static str] {
    &["polkit.submit", "polkit.cancel"]
}

/// Start result used by the daemon: topic and calls always exist; the bus is
/// touched only when the agent flag is set and the helper is present.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PolkitStart {
    pub topic: &'static str,
    pub calls: Vec<&'static str>,
    pub register_agent: bool,
}

pub fn start_polkit(agent_flag: Option<&str>, helper_present: bool) -> PolkitStart {
    PolkitStart {
        topic: "polkit",
        calls: polkit_call_names().to_vec(),
        register_agent: polkit_agent_enabled(agent_flag) && helper_present,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};

    static TEST_SEQ: AtomicU64 = AtomicU64::new(1);

    struct MapLookup {
        uid: u32,
        name: String,
    }
    impl UserLookup for MapLookup {
        fn username_for_uid(&self, uid: u32) -> Option<String> {
            if uid == self.uid {
                Some(self.name.clone())
            } else {
                None
            }
        }
    }

    fn temp_dir() -> PathBuf {
        let n = TEST_SEQ.fetch_add(1, Ordering::SeqCst);
        let dir = env::temp_dir().join(format!(
            "toren-polkit-{}-{}-{}",
            std::process::id(),
            n,
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn fake_helper(body: &str) -> PathBuf {
        let dir = temp_dir();
        let path = dir.join("polkit-agent-helper-1");
        fs::write(&path, format!("#!/bin/sh\n{body}")).unwrap();
        let mut perms = fs::metadata(&path).unwrap().permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&path, perms).unwrap();
        path
    }

    fn agent_with_helper(path: &Path) -> PolkitAgent {
        let agent = PolkitAgent::new(
            None,
            Arc::new(MapLookup {
                uid: 1000,
                name: "me".into(),
            }),
        );
        agent.set_helper_path(path);
        agent.set_helper_socket(path.parent().unwrap().join("absent.socket"));
        agent
    }

    fn converse_with_password(agent: &PolkitAgent, password: Option<&str>) -> (bool, bool) {
        let (tx, rx) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        *agent.current.lock().unwrap() = Some(PromptInner {
            cookie: "C".into(),
            resp_tx: tx,
            cancel: Arc::clone(&cancel),
        });
        *agent.resp_rx.lock().unwrap() = Some(rx);
        if let Some(pw) = password {
            agent.submit(pw);
        }
        let (gained, cancelled, err) = agent.converse("me", "C", &cancel).unwrap();
        assert!(err.is_none());
        (gained, cancelled)
    }

    #[test]
    fn unescape_g_str_reverses_helper_escapes() {
        let cases = [
            ("Password: ", "Password: "),
            (r"line1\nline2", "line1\nline2"),
            (r"tab\there", "tab\there"),
            (r"back\\slash", r"back\slash"),
            (r#"quote\"q"#, "quote\"q"),
            (r"octal\101", "octalA"),
            ("plain no escapes", "plain no escapes"),
        ];
        for (input, want) in cases {
            assert_eq!(unescape_g_str(input), want, "unescape_g_str({input:?})");
        }
    }

    #[test]
    fn helper_command_socket_mode_for_non_setuid() {
        let path = fake_helper("true\n");
        let (argv, initial) = polkit_helper_command(&path, "alice", "cookie123");
        assert_eq!(argv.len(), 2);
        assert_eq!(argv[0], path.to_string_lossy());
        assert_eq!(argv[1], "--socket-activated");
        assert_eq!(initial, "alice\ncookie123\n");
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn converse_success_publishes_prompt() {
        let path = fake_helper(
            "read u\nread c\nprintf 'PAM_TEXT_INFO please authenticate\\n'\nprintf 'PAM_PROMPT_ECHO_OFF Password: \\n'\nread pw\n[ \"$pw\" = \"hunter2\" ] && printf 'SUCCESS\\n' || printf 'FAILURE\\n'\n",
        );
        let agent = agent_with_helper(&path);
        let (gained, cancelled) = converse_with_password(&agent, Some("hunter2"));
        assert!(!cancelled);
        assert!(gained);
        let state = agent.state();
        assert_eq!(state.info, "please authenticate");
        assert_eq!(state.prompt, "Password: ");
        assert!(!state.echo);
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn converse_failure_does_not_gain() {
        let path = fake_helper(
            "read u\nread c\nprintf 'PAM_PROMPT_ECHO_OFF Password: \\n'\nread pw\n[ \"$pw\" = \"hunter2\" ] && printf 'SUCCESS\\n' || printf 'FAILURE\\n'\n",
        );
        let agent = agent_with_helper(&path);
        let (gained, cancelled) = converse_with_password(&agent, Some("wrong"));
        assert!(!cancelled);
        assert!(!gained);
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn converse_cancel_unwinds() {
        let path = fake_helper(
            "read u\nread c\nprintf 'PAM_PROMPT_ECHO_OFF Password: \\n'\nread pw\nprintf 'SUCCESS\\n'\n",
        );
        let agent = agent_with_helper(&path);
        let (tx, rx) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(true));
        *agent.current.lock().unwrap() = Some(PromptInner {
            cookie: "C".into(),
            resp_tx: tx,
            cancel: Arc::clone(&cancel),
        });
        *agent.resp_rx.lock().unwrap() = Some(rx);
        let (gained, cancelled, err) = agent.converse("me", "C", &cancel).unwrap();
        assert!(err.is_none());
        assert!(!gained);
        assert!(cancelled);
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn converse_fingerprint_scanning() {
        let path = fake_helper(
            "read u\nread c\nprintf 'PAM_TEXT_INFO Place your finger on the fingerprint reader\\n'\nprintf 'PAM_PROMPT_ECHO_OFF Password: \\n'\nread pw\nprintf 'SUCCESS\\n'\n",
        );
        let agent = agent_with_helper(&path);
        let _ = converse_with_password(&agent, Some("pw"));
        assert_eq!(agent.state().fingerprint, "scanning");
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn converse_fingerprint_fail() {
        let path = fake_helper(
            "read u\nread c\nprintf 'PAM_ERROR_MSG Failed to match fingerprint\\n'\nprintf 'PAM_PROMPT_ECHO_OFF Password: \\n'\nread pw\nprintf 'FAILURE\\n'\n",
        );
        let agent = agent_with_helper(&path);
        let _ = converse_with_password(&agent, Some("x"));
        assert_eq!(agent.state().fingerprint, "fail");
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn converse_fingerprint_success_without_response() {
        let path = fake_helper(
            "read u\nread c\nprintf 'PAM_TEXT_INFO Place your finger on the reader\\n'\nprintf 'PAM_PROMPT_ECHO_OFF Password: \\n'\nprintf 'SUCCESS\\n'\n",
        );
        let agent = Arc::new(agent_with_helper(&path));
        let agent2 = Arc::clone(&agent);
        let handle = thread::spawn(move || {
            let (tx, rx) = mpsc::channel();
            let cancel = Arc::new(AtomicBool::new(false));
            *agent2.current.lock().unwrap() = Some(PromptInner {
                cookie: "C".into(),
                resp_tx: tx,
                cancel: Arc::clone(&cancel),
            });
            *agent2.resp_rx.lock().unwrap() = Some(rx);
            agent2.converse("me", "C", &cancel)
        });
        let result = handle.join().unwrap().unwrap();
        assert!(result.2.is_none());
        assert!(!result.1);
        assert!(result.0);
        assert_eq!(agent.state().fingerprint, "scanning");
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn mentions_finger_matches_pam_fprintd() {
        for m in [
            "Place your finger on the reader",
            "Swipe your finger",
            "Failed to match fingerprint",
        ] {
            assert!(mentions_finger(m), "{m}");
        }
        for m in ["Password: ", "Authentication failure", "Sorry, try again"] {
            assert!(!mentions_finger(m), "{m}");
        }
    }

    #[test]
    fn pick_user_resolves_unix_user() {
        let lookup = MapLookup {
            uid: 1000,
            name: "mohit".into(),
        };
        let ids = vec![
            PolkitIdentity {
                kind: "unix-group".into(),
                details: HashMap::from([("gid".into(), VariantValue::UInt32(0))]),
            },
            PolkitIdentity {
                kind: "unix-user".into(),
                details: HashMap::from([("uid".into(), VariantValue::UInt32(1000))]),
            },
        ];
        assert_eq!(
            polkit_pick_user(&ids, &lookup).as_deref(),
            Some("mohit")
        );
        assert!(polkit_pick_user(
            &[PolkitIdentity {
                kind: "unix-group".into(),
                details: HashMap::new(),
            }],
            &lookup
        )
        .is_none());
    }

    #[test]
    fn submit_and_cancel_route_to_prompt() {
        let agent = PolkitAgent::new(
            None,
            Arc::new(MapLookup {
                uid: 1,
                name: "x".into(),
            }),
        );
        let (tx, rx) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        *agent.current.lock().unwrap() = Some(PromptInner {
            cookie: "C".into(),
            resp_tx: tx,
            cancel: Arc::clone(&cancel),
        });
        agent.submit("secret");
        assert_eq!(rx.recv().unwrap(), "secret");
        agent.cancel_current();
        assert!(cancel.load(Ordering::SeqCst));
        *agent.current.lock().unwrap() = None;
        agent.submit("ignored");
    }

    #[test]
    fn start_polkit_registers_calls_without_bus() {
        let start = start_polkit(Some(""), true);
        assert_eq!(start.topic, "polkit");
        assert_eq!(start.calls, vec!["polkit.submit", "polkit.cancel"]);
        assert!(!start.register_agent);
        let enabled = start_polkit(Some("1"), true);
        assert!(enabled.register_agent);
        let missing = start_polkit(Some("1"), false);
        assert!(!missing.register_agent);
    }
}
