use std::ffi::CString;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use std::{env, fs, io, process, thread};

use crate::error::Error;

/// Reports whether this process may write `path`, matching `unix.Access(..., W_OK)`.
pub fn access_writable(path: &str) -> bool {
    if path.is_empty() {
        return false;
    }
    let Ok(c_path) = CString::new(path) else {
        return false;
    };
    unsafe { libc::access(c_path.as_ptr(), libc::W_OK) == 0 }
}

/// Finds `name` on `PATH`, matching `exec.LookPath`.
pub fn look_path(name: &str) -> Option<PathBuf> {
    if name.contains('/') {
        let path = PathBuf::from(name);
        return is_executable(&path).then_some(path);
    }
    let path_var = env::var_os("PATH")?;
    for dir in env::split_paths(&path_var) {
        let candidate = dir.join(name);
        if is_executable(&candidate) {
            return Some(candidate);
        }
    }
    None
}

fn is_executable(path: &Path) -> bool {
    let Ok(meta) = fs::metadata(path) else {
        return false;
    };
    if !meta.is_file() {
        return false;
    }
    let Ok(c_path) = CString::new(path.as_os_str().as_bytes()) else {
        return false;
    };
    unsafe { libc::access(c_path.as_ptr(), libc::X_OK) == 0 }
}

/// Runs `bin` with `args`, returning combined stdout and stderr.
pub fn run_combined(bin: &Path, args: &[&str], timeout: Duration) -> Result<Vec<u8>, Error> {
    let mut child = process::Command::new(bin)
        .args(args)
        .stdin(process::Stdio::null())
        .stdout(process::Stdio::piped())
        .stderr(process::Stdio::piped())
        .spawn()
        .map_err(Error::from)?;

    let mut stdout = child.stdout.take().expect("stdout piped");
    let mut stderr = child.stderr.take().expect("stderr piped");
    let out_thread = thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = io::Read::read_to_end(&mut stdout, &mut buf);
        buf
    });
    let err_thread = thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = io::Read::read_to_end(&mut stderr, &mut buf);
        buf
    });

    let start = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {
                if start.elapsed() >= timeout {
                    let _ = child.kill();
                    let _ = child.wait();
                    let _ = out_thread.join();
                    let _ = err_thread.join();
                    return Err(Error::new("timed out"));
                }
                thread::sleep(Duration::from_millis(10));
            }
            Err(err) => return Err(Error::from(err)),
        }
    };

    let mut combined = out_thread.join().unwrap_or_default();
    combined.extend(err_thread.join().unwrap_or_default());
    if !status.success() {
        let msg = String::from_utf8_lossy(&combined).trim().to_string();
        if msg.is_empty() {
            return Err(Error::new(format!("exit status {status}")));
        }
        return Err(Error::new(msg));
    }
    Ok(combined)
}
