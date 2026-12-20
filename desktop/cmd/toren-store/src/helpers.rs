use std::env;
use std::fs;
use std::io::{self, Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Context carries a cancellation flag and, optionally, a deadline, mirroring
/// Go's context.Context at the few places this backend needs it.
pub struct Context {
    cancel: CancelSource,
    deadline: Option<Instant>,
}

enum CancelSource {
    None,
    Arc(Arc<AtomicBool>),
    Static(&'static AtomicBool),
}

impl Context {
    pub fn new() -> Self {
        Context {
            cancel: CancelSource::None,
            deadline: None,
        }
    }

    pub fn with_timeout(duration: Duration) -> Self {
        Context {
            cancel: CancelSource::None,
            deadline: Some(Instant::now() + duration),
        }
    }

    pub fn from_arc(flag: Arc<AtomicBool>, deadline: Option<Instant>) -> Self {
        Context {
            cancel: CancelSource::Arc(flag),
            deadline,
        }
    }

    pub fn from_static(flag: &'static AtomicBool) -> Self {
        Context {
            cancel: CancelSource::Static(flag),
            deadline: None,
        }
    }

    pub fn cancel(&self) {
        match &self.cancel {
            CancelSource::Arc(flag) => flag.store(true, Ordering::SeqCst),
            CancelSource::Static(flag) => flag.store(true, Ordering::SeqCst),
            CancelSource::None => {}
        }
    }

    pub fn is_cancelled(&self) -> bool {
        let flagged = match &self.cancel {
            CancelSource::None => false,
            CancelSource::Arc(flag) => flag.load(Ordering::SeqCst),
            CancelSource::Static(flag) => flag.load(Ordering::SeqCst),
        };
        if flagged {
            return true;
        }
        matches!(self.deadline, Some(at) if Instant::now() >= at)
    }
}

impl Default for Context {
    fn default() -> Self {
        Context::new()
    }
}

/// CommandFailure mirrors the useful parts of Go's exec error: whether the
/// process could be started, its exit code, and captured output.
#[derive(Debug, Clone)]
pub struct CommandFailure {
    pub message: String,
    pub exit_code: Option<i32>,
    pub output: Vec<u8>,
}

impl CommandFailure {
    fn spawn_error(program: &str, err: io::Error) -> Self {
        let message = if err.kind() == io::ErrorKind::NotFound {
            if program.contains('/') {
                format!("fork/exec {}: no such file or directory", program)
            } else {
                format!("exec: {:?}: executable file not found in $PATH", program)
            }
        } else {
            format!("fork/exec {}: {}", program, err)
        };
        CommandFailure {
            message,
            exit_code: None,
            output: Vec::new(),
        }
    }
}

impl std::fmt::Display for CommandFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

pub struct CommandOutput {
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

impl CommandOutput {
    pub fn combined(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.stdout.len() + self.stderr.len());
        out.extend_from_slice(&self.stdout);
        out.extend_from_slice(&self.stderr);
        out
    }
}

fn exit_signal_name(signal: i32) -> &'static str {
    match signal {
        libc::SIGHUP => "hangup",
        libc::SIGINT => "interrupt",
        libc::SIGQUIT => "quit",
        libc::SIGILL => "illegal instruction",
        libc::SIGABRT => "aborted",
        libc::SIGFPE => "floating point exception",
        libc::SIGKILL => "killed",
        libc::SIGSEGV => "segmentation fault",
        libc::SIGPIPE => "broken pipe",
        libc::SIGALRM => "alarm clock",
        libc::SIGTERM => "terminated",
        _ => "",
    }
}

fn status_failure(status: std::process::ExitStatus) -> (String, Option<i32>) {
    use std::os::unix::process::ExitStatusExt;
    if let Some(code) = status.code() {
        return (format!("exit status {}", code), Some(code));
    }
    if let Some(sig) = status.signal() {
        let name = exit_signal_name(sig);
        let message = if name.is_empty() {
            format!("signal: {}", sig)
        } else {
            format!("signal: {}", name)
        };
        return (message, None);
    }
    ("command failed".to_string(), None)
}

/// Runs a command to completion. Output is only captured when `capture` is
/// true; otherwise stdout/stderr are connected to the null device, mirroring
/// Go's exec.Cmd defaults. The child is killed if `ctx` is cancelled or its
/// deadline passes.
pub fn run_command(
    ctx: &Context,
    program: &str,
    args: &[&str],
    capture: bool,
) -> Result<CommandOutput, CommandFailure> {
    if ctx.is_cancelled() {
        return Err(CommandFailure {
            message: "context canceled".to_string(),
            exit_code: None,
            output: Vec::new(),
        });
    }

    let mut command = Command::new(program);
    command.args(args);
    if capture {
        command.stdout(Stdio::piped()).stderr(Stdio::piped());
    } else {
        command.stdout(Stdio::null()).stderr(Stdio::null());
    }

    let mut child = command
        .spawn()
        .map_err(|err| CommandFailure::spawn_error(program, err))?;

    let stdout_reader = if capture {
        let pipe = child.stdout.take();
        Some(std::thread::spawn(move || {
            let mut buf = Vec::new();
            if let Some(mut pipe) = pipe {
                let _ = pipe.read_to_end(&mut buf);
            }
            buf
        }))
    } else {
        None
    };
    let stderr_reader = if capture {
        let pipe = child.stderr.take();
        Some(std::thread::spawn(move || {
            let mut buf = Vec::new();
            if let Some(mut pipe) = pipe {
                let _ = pipe.read_to_end(&mut buf);
            }
            buf
        }))
    } else {
        None
    };

    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {
                if ctx.is_cancelled() {
                    let _ = child.kill();
                    let _ = child.wait();
                    let mut output = Vec::new();
                    if let Some(handle) = stdout_reader {
                        output.extend_from_slice(&handle.join().unwrap_or_default());
                    }
                    if let Some(handle) = stderr_reader {
                        output.extend_from_slice(&handle.join().unwrap_or_default());
                    }
                    return Err(CommandFailure {
                        message: "signal: killed".to_string(),
                        exit_code: None,
                        output,
                    });
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            Err(err) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(CommandFailure {
                    message: err.to_string(),
                    exit_code: None,
                    output: Vec::new(),
                });
            }
        }
    };

    let stdout = stdout_reader
        .map(|h| h.join().unwrap_or_default())
        .unwrap_or_default();
    let stderr = stderr_reader
        .map(|h| h.join().unwrap_or_default())
        .unwrap_or_default();

    if status.success() {
        Ok(CommandOutput { stdout, stderr })
    } else {
        let (message, exit_code) = status_failure(status);
        let mut output = Vec::with_capacity(stdout.len() + stderr.len());
        output.extend_from_slice(&stdout);
        output.extend_from_slice(&stderr);
        Err(CommandFailure {
            message,
            exit_code,
            output,
        })
    }
}

pub fn have(name: &str) -> bool {
    if name.contains('/') {
        return is_executable(Path::new(name));
    }
    let path = env_string("PATH");
    for dir in env::split_paths(&path) {
        let candidate = if dir.as_os_str().is_empty() {
            PathBuf::from(name)
        } else {
            dir.join(name)
        };
        if is_executable(&candidate) {
            return true;
        }
    }
    false
}

fn is_executable(path: &Path) -> bool {
    match fs::metadata(path) {
        Ok(meta) => meta.is_file() && (meta.permissions().mode() & 0o111 != 0),
        Err(_) => false,
    }
}

pub fn env_string(name: &str) -> String {
    match env::var(name) {
        Ok(value) => value,
        Err(_) => String::new(),
    }
}

pub fn home_dir() -> PathBuf {
    PathBuf::from(env_string("HOME"))
}

pub fn config_home() -> PathBuf {
    let value = env_string("XDG_CONFIG_HOME");
    if !value.is_empty() {
        PathBuf::from(value)
    } else {
        home_dir().join(".config")
    }
}

pub fn emit_stage(stage: &str, percent: i32) {
    let mut out = io::stdout().lock();
    let _ = writeln!(out, "{{\"stage\":\"{}\",\"percent\":{}}}", stage, percent);
    let _ = out.flush();
}

/// go_filepath_ext mirrors Go's filepath.Ext for a plain file name.
pub fn go_filepath_ext(name: &str) -> &str {
    match name.rfind('.') {
        Some(idx) => &name[idx..],
        None => "",
    }
}

/// Sorted directory entries, matching os.ReadDir's filename ordering.
pub fn read_dir_sorted(path: &Path) -> io::Result<Vec<fs::DirEntry>> {
    let mut entries: Vec<fs::DirEntry> =
        fs::read_dir(path)?.filter_map(|entry| entry.ok()).collect();
    entries.sort_by(|a, b| a.file_name().cmp(&b.file_name()));
    Ok(entries)
}

/// remove_path_all mirrors Go's os.RemoveAll: a missing path is success and a
/// symlink is removed without touching its target.
pub fn remove_path_all(path: &Path) -> io::Result<()> {
    match fs::symlink_metadata(path) {
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(err),
        Ok(meta) => {
            if meta.is_dir() {
                fs::remove_dir_all(path)
            } else {
                fs::remove_file(path)
            }
        }
    }
}

/// Current UTC time formatted as RFC3339 UTC seconds: YYYY-MM-DDTHH:MM:SSZ.
/// Implemented without a date-time dependency.
pub fn utc_now_rfc3339() -> String {
    let now = std::time::SystemTime::now();
    let seconds = match now.duration_since(std::time::UNIX_EPOCH) {
        Ok(duration) => duration.as_secs() as i64,
        Err(err) => -(err.duration().as_secs() as i64),
    };
    format_unix_utc(seconds)
}

pub fn format_unix_utc(seconds: i64) -> String {
    let days = seconds.div_euclid(86_400);
    let second_of_day = seconds.rem_euclid(86_400);
    let hour = second_of_day / 3_600;
    let minute = (second_of_day % 3_600) / 60;
    let second = second_of_day % 60;
    let (year, month, day) = civil_from_days(days);
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z",
        year, month, day, hour, minute, second
    )
}

// Howard Hinnant's civil_from_days algorithm.
fn civil_from_days(days_since_epoch: i64) -> (i64, i64, i64) {
    let z = days_since_epoch + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let mut year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    if month <= 2 {
        year += 1;
    }
    (year, month, day)
}

/// Escapes a byte slice for display in error output, trimming surrounding
/// whitespace. Used where Go called strings.TrimSpace(string(out)).
pub fn trimmed_output(output: &[u8]) -> String {
    String::from_utf8_lossy(output).trim().to_string()
}

/// Scans lines the way bufio.Scanner with ScanLines does: newlines separate
/// tokens, a trailing carriage return is dropped, and a final newline does not
/// produce an extra empty token.
pub fn scan_lines(bytes: &[u8]) -> Vec<String> {
    let mut lines = Vec::new();
    if bytes.is_empty() {
        return lines;
    }
    let mut start = 0usize;
    for (index, byte) in bytes.iter().enumerate() {
        if *byte == b'\n' {
            let mut end = index;
            if end > start && bytes[end - 1] == b'\r' {
                end -= 1;
            }
            lines.push(String::from_utf8_lossy(&bytes[start..end]).into_owned());
            start = index + 1;
        }
    }
    if start < bytes.len() {
        let mut end = bytes.len();
        if end > start && bytes[end - 1] == b'\r' {
            end -= 1;
        }
        lines.push(String::from_utf8_lossy(&bytes[start..end]).into_owned());
    }
    lines
}

pub fn write_all_flush(out: &mut dyn Write, text: &str) -> io::Result<()> {
    out.write_all(text.as_bytes())?;
    out.flush()
}
