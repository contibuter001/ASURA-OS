//! `toren apps defaults` — make Ghostty the default terminal for this user.

use std::env;
use std::fs;
use std::path::Path;
use std::process::Command;
use std::sync::Mutex;

use crate::flags::{new_flags, parse_flags};
use crate::helpers::{home_dir, EXIT_FAIL, EXIT_OK, EXIT_USAGE};
use crate::toren_println as println;

pub const APPS_DEFAULTS_USAGE: &str = r#"Usage: toren apps defaults [--check]

Make Ghostty the default terminal for this user. What this user owns is applied;
the root-only registration and the lines your own dotfiles need are printed and
never run or written.

  --check   say what would change and change nothing
"#;

const DEFAULTS_DESKTOP_ID: &str = "com.mitchellh.ghostty.desktop";
const DEFAULTS_TERM_SCHEMA: &str = "org.gnome.desktop.default-applications.terminal";

static GHOSTTY: Mutex<String> = Mutex::new(String::new());
static EXEC: Mutex<Option<fn(&str, &[&str]) -> Result<String, String>>> = Mutex::new(None);

pub fn set_defaults_ghostty(path: &str) {
    *GHOSTTY.lock().unwrap_or_else(|e| e.into_inner()) = path.to_string();
}

pub fn set_defaults_exec(f: Option<fn(&str, &[&str]) -> Result<String, String>>) {
    *EXEC.lock().unwrap_or_else(|e| e.into_inner()) = f;
}

fn defaults_ghostty() -> String {
    let g = GHOSTTY.lock().unwrap_or_else(|e| e.into_inner()).clone();
    if g.is_empty() {
        "/usr/bin/ghostty".into()
    } else {
        g
    }
}

fn defaults_exec(name: &str, args: &[&str]) -> Result<String, String> {
    if let Some(f) = *EXEC.lock().unwrap_or_else(|e| e.into_inner()) {
        return f(name, args);
    }
    let out = Command::new(name)
        .args(args)
        .output()
        .map_err(|e| e.to_string())?;
    let text = String::from_utf8_lossy(&out.stdout);
    let err = String::from_utf8_lossy(&out.stderr);
    let combined = format!("{text}{err}").trim().to_string();
    if out.status.success() {
        Ok(combined)
    } else {
        Err(if combined.is_empty() {
            format!("{name} failed")
        } else {
            combined
        })
    }
}

pub fn apps_defaults(args: &[String]) -> i32 {
    let mut set = new_flags();
    set.bool("check", false);
    let positional = match parse_flags(&mut set, args) {
        Ok(p) => p,
        Err(_) => return EXIT_USAGE,
    };
    if !positional.is_empty() {
        eprint!("{APPS_DEFAULTS_USAGE}");
        return EXIT_USAGE;
    }
    run_apps_defaults(set.get_bool("check"))
}

pub fn run_apps_defaults(check: bool) -> i32 {
    let say = |status: &str, msg: &str| {
        println!("{status:<6} {msg}");
    };
    if !Path::new(&defaults_ghostty()).exists() {
        say("fail", "not available: install ghostty (xbps-install -S ghostty)");
        return EXIT_FAIL;
    }
    let mut failed = false;
    for (key, want) in [("exec", "ghostty"), ("exec-arg", "-e")] {
        match defaults_exec("gsettings", &["get", DEFAULTS_TERM_SCHEMA, key]) {
            Err(err) => {
                say("fail", &format!("gsettings {key}: {err}"));
                failed = true;
            }
            Ok(got) => {
                if got.trim_matches('\'') == want {
                    say("ok", &format!("gsettings {key} is {want}"));
                } else if check {
                    say("would", &format!("gsettings {key}: {got} -> {want}"));
                } else {
                    let quoted = format!("'{want}'");
                    match defaults_exec("gsettings", &["set", DEFAULTS_TERM_SCHEMA, key, &quoted]) {
                        Err(err) => {
                            say("fail", &format!("gsettings set {key}: {err}"));
                            failed = true;
                        }
                        Ok(_) => say("set", &format!("gsettings {key}: {got} -> {want}")),
                    }
                }
            }
        }
    }
    let list = Path::new(&defaults_config_home()).join("toren-xdg-terminals.list");
    let body = fs::read_to_string(&list).unwrap_or_default();
    let first = defaults_first_entry(&body);
    if list.exists() && first == DEFAULTS_DESKTOP_ID {
        say("ok", &format!("{} names Ghostty", list.display()));
    } else if list.exists() {
        say(
            "kept",
            &format!("{} names {first:?} first; it is yours, left alone", list.display()),
        );
    } else if check {
        say("would", &format!("write {}", list.display()));
    } else {
        let write = fs::create_dir_all(list.parent().unwrap_or(Path::new(".")))
            .and_then(|_| fs::write(&list, format!("{DEFAULTS_DESKTOP_ID}\n")));
        match write {
            Err(err) => {
                say("fail", &format!("{}: {err}", list.display()));
                failed = true;
            }
            Ok(()) => say(
                "set",
                &format!("{} names Ghostty, so xdg-terminal-exec opens it", list.display()),
            ),
        }
    }
    let query = defaults_exec("update-alternatives", &["--query", "x-terminal-emulator"]).unwrap_or_default();
    let (current, registered) = defaults_alternative(&query);
    if !query.is_empty() && current == defaults_ghostty() {
        say("ok", "x-terminal-emulator is Ghostty");
    } else {
        say("root", "x-terminal-emulator is not Ghostty; as root:");
        if !registered {
            println!(
                "         sudo update-alternatives --install /usr/bin/x-terminal-emulator x-terminal-emulator {} 30",
                defaults_ghostty()
            );
        }
        println!(
            "         sudo update-alternatives --set x-terminal-emulator {}",
            defaults_ghostty()
        );
    }
    let cfg = defaults_config_home();
    let mut zshrc = Path::new(&defaults_home()).join(".zshrc");
    if let Ok(dir) = env::var("ZDOTDIR") {
        if !dir.is_empty() {
            zshrc = Path::new(&dir).join(".zshrc");
        }
    }
    defaults_hook(
        &[
            Path::new(&cfg).join("ghostty/config").to_string_lossy().into_owned(),
            Path::new(&cfg).join("ghostty/config.ghostty").to_string_lossy().into_owned(),
        ],
        "toren/apps/ghostty/config",
        "config-file = ?~/.config/toren/apps/ghostty/config",
    );
    defaults_hook(
        &[zshrc.to_string_lossy().into_owned()],
        "toren/apps/zsh/toren.zsh",
        r#"[ -r "$HOME/.config/toren/apps/zsh/toren.zsh" ] && . "$HOME/.config/toren/apps/zsh/toren.zsh""#,
    );
    if failed {
        EXIT_FAIL
    } else {
        EXIT_OK
    }
}

fn defaults_hook(files: &[String], marker: &str, line: &str) {
    let mut target = files[0].clone();
    for file in files.iter().rev() {
        if let Ok(body) = fs::read_to_string(file) {
            if body.contains(marker) {
                println!("{:<6} {} reads Toren's base", "ok", file);
                return;
            }
            target = file.clone();
        }
    }
    println!("{:<6} add this line to {target}:", "you");
    println!("         {line}");
}

pub fn defaults_first_entry(list: &str) -> String {
    for line in list.split('\n') {
        let line = line.trim();
        if !line.is_empty() && !line.starts_with('#') {
            return line.to_string();
        }
    }
    String::new()
}

pub fn defaults_alternative(query: &str) -> (String, bool) {
    let mut current = String::new();
    let mut registered = false;
    let ghostty = defaults_ghostty();
    for line in query.split('\n') {
        if let Some(v) = line.strip_prefix("Value: ") {
            current = v.to_string();
        } else if line == format!("Alternative: {ghostty}") {
            registered = true;
        }
    }
    (current, registered)
}

fn defaults_home() -> String {
    home_dir()
}

fn defaults_config_home() -> String {
    if let Ok(dir) = env::var("XDG_CONFIG_HOME") {
        if !dir.is_empty() {
            return dir;
        }
    }
    Path::new(&defaults_home()).join(".config").to_string_lossy().into_owned()
}
