//! Overlay helpers and `toren materialize`. `toren manage` lists the machine commands.

use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::process::Command;

use toren_overlay::{hand_to_owner, materialize, Paths};

use crate::flags::{new_flags, parse_flags};
use crate::helpers::{EXIT_FAIL, EXIT_OK, EXIT_USAGE};
use crate::status::overlay_paths;
use crate::sys::repo_git;

pub const MATERIALIZE_USAGE: &str = r#"Usage: toren materialize [flags]

Re-lays the whole base into the config tree, clobbering shipped content. User
edits are preserved. For one file, use `toren reset <path>`.

  --root DIR   operate on a tree under this directory
"#;

pub const MANAGE_USAGE: &str = r#"Usage: toren manage [COMMAND [ARGS...]]

Manage this machine: materialize, reset, status, doctor, update, rollback,
snapshot, migrate, and recovery.

  (none)              list the commands
  materialize         re-lay the base, clobbering shipped content
  reset PATH          drop one user edit back to the base
  status              revision, paths, and how much drift
  doctor              check this machine
  update              pull Toren, update packages, refresh the desktop
  rollback            re-materialize the previous revision
  snapshot            take or list system (Btrfs) snapshots
  migrate             run the one-time fixes this machine has not had yet
  recovery            guided recovery menu on TTY
"#;

pub fn toren_materialize(args: &[String]) -> i32 {
    let mut set = new_flags();
    set.string("root", "");
    let positional = match parse_flags(&mut set, args) {
        Ok(p) => p,
        Err(_) => return EXIT_USAGE,
    };
    if !positional.is_empty() {
        eprintln!(
            "toren materialize: takes no path; it re-lays the whole base. Use `toren reset <path>` for one file."
        );
        return EXIT_USAGE;
    }
    let root = set.get_string("root");
    let paths = match overlay_paths(&root) {
        Ok(p) => p,
        Err(err) => {
            eprintln!("toren materialize: {err}");
            return EXIT_FAIL;
        }
    };
    if let Err(err) = materialize(&paths) {
        eprintln!("toren materialize: {err}");
        return EXIT_FAIL;
    }
    if let Err(err) = hand_to_owner(&paths) {
        eprintln!("toren materialize: {err}");
        return EXIT_FAIL;
    }
    println!("base materialized; user edits preserved");
    EXIT_OK
}

pub fn git_snapshot(paths: &Paths) -> Result<(), String> {
    if !Path::new(&paths.config).exists() {
        return Ok(());
    }
    let git_dir = Path::new(&paths.config).join(".git");
    if crate::sys::euid() == 0 {
        if let Ok(info) = fs::metadata(&paths.config) {
            if info.uid() != 0 {
                let _ = walk_chown(&git_dir, info.uid(), info.gid());
            }
        }
    }
    if git_dir.exists() {
        if !writable(&git_dir) {
            return Ok(());
        }
        let cfg = git_dir.join("config");
        if cfg.exists() && !writable(&cfg) {
            return Ok(());
        }
    } else if !writable(Path::new(&paths.config)) {
        return Ok(());
    }
    let steps: Vec<Vec<&str>> = if !git_dir.exists() {
        vec![
            vec!["init", "--quiet"],
            vec!["config", "user.email", "toren@localhost"],
            vec!["config", "user.name", "toren"],
            vec!["add", "--all", "."],
            vec![
                "commit",
                "--allow-empty",
                "--quiet",
                "-m",
                "toren: snapshot before update",
            ],
        ]
    } else {
        vec![
            vec!["add", "--all", "."],
            vec![
                "commit",
                "--allow-empty",
                "--quiet",
                "-m",
                "toren: snapshot before update",
            ],
        ]
    };
    for args in steps {
        let mut command = repo_git(&paths.config, &args);
        command.env("GIT_DIR", &git_dir);
        let _ = command.output();
    }
    Ok(())
}

fn writable(path: &Path) -> bool {
    let Ok(c) = std::ffi::CString::new(path.to_string_lossy().as_bytes()) else {
        return false;
    };
    unsafe { libc::access(c.as_ptr(), libc::W_OK) == 0 }
}

fn walk_chown(path: &Path, uid: u32, gid: u32) {
    let _ = Command::new("chown")
        .args(["-R", &format!("{uid}:{gid}"), &path.to_string_lossy()])
        .status();
}

pub fn toren_manage(args: &[String]) -> i32 {
    if args.is_empty() || matches!(args[0].as_str(), "-h" | "--help" | "help") {
        print!("{MANAGE_USAGE}");
        return EXIT_OK;
    }
    match args[0].as_str() {
        "materialize" => toren_materialize(&args[1..]),
        "reset" => crate::reset::toren_reset(&args[1..]),
        "status" => crate::status::toren_status(&args[1..]),
        "doctor" => crate::doctor::toren_doctor(&args[1..]),
        "update" => crate::update::toren_update(&args[1..]),
        "rollback" => crate::rollback::toren_rollback(&args[1..]),
        "snapshot" => crate::snapshot::toren_snapshot(&args[1..]),
        "migrate" => crate::migrate::toren_migrate(&args[1..]),
        "recovery" => crate::recovery::toren_recovery(&args[1..]),
        other => {
            eprintln!("toren manage: unknown command {other:?}");
            eprint!("{MANAGE_USAGE}");
            EXIT_USAGE
        }
    }
}
