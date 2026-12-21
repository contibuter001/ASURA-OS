//! The look of `toren update`: fancy TTY progress, or plain `==> Step` lines.

use std::env;
use std::fs;
use std::io::{self, Write};
use std::path::Path;
use std::time::Instant;

use crate::helpers::home_dir;

pub const UI_RESET: &str = "\x1b[0m";
pub const UI_BOLD: &str = "\x1b[1m";
pub const UI_DIM: &str = "\x1b[2m";
pub const UI_RED: &str = "\x1b[31m";
pub const UI_GREEN: &str = "\x1b[32m";
pub const UI_YELLOW: &str = "\x1b[33m";
pub const UI_CYAN: &str = "\x1b[36m";

pub struct UpdateUi {
    pub fancy: bool,
    total: usize,
    done: usize,
    failed: usize,
    title: String,
    started: Instant,
    last: String,
    step_start: Instant,
}

fn is_terminal_stdout() -> bool {
    unsafe { libc::isatty(libc::STDOUT_FILENO) == 1 }
}

pub fn update_log_path() -> String {
    let mut base = env::var("XDG_CACHE_HOME").unwrap_or_default();
    if base.is_empty() {
        base = Path::new(&home_dir()).join(".cache").to_string_lossy().into();
    }
    Path::new(&base)
        .join("toren/update.log")
        .to_string_lossy()
        .into()
}

impl UpdateUi {
    pub fn new(total: usize) -> Self {
        let fancy = is_terminal_stdout()
            && env::var("TERM").ok().as_deref() != Some("dumb")
            && env::var("TOREN_UPDATE_PLAIN").ok().filter(|s| !s.is_empty()).is_none();
        if fancy {
            let path = update_log_path();
            if let Some(parent) = Path::new(&path).parent() {
                let _ = fs::create_dir_all(parent);
            }
            let _ = fs::write(&path, format!("toren update, {}\n", rfc1123()));
            println!();
            println!("  {UI_DIM}╭{}╮{UI_RESET}", "─".repeat(54));
            println!(
                "  {UI_DIM}│{UI_RESET} {UI_CYAN}{UI_BOLD}◆{UI_RESET} {UI_BOLD}Toren Update{UI_RESET}{:>39}{UI_DIM}│{UI_RESET}",
                ""
            );
            println!("  {UI_DIM}╰{}╯{UI_RESET}", "─".repeat(54));
            println!();
        }
        Self {
            fancy,
            total: total.max(1),
            done: 0,
            failed: 0,
            title: String::new(),
            started: Instant::now(),
            last: String::new(),
            step_start: Instant::now(),
        }
    }

    pub fn begin(&mut self, title: &str) {
        if !self.fancy {
            println!("==> {title}...");
            return;
        }
        self.title = title.to_string();
        self.last.clear();
        self.step_start = Instant::now();
        let path = update_log_path();
        if let Ok(mut f) = fs::OpenOptions::new().append(true).open(&path) {
            let _ = writeln!(f, "\n==> {title}");
        }
        let step = (self.done + 1).min(self.total);
        println!("  {UI_CYAN}▸{UI_RESET} {UI_DIM}[{step}/{}]{UI_RESET} {UI_BOLD}{title}{UI_RESET}", self.total);
    }

    pub fn end(&mut self, err: Option<&str>, note: &str) {
        if !self.fancy {
            if let Some(err) = err {
                eprintln!("toren update: {err}");
            }
            return;
        }
        self.done += 1;
        let step = self.done.min(self.total);
        let took = elapsed(self.step_start.elapsed());
        let bar = progress_bar(step, self.total, 12);
        if let Some(err) = err {
            self.failed += 1;
            println!(
                "  {UI_RED}✗{UI_RESET} {UI_DIM}[{step}/{}]{UI_RESET} {:<24}  {UI_DIM}{took:>4}{UI_RESET}",
                self.total, self.title
            );
            println!("    {UI_RED}{err}{UI_RESET}");
        } else {
            let summary = if note.is_empty() { &self.last } else { note };
            print!(
                "  {UI_GREEN}✓{UI_RESET} {UI_DIM}[{step}/{}]{UI_RESET} {:<24}  {UI_DIM}{took:>4}{UI_RESET}  {bar}",
                self.total, self.title
            );
            if !summary.is_empty() {
                print!("  {UI_DIM}· {summary}{UI_RESET}");
            }
            println!();
        }
        self.title.clear();
    }

    pub fn skip(&mut self, title: &str, why: &str) {
        if !self.fancy {
            println!("==> {title}: skipped ({why})");
            return;
        }
        self.done += 1;
        let step = self.done.min(self.total);
        print!(
            "  {UI_DIM}– [{step}/{}] {title:<24}     –{UI_RESET}",
            self.total
        );
        if !why.is_empty() {
            print!("  {UI_DIM}· {why}{UI_RESET}");
        }
        println!();
    }

    pub fn say(&self, line: &str) {
        println!("{line}");
    }

    pub fn finish(&mut self, ok: bool, headline: &str) {
        if !self.fancy {
            return;
        }
        let took = elapsed(self.started.elapsed());
        println!();
        println!("  {UI_DIM}{}{UI_RESET}", "─".repeat(56));
        if ok && self.failed > 0 {
            let steps = if self.failed > 1 { "steps" } else { "step" };
            println!(
                "  {UI_YELLOW}{UI_BOLD}!  {headline}, but {} {steps} had a problem (above){UI_RESET}  {UI_DIM}· {took}{UI_RESET}",
                self.failed
            );
        } else if ok {
            println!("  {UI_GREEN}{UI_BOLD}✓  {headline}{UI_RESET}  {UI_DIM}· {took}{UI_RESET}");
        } else {
            println!("  {UI_RED}{UI_BOLD}✗  {headline}{UI_RESET}  {UI_DIM}· {took}{UI_RESET}");
        }
        let mut display = update_log_path();
        let home = home_dir();
        if !home.is_empty() && display.starts_with(&format!("{home}/")) {
            display = format!("~{}", display.trim_start_matches(&home));
        }
        println!("     {UI_DIM}Log: {display}{UI_RESET}");
        println!();
        let _ = io::stdout().flush();
    }
}

fn progress_bar(done: usize, total: usize, width: usize) -> String {
    let total = total.max(1);
    let filled = ((done.min(total) * width) + total / 2) / total;
    let empty = width.saturating_sub(filled);
    format!(
        "{UI_CYAN}{}{UI_DIM}{}{UI_RESET}",
        "━".repeat(filled),
        "─".repeat(empty)
    )
}

fn elapsed(d: std::time::Duration) -> String {
    if d.as_secs() < 60 {
        format!("{}s", (d.as_secs_f64() + 0.5) as u64)
    } else {
        format!("{}m{:02}s", d.as_secs() / 60, d.as_secs() % 60)
    }
}

fn rfc1123() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0) as libc::time_t;
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    unsafe { libc::gmtime_r(&secs, &mut tm) };
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02} GMT",
        tm.tm_year + 1900,
        tm.tm_mon + 1,
        tm.tm_mday,
        tm.tm_hour,
        tm.tm_min,
        tm.tm_sec
    )
}
