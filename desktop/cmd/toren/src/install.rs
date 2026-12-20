//! `toren install` — launch the guided system installer.

use std::env;
use std::path::Path;
use std::process::{Command, Stdio};

use crate::helpers::{look_path, EXIT_FAIL, EXIT_OK};

pub const INSTALL_USAGE: &str = r#"Usage: toren install [target-disk]

Launches the Toren Linux system installer to partition and install
Toren Linux onto a specified drive (e.g. /dev/nvme0n1 or /dev/vda).
"#;

pub fn toren_install(args: &[String]) -> i32 {
    if !args.is_empty() && matches!(args[0].as_str(), "-h" | "--help" | "help") {
        print!("{INSTALL_USAGE}");
        return EXIT_OK;
    }
    let mut candidates = vec![
        "/usr/bin/toren-installer".to_string(),
        "/usr/share/toren/installation/toren-installer.sh".to_string(),
        "installation/toren-installer.sh".to_string(),
    ];
    if let Ok(exe) = env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join("toren-installer").to_string_lossy().into_owned());
            candidates.push(
                dir.join("../installation/toren-installer.sh")
                    .to_string_lossy()
                    .into_owned(),
            );
            candidates.push(
                dir.join("../../installation/toren-installer.sh")
                    .to_string_lossy()
                    .into_owned(),
            );
        }
    }
    let mut installer = String::new();
    for p in candidates {
        if Path::new(&p).is_file() {
            installer = p;
            break;
        }
    }
    if installer.is_empty() {
        eprintln!("toren install: installer binary not found");
        return EXIT_FAIL;
    }
    let mut cmd = if crate::sys::euid() != 0 {
        let Some(sudo) = look_path("sudo") else {
            eprintln!("toren install: root privileges required but sudo not found");
            return EXIT_FAIL;
        };
        let mut c = Command::new(sudo);
        c.arg(&installer);
        c
    } else {
        Command::new(&installer)
    };
    cmd.args(args)
        .stdin(Stdio::inherit())
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit());
    match cmd.status() {
        Ok(status) => status.code().unwrap_or(EXIT_FAIL),
        Err(_) => EXIT_FAIL,
    }
}
