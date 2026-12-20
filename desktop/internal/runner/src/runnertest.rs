//! The fake program runner the tests use.
//!
//! Ported from `desktop/internal/runner/runnertest` (Go). It lives apart from
//! the runner's real implementation so that nothing in the shipped binary
//! reaches for it.

use std::collections::{HashMap, VecDeque};
use std::sync::Mutex;

use crate::{Error, ExitError, Runner};

/// What a fake program does when it is run.
#[derive(Debug, Clone, Default)]
pub struct Answer {
    pub stdout: String,
    /// Returned as it stands. Use [`exit`] for a program that ran and failed.
    pub err: Option<Error>,
}

/// Builds the error a program that ran and failed returns.
pub fn exit(code: i32, stderr: &str) -> Error {
    Error::Exit(ExitError {
        name: "fake".to_string(),
        args: Vec::new(),
        code,
        stderr: stderr.to_string(),
    })
}

/// The error a missing program produces, the one [`crate::not_found`]
/// recognises.
pub fn not_installed(name: &str) -> Error {
    Error::NotFound {
        program: name.to_string(),
    }
}

#[derive(Default)]
struct Inner {
    answers: HashMap<String, VecDeque<Answer>>,
    calls: Vec<String>,
}

/// Answers commands from a table and records every one it was asked.
///
/// A command with no answer is an error, not an empty success: a test that
/// reaches a command it did not expect has found a code path it did not know
/// about, and silently succeeding would hide it.
#[derive(Default)]
pub struct Fake {
    inner: Mutex<Inner>,
}

impl Fake {
    /// Returns a fake with no answers.
    pub fn new() -> Self {
        Fake::default()
    }

    /// Registers the answer for a command line, written as the words joined by
    /// single spaces. Registering the same line again queues another answer,
    /// taken in order; the last one repeats once the queue is down to it.
    pub fn on(&self, line: &str, answer: Answer) -> &Self {
        self.inner
            .lock()
            .expect("runnertest: answer table poisoned")
            .answers
            .entry(line.to_string())
            .or_default()
            .push_back(answer);
        self
    }

    /// Registers a successful answer that prints stdout.
    pub fn out(&self, line: &str, stdout: &str) -> &Self {
        self.on(
            line,
            Answer {
                stdout: stdout.to_string(),
                err: None,
            },
        )
    }

    /// Registers an answer that fails.
    pub fn fail(&self, line: &str, err: Error) -> &Self {
        self.on(
            line,
            Answer {
                stdout: String::new(),
                err: Some(err),
            },
        )
    }

    /// Every command line run so far, in order.
    pub fn calls(&self) -> Vec<String> {
        self.inner
            .lock()
            .expect("runnertest: call log poisoned")
            .calls
            .clone()
    }

    /// Reports whether a command line was run.
    pub fn ran(&self, line: &str) -> bool {
        self.calls().iter().any(|call| call == line)
    }
}

impl Runner for Fake {
    fn run(&self, name: &str, args: &[&str]) -> Result<String, Error> {
        let line = format!("{} {}", name, args.join(" ")).trim().to_string();

        let mut inner = self.inner.lock().expect("runnertest: table poisoned");
        inner.calls.push(line.clone());

        let answer = match inner.answers.get_mut(&line) {
            Some(queue) if !queue.is_empty() => {
                if queue.len() > 1 {
                    queue.pop_front().expect("queue is not empty")
                } else {
                    queue.front().expect("queue is not empty").clone()
                }
            }
            _ => {
                return Err(Error::Other(format!(
                    "runnertest: no answer for {line:?}"
                )));
            }
        };

        match answer.err {
            Some(error) => Err(error),
            None => Ok(answer.stdout),
        }
    }
}
