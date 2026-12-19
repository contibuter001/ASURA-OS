//! Toren control tool — Phase 1 and Phase 2A CLI.
//!
//! Built-in commands, the user-creation commands, and the Phase 2A commands
//! (`adopt`, `apps`, `bundle`, `channel`, `doctor`, `fingerprint`, `gpu`,
//! `greeter`, `hardware`, `hibernate`, `hold`, `hooks`, `install`, `kernel`,
//! `layout`, `machinemap`) are implemented. Remaining registered names refuse
//! with `not implemented yet (deferred to Phase 2)`.

#![deny(warnings)]

pub mod adopt;
pub mod app;
pub mod apps;
pub mod apps_defaults;
pub mod binds;
pub mod brightness;
pub mod bundle;
pub mod capture;
pub mod channel;
pub mod channel_follow;
pub mod clipboard;
pub mod config;
pub mod doctor;
pub mod doctor_json;
pub mod fingerprint;
pub mod flags;
pub mod gpu;
pub mod greeter;
pub mod hardware;
pub mod helpers;
pub mod hibernate;
pub mod hold;
pub mod hooks;
pub mod icons;
pub mod install;
pub mod ipc;
pub mod kernel;
pub mod layout;
pub mod machinemap;
pub mod page;
pub mod plugin;
pub mod plugin_audit;
pub mod plugin_builtin;
pub mod plugin_catalog;
pub mod plugin_env;
pub mod plugin_hosts;
pub mod plugin_new;
pub mod portal_check;
pub mod state;
pub mod status;
pub mod stubs;
pub mod sys;
pub mod theme;
pub mod theme_set;
pub mod usage;
pub mod values;
pub mod windows;
pub mod wm;

use crate::helpers::{applied_commit, or_unknown, EXIT_FAIL, EXIT_OK, EXIT_USAGE, VERSION};
use crate::stubs::{is_phase2, run_stub, PHASE2_COMMANDS};

const EXTRA_COMMANDS: &[(&str, &str)] = &[
    ("adopt", "adopt ASURA shell on existing Void Linux glibc installation"),
    ("app", "scaffold and remove user desktop apps"),
    ("brightness", "screen and keyboard backlight, with no group to join"),
    ("bundle", "install a curated set of apps: gaming, dev, editors, apps, creative, office"),
    ("channel", "the channel updates follow (get, or set stable|unstable)"),
    ("clipboard", "clipboard history: list, clear, pin, unpin, delete"),
    ("fingerprint", "manage fingerprint reader, enrolment, and PAM authentication"),
    ("gpu", "inspect GPUs and run commands offloaded to discrete graphics"),
    ("greeter", "turn the Toren login screen on or off, or try it"),
    ("hibernate", "manage system hibernation, swapfile, and resume configuration"),
    ("hold", "hold packages back from updates, or list held packages"),
    ("hooks", "run or list user extension hooks"),
    ("icons", "the icon index the shell draws from, as JSON"),
    ("install", "launch guided Toren Linux system installer"),
    ("kernel", "manage Void Linux kernel series (list, set, remove)"),
    ("layout", "the current workspace's layout: tile, scroll, master, monocle or float; --workspace all applies to every workspace"),
    ("machinemap", "write a readable map of this machine for people and AI agents"),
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
        "adopt" => adopt::toren_adopt(&args[1..]),
        "apps" => apps::toren_apps(&args[1..]),
        "bundle" => bundle::toren_bundle(&args[1..]),
        "channel" => channel::toren_channel(&args[1..]),
        "doctor" => doctor::toren_doctor(&args[1..]),
        "fingerprint" => fingerprint::toren_fingerprint(&args[1..]),
        "gpu" => gpu::toren_gpu(&args[1..]),
        "greeter" => greeter::toren_greeter(&args[1..]),
        "hardware" => hardware::toren_hardware(&args[1..]),
        "hibernate" => hibernate::toren_hibernate(&args[1..]),
        "hold" => hold::toren_hold(&args[1..]),
        "hooks" => hooks::toren_hooks(&args[1..]),
        "install" => install::toren_install(&args[1..]),
        "kernel" => kernel::toren_kernel(&args[1..]),
        "layout" => layout::toren_layout(&args[1..]),
        "machinemap" => machinemap::toren_machinemap(&args[1..]),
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
        "hardware" => hardware::HARDWARE_USAGE,
        "apps" => usage::APPS_USAGE,
        "doctor" => doctor::DOCTOR_USAGE,
        "adopt" => adopt::ADOPT_USAGE,
        "bundle" => bundle::BUNDLE_USAGE,
        "channel" => channel::CHANNEL_USAGE,
        "fingerprint" => fingerprint::FINGERPRINT_USAGE,
        "gpu" => gpu::GPU_USAGE,
        "greeter" => greeter::GREETER_USAGE,
        "hibernate" => hibernate::HIBERNATE_USAGE,
        "hold" => hold::HOLD_USAGE,
        "hooks" => hooks::HOOK_USAGE,
        "install" => install::INSTALL_USAGE,
        "kernel" => kernel::KERNEL_USAGE,
        "layout" => layout::LAYOUT_USAGE,
        "machinemap" => machinemap::MAP_USAGE,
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
