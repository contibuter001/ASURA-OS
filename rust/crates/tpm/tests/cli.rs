use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

static NEXT_TEMP_DIR: AtomicUsize = AtomicUsize::new(0);

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        let base = std::env::temp_dir();
        loop {
            let id = NEXT_TEMP_DIR.fetch_add(1, Ordering::Relaxed);
            let path = base.join(format!("tpm-test-{}-{id}", std::process::id()));
            match fs::create_dir(&path) {
                Ok(()) => return Self(path),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(error) => panic!("create temp dir {}: {error}", path.display()),
            }
        }
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn fake_toren(directory: &Path, body: &str) {
    let path = directory.join("toren");
    fs::write(&path, format!("#!/bin/sh\n{body}\n"))
        .unwrap_or_else(|error| panic!("write fake toren {}: {error}", path.display()));
    let mut permissions = fs::metadata(&path).unwrap().permissions();
    permissions.set_mode(0o755);
    fs::set_permissions(path, permissions).unwrap();
}

fn run_tpm(args: &[&str], path: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_tpm"))
        .args(args)
        .env("PATH", path)
        .output()
        .expect("run tpm")
}

#[test]
fn forward_passes_everything_through() {
    let directory = TempDir::new();
    fake_toren(directory.path(), "echo \"pkg $*\"");

    let output = run_tpm(&["install", "-y", "cpu"], directory.path());

    assert!(output.status.success());
    assert_eq!(String::from_utf8_lossy(&output.stdout), "pkg pkg install -y cpu\n");
}

#[test]
fn forward_carries_the_exit_status() {
    let directory = TempDir::new();
    fake_toren(directory.path(), "exit 3");

    let output = run_tpm(&["update"], directory.path());

    assert_eq!(output.status.code(), Some(3));
}

#[test]
fn help_flags_print_the_exact_usage() {
    let directory = TempDir::new();
    let expected = "Usage: tpm [-flatpak] [-mise] [-repo URL] install|remove|search|update|upgrade [package...]\n\napm is `toren pkg`: the same verbs and flags, shorter to type.\n";

    for flag in ["-h", "--help"] {
        let output = run_tpm(&[flag], directory.path());
        assert_eq!(output.status.code(), Some(0));
        assert_eq!(String::from_utf8_lossy(&output.stdout), expected);
        assert!(output.stderr.is_empty());
    }
}

#[test]
fn missing_toren_reports_the_install_error() {
    let directory = TempDir::new();

    let output = run_tpm(&["install"], directory.path());

    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.starts_with("tpm: the toren control tool is not installed: "),
        "unexpected stderr: {stderr:?}"
    );
    assert!(stderr.contains("toren"));
}
