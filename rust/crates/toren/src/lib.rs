//! Toren control tool — Phase 1 CLI.
//!
//! Built-in commands and the user-creation commands (`app`, `page`, `plugin`,
//! `theme`, `brightness`, `clipboard`, `icons`, `wm`) are implemented. Every
//! other registered name is a stub that refuses with
//! `not implemented yet (deferred to Phase 2)`.

#![deny(warnings)]

pub mod app;
pub mod binds;
pub mod brightness;
pub mod capture;
pub mod clipboard;
pub mod config;
pub mod flags;
pub mod helpers;
pub mod icons;
pub mod ipc;
pub mod page;
pub mod plugin;
pub mod plugin_audit;
pub mod plugin_builtin;
pub mod plugin_catalog;
pub mod plugin_env;
pub mod plugin_hosts;
pub mod plugin_new;
pub mod state;
pub mod status;
pub mod stubs;
pub mod theme;
pub mod theme_set;
pub mod usage;
pub mod values;
pub mod windows;
pub mod wm;

use crate::helpers::{applied_commit, or_unknown, EXIT_FAIL, EXIT_OK, EXIT_USAGE, VERSION};
use crate::stubs::{is_phase2, run_stub, PHASE2_COMMANDS};

const EXTRA_COMMANDS: &[(&str, &str)] = &[
    ("app", "scaffold and remove user desktop apps"),
    ("brightness", "screen and keyboard backlight, with no group to join"),
    ("clipboard", "clipboard history: list, clear, pin, unpin, delete"),
    ("icons", "the icon index the shell draws from, as JSON"),
    ("page", "scaffold and manage user Settings pages"),
    ("plugin", "shell plugins: new, audit, install, enable, remove"),
    ("wm", "compositor seam: status, caps, and actions"),
];

/// Dispatch one invocation. `args` is argv without the program name.
pub fn run(args: &[String]) -> i32 {
    if args.is_empty() {
        usage(false);
        return EXIT_USAGE;
    }

    match args[0].as_str() {
        "-h" | "--help" | "help" => {
            usage(true);
            return EXIT_OK;
        }
        "-V" | "--version" => return run_version(&[]),
        _ => {}
    }

    if args.len() == 2 && (args[1] == "-h" || args[1] == "--help" || args[1] == "help") {
        if let Some(text) = help_text(&args[0]) {
            print!("{text}");
            return EXIT_OK;
        }
    }

    match args[0].as_str() {
        "config" => config::toren_config(&args[1..]),
        "binds" => binds::toren_binds(&args[1..]),
        "ipc" => ipc::toren_ipc(&args[1..]),
        "theme" => theme::toren_theme(&args[1..]),
        "status" => status::toren_status(&args[1..]),
        "state" => state::toren_state(&args[1..]),
        "windows" => windows::toren_windows(&args[1..]),
        "version" => run_version(&args[1..]),
        "app" => app::toren_app(&args[1..]),
        "page" => page::toren_page(&args[1..]),
        "plugin" => plugin::toren_plugin(&args[1..]),
        "brightness" => brightness::toren_brightness(&args[1..]),
        "clipboard" => clipboard::toren_clipboard(&args[1..]),
        "icons" => icons::toren_icons(&args[1..]),
        "wm" => wm::toren_wm(&args[1..]),
        name if is_phase2(name) => run_stub(name, &args[1..]),
        other => {
            eprintln!("toren: unknown command {other:?}\n");
            usage(false);
            EXIT_USAGE
        }
    }
}

fn help_text(name: &str) -> Option<&'static str> {
    Some(match name {
        "config" => usage::CONFIG_USAGE,
        "app" => usage::APP_USAGE,
        "binds" => usage::BINDS_USAGE,
        "ipc" => usage::IPC_USAGE,
        "theme" => usage::THEME_USAGE,
        "page" => usage::PAGE_USAGE,
        "status" => usage::STATUS_USAGE,
        "state" => "Usage: toren state\n\nPrints the live desktop state as JSON, for the sidebar.\n",
        "windows" => "Usage: toren windows\n\nPrints the switchable windows as JSON, most recently focused first.\n",
        "version" => "Usage: toren version [--commit | -v]\n\n  (none)    the edition, e.g. 0.2.5-beta.1\n  --commit  the commit applied to this system\n  -v        both\n",
        "brightness" => usage::BRIGHTNESS_USAGE,
        "icons" => usage::ICONS_USAGE,
        "plugin" => usage::PLUGIN_USAGE,
        "clipboard" => usage::CLIPBOARD_USAGE,
        "wm" => usage::WM_USAGE,
        _ => return None,
    })
}

fn usage(to_stdout: bool) {
    let text = format!(
        "toren {VERSION} — Toren Linux control tool\n\n\
Usage:\n  toren <command> [flags]\n\n\
Commands:\n  \
hardware      read this machine, and the profile database\n  \
update        pull Toren, update packages, refresh the desktop\n  \
rollback      re-materialize the previous revision\n  \
materialize   re-lay the base, clobbering shipped content\n  \
reset PATH    drop one user edit back to the base\n  \
config        read and write Toren's settings\n  \
apps          the applications on this machine, as JSON, for the launcher\n  \
binds         the keybinding catalogue, as JSON, for the cheat sheet\n  \
ipc           call the running shell's IPC surface, as the keybinds do\n  \
theme         take the desktop's colours from one image\n  \
doctor        check this machine: config drift, services, session, desktop\n  \
status        revision, paths, and how much drift\n  \
state         live desktop state as JSON, for the sidebar\n  \
windows       switchable windows, most recently focused first\n  \
version       print the version\n"
    );
    let mut extra: Vec<(&str, &str)> = EXTRA_COMMANDS.to_vec();
    extra.sort_by_key(|(n, _)| *n);
    let mut body = text;
    body.push('\n');
    for (name, summary) in extra {
        body.push_str(&format!("  {name:<13} {summary}\n"));
    }
    body.push_str("\nRun \"toren <command> --help\" for that command's own usage.\n");
    if to_stdout {
        print!("{body}");
    } else {
        eprint!("{body}");
    }
}

fn run_version(args: &[String]) -> i32 {
    let commit = applied_commit("");
    match args {
        [] => {
            println!("{VERSION}");
            EXIT_OK
        }
        [flag] if flag == "--commit" => {
            if commit.is_empty() {
                eprintln!("toren version: no applied commit recorded; toren update records one");
                EXIT_FAIL
            } else {
                println!("{commit}");
                EXIT_OK
            }
        }
        [flag] if flag == "-v" || flag == "--verbose" => {
            println!("toren {VERSION}");
            println!("commit {}", or_unknown(&commit));
            EXIT_OK
        }
        _ => {
            eprint!("{}", help_text("version").unwrap_or(""));
            EXIT_USAGE
        }
    }
}

/// Names deferred to Phase 2, for tests and reports.
pub fn phase2_command_names() -> Vec<&'static str> {
    PHASE2_COMMANDS.iter().map(|(n, _)| *n).collect()
}
