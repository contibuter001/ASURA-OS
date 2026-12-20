//! `toren reload` — reload the running shell and daemon.

use std::io::Write;
use std::path::Path;
use std::time::Duration;

use toren_runner::{exec, reason, Runner};

use crate::helpers::{user_service_dir, EXIT_FAIL, EXIT_OK, EXIT_USAGE};
use crate::refresh::clear_shell_crash_count;

pub const RELOAD_USAGE: &str = r#"Usage: toren reload

Reloads the running shell and daemon via user runit supervision.
Use it after changing config that is already in place.
"#;

pub const RELOAD_SHELL_SERVICE: &str = "quickshell";
pub const RELOAD_DAEMON_SERVICE: &str = "torend";

pub fn reload_main<W: Write, E: Write, R: Runner>(
    args: &[String],
    out: &mut W,
    err_out: &mut E,
    run: &R,
) -> i32 {
    if !args.is_empty() {
        if args[0] == "-h" || args[0] == "--help" {
            let _ = write!(out, "{RELOAD_USAGE}");
            return EXIT_OK;
        }
        let _ = write!(err_out, "{RELOAD_USAGE}");
        return EXIT_USAGE;
    }
    let mut code = EXIT_OK;
    let svc_dir = user_service_dir();
    let shell_path = Path::new(&svc_dir).join(RELOAD_SHELL_SERVICE);
    let daemon_path = Path::new(&svc_dir).join(RELOAD_DAEMON_SERVICE);
    clear_shell_crash_count();
    match run.run("sv", &["restart", shell_path.to_str().unwrap_or("")]) {
        Err(err) => {
            let _ = writeln!(err_out, "shell:   not reloaded: {}", reason(&err));
            code = EXIT_FAIL;
        }
        Ok(_) => {
            let _ = writeln!(out, "shell:   reloaded");
        }
    }
    match run.run("sv", &["status", daemon_path.to_str().unwrap_or("")]) {
        Err(_) => {
            let _ = writeln!(out, "daemon:  not running");
        }
        Ok(_) => match run.run("sv", &["restart", daemon_path.to_str().unwrap_or("")]) {
            Err(err) => {
                let _ = writeln!(err_out, "daemon:  not reloaded: {}", reason(&err));
                code = EXIT_FAIL;
            }
            Ok(_) => {
                let _ = writeln!(out, "daemon:  reloaded");
            }
        },
    }
    code
}

pub fn toren_reload(args: &[String]) -> i32 {
    reload_main(
        args,
        &mut std::io::stdout(),
        &mut std::io::stderr(),
        &exec(Duration::from_secs(30)),
    )
}
