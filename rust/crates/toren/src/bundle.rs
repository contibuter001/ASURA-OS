//! `toren bundle` — install a curated set of apps.

use std::collections::{HashMap, HashSet};
use std::process::Command;
use std::sync::Mutex;

use crate::helpers::{look_path, EXIT_FAIL, EXIT_OK, EXIT_USAGE};
use crate::sys::{run_privileged, self_path};

#[derive(Clone)]
struct Bundle {
    about: &'static str,
    packages: &'static [&'static str],
    gpu: &'static [(&'static str, &'static [&'static str])],
    flatpaks: &'static [&'static str],
    services: &'static [&'static str],
    note: &'static str,
}

fn bundles() -> HashMap<&'static str, Bundle> {
    let mut m = HashMap::new();
    m.insert(
        "gaming",
        Bundle {
            about: "Steam, Lutris, Heroic, RetroArch, MangoHud, GameMode, Gamescope, Wine and 32-bit graphics drivers",
            packages: &[
                "steam", "lutris", "retroarch", "mangohud", "gamemode", "gamescope", "wine",
                "winetricks", "vulkan-loader-32bit", "libgcc-32bit", "libstdc++-32bit", "libdrm-32bit",
                "libglvnd-32bit",
            ],
            gpu: &[
                ("amd", &["mesa-dri-32bit", "mesa-vulkan-radeon-32bit"]),
                ("intel", &["mesa-dri-32bit", "mesa-vulkan-intel-32bit"]),
                ("nvidia", &["nvidia-libs-32bit"]),
            ],
            flatpaks: &["com.heroicgameslauncher.hgl"],
            services: &[],
            note: "Start games with gamemoderun %command% in Steam's launch options for GameMode, and mangohud for the overlay.",
        },
    );
    m.insert(
        "dev",
        Bundle {
            about: "compilers and toolchains (C/C++, Go, Rust, Node.js, Python), Docker with Compose, and common CLI tools",
            packages: &[
                "base-devel", "git", "go", "rust", "cargo", "nodejs", "python3", "python3-pip",
                "python3-virtualenv", "docker", "docker-compose", "jq", "ripgrep", "fd", "github-cli",
                "lazygit", "direnv",
            ],
            gpu: &[],
            flatpaks: &[],
            services: &["docker"],
            note: "Log out and back in once so the docker group applies.",
        },
    );
    m.insert(
        "editors",
        Bundle {
            about: "Helix, Emacs and Visual Studio Code (Neovim is already installed)",
            packages: &["helix", "emacs-pgtk"],
            gpu: &[],
            flatpaks: &["com.visualstudio.code"],
            services: &[],
            note: "",
        },
    );
    m.insert(
        "apps",
        Bundle {
            about: "Signal, Discord, Spotify, Obsidian, Dropbox, Tailscale and the Bitwarden password manager",
            packages: &["tailscale"],
            gpu: &[],
            flatpaks: &[
                "org.signal.Signal",
                "com.discordapp.Discord",
                "com.spotify.Client",
                "md.obsidian.Obsidian",
                "com.dropbox.Client",
                "com.bitwarden.desktop",
            ],
            services: &["tailscale"],
            note: "Run sudo tailscale up to log this machine in to Tailscale.",
        },
    );
    m.insert(
        "creative",
        Bundle {
            about: "GIMP, Inkscape, Krita, Blender, OBS Studio and Kdenlive",
            packages: &["gimp", "inkscape", "krita", "blender", "obs", "kdenlive"],
            gpu: &[],
            flatpaks: &[],
            services: &[],
            note: "",
        },
    );
    m.insert(
        "office",
        Bundle {
            about: "LibreOffice, a PDF editor (Xournal++) and a scanner app (Simple Scan)",
            packages: &["libreoffice", "xournalpp", "simple-scan"],
            gpu: &[],
            flatpaks: &[],
            services: &["printing"],
            note: "",
        },
    );
    m
}

pub const BUNDLE_USAGE: &str = r#"Usage: toren bundle [list | show NAME | install NAME...]

Installs a curated set of apps in one go.

  list            every bundle (the default)
  show NAME       what a bundle installs
  install NAME    install one or more bundles; a system snapshot is taken
                  first, so sudo toren rollback --system can undo it
"#;

type RepoFn = fn(&str) -> bool;
type GpuFn = fn() -> Vec<String>;
type RunFn = fn(&[&str]) -> Result<(), String>;
type BoolFn = fn() -> bool;
type EnableFn = fn(&str) -> i32;

struct BundleSeams {
    repo_has: RepoFn,
    installed: RepoFn,
    gpus: GpuFn,
    root: RunFn,
    user: RunFn,
    has_flatpak: BoolFn,
    has_xbps: BoolFn,
    enable: EnableFn,
}

fn default_repo_has(pkg: &str) -> bool {
    Command::new("xbps-query")
        .args(["-R", pkg])
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

fn default_installed(pkg: &str) -> bool {
    Command::new("xbps-query")
        .arg(pkg)
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

fn default_root(args: &[&str]) -> Result<(), String> {
    run_privileged(args)
}

fn default_user(args: &[&str]) -> Result<(), String> {
    if args.is_empty() {
        return Err("no command".into());
    }
    Command::new(args[0])
        .args(&args[1..])
        .status()
        .map_err(|e| e.to_string())
        .and_then(|s| {
            if s.success() {
                Ok(())
            } else {
                Err(format!("{} failed", args[0]))
            }
        })
}

fn default_has_flatpak() -> bool {
    look_path("flatpak").is_some()
}

fn default_has_xbps() -> bool {
    look_path("xbps-install").is_some()
}

fn default_enable(name: &str) -> i32 {
    eprintln!("toren enable: not implemented yet (deferred to Phase 2)");
    let _ = name;
    EXIT_FAIL
}

static SEAMS: Mutex<Option<BundleSeams>> = Mutex::new(None);

fn seams() -> BundleSeams {
    SEAMS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone_seams()
}

trait CloneSeams {
    fn clone_seams(&self) -> BundleSeams;
}

impl CloneSeams for Option<BundleSeams> {
    fn clone_seams(&self) -> BundleSeams {
        match self {
            Some(s) => BundleSeams {
                repo_has: s.repo_has,
                installed: s.installed,
                gpus: s.gpus,
                root: s.root,
                user: s.user,
                has_flatpak: s.has_flatpak,
                has_xbps: s.has_xbps,
                enable: s.enable,
            },
            None => BundleSeams {
                repo_has: default_repo_has,
                installed: default_installed,
                gpus: detect_gpu_vendors,
                root: default_root,
                user: default_user,
                has_flatpak: default_has_flatpak,
                has_xbps: default_has_xbps,
                enable: default_enable,
            },
        }
    }
}

pub fn set_bundle_seams(
    repo_has: RepoFn,
    installed: RepoFn,
    gpus: GpuFn,
    root: RunFn,
    user: RunFn,
    has_flatpak: BoolFn,
    has_xbps: BoolFn,
    enable: EnableFn,
) {
    *SEAMS.lock().unwrap_or_else(|e| e.into_inner()) = Some(BundleSeams {
        repo_has,
        installed,
        gpus,
        root,
        user,
        has_flatpak,
        has_xbps,
        enable,
    });
}

pub fn reset_bundle_seams() {
    *SEAMS.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

fn bundle_names() -> Vec<String> {
    let mut names: Vec<String> = bundles().keys().map(|s| s.to_string()).collect();
    names.sort();
    names
}

pub fn toren_bundle(args: &[String]) -> i32 {
    if args.is_empty() || args[0] == "list" {
        print!("{BUNDLE_USAGE}\n");
        let map = bundles();
        for n in bundle_names() {
            println!("  {n:<9} {}", map[n.as_str()].about);
        }
        return EXIT_OK;
    }
    match args[0].as_str() {
        "-h" | "--help" | "help" => {
            print!("{BUNDLE_USAGE}");
            EXIT_OK
        }
        "show" => {
            if args.len() != 2 {
                eprint!("{BUNDLE_USAGE}");
                return EXIT_USAGE;
            }
            let map = bundles();
            let Some(b) = map.get(args[1].as_str()) else {
                return unknown_bundle(&args[1]);
            };
            println!("{}: {}", args[1], b.about);
            println!("  packages: {}", b.packages.join(" "));
            for v in ["amd", "intel", "nvidia"] {
                if let Some((_, extra)) = b.gpu.iter().find(|(name, _)| *name == v) {
                    if !extra.is_empty() {
                        println!("  with {v} graphics: {}", extra.join(" "));
                    }
                }
            }
            if !b.flatpaks.is_empty() {
                println!("  from Flathub: {}", b.flatpaks.join(" "));
            }
            if !b.services.is_empty() {
                println!("  switches on: {}", b.services.join(" "));
            }
            EXIT_OK
        }
        "install" => {
            if args.len() < 2 {
                eprint!("{BUNDLE_USAGE}");
                return EXIT_USAGE;
            }
            let map = bundles();
            for n in &args[1..] {
                if !map.contains_key(n.as_str()) {
                    return unknown_bundle(n);
                }
            }
            install_bundles(&args[1..])
        }
        other => unknown_bundle(other),
    }
}

fn unknown_bundle(name: &str) -> i32 {
    eprintln!(
        "toren bundle: no bundle {name:?}; one of: {}",
        bundle_names().join(", ")
    );
    EXIT_USAGE
}

#[derive(Default)]
pub struct BundlePlan {
    pub packages: Vec<String>,
    pub missing: Vec<String>,
    pub flatpaks: Vec<String>,
    pub services: Vec<String>,
    pub notes: Vec<String>,
}

pub fn plan_bundles(names: &[String]) -> BundlePlan {
    let s = seams();
    let map = bundles();
    let mut plan = BundlePlan::default();
    let mut seen = HashSet::new();
    let add = |list: &mut Vec<String>, v: &str, seen: &mut HashSet<String>| {
        if seen.insert(v.to_string()) {
            list.push(v.to_string());
        }
    };
    let gpus = (s.gpus)();
    for n in names {
        let Some(b) = map.get(n.as_str()) else { continue };
        let mut pkgs: Vec<String> = b.packages.iter().map(|p| p.to_string()).collect();
        for v in &gpus {
            if v == "nvidia" && !(s.installed)("nvidia") {
                if let Some((_, extra)) = b.gpu.iter().find(|(name, _)| *name == "amd") {
                    if let Some(first) = extra.first() {
                        pkgs.push((*first).to_string());
                    }
                }
                continue;
            }
            if let Some((_, extra)) = b.gpu.iter().find(|(name, _)| *name == v.as_str()) {
                pkgs.extend(extra.iter().map(|p| p.to_string()));
            }
        }
        for p in pkgs {
            if seen.contains(&p) {
                continue;
            }
            if (s.installed)(&p) {
                seen.insert(p);
            } else if (s.repo_has)(&p) {
                add(&mut plan.packages, &p, &mut seen);
            } else {
                add(&mut plan.missing, &p, &mut seen);
            }
        }
        for f in b.flatpaks {
            add(&mut plan.flatpaks, f, &mut seen);
        }
        for svc in b.services {
            add(&mut plan.services, &format!("service:{svc}"), &mut seen);
        }
        if !b.note.is_empty() {
            plan.notes.push(b.note.to_string());
        }
    }
    for svc in &mut plan.services {
        *svc = svc.trim_start_matches("service:").to_string();
    }
    plan
}

pub fn install_bundles(names: &[String]) -> i32 {
    let s = seams();
    if !(s.has_xbps)() {
        eprintln!("toren bundle: xbps-install is not installed");
        return EXIT_FAIL;
    }
    println!("==> Refreshing the package lists");
    if let Err(err) = (s.root)(&["xbps-install", "-S"]) {
        eprintln!("toren bundle: refreshing the package lists: {err}");
        return EXIT_FAIL;
    }
    let plan = plan_bundles(names);
    for m in &plan.missing {
        println!("skipped: {m} is not in the configured repositories");
    }
    if !plan.packages.is_empty() {
        let bin = self_path();
        let _ = (s.root)(&[&bin, "snapshot", "create", "--reason", "install"]);
        println!(
            "==> Installing {} package(s): {}",
            plan.packages.len(),
            plan.packages.join(" ")
        );
        let mut args = vec!["xbps-install", "-y"];
        let owned: Vec<&str> = plan.packages.iter().map(String::as_str).collect();
        args.extend(owned);
        if let Err(err) = (s.root)(&args) {
            eprintln!("toren bundle: installing packages: {err}");
            return EXIT_FAIL;
        }
    } else {
        println!("==> Every package is installed already");
    }
    if !plan.flatpaks.is_empty() {
        if !(s.has_flatpak)() {
            println!(
                "skipped: Flatpak is not installed, so {} were not installed",
                plan.flatpaks.join(" ")
            );
        } else {
            println!("==> Installing from Flathub: {}", plan.flatpaks.join(" "));
            let _ = (s.user)(&[
                "flatpak",
                "remote-add",
                "--user",
                "--if-not-exists",
                "flathub",
                "https://dl.flathub.org/repo/flathub.flatpakrepo",
            ]);
            let mut args = vec![
                "flatpak",
                "install",
                "--user",
                "-y",
                "--noninteractive",
                "flathub",
            ];
            let owned: Vec<&str> = plan.flatpaks.iter().map(String::as_str).collect();
            args.extend(owned);
            if let Err(err) = (s.user)(&args) {
                eprintln!("toren bundle: installing from Flathub: {err}");
                return EXIT_FAIL;
            }
        }
    }
    for svc in &plan.services {
        let code = (s.enable)(svc);
        if code != EXIT_OK {
            return code;
        }
    }
    for n in &plan.notes {
        println!("note: {n}");
    }
    println!("bundle installed: {}", names.join(", "));
    EXIT_OK
}

fn detect_gpu_vendors() -> Vec<String> {
    let out = Command::new("lspci").output();
    match out {
        Ok(o) if o.status.success() => gpu_vendors_in(&String::from_utf8_lossy(&o.stdout)),
        _ => Vec::new(),
    }
}

pub fn gpu_vendors_in(lspci: &str) -> Vec<String> {
    let mut found = HashSet::new();
    for line in lspci.split('\n') {
        let l = line.to_lowercase();
        if !l.contains("vga") && !l.contains("3d controller") && !l.contains("display controller") {
            continue;
        }
        if l.contains("nvidia") {
            found.insert("nvidia");
        } else if l.contains("amd") || l.contains("ati ") {
            found.insert("amd");
        } else if l.contains("intel") {
            found.insert("intel");
        }
    }
    ["amd", "intel", "nvidia"]
        .into_iter()
        .filter(|v| found.contains(v))
        .map(|v| v.to_string())
        .collect()
}
