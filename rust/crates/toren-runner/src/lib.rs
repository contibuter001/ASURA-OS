//! How the control tool starts other programs.
//!
//! Ported from `desktop/internal/runner` (Go).
//!
//! The commands that manage the running desktop — reload, restart, the
//! compositor wrapper, the doctor's probes — all end in someone else's
//! program: systemctl, hyprctl, dpkg-query. Those programs act on the live
//! session of whoever runs the test, so a test that reached the real one would
//! restart a shell or move a window on the machine it was written on.
//!
//! So none of them call the process API directly. They take a [`Runner`], the
//! real one is built only by the thin entry point of each command, and a test
//! hands in a table of canned answers. A test that forgets to inject anything
//! has nothing to run: there is no implicit fallback to the real process API.

use std::fmt;
use std::io::Read;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

pub mod runnertest;

/// Runs a program and returns what it wrote to standard output.
///
/// A program that ran and failed returns an [`Error::Exit`] carrying its
/// standard error; a program that could not be started returns
/// [`Error::NotFound`], which [`not_found`] recognises.
pub trait Runner {
    fn run(&self, name: &str, args: &[&str]) -> Result<String, Error>;
}

/// A program that ran and exited non-zero.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExitError {
    pub name: String,
    pub args: Vec<String>,
    pub code: i32,
    pub stderr: String,
}

impl ExitError {
    /// The program's own words, without the command line. It is what a person
    /// wants to read after "could not restart the shell:".
    pub fn message(&self) -> String {
        let detail = first_line(&self.stderr);
        if detail.is_empty() {
            format!("exit status {}", self.code)
        } else {
            detail
        }
    }
}

impl fmt::Display for ExitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let detail = first_line(&self.stderr);
        let detail = if detail.is_empty() {
            format!("exit status {}", self.code)
        } else {
            detail
        };
        write!(f, "{} {}: {}", self.name, self.args.join(" "), detail)
    }
}

impl std::error::Error for ExitError {}

/// Everything a [`Runner`] can fail with.
#[derive(Debug, Clone)]
pub enum Error {
    /// The program ran and exited non-zero.
    Exit(ExitError),
    /// The program is not installed.
    NotFound { program: String },
    /// The program did not answer before its deadline.
    Timeout { program: String, timeout: Duration },
    /// The process could not be started or its pipes could not be read.
    Io {
        kind: std::io::ErrorKind,
        message: String,
    },
    /// Anything else, including a fake runner with no answer.
    Other(String),
}

impl Error {
    /// The [`ExitError`] inside this error, if it is one.
    pub fn exit_error(&self) -> Option<&ExitError> {
        match self {
            Error::Exit(error) => Some(error),
            _ => None,
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Exit(error) => write!(f, "{error}"),
            Error::NotFound { program } => {
                write!(f, "{program}: exec: executable file not found in $PATH")
            }
            Error::Timeout { program, timeout } => {
                write!(f, "{program}: no answer after {}", format_duration(*timeout))
            }
            Error::Io { message, .. } => write!(f, "{message}"),
            Error::Other(message) => write!(f, "{message}"),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Error::Exit(error) => Some(error),
            _ => None,
        }
    }
}

impl From<std::io::Error> for Error {
    fn from(error: std::io::Error) -> Self {
        Error::Io {
            kind: error.kind(),
            message: error.to_string(),
        }
    }
}

/// Reports whether the program is not installed.
pub fn not_found(error: &Error) -> bool {
    matches!(error, Error::NotFound { .. })
}

/// A runner built by [`exec`].
#[derive(Clone)]
pub struct Func(Arc<dyn Fn(&str, &[&str]) -> Result<String, Error> + Send + Sync>);

impl Func {
    /// Wraps a closure as a [`Func`].
    pub fn new<F>(function: F) -> Self
    where
        F: Fn(&str, &[&str]) -> Result<String, Error> + Send + Sync + 'static,
    {
        Func(Arc::new(function))
    }
}

impl Runner for Func {
    fn run(&self, name: &str, args: &[&str]) -> Result<String, Error> {
        (self.0)(name, args)
    }
}

impl<T: Runner + ?Sized> Runner for Arc<T> {
    fn run(&self, name: &str, args: &[&str]) -> Result<String, Error> {
        (**self).run(name, args)
    }
}

/// Returns a [`Runner`] that runs the real program, with a deadline.
///
/// The deadline is there because every program this tool leans on can hang: a
/// compositor that is busy answers hyprctl in five seconds or never, and
/// systemctl waits on a bus that may have gone. A control command that blocks
/// forever is one the user can only stop with a signal.
///
/// LC_ALL=C because the output is parsed, and a translated "active" is not
/// "active".
pub fn exec(timeout: Duration) -> Func {
    Func::new(move |name, args| exec_once(timeout, name, args))
}

fn exec_once(timeout: Duration, name: &str, args: &[&str]) -> Result<String, Error> {
    let mut command = Command::new(name);
    command
        .args(args)
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(error) => {
            if error.kind() == std::io::ErrorKind::NotFound {
                return Err(Error::NotFound {
                    program: name.to_string(),
                });
            }
            return Err(error.into());
        }
    };

    let stdout_pipe = child.stdout.take();
    let stderr_pipe = child.stderr.take();
    let stdout_thread = stdout_pipe.map(|mut pipe| {
        thread::spawn(move || {
            let mut buffer = Vec::new();
            let _ = pipe.read_to_end(&mut buffer);
            buffer
        })
    });
    let stderr_thread = stderr_pipe.map(|mut pipe| {
        thread::spawn(move || {
            let mut buffer = Vec::new();
            let _ = pipe.read_to_end(&mut buffer);
            buffer
        })
    });

    let deadline = Instant::now() + timeout;
    let mut timed_out = false;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    timed_out = true;
                    break None;
                }
                thread::sleep(Duration::from_millis(2));
            }
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                timed_out = true;
                break None;
            }
        }
    };

    let stdout = stdout_thread
        .and_then(|handle| handle.join().ok())
        .unwrap_or_default();
    let stderr = stderr_thread
        .and_then(|handle| handle.join().ok())
        .unwrap_or_default();
    let stdout = String::from_utf8_lossy(&stdout).into_owned();
    let stderr = String::from_utf8_lossy(&stderr).into_owned();

    if timed_out {
        return Err(Error::Timeout {
            program: name.to_string(),
            timeout,
        });
    }

    match status {
        Some(status) if status.success() => Ok(stdout),
        Some(status) => Err(Error::Exit(ExitError {
            name: name.to_string(),
            args: args.iter().map(|arg| arg.to_string()).collect(),
            code: status.code().unwrap_or(-1),
            stderr,
        })),
        None => Err(Error::Timeout {
            program: name.to_string(),
            timeout,
        }),
    }
}

/// The short human form of an error from a [`Runner`]: the program's own
/// message when it ran and failed, the error text otherwise.
pub fn reason(error: &Error) -> String {
    match error {
        Error::Exit(exited) => exited.message(),
        _ => error.to_string(),
    }
}

/// A program's first non-empty output line.
fn first_line(text: &str) -> String {
    let text = text.trim();
    match text.split_once('\n') {
        Some((before, _)) => before.trim().to_string(),
        None => text.to_string(),
    }
}

/// Formats a duration the way Go's `time.Duration` does for the values this
/// module uses (milliseconds and whole seconds).
fn format_duration(duration: Duration) -> String {
    let seconds = duration.as_secs();
    let nanos = duration.subsec_nanos();

    if seconds == 0 && nanos == 0 {
        "0s".to_string()
    } else if seconds == 0 && nanos % 1_000_000 == 0 {
        format!("{}ms", nanos / 1_000_000)
    } else if seconds == 0 && nanos % 1_000 == 0 {
        format!("{}µs", nanos / 1_000)
    } else if seconds == 0 {
        format!("{nanos}ns")
    } else if nanos == 0 {
        format!("{seconds}s")
    } else {
        format!("{seconds}.{nanos:09}s")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // The real exec is exercised against programs that cannot touch anything:
    // sh and a name that is not installed.
    #[test]
    fn exec_reports_what_the_program_did() {
        let run = exec(Duration::from_secs(5));

        // stdout is returned
        let out = run.run("sh", &["-c", "printf hello"]).expect("hello");
        assert_eq!(out, "hello");

        // a failing program carries its own words
        let error = run
            .run("sh", &["-c", "echo broken >&2; exit 3"])
            .expect_err("a failing program");
        let exited = error.exit_error().expect("error is an ExitError");
        assert_eq!(exited.code, 3);
        assert_eq!(exited.message(), "broken");
        assert_eq!(reason(&error), "broken");

        // a program that is not installed is recognised
        let error = run
            .run("toren-no-such-program-w17", &[])
            .expect_err("a missing program");
        assert!(not_found(&error), "NotFound({error}) = false, want true");

        // a program that never answers is stopped
        let started = Instant::now();
        let error = exec(Duration::from_millis(150))
            .run("sleep", &["5"])
            .expect_err("a timeout");
        assert!(
            error.to_string().contains("no answer after"),
            "got {error}, want a timeout"
        );
        assert!(
            started.elapsed() < Duration::from_secs(3),
            "the deadline did not stop the program: {:?}",
            started.elapsed()
        );
    }

    #[test]
    fn exit_error_falls_back_to_the_status() {
        let error = ExitError {
            name: "x".to_string(),
            args: vec!["y".to_string()],
            code: 7,
            stderr: String::new(),
        };
        assert_eq!(error.message(), "exit status 7");
        assert!(
            error.to_string().contains("x y"),
            "Error = {error}, want the command line in it"
        );
    }
}
