//! `toren recovery` — guided recovery menu on TTY.

use std::fs;
use std::io::{BufRead, Write};
use std::path::Path;
use std::process::{Command, Stdio};

use crate::helpers::{home_dir, EXIT_FAIL, EXIT_OK};

pub const RECOVERY_USAGE: &str = r#"Usage: toren recovery

A guided text menu that works on a TTY (no desktop needed) to diagnose and
repair system issues: run doctor, reset desktop configuration, reinstall
Toren files, list and restore snapshots, launch safe-mode session, or inspect logs.
"#;

pub struct RecoveryRunner<R: BufRead, W: Write> {
    pub reader: R,
    pub out: W,
    pub doctor: fn() -> i32,
    pub reset: fn() -> i32,
    pub reinstall: fn() -> i32,
    pub rollback: fn() -> i32,
    pub safe_mode: fn() -> i32,
    pub show_logs: fn() -> i32,
}

pub fn toren_recovery(args: &[String]) -> i32 {
    if !args.is_empty() && matches!(args[0].as_str(), "-h" | "--help" | "help") {
        print!("{RECOVERY_USAGE}");
        return EXIT_OK;
    }
    let stdin = std::io::BufReader::new(std::io::stdin());
    let mut runner = RecoveryRunner {
        reader: stdin,
        out: std::io::stdout(),
        doctor: || crate::doctor::toren_doctor(&[]),
        reset: || crate::reset::toren_reset(&["--desktop".into()]),
        reinstall: || crate::reinstall::toren_reinstall(&[]),
        rollback: || crate::rollback::toren_rollback(&["--system".into()]),
        safe_mode: default_safe_mode,
        show_logs: || {
            print_recent_logs(&mut std::io::stdout());
            EXIT_OK
        },
    };
    run_recovery_menu(&mut runner)
}

fn default_safe_mode() -> i32 {
    println!("Starting safe-mode session via /usr/share/toren/session/toren-session-safe...");
    let mut safe = "/usr/share/toren/session/toren-session-safe".to_string();
    if !Path::new(&safe).exists() {
        safe = "session/toren-session-safe".into();
    }
    let mut cmd = Command::new(&safe);
    cmd.stdin(Stdio::inherit())
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit());
    match cmd.status() {
        Ok(s) if s.success() => EXIT_OK,
        Ok(_) | Err(_) => {
            eprintln!("failed to run safe-mode session");
            EXIT_FAIL
        }
    }
}

pub fn print_recent_logs<W: Write>(out: &mut W) {
    let state_dir = Path::new(&home_dir()).join(".local/state/toren");
    let log_files = [
        state_dir.join("session.log"),
        state_dir.join("quickshell.log"),
        state_dir.join("session-safe.log"),
    ];
    let mut found = false;
    for f in log_files {
        if let Ok(data) = fs::read_to_string(&f) {
            if data.is_empty() {
                continue;
            }
            found = true;
            let _ = writeln!(
                out,
                "\n=== {} ===",
                f.file_name()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_default()
            );
            let lines: Vec<&str> = data.split('\n').collect();
            let start = if lines.len() > 25 { lines.len() - 25 } else { 0 };
            for line in &lines[start..] {
                let _ = writeln!(out, "{line}");
            }
        }
    }
    if !found {
        let _ = writeln!(out, "No recent ASURA log files found in ~/.local/state/toren/");
    }
}

fn confirm<R: BufRead, W: Write>(reader: &mut R, out: &mut W, prompt: &str) -> bool {
    let _ = write!(out, "{prompt}");
    let _ = out.flush();
    let mut line = String::new();
    if reader.read_line(&mut line).is_err() {
        return false;
    }
    let ans = line.trim().to_ascii_lowercase();
    ans == "y" || ans == "yes"
}

pub fn run_recovery_menu<R: BufRead, W: Write>(r: &mut RecoveryRunner<R, W>) -> i32 {
    loop {
        let _ = writeln!(r.out);
        let _ = writeln!(r.out, "============================================================");
        let _ = writeln!(r.out, "                ASURA System Recovery                       ");
        let _ = writeln!(r.out, "============================================================");
        let _ = writeln!(r.out, "1) Run Doctor (system diagnostics & configuration drift)");
        let _ = writeln!(r.out, "2) Reset Desktop (restore defaults, back up current files)");
        let _ = writeln!(r.out, "3) Reinstall ASURA (re-apply files for installed commit)");
        let _ = writeln!(r.out, "4) System Snapshots (list & restore Btrfs root snapshots)");
        let _ = writeln!(r.out, "5) Safe-Mode Session (start minimal recovery desktop)");
        let _ = writeln!(r.out, "6) Show Logs (inspect recent session and shell error logs)");
        let _ = writeln!(r.out, "7) Exit");
        let _ = writeln!(r.out, "------------------------------------------------------------");
        let _ = write!(r.out, "Select an option [1-7]: ");
        let _ = r.out.flush();
        let mut line = String::new();
        if r.reader.read_line(&mut line).is_err() {
            return EXIT_OK;
        }
        match line.trim() {
            "1" => {
                let _ = writeln!(r.out, "\n[Option 1: System Doctor]");
                let _ = writeln!(
                    r.out,
                    "This runs 'toren doctor' to inspect service states, missing tools,"
                );
                let _ = writeln!(
                    r.out,
                    "and any configuration drift between packaged base and user settings."
                );
                if confirm(&mut r.reader, &mut r.out, "Run system doctor now? [y/N]: ") {
                    (r.doctor)();
                }
            }
            "2" => {
                let _ = writeln!(r.out, "\n[Option 2: Reset Desktop Configuration]");
                let _ = writeln!(
                    r.out,
                    "This moves your current desktop configuration (desktop config.json,"
                );
                let _ = writeln!(
                    r.out,
                    "Hyprland overrides, shell state) into a dated backup folder under"
                );
                let _ = writeln!(r.out, "~/.local/state/toren/backups/ and restores clean ASURA defaults.");
                let _ = writeln!(r.out, "Nothing outside your desktop configuration is touched.");
                if confirm(
                    &mut r.reader,
                    &mut r.out,
                    "Reset desktop configuration to defaults? [y/N]: ",
                ) {
                    (r.reset)();
                }
            }
            "3" => {
                let _ = writeln!(r.out, "\n[Option 3: Reinstall Shipped ASURA Files]");
                let _ = writeln!(
                    r.out,
                    "This re-applies repository files for the exact commit currently installed"
                );
                let _ = writeln!(
                    r.out,
                    "to repair deleted or damaged system files, without updating newer code."
                );
                if confirm(&mut r.reader, &mut r.out, "Reinstall ASURA files now? [y/N]: ") {
                    (r.reinstall)();
                }
            }
            "4" => {
                let _ = writeln!(r.out, "\n[Option 4: System Snapshots]");
                let _ = writeln!(
                    r.out,
                    "This lists available Btrfs root snapshots in /.snapshots and allows you"
                );
                let _ = writeln!(
                    r.out,
                    "to stage a boot rollback to a known-good earlier snapshot."
                );
                if confirm(&mut r.reader, &mut r.out, "Inspect and manage snapshots? [y/N]: ") {
                    (r.rollback)();
                }
            }
            "5" => {
                let _ = writeln!(r.out, "\n[Option 5: Safe-Mode Session]");
                let _ = writeln!(
                    r.out,
                    "This starts a minimal Hyprland recovery session with a terminal window,"
                );
                let _ = writeln!(
                    r.out,
                    "no desktop shell, and no user plugins, allowing manual repair."
                );
                if confirm(&mut r.reader, &mut r.out, "Launch safe-mode session now? [y/N]: ") {
                    (r.safe_mode)();
                }
            }
            "6" => {
                let _ = writeln!(r.out, "\n[Option 6: View System & Session Logs]");
                let _ = writeln!(
                    r.out,
                    "This reads and displays the most recent 25 lines from session.log,"
                );
                let _ = writeln!(r.out, "quickshell.log, and recovery logs.");
                if confirm(&mut r.reader, &mut r.out, "Display recent logs? [y/N]: ") {
                    (r.show_logs)();
                }
            }
            "7" | "q" | "exit" | "quit" => {
                let _ = writeln!(r.out, "Exiting recovery menu.");
                return EXIT_OK;
            }
            _ => {
                let _ = writeln!(r.out, "Invalid choice. Please select 1 through 7.");
            }
        }
    }
}
