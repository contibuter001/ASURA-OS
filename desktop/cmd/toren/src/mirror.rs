//! `toren mirror` — choose the Void mirror packages download from.

use std::fs;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use crate::helpers::{EXIT_FAIL, EXIT_OK, EXIT_USAGE};
use crate::sys::{http_get, run_privileged};

pub const MIRROR_USAGE: &str = r#"Usage: toren mirror [list | fastest | set NAME|URL | reset]

Chooses the Void mirror packages download from.

  list      the known mirrors, and the one in use (the default)
  fastest   time each mirror and use the quickest
  set       use a mirror by name (see list) or by its https:// URL
  reset     back to ASURA's default (worldwide CDN)

The choice is /etc/xbps.d/00-toren-mirror.conf; updates keep it.
"#;

#[derive(Clone, Debug)]
pub struct VoidMirror {
    pub name: &'static str,
    pub where_: &'static str,
    pub url: &'static str,
}

pub const VOID_MIRRORS: &[VoidMirror] = &[
    VoidMirror { name: "fastly", where_: "worldwide (CDN)", url: "https://repo-fastly.voidlinux.org" },
    VoidMirror { name: "default", where_: "Finland", url: "https://repo-default.voidlinux.org" },
    VoidMirror { name: "fi", where_: "Finland", url: "https://repo-fi.voidlinux.org" },
    VoidMirror { name: "de", where_: "Germany", url: "https://repo-de.voidlinux.org" },
    VoidMirror { name: "se", where_: "Sweden", url: "https://ftp.lysator.liu.se/pub/voidlinux" },
    VoidMirror { name: "us", where_: "USA (Chicago)", url: "https://mirrors.servercentral.com/voidlinux" },
    VoidMirror { name: "au", where_: "Australia", url: "https://mirror.aarnet.edu.au/pub/voidlinux" },
    VoidMirror { name: "cn", where_: "China", url: "https://mirrors.tuna.tsinghua.edu.cn/voidlinux" },
    VoidMirror { name: "ru", where_: "Russia", url: "https://mirror.yandex.ru/mirrors/voidlinux" },
];

const MIRROR_REPOS: &[&str] = &[
    "current",
    "current/nonfree",
    "current/multilib",
    "current/multilib/nonfree",
];

static MIRROR_CONF: Mutex<String> = Mutex::new(String::new());
static MIRROR_ASURA: Mutex<String> = Mutex::new(String::new());
static WRITE: Mutex<Option<fn(&str, &str) -> Result<(), String>>> = Mutex::new(None);
static PROBE: Mutex<Option<fn(&str) -> Result<Duration, String>>> = Mutex::new(None);

pub fn set_mirror_paths(conf: &str, asura: &str) {
    *MIRROR_CONF.lock().unwrap_or_else(|e| e.into_inner()) = conf.to_string();
    *MIRROR_ASURA.lock().unwrap_or_else(|e| e.into_inner()) = asura.to_string();
}

pub fn set_mirror_write(f: Option<fn(&str, &str) -> Result<(), String>>) {
    *WRITE.lock().unwrap_or_else(|e| e.into_inner()) = f;
}

pub fn set_mirror_probe(f: Option<fn(&str) -> Result<Duration, String>>) {
    *PROBE.lock().unwrap_or_else(|e| e.into_inner()) = f;
}

fn mirror_conf() -> String {
    let v = MIRROR_CONF.lock().unwrap_or_else(|e| e.into_inner()).clone();
    if v.is_empty() {
        "/etc/xbps.d/00-toren-mirror.conf".into()
    } else {
        v
    }
}

fn mirror_asura_conf() -> String {
    let v = MIRROR_ASURA.lock().unwrap_or_else(|e| e.into_inner()).clone();
    if v.is_empty() {
        "/etc/xbps.d/toren.conf".into()
    } else {
        v
    }
}

pub fn write_file_privileged(path: &str, content: &str) -> Result<(), String> {
    if let Some(f) = *WRITE.lock().unwrap_or_else(|e| e.into_inner()) {
        return f(path, content);
    }
    if content.is_empty() {
        return run_privileged(&["rm", "-f", path]);
    }
    let tmp = std::env::temp_dir().join(format!(
        "toren-mirror-{}-{}",
        std::process::id(),
        Instant::now().elapsed().as_nanos()
    ));
    fs::write(&tmp, content).map_err(|e| e.to_string())?;
    if let Some(parent) = Path::new(path).parent() {
        run_privileged(&["mkdir", "-p", parent.to_str().unwrap_or("")])?;
    }
    let result = run_privileged(&[
        "install",
        "-m",
        "0644",
        tmp.to_str().unwrap_or(""),
        path,
    ]);
    let _ = fs::remove_file(&tmp);
    result
}

fn read_lines(path: &str) -> Vec<String> {
    fs::read_to_string(path)
        .map(|s| s.lines().map(|l| l.to_string()).collect())
        .unwrap_or_default()
}

pub fn resolve_mirror(arg: &str) -> Result<String, String> {
    for m in VOID_MIRRORS {
        if m.name == arg {
            return Ok(m.url.to_string());
        }
    }
    if arg.starts_with("https://") && !arg.chars().any(|c| c.is_whitespace() || c == '"' || c == '\'')
    {
        return Ok(arg.trim_end_matches('/').to_string());
    }
    Err(format!(
        "{arg:?} is not a known mirror (toren mirror list) or an https:// URL"
    ))
}

pub fn mirror_config(url: &str, toren_conf: &[String]) -> String {
    let mut b = String::from("# Written by `toren mirror`; `toren mirror reset` removes it.\n");
    for line in toren_conf {
        let line = line.trim();
        if let Some(v) = line.strip_prefix("repository=") {
            if !v.contains("voidlinux") {
                b.push_str(line);
                b.push('\n');
            }
        }
    }
    for repo in MIRROR_REPOS {
        b.push_str(&format!("repository={url}/{repo}\n"));
    }
    b
}

pub fn current_mirror() -> String {
    for file in [mirror_conf(), mirror_asura_conf()] {
        for line in read_lines(&file) {
            if let Some(v) = line.trim().strip_prefix("repository=") {
                if let Some(base) = v.strip_suffix("/current") {
                    return base.to_string();
                }
            }
        }
    }
    String::new()
}

fn use_mirror(url: &str) -> i32 {
    if let Err(err) = write_file_privileged(&mirror_conf(), &mirror_config(url, &read_lines(&mirror_asura_conf())))
    {
        eprintln!("toren mirror: {err}");
        return EXIT_FAIL;
    }
    println!("mirror: {url} (sudo xbps-install -S refreshes the package lists)");
    EXIT_OK
}

fn list_mirrors() -> i32 {
    let current = current_mirror();
    for m in VOID_MIRRORS {
        let mark = if m.url == current { "*" } else { " " };
        println!("{mark} {:<8} {:<18} {}", m.name, m.where_, m.url);
    }
    let urls: Vec<&str> = VOID_MIRRORS.iter().map(|m| m.url).collect();
    if !current.is_empty() && !urls.iter().any(|u| *u == current) {
        println!("* {:<8} {:<18} {current}", "custom", "");
    }
    println!("\ntoren mirror fastest picks the quickest; toren mirror set NAME picks one.");
    EXIT_OK
}

#[derive(Clone, Debug)]
pub struct MirrorTiming {
    pub mirror: VoidMirror,
    pub took: Duration,
}

fn probe_mirror(url: &str) -> Result<Duration, String> {
    if let Some(f) = *PROBE.lock().unwrap_or_else(|e| e.into_inner()) {
        return f(url);
    }
    let start = Instant::now();
    let (status, _) = http_get(
        &format!("{url}/current/x86_64-repodata"),
        &[("Range", "bytes=0-65535".into())],
    )?;
    if status != 200 && status != 206 {
        return Err(format!("HTTP {status}"));
    }
    Ok(start.elapsed())
}

pub fn rank_mirrors<F>(mirrors: &[VoidMirror], probe: F) -> Vec<MirrorTiming>
where
    F: Fn(&str) -> Result<Duration, String> + Send + Sync + Copy + 'static,
{
    let out = Arc::new(Mutex::new(Vec::new()));
    let mut handles = Vec::new();
    for m in mirrors {
        let mirror = m.clone();
        let out = Arc::clone(&out);
        handles.push(thread::spawn(move || {
            if let Ok(took) = probe(mirror.url) {
                out.lock().unwrap_or_else(|e| e.into_inner()).push(MirrorTiming { mirror, took });
            }
        }));
    }
    for h in handles {
        let _ = h.join();
    }
    let mut ranked = out.lock().unwrap_or_else(|e| e.into_inner()).clone();
    ranked.sort_by_key(|t| t.took);
    ranked
}

fn probe_dispatch(url: &str) -> Result<Duration, String> {
    probe_mirror(url)
}

pub fn toren_mirror(args: &[String]) -> i32 {
    if args.is_empty() || args[0] == "list" {
        return list_mirrors();
    }
    match args[0].as_str() {
        "-h" | "--help" | "help" => {
            print!("{MIRROR_USAGE}");
            EXIT_OK
        }
        "reset" => {
            if let Err(err) = write_file_privileged(&mirror_conf(), "") {
                eprintln!("toren mirror: {err}");
                return EXIT_FAIL;
            }
            println!("mirror: back to ASURA's default (worldwide CDN)");
            EXIT_OK
        }
        "set" => {
            if args.len() != 2 {
                eprint!("{MIRROR_USAGE}");
                return EXIT_USAGE;
            }
            match resolve_mirror(&args[1]) {
                Ok(url) => use_mirror(&url),
                Err(err) => {
                    eprintln!("toren mirror: {err}");
                    EXIT_USAGE
                }
            }
        }
        "fastest" => {
            println!("timing the mirrors...");
            let ranked = rank_mirrors(VOID_MIRRORS, probe_dispatch);
            if ranked.is_empty() {
                eprintln!("toren mirror: no mirror answered; nothing changed");
                return EXIT_FAIL;
            }
            for r in &ranked {
                println!(
                    "  {:<8} {:>5} ms  {}",
                    r.mirror.name,
                    r.took.as_millis(),
                    r.mirror.where_
                );
            }
            use_mirror(ranked[0].mirror.url)
        }
        _ => {
            eprint!("{MIRROR_USAGE}");
            EXIT_USAGE
        }
    }
}
