//! `toren migrate` — one-time fixes this machine has not had yet.

use std::env;
use std::fs;
use std::io::{BufRead, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

use regex::Regex;

use crate::helpers::{home_dir, EXIT_FAIL, EXIT_NO_MATCH, EXIT_OK, EXIT_USAGE};
use crate::sys::{euid, self_path};

pub const MIGRATE_USAGE: &str = r#"Usage: toren migrate [--system | --user] [--pending | --list | --mark-done]

Runs the one-time fixes this machine has not run yet: system migrations as
root (through sudo), then the user's. toren update runs it after applying ASURA.

  --system     only the machine's migrations (as root)
  --user       only this user's migrations
  --pending    list what would run, and run nothing
  --list       every migration, with done, pending or failed
  --mark-done  record every migration as done without running it (a fresh install)
"#;

const MIGRATIONS_DIR: &str = "/usr/share/toren/migrations";
const SYSTEM_MIGRATION_STATE: &str = "/var/lib/toren/migrations";

fn migration_name_re() -> Regex {
    Regex::new(r"^[0-9]{10,}\.sh$").expect("migration name")
}

#[derive(Clone, Debug)]
pub struct Migration {
    pub name: String,
    pub path: String,
    pub about: String,
}

pub fn migration_dirs(kind: &str) -> (String, String) {
    let mut tree = MIGRATIONS_DIR.to_string();
    if let Ok(env) = env::var("ASURA_MIGRATIONS_DIR") {
        if !env.is_empty() {
            tree = env;
        }
    }
    let mut state = SYSTEM_MIGRATION_STATE.to_string();
    if kind == "system" {
        if let Ok(env) = env::var("ASURA_MIGRATION_STATE") {
            if !env.is_empty() {
                state = env;
            }
        }
    }
    if kind == "user" {
        let mut base = env::var("XDG_STATE_HOME").unwrap_or_default();
        if base.is_empty() {
            base = Path::new(&home_dir())
                .join(".local/state")
                .to_string_lossy()
                .into();
        }
        state = Path::new(&base)
            .join("toren/migrations")
            .to_string_lossy()
            .into();
    }
    (
        Path::new(&tree).join(kind).to_string_lossy().into(),
        state,
    )
}

pub fn list_migrations(kind: &str) -> Result<Vec<Migration>, String> {
    let (dir, _) = migration_dirs(kind);
    let entries = match fs::read_dir(&dir) {
        Ok(e) => e,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => return Err(err.to_string()),
    };
    let re = migration_name_re();
    let mut out = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if entry.path().is_dir() || !re.is_match(&name) {
            continue;
        }
        let path = Path::new(&dir).join(&name);
        out.push(Migration {
            about: migration_about(&path),
            path: path.to_string_lossy().into_owned(),
            name,
        });
    }
    out.sort_by_key(|m| migration_time(&m.name));
    Ok(out)
}

fn migration_time(name: &str) -> i64 {
    name.trim_end_matches(".sh").parse().unwrap_or(0)
}

fn migration_about(path: &Path) -> String {
    let Ok(file) = fs::File::open(path) else {
        return String::new();
    };
    for line in std::io::BufReader::new(file).lines().flatten() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(rest) = line.strip_prefix("echo ") {
            return rest.trim_matches(|c| c == '"' || c == '\'').to_string();
        }
        return String::new();
    }
    String::new()
}

pub fn migration_done(state: &str, name: &str) -> bool {
    Path::new(state).join(name).exists()
}

pub fn migration_failed(state: &str, name: &str) -> bool {
    Path::new(state).join(format!("{name}.failed")).exists()
}

pub fn pending_migrations(kind: &str) -> (usize, Vec<String>) {
    let list = list_migrations(kind).unwrap_or_default();
    let (_, state) = migration_dirs(kind);
    let mut pending = 0;
    let mut failed = Vec::new();
    for m in list {
        if migration_failed(&state, &m.name) {
            failed.push(m.name.clone());
        }
        if !migration_done(&state, &m.name) {
            pending += 1;
        }
    }
    (pending, failed)
}

fn utc_rfc3339() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let t = secs as libc::time_t;
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    unsafe { libc::gmtime_r(&t, &mut tm) };
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z",
        tm.tm_year + 1900,
        tm.tm_mon + 1,
        tm.tm_mday,
        tm.tm_hour,
        tm.tm_min,
        tm.tm_sec
    )
}

fn run_self(argv: &[String]) -> i32 {
    if argv.is_empty() {
        return EXIT_FAIL;
    }
    let mut cmd = Command::new(&argv[0]);
    cmd.args(&argv[1..])
        .stdin(Stdio::inherit())
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit());
    match cmd.status() {
        Ok(status) => status.code().unwrap_or(EXIT_FAIL),
        Err(err) => {
            eprintln!("toren migrate: {err}");
            EXIT_FAIL
        }
    }
}

fn lookup_home(name: &str) -> Option<String> {
    let path = format!("/home/{name}");
    if Path::new(&path).is_dir() {
        Some(path)
    } else {
        None
    }
}

fn migrate_as(kind: &str, mode: &str) -> i32 {
    let flag = format!("--{kind}");
    let mut extra = Vec::new();
    if mode == "mark-done" {
        extra.push("--mark-done".to_string());
    }
    if mode == "run" && !(kind == "user" && euid() == 0) {
        if pending_migrations(kind).0 == 0 {
            println!("migrations: {kind}: nothing to run");
            return EXIT_OK;
        }
    }
    if kind == "system" && euid() != 0 {
        let mut argv = vec!["sudo".into(), self_path(), "migrate".into(), flag];
        argv.extend(extra);
        return run_self(&argv);
    }
    if kind == "user" && euid() == 0 {
        let name = env::var("SUDO_USER").unwrap_or_default();
        if name.is_empty() || name == "root" {
            println!("migrations: user: run as root with no SUDO_USER; no user to migrate");
            return EXIT_OK;
        }
        let Some(home) = lookup_home(&name) else {
            eprintln!("toren migrate: unknown user {name}");
            return EXIT_FAIL;
        };
        let mut argv = vec![
            "sudo".into(),
            "-u".into(),
            name,
            "env".into(),
            format!("HOME={home}"),
            self_path(),
            "migrate".into(),
            flag,
        ];
        argv.extend(extra);
        return run_self(&argv);
    }
    if mode == "mark-done" {
        return mark_migrations_done(kind);
    }
    run_migrations(kind, &mut std::io::stdout(), &mut std::io::stderr())
}

pub fn run_migrations<W: Write, E: Write>(kind: &str, out: &mut W, err_out: &mut E) -> i32 {
    let list = match list_migrations(kind) {
        Ok(l) => l,
        Err(err) => {
            let _ = writeln!(err_out, "toren migrate: {err}");
            return EXIT_FAIL;
        }
    };
    let (_, state) = migration_dirs(kind);
    let pending: Vec<_> = list
        .into_iter()
        .filter(|m| !migration_done(&state, &m.name))
        .collect();
    if pending.is_empty() {
        let _ = writeln!(out, "migrations: {kind}: nothing to run");
        return EXIT_OK;
    }
    if let Err(err) = fs::create_dir_all(&state) {
        let _ = writeln!(err_out, "toren migrate: {err}");
        return EXIT_FAIL;
    }
    let log_path = Path::new(&state)
        .parent()
        .unwrap_or(Path::new("."))
        .join("migrate.log");
    let mut log_file = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&log_path)
        .ok();
    for m in &pending {
        let _ = writeln!(out, "migrations: {kind}: {}", m.name);
        if let Some(f) = log_file.as_mut() {
            let _ = writeln!(f, "== {} {kind} {}", utc_rfc3339(), m.name);
        }
        let output = Command::new("sh").arg(&m.path).output();
        match output {
            Ok(result) => {
                let _ = out.write_all(&result.stdout);
                let _ = err_out.write_all(&result.stderr);
                if let Some(f) = log_file.as_mut() {
                    let _ = f.write_all(&result.stdout);
                    let _ = f.write_all(&result.stderr);
                }
                if !result.status.success() {
                    let err = format!("exit status {}", result.status.code().unwrap_or(1));
                    let _ = fs::write(
                        Path::new(&state).join(format!("{}.failed", m.name)),
                        format!("{err}\n"),
                    );
                    let _ = writeln!(
                        err_out,
                        "migrations: {kind}: {} failed ({err}); it runs again on the next update. Log: {}",
                        m.name,
                        log_path.display()
                    );
                    return EXIT_FAIL;
                }
            }
            Err(err) => {
                let _ = fs::write(
                    Path::new(&state).join(format!("{}.failed", m.name)),
                    format!("{err}\n"),
                );
                let _ = writeln!(
                    err_out,
                    "migrations: {kind}: {} failed ({err}); it runs again on the next update. Log: {}",
                    m.name,
                    log_path.display()
                );
                return EXIT_FAIL;
            }
        }
        let _ = fs::remove_file(Path::new(&state).join(format!("{}.failed", m.name)));
        if let Err(err) = fs::write(
            Path::new(&state).join(&m.name),
            format!("{}\n", utc_rfc3339()),
        ) {
            let _ = writeln!(err_out, "toren migrate: {err}");
            return EXIT_FAIL;
        }
    }
    let _ = writeln!(out, "migrations: {kind}: ran {}", pending.len());
    EXIT_OK
}

pub fn mark_migrations_done(kind: &str) -> i32 {
    let list = match list_migrations(kind) {
        Ok(l) => l,
        Err(err) => {
            eprintln!("toren migrate: {err}");
            return EXIT_FAIL;
        }
    };
    let (_, state) = migration_dirs(kind);
    if let Err(err) = fs::create_dir_all(&state) {
        eprintln!("toren migrate: {err}");
        return EXIT_FAIL;
    }
    for m in &list {
        if let Err(err) = fs::write(Path::new(&state).join(&m.name), b"marked done\n") {
            eprintln!("toren migrate: {err}");
            return EXIT_FAIL;
        }
    }
    println!("migrations: {kind}: {} marked done", list.len());
    EXIT_OK
}

pub fn report_migrations<W: Write>(kind: &str, mode: &str, out: &mut W) -> i32 {
    let list = match list_migrations(kind) {
        Ok(l) => l,
        Err(err) => {
            eprintln!("toren migrate: {err}");
            return EXIT_FAIL;
        }
    };
    let (_, state) = migration_dirs(kind);
    let mut pending = 0;
    for m in list {
        let mut status = "done";
        if migration_failed(&state, &m.name) {
            status = "FAILED";
            pending += 1;
        } else if !migration_done(&state, &m.name) {
            status = "pending";
            pending += 1;
        }
        if mode == "list" || status != "done" {
            let _ = writeln!(out, "{kind:<8} {status:<7} {}  {}", m.name, m.about);
        }
    }
    if mode == "pending" && pending == 0 {
        let _ = writeln!(out, "{kind:<8} nothing pending");
    }
    if pending > 0 {
        EXIT_NO_MATCH
    } else {
        EXIT_OK
    }
}

pub fn toren_migrate(args: &[String]) -> i32 {
    let mut kinds = vec!["system", "user"];
    let mut mode = "run";
    for a in args {
        match a.as_str() {
            "--system" => kinds = vec!["system"],
            "--user" => kinds = vec!["user"],
            "--pending" => mode = "pending",
            "--list" => mode = "list",
            "--mark-done" => mode = "mark-done",
            "-h" | "--help" => {
                print!("{MIGRATE_USAGE}");
                return EXIT_OK;
            }
            _ => {
                eprint!("{MIGRATE_USAGE}");
                return EXIT_USAGE;
            }
        }
    }
    let mut code = EXIT_OK;
    for kind in kinds {
        let c = if mode == "list" || mode == "pending" {
            report_migrations(kind, mode, &mut std::io::stdout())
        } else {
            migrate_as(kind, mode)
        };
        if c != EXIT_OK {
            code = c;
            if mode == "run" {
                break;
            }
        }
    }
    code
}

pub fn migration_name_matches(name: &str) -> bool {
    migration_name_re().is_match(name)
}
