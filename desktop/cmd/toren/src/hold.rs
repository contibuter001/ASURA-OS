//! `toren hold` — hold packages back from updates.

use std::io::Write;

use toren_runner::{exec, reason, Runner};

use crate::flags::{new_flags, parse_flags};
use crate::helpers::{EXIT_FAIL, EXIT_OK, EXIT_USAGE};
use crate::sys::pkg_sudo_pick;

pub const HOLD_USAGE: &str = r#"Usage: toren hold [package...]

Hold packages back from updates, or list packages currently held.

When called with package names, xbps-pkgdb places each named package on hold so
xbps-install will not upgrade it during system updates.
When called with no arguments, lists all packages currently on hold.
"#;

pub const UNHOLD_USAGE: &str = r#"Usage: toren unhold <package...>

Release held packages so system updates can upgrade them.
"#;

pub fn toren_hold(args: &[String]) -> i32 {
    let run = exec(std::time::Duration::from_secs(30 * 60));
    hold_main(args, &mut std::io::stdout(), &mut std::io::stderr(), &run)
}

pub fn hold_main<W: Write, E: Write, R: Runner>(
    args: &[String],
    out: &mut W,
    err_out: &mut E,
    run: &R,
) -> i32 {
    let mut set = new_flags();
    let packages = match parse_flags(&mut set, args) {
        Ok(p) => p,
        Err(_) => {
            let _ = write!(err_out, "{HOLD_USAGE}");
            return EXIT_USAGE;
        }
    };
    if packages.is_empty() {
        match run.run("xbps-query", &["-H"]) {
            Err(err) => {
                let _ = writeln!(err_out, "toren hold: {}", reason(&err));
                return EXIT_FAIL;
            }
            Ok(text) => {
                let trimmed = text.trim();
                if trimmed.is_empty() {
                    let _ = writeln!(out, "No packages are currently held.");
                    return EXIT_OK;
                }
                let _ = writeln!(out, "{trimmed}");
                return EXIT_OK;
            }
        }
    }
    let mut argv = pkg_sudo_pick();
    argv.extend(["xbps-pkgdb".into(), "-m".into(), "hold".into()]);
    argv.extend(packages.iter().cloned());
    let name = argv[0].clone();
    let rest: Vec<&str> = argv[1..].iter().map(String::as_str).collect();
    match run.run(&name, &rest) {
        Err(err) => {
            let _ = writeln!(err_out, "toren hold: {}", reason(&err));
            EXIT_FAIL
        }
        Ok(text) => {
            if !text.trim().is_empty() {
                let _ = writeln!(out, "{}", text.trim());
            }
            let _ = writeln!(out, "Held package(s): {}", packages.join(" "));
            EXIT_OK
        }
    }
}

pub fn unhold_main<W: Write, E: Write, R: Runner>(
    args: &[String],
    out: &mut W,
    err_out: &mut E,
    run: &R,
) -> i32 {
    let mut set = new_flags();
    let packages = match parse_flags(&mut set, args) {
        Ok(p) => p,
        Err(_) => {
            let _ = write!(err_out, "{UNHOLD_USAGE}");
            return EXIT_USAGE;
        }
    };
    if packages.is_empty() {
        let _ = write!(err_out, "{UNHOLD_USAGE}");
        return EXIT_USAGE;
    }
    let mut argv = pkg_sudo_pick();
    argv.extend(["xbps-pkgdb".into(), "-m".into(), "unhold".into()]);
    argv.extend(packages.iter().cloned());
    let name = argv[0].clone();
    let rest: Vec<&str> = argv[1..].iter().map(String::as_str).collect();
    match run.run(&name, &rest) {
        Err(err) => {
            let _ = writeln!(err_out, "toren unhold: {}", reason(&err));
            EXIT_FAIL
        }
        Ok(text) => {
            if !text.trim().is_empty() {
                let _ = writeln!(out, "{}", text.trim());
            }
            let _ = writeln!(out, "Unheld package(s): {}", packages.join(" "));
            EXIT_OK
        }
    }
}

pub fn toren_unhold(args: &[String]) -> i32 {
    let run = exec(std::time::Duration::from_secs(30 * 60));
    unhold_main(args, &mut std::io::stdout(), &mut std::io::stderr(), &run)
}
