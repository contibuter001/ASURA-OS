//! `toren manual` — read the ASURA user manual.

use std::fs;
use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;

use glob::glob;

use crate::helpers::{look_path, EXIT_FAIL, EXIT_OK, EXIT_USAGE};

pub const MANUAL_USAGE: &str = r#"Usage: toren manual [CHAPTER | --all]

  (none)    the chapters
  CHAPTER   one chapter, by name or number (toren manual updates, toren manual 4)
  --all     every chapter, one after the other
"#;

static MANUAL_DIR: Mutex<String> = Mutex::new(String::new());
static PAGER: Mutex<Option<fn(&str) -> Result<(), String>>> = Mutex::new(None);

pub fn set_manual_dir(dir: &str) {
    *MANUAL_DIR.lock().unwrap_or_else(|e| e.into_inner()) = dir.to_string();
}

pub fn set_manual_pager(f: Option<fn(&str) -> Result<(), String>>) {
    *PAGER.lock().unwrap_or_else(|e| e.into_inner()) = f;
}

fn manual_dir() -> String {
    let v = MANUAL_DIR.lock().unwrap_or_else(|e| e.into_inner()).clone();
    if v.is_empty() {
        "/usr/share/doc/toren/manual".into()
    } else {
        v
    }
}

#[derive(Clone, Debug)]
pub struct ManualChapter {
    pub num: String,
    pub name: String,
    pub title: String,
    pub path: String,
}

pub fn manual_chapters(dir: &str) -> Result<Vec<ManualChapter>, String> {
    let pattern = Path::new(dir).join("[0-9][0-9]-*.md");
    let mut files: Vec<PathBuf> = glob(pattern.to_str().unwrap_or(""))
        .map_err(|e| e.to_string())?
        .flatten()
        .collect();
    files.sort();
    let mut out = Vec::new();
    for f in files {
        let base = f
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        let (num, name) = base.split_once('-').unwrap_or((base.as_str(), ""));
        out.push(ManualChapter {
            num: num.to_string(),
            name: name.to_string(),
            title: first_heading(&f),
            path: f.to_string_lossy().into_owned(),
        });
    }
    Ok(out)
}

fn first_heading(path: &Path) -> String {
    let Ok(file) = fs::File::open(path) else {
        return String::new();
    };
    for line in io::BufReader::new(file).lines().flatten() {
        if let Some(rest) = line.strip_prefix("# ") {
            return rest.to_string();
        }
    }
    String::new()
}

fn is_terminal_stdout() -> bool {
    unsafe { libc::isatty(libc::STDOUT_FILENO) == 1 }
}

fn default_pager(text: &str) -> Result<(), String> {
    if !is_terminal_stdout() {
        print!("{text}");
        let _ = io::stdout().flush();
        return Ok(());
    }
    let mut pager = "less".to_string();
    let mut args = vec!["-R".to_string()];
    if let Some(p) = look_path("glow") {
        pager = p.to_string_lossy().into_owned();
        args = vec!["-p".into(), "-".into()];
    }
    let mut child = Command::new(&pager)
        .args(&args)
        .stdin(Stdio::piped())
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit())
        .spawn()
        .map_err(|e| e.to_string())?;
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(text.as_bytes());
    }
    match child.wait() {
        Ok(status) if status.success() => Ok(()),
        _ => {
            print!("{text}");
            Ok(())
        }
    }
}

fn show(text: &str) -> Result<(), String> {
    if let Some(f) = *PAGER.lock().unwrap_or_else(|e| e.into_inner()) {
        return f(text);
    }
    default_pager(text)
}

pub fn toren_manual(args: &[String]) -> i32 {
    let dir = manual_dir();
    let chapters = match manual_chapters(&dir) {
        Ok(c) if !c.is_empty() => c,
        _ => {
            eprintln!("toren manual: the manual is not installed ({dir})");
            return EXIT_FAIL;
        }
    };
    if args.is_empty() {
        println!("Toren Linux manual. Read a chapter with toren manual NAME:");
        for c in &chapters {
            let num = c.num.trim_start_matches('0');
            let num = if num.is_empty() { "0" } else { num };
            println!("  {num}  {:<10} {}", c.name, c.title);
        }
        return EXIT_OK;
    }
    if args.len() > 1 {
        eprint!("{MANUAL_USAGE}");
        return EXIT_USAGE;
    }
    let pick: Vec<ManualChapter> = match args[0].as_str() {
        "-h" | "--help" | "help" => {
            print!("{MANUAL_USAGE}");
            return EXIT_OK;
        }
        "--all" => chapters.clone(),
        other => {
            let want = other.to_ascii_lowercase();
            chapters
                .iter()
                .filter(|c| {
                    c.name == want || c.num == want || c.num.trim_start_matches('0') == want
                })
                .cloned()
                .collect()
        }
    };
    if pick.is_empty() {
        eprintln!(
            "toren manual: no chapter {:?} (toren manual lists them)",
            args[0]
        );
        return EXIT_USAGE;
    }
    let mut text = String::new();
    for (i, c) in pick.iter().enumerate() {
        let body = match fs::read_to_string(&c.path) {
            Ok(b) => b,
            Err(err) => {
                eprintln!("toren manual: {err}");
                return EXIT_FAIL;
            }
        };
        if i > 0 {
            text.push_str("\n---\n\n");
        }
        text.push_str(&body);
    }
    if let Err(err) = show(&text) {
        eprintln!("toren manual: {err}");
        return EXIT_FAIL;
    }
    EXIT_OK
}
