//! Machine map writer. CLI `map` stays deferred; `machinemap` is Phase 2A.

use std::fs;
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::Deserialize;
use toren_runner::{exec, Runner};
use walkdir::WalkDir;

use crate::helpers::{home_dir, xdg_data_home, EXIT_FAIL, EXIT_OK, EXIT_USAGE};

pub const MAP_USAGE: &str = r#"Usage: toren map [--out DIR]

Writes a readable map of this machine as Markdown files, by default to
~/.local/share/toren/machine/:

  README.md     what this is, when it was written, the Toren and desktop in use
  hardware.md   the model, CPU, memory, graphics, screens, disks, battery
  software.md   the packages you installed, Flatpak apps, services that run
  changes.md    the Toren files you changed and your own settings files

It is written when you run it (the settings window's AI page has a button) and
read by coding agents through the toren skill. Nothing runs in the background,
and no file contents or secrets are copied: only names, models and counts.
"#;

pub struct MachineMap<R: Runner> {
    pub run: R,
    pub sys: String,
    pub home: String,
    pub now: SystemTime,
}

fn default_map_dir() -> String {
    Path::new(&xdg_data_home())
        .join("toren/machine")
        .to_string_lossy()
        .into()
}

pub fn toren_machinemap(args: &[String]) -> i32 {
    let mut out = String::new();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--out" => {
                if i + 1 >= args.len() {
                    eprint!("{MAP_USAGE}");
                    return EXIT_USAGE;
                }
                out = args[i + 1].clone();
                i += 2;
            }
            "-h" | "--help" => {
                print!("{MAP_USAGE}");
                return EXIT_OK;
            }
            _ => {
                eprint!("{MAP_USAGE}");
                return EXIT_USAGE;
            }
        }
    }
    if out.is_empty() {
        out = default_map_dir();
    }
    let m = MachineMap {
        run: exec(Duration::from_secs(20)),
        sys: "/".into(),
        home: home_dir(),
        now: SystemTime::now(),
    };
    if let Err(err) = m.write(&out) {
        eprintln!("toren machinemap: {err}");
        return EXIT_FAIL;
    }
    println!("{out}");
    EXIT_OK
}

impl<R: Runner> MachineMap<R> {
    pub fn write(&self, dir: &str) -> Result<(), String> {
        fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        let files = [
            ("README.md", self.readme()),
            ("hardware.md", self.hardware()),
            ("software.md", self.software()),
            ("changes.md", self.changes()),
        ];
        for (name, body) in files {
            let tmp = Path::new(dir).join(format!(".{name}.new"));
            fs::write(&tmp, body.as_bytes()).map_err(|e| e.to_string())?;
            fs::rename(&tmp, Path::new(dir).join(name)).map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    fn file(&self, rel: &str) -> String {
        fs::read_to_string(Path::new(&self.sys).join(rel))
            .map(|s| s.trim().to_string())
            .unwrap_or_default()
    }

    fn cmd(&self, name: &str, args: &[&str]) -> String {
        self.run
            .run(name, args)
            .map(|s| s.trim().to_string())
            .unwrap_or_default()
    }

    fn readme(&self) -> String {
        let mut b = String::new();
        b.push_str("# This machine\n\n");
        b.push_str(&format!(
            "Written by `toren map` on {}. Run it again to refresh; nothing updates it in the background.\n\n",
            format_time(self.now)
        ));
        b.push_str("| | |\n|---|---|\n");
        let mut row = |k: &str, v: &str| {
            if !v.is_empty() {
                b.push_str(&format!("| {k} | {v} |\n"));
            }
        };
        row("System", &os_release(&self.file("etc/os-release")));
        row("Channel", &self.cmd("toren", &["channel", "get"]));
        row("Toren commit", &self.cmd("toren", &["version", "--commit"]));
        row("Kernel", &self.cmd("uname", &["-r"]));
        if Path::new(&self.sys)
            .join("usr/share/toren/shell-desktop/shell.qml")
            .exists()
        {
            row("Desktop", "the Toren desktop (`/usr/share/toren/shell-desktop`)");
        }
        let hv = self.cmd("hyprctl", &["version", "-j"]);
        if !hv.is_empty() {
            #[derive(Deserialize)]
            struct Hv {
                #[serde(default)]
                version: String,
                #[serde(default)]
                tag: String,
            }
            if let Ok(v) = serde_json::from_str::<Hv>(&hv) {
                row("Hyprland", first_non_empty(&[&v.version, &v.tag]));
            }
        }
        b.push_str("\n## Files\n\n");
        b.push_str("- [`hardware.md`](hardware.md): the model, CPU, memory, graphics, screens, disks, battery\n");
        b.push_str("- [`software.md`](software.md): installed packages, Flatpak apps, running services\n");
        b.push_str("- [`changes.md`](changes.md): the Toren files changed on this machine\n");
        b
    }

    fn hardware(&self) -> String {
        let mut b = String::new();
        b.push_str("# Hardware\n\n");
        let vendor = self.file("sys/class/dmi/id/sys_vendor");
        let product = self.file("sys/class/dmi/id/product_name");
        let model = format!("{vendor} {product}").trim().to_string();
        if !model.is_empty() {
            b.push_str(&format!("**Model:** {model}\n\n"));
        }
        let (cpu, cores) = cpu_info(&self.file("proc/cpuinfo"));
        if !cpu.is_empty() {
            b.push_str(&format!("**CPU:** {cpu} ({cores} threads)\n\n"));
        }
        let mem = mem_total(&self.file("proc/meminfo"));
        if !mem.is_empty() {
            b.push_str(&format!("**Memory:** {mem}\n\n"));
        }
        let gpus = gpu_lines(&self.cmd("lspci", &["-mm"]));
        if !gpus.is_empty() {
            b.push_str("## Graphics\n\n");
            for g in gpus {
                b.push_str(&format!("- {g}\n"));
            }
            b.push('\n');
        }
        let mons = self.cmd("hyprctl", &["monitors", "-j"]);
        if !mons.is_empty() {
            #[derive(Deserialize)]
            struct Mon {
                name: String,
                description: String,
                width: i32,
                height: i32,
                #[serde(rename = "refreshRate")]
                refresh_rate: f64,
                scale: f64,
            }
            if let Ok(ms) = serde_json::from_str::<Vec<Mon>>(&mons) {
                if !ms.is_empty() {
                    b.push_str("## Screens\n\n| Output | Screen | Mode | Scale |\n|---|---|---|---|\n");
                    for s in ms {
                        b.push_str(&format!(
                            "| {} | {} | {}x{} @ {:.0} Hz | {} |\n",
                            s.name, s.description, s.width, s.height, s.refresh_rate, s.scale
                        ));
                    }
                    b.push('\n');
                }
            }
        }
        let disks = self.cmd(
            "lsblk",
            &["-d", "-n", "-o", "NAME,SIZE,MODEL,TRAN", "-e", "7,11"],
        );
        if !disks.is_empty() {
            let real: Vec<&str> = disks
                .lines()
                .filter(|l| !l.trim().starts_with("zram"))
                .collect();
            if !real.is_empty() {
                b.push_str("## Disks\n\n```\n");
                b.push_str(&real.join("\n"));
                b.push_str("\n```\n\n");
            }
        }
        let bat = self.battery();
        if !bat.is_empty() {
            b.push_str("## Battery\n\n");
            b.push_str(&bat);
            b.push('\n');
        }
        let limit = self.file("etc/toren/charge-limit");
        if !limit.is_empty() {
            b.push_str(&format!("**Configured charge limit:** {limit}%\n\n"));
        }
        b
    }

    fn battery(&self) -> String {
        let mut b = String::new();
        let Ok(entries) = fs::read_dir(Path::new(&self.sys).join("sys/class/power_supply")) else {
            return b;
        };
        let mut bats: Vec<_> = entries
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().starts_with("BAT"))
            .collect();
        bats.sort_by_key(|e| e.file_name());
        for bat in bats {
            let name = bat.file_name().to_string_lossy().into_owned();
            let rel = format!("sys/class/power_supply/{name}");
            let get = |f: &str| self.file(&format!("{rel}/{f}"));
            b.push_str(&format!(
                "- {name}: {}%, {}",
                get("capacity"),
                get("status").to_ascii_lowercase()
            ));
            let end = get("charge_control_end_threshold");
            let stop = get("charge_stop_threshold");
            let limit = first_non_empty(&[&end, &stop]);
            if !limit.is_empty() {
                b.push_str(&format!(", charge limit {limit}%"));
            }
            b.push('\n');
        }
        b
    }

    fn software(&self) -> String {
        let mut b = String::new();
        b.push_str("# Software\n\n");
        let pkgs_out = self.cmd("xbps-query", &["-m"]);
        if !pkgs_out.is_empty() {
            let mut pkgs: Vec<&str> = pkgs_out.split_whitespace().collect();
            pkgs.sort();
            b.push_str(&format!("## Packages installed by hand ({})\n\n", pkgs.len()));
            b.push_str("Void packages (XBPS) chosen explicitly, not pulled in as dependencies. ");
            b.push_str("Versions are part of each name.\n\n");
            for p in pkgs {
                b.push_str(&format!("- {p}\n"));
            }
            b.push('\n');
        }
        let flat = self.cmd("flatpak", &["list", "--app", "--columns=application,version"]);
        if !flat.is_empty() {
            b.push_str("## Flatpak apps\n\n");
            for l in flat.lines() {
                let l = l.trim();
                if !l.is_empty() {
                    b.push_str(&format!("- {}\n", l.split_whitespace().collect::<Vec<_>>().join(" ")));
                }
            }
            b.push('\n');
        }
        let plugins = self.plugins();
        if !plugins.is_empty() {
            b.push_str("## Toren shell plugins\n\n");
            for p in plugins {
                b.push_str(&format!("- {p}\n"));
            }
            b.push('\n');
        }
        for (title, dir) in [
            (
                "System services (runit)",
                Path::new(&self.sys).join("var/service"),
            ),
            (
                "Your session's services (runit)",
                Path::new(&self.home).join(".config/service"),
            ),
        ] {
            let lines = self.services(&dir);
            if !lines.is_empty() {
                b.push_str(&format!("## {title}\n\n"));
                for l in lines {
                    b.push_str(&format!("- {l}\n"));
                }
                b.push('\n');
            }
        }
        b
    }

    fn services(&self, dir: &Path) -> Vec<String> {
        let Ok(entries) = fs::read_dir(dir) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            let mut state = "unknown".to_string();
            let s = self.cmd("sv", &["status", &dir.join(&name).to_string_lossy()]);
            if !s.is_empty() {
                state = s.split(':').next().unwrap_or("unknown").to_string();
            }
            out.push(format!("{name}: {state}"));
        }
        out.sort();
        out
    }

    fn plugins(&self) -> Vec<String> {
        let dir = Path::new(&self.home).join(".local/share/toren/plugins");
        let Ok(entries) = fs::read_dir(&dir) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for e in entries.flatten() {
            if !e.path().is_dir() || e.file_name().to_string_lossy().starts_with('.') {
                continue;
            }
            let mut label = e.file_name().to_string_lossy().into_owned();
            if let Ok(raw) = fs::read(e.path().join("manifest.json")) {
                #[derive(Deserialize)]
                struct Mf {
                    #[serde(default)]
                    id: String,
                    #[serde(default)]
                    version: String,
                }
                if let Ok(mf) = serde_json::from_slice::<Mf>(&raw) {
                    let id = if mf.id.is_empty() {
                        e.file_name().to_string_lossy().into_owned()
                    } else {
                        mf.id
                    };
                    label = if mf.version.is_empty() {
                        id
                    } else {
                        format!("{id} ({})", mf.version)
                    };
                }
            }
            out.push(label);
        }
        out.sort();
        out
    }

    fn changes(&self) -> String {
        let mut b = String::new();
        b.push_str("# Changes on this machine\n\n");
        b.push_str("What differs from a fresh Toren install. Only paths are listed, never contents.\n\n");
        let edits = list_files(&Path::new(&self.home).join(".config/toren/user_edits"));
        b.push_str("## Toren files you changed\n\n");
        if edits.is_empty() {
            b.push_str("None: every Toren file is as shipped.\n\n");
        } else {
            b.push_str("Kept in `~/.config/toren/user_edits/`, they win over the shipped files on update. ");
            b.push_str("`toren reset PATH` drops one.\n\n");
            for e in edits {
                b.push_str(&format!("- {e}\n"));
            }
            b.push('\n');
        }
        b.push_str("## Settings files\n\n");
        let mut any = false;
        for (path, what) in [
            (".config/toren/desktop/config.json", "the desktop's settings (Settings → Desktop)"),
            (".config/toren/hyprland/user.lua", "your own Hyprland lines"),
            (".config/toren/hyprland/settings.lua", "Window Manager and Input settings (written by Settings)"),
            (".config/toren/hyprland/rebinds.lua", "changed keyboard shortcuts (Settings → Keybinds)"),
            (".config/toren/hyprland/monitors-user.lua", "screen layout (Settings → Displays)"),
            (".config/toren/layouts.json", "per-workspace layouts (`toren layout`)"),
            (".config/toren/performance.json", "Performance settings"),
        ] {
            if let Ok(fi) = fs::metadata(Path::new(&self.home).join(path)) {
                if fi.len() > 0 {
                    b.push_str(&format!("- `~/{path}`: {what}\n"));
                    any = true;
                }
            }
        }
        if !any {
            b.push_str("None yet.\n");
        }
        b
    }
}

fn list_files(root: &Path) -> Vec<String> {
    let mut out = Vec::new();
    for entry in WalkDir::new(root).into_iter().flatten() {
        if entry.file_type().is_file() {
            if let Ok(rel) = entry.path().strip_prefix(root) {
                out.push(rel.to_string_lossy().replace('\\', "/"));
            }
        }
    }
    out.sort();
    out
}

fn os_release(s: &str) -> String {
    for l in s.lines() {
        if let Some(v) = l.strip_prefix("PRETTY_NAME=") {
            return v.trim_matches('"').to_string();
        }
    }
    String::new()
}

fn cpu_info(s: &str) -> (String, i32) {
    let mut model = String::new();
    let mut n = 0;
    for line in s.lines() {
        let Some((k, v)) = line.split_once(':') else { continue };
        match k.trim() {
            "model name" if model.is_empty() => model = v.trim().to_string(),
            "processor" => n += 1,
            _ => {}
        }
    }
    (model, n)
}

fn mem_total(s: &str) -> String {
    for l in s.lines() {
        let f: Vec<&str> = l.split_whitespace().collect();
        if f.len() >= 2 && f[0] == "MemTotal:" {
            if let Ok(kb) = f[1].parse::<f64>() {
                return format!("{:.1} GiB", kb / 1024.0 / 1024.0);
            }
        }
    }
    String::new()
}

fn gpu_lines(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    for l in s.lines() {
        if !l.contains("VGA") && !l.contains("3D controller") && !l.contains("Display controller") {
            continue;
        }
        let f = quoted_fields(l);
        if f.len() >= 3 {
            out.push(format!("{} {}", f[1], f[2]));
        }
    }
    out
}

fn quoted_fields(l: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = l;
    loop {
        let Some(i) = rest.find('"') else { return out };
        let after = &rest[i + 1..];
        let Some(j) = after.find('"') else { return out };
        out.push(after[..j].to_string());
        rest = &after[j + 1..];
    }
}

fn first_non_empty<'a>(vs: &[&'a str]) -> &'a str {
    vs.iter().copied().find(|v| !v.is_empty()).unwrap_or("")
}

fn format_time(t: SystemTime) -> String {
    let secs = t.duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    // UTC formatting without chrono: good enough for tests that pin a date.
    let days = secs / 86400;
    let tod = secs % 86400;
    let (y, m, d) = civil_from_days(days as i64);
    format!(
        "{y:04}-{m:02}-{d:02} {:02}:{:02}",
        tod / 3600,
        (tod % 3600) / 60
    )
}

fn civil_from_days(z: i64) -> (i32, u32, u32) {
    let z = z + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = (z - era * 146097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    (y as i32, m as u32, d as u32)
}
