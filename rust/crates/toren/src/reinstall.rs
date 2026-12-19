//! `toren reinstall` — re-apply Toren files for the currently installed commit.

use std::path::Path;
use std::sync::Mutex;

use crate::flags::{new_flags, parse_flags};
use crate::helpers::{applied_commit, EXIT_FAIL, EXIT_OK, EXIT_USAGE};
use crate::sys::{git_out, repo_git, short};
use crate::update::{apply_repo, apply_repo_args, find_or_clone_repo};

pub const REINSTALL_USAGE: &str = r#"Usage: toren reinstall [flags]

Re-apply the Toren files for the commit already installed, to repair deleted
or edited shipped files without updating to anything newer.

  --root DIR   operate on a tree under this directory
"#;

static APPLY: Mutex<Option<fn(&str, &str) -> Result<(), String>>> = Mutex::new(None);

pub fn set_reinstall_apply(f: Option<fn(&str, &str) -> Result<(), String>>) {
    *APPLY.lock().unwrap_or_else(|e| e.into_inner()) = f;
}

pub fn reinstall_plan(repo_dir: &str, _commit: &str, root: &str) -> Vec<String> {
    apply_repo_args(repo_dir, root)
}

fn reinstall_apply(repo_dir: &str, root: &str) -> Result<(), String> {
    if let Some(f) = *APPLY.lock().unwrap_or_else(|e| e.into_inner()) {
        return f(repo_dir, root);
    }
    apply_repo(repo_dir, root)
}

pub fn toren_reinstall(args: &[String]) -> i32 {
    let mut set = new_flags();
    set.string("root", "");
    if parse_flags(&mut set, args).is_err() {
        eprint!("{REINSTALL_USAGE}");
        return EXIT_USAGE;
    }
    let root = set.get_string("root");
    let mut commit = applied_commit(&root);
    if commit.is_empty() {
        if root.is_empty() {
            let head = git_out(".", &["rev-parse", "HEAD"]);
            if !head.is_empty() {
                commit = head;
            }
        }
        if commit.is_empty() {
            eprintln!("toren reinstall: no applied commit recorded in /usr/share/toren/applied-commit");
            return EXIT_FAIL;
        }
    }
    let mut repo_dir = match find_or_clone_repo("main") {
        Ok(p) => p,
        Err(err) => {
            if Path::new("installation/apply-repo.sh").exists() {
                std::env::current_dir()
                    .map(|p| p.to_string_lossy().into_owned())
                    .unwrap_or_else(|_| ".".into())
            } else {
                eprintln!("toren reinstall: {err}");
                return EXIT_FAIL;
            }
        }
    };
    if git_out(&repo_dir, &["cat-file", "-t", &commit]) != "commit" {
        println!("    fetching commit {} from origin...", short(&commit));
        let _ = repo_git(&repo_dir, &["fetch", "origin", &commit]).status();
        let _ = repo_git(&repo_dir, &["fetch", "origin"]).status();
        if git_out(&repo_dir, &["cat-file", "-t", &commit]) != "commit" {
            eprintln!("toren reinstall: commit {commit} not found in repository");
            return EXIT_FAIL;
        }
    }
    if git_out(&repo_dir, &["rev-parse", "HEAD"]) != commit {
        if repo_git(&repo_dir, &["checkout", "--quiet", "--detach", &commit])
            .status()
            .map(|s| !s.success())
            .unwrap_or(true)
        {
            eprintln!(
                "toren reinstall: checkout commit {}",
                short(&commit)
            );
            return EXIT_FAIL;
        }
    }
    println!("==> Reinstalling Toren files at commit {}", short(&commit));
    if let Err(err) = reinstall_apply(&repo_dir, &root) {
        eprintln!("toren reinstall: apply-repo failed: {err}");
        return EXIT_FAIL;
    }
    println!("reinstalled Toren files at commit {}", short(&commit));
    let _ = &mut repo_dir;
    EXIT_OK
}
