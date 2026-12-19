//! `toren pkg` — install, remove, search or move packages.

use std::collections::HashMap;
use std::io::Write;
use std::time::Duration;

use toren_runner::{exec, reason, Runner};

use crate::flags::{new_flags, parse_flags};
use crate::helpers::{look_path, EXIT_FAIL, EXIT_OK, EXIT_USAGE};
use crate::pkg_catalog::{pkg_catalog_list, resolve_pkg_catalog};
use crate::sys::pkg_sudo_pick;

pub const PKG_USAGE: &str = r#"Usage: toren pkg [-flatpak] [-mise] [-repo URL] verb [package...]
       toren pkg catalog

Verbs: install, remove, search, update, upgrade, hold, unhold, catalog.

The package manager is xbps. A package name that carries an application id
(org.mozilla.firefox) is routed to flatpak, and --flatpak forces that; the
route must already have its remote enabled, because nothing here chooses one.

update and upgrade take no packages; the other verbs take one or more. The
verbs install, remove and update run the system managers behind sudo, and the
password is asked for in the terminal that runs the command.
"#;

fn pkg_backend() -> String {
    if look_path("xbps-install").is_some() {
        "xbps".into()
    } else {
        String::new()
    }
}

fn pkg_verbs() -> HashMap<&'static str, HashMap<&'static str, Vec<&'static str>>> {
    let mut all = HashMap::new();
    let mut xbps = HashMap::new();
    xbps.insert("install", vec!["xbps-install", "-S", "-y"]);
    xbps.insert("update", vec!["xbps-install", "-S"]);
    xbps.insert("upgrade", vec!["xbps-install", "-Su"]);
    xbps.insert("remove", vec!["xbps-remove", "-y"]);
    xbps.insert("search", vec!["xbps-query", "-Rs"]);
    xbps.insert("hold", vec!["xbps-pkgdb", "-m", "hold"]);
    xbps.insert("unhold", vec!["xbps-pkgdb", "-m", "unhold"]);
    all.insert("xbps", xbps);
    let mut flatpak = HashMap::new();
    flatpak.insert("install", vec!["flatpak", "install", "-y"]);
    flatpak.insert("update", vec!["flatpak", "update", "-y"]);
    flatpak.insert("upgrade", vec!["flatpak", "update", "-y"]);
    flatpak.insert("remove", vec!["flatpak", "uninstall", "-y"]);
    flatpak.insert("search", vec!["flatpak", "search"]);
    all.insert("flatpak", flatpak);
    let mut mise = HashMap::new();
    mise.insert("install", vec!["mise", "use", "-g"]);
    mise.insert("update", vec!["mise", "upgrade"]);
    mise.insert("upgrade", vec!["mise", "upgrade"]);
    mise.insert("remove", vec!["mise", "uninstall"]);
    mise.insert("search", vec!["mise", "search"]);
    all.insert("mise", mise);
    all
}

fn needs_packages(verb: &str) -> bool {
    matches!(verb, "install" | "remove" | "search" | "hold" | "unhold")
}

pub fn pkg_argv(backend: &str, verb: &str, packages: &[String], repo: &str) -> Option<Vec<String>> {
    let verbs = pkg_verbs();
    let table = verbs.get(backend)?;
    let base = table.get(verb)?;
    if needs_packages(verb) && packages.is_empty() {
        return None;
    }
    let mut argv: Vec<String> = base.iter().map(|s| s.to_string()).collect();
    if !repo.is_empty() && backend == "xbps" {
        argv.insert(1, repo.to_string());
        argv.insert(1, "-R".into());
    }
    match backend {
        "flatpak" | "mise" => {}
        _ if verb == "search" => {}
        _ => {
            let mut prefixed = pkg_sudo_pick();
            prefixed.extend(argv);
            argv = prefixed;
        }
    }
    argv.extend(packages.iter().cloned());
    Some(argv)
}

pub fn is_flatpak_ref(pkg: &str) -> bool {
    if pkg.contains('/') {
        return true;
    }
    let parts: Vec<&str> = pkg.split('.').collect();
    parts.len() >= 3 && !parts[0].is_empty() && !parts[1].is_empty() && !parts[2].is_empty()
}

pub fn pkg_main<W: Write, E: Write, R: Runner>(
    args: &[String],
    out: &mut W,
    err_out: &mut E,
    run: &R,
    backend: &str,
) -> i32 {
    let mut set = new_flags();
    set.bool("flatpak", false);
    set.bool("mise", false);
    set.string("repo", "");
    let positional = match parse_flags(&mut set, args) {
        Ok(p) => p,
        Err(_) => {
            let _ = write!(err_out, "{PKG_USAGE}");
            return EXIT_USAGE;
        }
    };
    if positional.is_empty() {
        let _ = write!(err_out, "{PKG_USAGE}");
        return EXIT_USAGE;
    }
    let verb = positional[0].clone();
    let mut packages = positional[1..].to_vec();
    let force_flatpak = set.get_bool("flatpak");
    let force_mise = set.get_bool("mise");
    let repo = set.get_string("repo");
    if verb == "catalog" {
        if !packages.is_empty() || force_flatpak || force_mise || !repo.is_empty() {
            let _ = write!(err_out, "{PKG_USAGE}");
            return EXIT_USAGE;
        }
        return pkg_catalog_list(out);
    }
    let mut chosen = if backend.is_empty() {
        pkg_backend()
    } else {
        backend.to_string()
    };
    if force_flatpak {
        chosen = "flatpak".into();
    } else if force_mise {
        chosen = "mise".into();
    } else {
        for pkg in &packages {
            if pkg.contains('/') || is_flatpak_ref(pkg) {
                chosen = "flatpak".into();
                break;
            }
        }
    }
    if !force_flatpak && !force_mise && repo.is_empty() {
        let (next, resolved, ok) = resolve_pkg_catalog(&chosen, &packages);
        if !ok {
            let _ = writeln!(
                err_out,
                "toren pkg: friendly names in one command must use the same backend"
            );
            let _ = write!(err_out, "{PKG_USAGE}");
            return EXIT_USAGE;
        }
        chosen = next;
        packages = resolved;
    }
    let Some(argv) = pkg_argv(&chosen, &verb, &packages, &repo) else {
        if chosen.is_empty() {
            let _ = writeln!(
                err_out,
                "toren pkg: xbps is not on this machine; install its packages from your own package manager"
            );
        } else {
            let _ = writeln!(
                err_out,
                "toren pkg: the {chosen} backend cannot perform {verb}"
            );
        }
        let _ = write!(err_out, "{PKG_USAGE}");
        return EXIT_USAGE;
    };
    let name = argv[0].clone();
    let rest: Vec<&str> = argv[1..].iter().map(String::as_str).collect();
    match run.run(&name, &rest) {
        Err(err) => {
            let _ = writeln!(
                err_out,
                "toren pkg: {}: {}",
                argv.join(" "),
                reason(&err)
            );
            EXIT_FAIL
        }
        Ok(text) => {
            let _ = write!(out, "{text}");
            EXIT_OK
        }
    }
}

pub fn toren_pkg(args: &[String]) -> i32 {
    pkg_main(
        args,
        &mut std::io::stdout(),
        &mut std::io::stderr(),
        &exec(Duration::from_secs(30 * 60)),
        "",
    )
}
