//! Phase 2 command stubs. These names are registered so `toren <cmd>` is a
//! known command, and every one of them refuses rather than faking success.

use crate::helpers::{EXIT_FAIL, EXIT_USAGE};

pub const DEFERRED: &str = "not implemented yet (deferred to Phase 2)";

/// Commands deferred to Phase 2B, including the extra names those families
/// register (`map` for machinemap, `hook` for hooks, `enable`/`disable` for
/// services, `unhold` for hold, `firmware`/`clean`/`notify-updates` for upkeep).
pub const PHASE2_COMMANDS: &[(&str, &str)] = &[
    ("clean", "remove orphaned packages and the downloaded package cache"),
    ("disable", "switch an optional service off"),
    ("enable", "switch an optional service on (docker, bluetooth, ssh, ...)"),
    ("firmware", "check or install device firmware updates (fwupd)"),
    ("hook", "run or list user extension hooks"),
    ("manage", "manage this machine"),
    ("manual", "read the ASURA user manual"),
    ("map", "write a readable map of this machine for people and AI agents"),
    ("materialize", "re-lay the base, clobbering shipped content"),
    ("menu", "open the ASURA \"do everything\" menu"),
    ("migrate", "run the one-time fixes this machine has not had yet"),
    ("mirror", "choose the Void mirror packages download from"),
    ("notify-updates", "check once for an update or a needed reboot, and notify the desktop"),
    ("pamblock", "PAM block helpers"),
    ("passkey", "sign in with a FIDO2 security key"),
    ("pkg", "install, remove, search or move packages (the verbs tpm calls)"),
    ("power", "manage CPU governors, energy preference, battery thresholds, and sleep modes"),
    ("quirks", "model-specific hardware fixes and device tuning"),
    ("recovery", "guided recovery menu on TTY"),
    ("refresh", "apply installed desktop changes to the running session"),
    ("reinstall", "re-apply Toren files for currently installed commit"),
    ("reload", "reload the running shell and daemon"),
    ("reset", "drop one user edit back to the base"),
    ("role", "switch system roles"),
    ("rollback", "re-materialize the previous revision"),
    ("services", "optional services"),
    ("share", "share files across devices with Tailscale"),
    ("snapshot", "take or list system (Btrfs) snapshots"),
    ("unhold", "release held packages so updates can upgrade them"),
    ("update", "pull Toren, update packages, refresh the desktop"),
    ("upkeep", "firmware, cleanup, and update notifications"),
];

pub fn is_phase2(name: &str) -> bool {
    PHASE2_COMMANDS.iter().any(|(n, _)| *n == name)
}

pub fn run_stub(name: &str, _args: &[String]) -> i32 {
    eprintln!("toren {name}: {DEFERRED}");
    let _ = EXIT_USAGE;
    EXIT_FAIL
}
