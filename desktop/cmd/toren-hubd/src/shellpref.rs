use crate::desktop::{apply_desktop, desktop_store_path, with_desktop_lock};
use crate::error::{err, Result};
use crate::util::{atomic_write, escalate_self, must_json, read_json_map};
use serde::Serialize;
use serde_json::Value;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;

const BASH_LOADER: &str =
    r#"[ -r "$HOME/.config/bash/toren.bash" ] && . "$HOME/.config/bash/toren.bash""#;
const ZSH_LOADER: &str = r#"[ -r "$HOME/.config/toren/apps/zsh/toren.zsh" ] && . "$HOME/.config/toren/apps/zsh/toren.zsh" || [ -r "/usr/share/toren/apps/zsh/toren.zsh" ] && . "/usr/share/toren/apps/zsh/toren.zsh""#;

fn account_shells() -> [(&'static str, &'static str); 3] {
    [
        ("fish", "/usr/bin/fish"),
        ("bash", "/usr/bin/bash"),
        ("zsh", "/usr/bin/zsh"),
    ]
}

#[derive(Serialize)]
struct ShellChoice {
    key: String,
    label: String,
    path: String,
    installed: bool,
}

#[derive(Serialize)]
struct ShellState {
    current: String,
    choices: Vec<ShellChoice>,
    #[serde(rename = "zshPrompt")]
    zsh_prompt: String,
}

pub fn validate_shell_choice(
    key: &str,
    choices: &std::collections::HashMap<String, String>,
    shells_file: &str,
) -> Result<String> {
    let Some(path) = choices.get(key) else {
        return Err(err("shell must be fish, bash, or zsh"));
    };
    match fs::metadata(path) {
        Ok(st) if !st.is_dir() && st.permissions().mode() & 0o111 != 0 => {}
        _ => return Err(err(format!("{key} is not installed"))),
    }
    let b = fs::read_to_string(shells_file).map_err(|e| err(format!("read /etc/shells: {e}")))?;
    for line in b.lines() {
        if line.trim() == path {
            return Ok(path.clone());
        }
    }
    Err(err(format!("{path} is not listed in /etc/shells")))
}

pub fn ensure_shell_loaders(home: &str, key: &str) -> Result<bool> {
    let files: Vec<(PathBuf, &str)> = match key {
        "fish" => return Ok(false),
        "bash" => vec![
            (PathBuf::from(home).join(".bashrc"), BASH_LOADER),
            (PathBuf::from(home).join(".bash_profile"), BASH_LOADER),
        ],
        "zsh" => vec![(PathBuf::from(home).join(".zshrc"), ZSH_LOADER)],
        _ => return Err(err(format!("unknown shell {key:?}"))),
    };
    let mut changed = false;
    for (path, line) in files {
        changed |= ensure_loader_last(&path, line)?;
    }
    Ok(changed)
}

pub fn ensure_loader_last(path: &Path, line: &str) -> Result<bool> {
    let mut old = Vec::new();
    let mut mode = 0o644;
    match fs::symlink_metadata(path) {
        Ok(st) => {
            if st.file_type().is_symlink() {
                return Err(err(format!("refusing to replace symlink {}", path.display())));
            }
            mode = st.permissions().mode() & 0o777;
            old = fs::read(path)?;
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e.into()),
    }
    let old_s = String::from_utf8_lossy(&old);
    let mut body = String::new();
    let mut rest = old_s.as_ref();
    while !rest.is_empty() {
        if let Some(idx) = rest.find('\n') {
            let part = &rest[..=idx];
            if part.trim_end_matches('\n') != line {
                body.push_str(part);
            }
            rest = &rest[idx + 1..];
        } else {
            if rest != line {
                body.push_str(rest);
            }
            break;
        }
    }
    if !body.is_empty() && !body.ends_with('\n') {
        body.push('\n');
    }
    body.push_str(line);
    body.push('\n');
    if body.as_bytes() == old.as_slice() {
        return Ok(false);
    }
    let tmp = format!("{}.toren-tmp", path.display());
    fs::write(&tmp, body.as_bytes())?;
    fs::set_permissions(&tmp, fs::Permissions::from_mode(mode))?;
    if let Err(e) = fs::rename(&tmp, path) {
        let _ = fs::remove_file(&tmp);
        return Err(e.into());
    }
    Ok(true)
}

fn shell_key(path: &str) -> String {
    for (key, candidate) in account_shells() {
        if path == candidate {
            return key.into();
        }
    }
    Path::new(path)
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

fn zsh_prompt_path(home: &str) -> PathBuf {
    PathBuf::from(home).join(".config/zsh/toren-prompt")
}

pub fn zsh_prompt(home: &str) -> Result<String> {
    match fs::read_to_string(zsh_prompt_path(home)) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok("starship".into()),
        Err(e) => Err(e.into()),
        Ok(b) => {
            let prompt = b.trim();
            if prompt == "starship" || prompt == "oh-my-zsh" {
                Ok(prompt.into())
            } else {
                Ok("starship".into())
            }
        }
    }
}

pub fn set_zsh_prompt(home: &str, prompt: &str) -> Result<()> {
    if prompt != "starship" && prompt != "oh-my-zsh" {
        return Err(err("zsh prompt must be starship or oh-my-zsh"));
    }
    let path = zsh_prompt_path(home);
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let tmp = format!("{}.toren-tmp", path.display());
    fs::write(&tmp, format!("{prompt}\n"))?;
    fs::rename(&tmp, &path)?;
    Ok(())
}

fn passwd_shell(path: &str, username: &str) -> Result<String> {
    let b = fs::read_to_string(path)?;
    for line in b.lines() {
        let parts: Vec<&str> = line.split(':').collect();
        if parts.len() == 7 && parts[0] == username {
            return Ok(parts[6].to_string());
        }
    }
    Err(err(format!("user {username} not found")))
}

fn current_user() -> Result<(String, String)> {
    let uid = unsafe { libc::getuid() };
    let passwd = fs::read_to_string("/etc/passwd")?;
    for line in passwd.lines() {
        let parts: Vec<&str> = line.split(':').collect();
        if parts.len() == 7 && parts[2] == uid.to_string() {
            return Ok((parts[0].to_string(), parts[5].to_string()));
        }
    }
    let user = std::env::var("USER").unwrap_or_default();
    let home = std::env::var("HOME").unwrap_or_default();
    if user.is_empty() {
        return Err(err("cannot resolve current user"));
    }
    Ok((user, home))
}

pub fn run_shell_pref(args: &[String]) -> Result<()> {
    if args.is_empty() {
        return Err(err("shell needs get|set"));
    }
    let (username, home) = current_user()?;
    match args[0].as_str() {
        "get" => {
            let path = passwd_shell("/etc/passwd", &username)?;
            let prompt = zsh_prompt(&home)?;
            let mut state = ShellState {
                current: shell_key(&path),
                choices: Vec::new(),
                zsh_prompt: prompt,
            };
            for key in ["fish", "bash", "zsh"] {
                let path = account_shells()
                    .iter()
                    .find(|(k, _)| *k == key)
                    .map(|(_, p)| *p)
                    .unwrap();
                let installed = Path::new(path).exists();
                let mut label = key.to_string();
                if let Some(c) = label.get_mut(0..1) {
                    c.make_ascii_uppercase();
                }
                state.choices.push(ShellChoice {
                    key: key.into(),
                    label,
                    path: path.into(),
                    installed,
                });
            }
            let mut b = serde_json::to_vec(&state)?;
            b.push(b'\n');
            crate::util::write_stdout(&b);
            Ok(())
        }
        "set" => {
            if args.len() != 2 {
                return Err(err("shell set needs fish, bash, or zsh"));
            }
            let mut choices = std::collections::HashMap::new();
            for (k, p) in account_shells() {
                choices.insert(k.to_string(), p.to_string());
            }
            let path = validate_shell_choice(&args[1], &choices, "/etc/shells")?;
            ensure_shell_loaders(&home, &args[1])?;
            escalate_self(&["shell", "apply", &args[1]])?;
            sync_session_shell(&path);
            Ok(())
        }
        "prompt" => {
            if args.len() != 2 {
                return Err(err("shell prompt needs starship or oh-my-zsh"));
            }
            set_zsh_prompt(&home, &args[1])
        }
        "apply" => {
            if args.len() != 2 || unsafe { libc::geteuid() } != 0 {
                return Err(err("shell apply requires privileged fish, bash, or zsh"));
            }
            let mut choices = std::collections::HashMap::new();
            for (k, p) in account_shells() {
                choices.insert(k.to_string(), p.to_string());
            }
            let path = validate_shell_choice(&args[1], &choices, "/etc/shells")?;
            let uid = std::env::var("PKEXEC_UID").unwrap_or_default();
            let invoking = lookup_uid(&uid)?;
            if invoking.1 == "0" {
                return Err(err("cannot resolve invoking user"));
            }
            let out = Command::new("usermod")
                .args(["-s", &path, &invoking.0])
                .output()?;
            if !out.status.success() {
                return Err(err(format!(
                    "set login shell: {}: {}",
                    out.status,
                    String::from_utf8_lossy(&out.stdout).trim().to_string()
                        + String::from_utf8_lossy(&out.stderr).trim()
                )));
            }
            Ok(())
        }
        _ => Err(err("shell needs get|set")),
    }
}

fn lookup_uid(uid: &str) -> Result<(String, String)> {
    let passwd = fs::read_to_string("/etc/passwd")?;
    for line in passwd.lines() {
        let parts: Vec<&str> = line.split(':').collect();
        if parts.len() == 7 && parts[2] == uid {
            return Ok((parts[0].to_string(), parts[2].to_string()));
        }
    }
    Err(err("cannot resolve invoking user"))
}

type SessionFn = fn(&str, &[&str]) -> std::io::Result<()>;

fn default_session(name: &str, args: &[&str]) -> std::io::Result<()> {
    Command::new(name).args(args).status().map(|_| ())
}

static RUN_SESSION: Mutex<SessionFn> = Mutex::new(default_session);

pub fn set_run_session_command(f: SessionFn) {
    *RUN_SESSION.lock().unwrap_or_else(|e| e.into_inner()) = f;
}

pub fn reset_run_session_command() {
    set_run_session_command(default_session);
}

fn run_session_command(name: &str, args: &[&str]) -> std::io::Result<()> {
    let f = *RUN_SESSION.lock().unwrap_or_else(|e| e.into_inner());
    f(name, args)
}

pub fn sync_session_shell(path: &str) {
    unsafe { std::env::set_var("SHELL", path) };
    let _ = run_session_command("systemctl", &["--user", "set-environment", &format!("SHELL={path}")]);
    let _ = run_session_command(
        "dbus-update-activation-environment",
        &["--systemd", &format!("SHELL={path}")],
    );
    persist_shell_env(path);
    let _ = apply_desktop();
    let _ = run_session_command("toren", &["reload"]);
}

fn persist_shell_env(path: &str) {
    let _ = with_desktop_lock(|| {
        let mut ns = read_json_map(desktop_store_path());
        let d = crate::util::child_map(&mut ns, "desktop");
        let mut env: Vec<Value> = match d.get("env") {
            Some(v) => serde_json::from_value(v.clone()).unwrap_or_default(),
            None => Vec::new(),
        };
        let mut found = false;
        for e in &mut env {
            if e.get("key").and_then(|k| k.as_str()) == Some("SHELL") {
                if let Some(obj) = e.as_object_mut() {
                    obj.insert("value".into(), Value::String(path.to_string()));
                }
                found = true;
            }
        }
        if !found {
            env.push(serde_json::json!({"key": "SHELL", "value": path}));
        }
        d.insert("env".into(), Value::Array(env));
        atomic_write(desktop_store_path(), &must_json(&Value::Object(ns)), 0o644)
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::TestEnv;
    use crate::util::read_json_map;
    use std::fs;
    use std::sync::Mutex;

    static CALLS: Mutex<Vec<String>> = Mutex::new(Vec::new());

    fn stub_session(name: &str, args: &[&str]) -> std::io::Result<()> {
        CALLS
            .lock()
            .unwrap()
            .push(format!("{name} {}", args.join(" ")));
        Ok(())
    }

    #[test]
    fn test_ensure_shell_loaders_preserves_user_content() {
        let env = TestEnv::new();
        let home = env.root.to_str().unwrap();
        let bashrc = env.root.join(".bashrc");
        let profile = env.root.join(".bash_profile");
        fs::write(&bashrc, "alias mine='yes'\n").unwrap();
        fs::set_permissions(&bashrc, fs::Permissions::from_mode(0o640)).unwrap();
        fs::write(&profile, "export MINE=1\n").unwrap();
        fs::set_permissions(&profile, fs::Permissions::from_mode(0o600)).unwrap();
        let (changed, err) = {
            let r = ensure_shell_loaders(home, "bash");
            (r.as_ref().ok().copied().unwrap_or(false), r.err())
        };
        assert!(err.is_none() && changed);
        for path in [&bashrc, &profile] {
            let text = fs::read_to_string(path).unwrap();
            assert!(text.ends_with(&format!("{BASH_LOADER}\n")), "{text:?}");
        }
        assert!(fs::read_to_string(&bashrc).unwrap().contains("alias mine='yes'"));
        let (changed, err) = {
            let r = ensure_shell_loaders(home, "bash");
            (r.as_ref().ok().copied().unwrap_or(false), r.err())
        };
        assert!(err.is_none() && !changed);
    }

    #[test]
    fn test_shell_choice_validation() {
        let env = TestEnv::new();
        let fish = env.root.join("fish");
        fs::write(&fish, b"").unwrap();
        fs::set_permissions(&fish, fs::Permissions::from_mode(0o755)).unwrap();
        let shells = env.root.join("shells");
        fs::write(&shells, format!("{}\n", fish.display())).unwrap();
        let mut choices = std::collections::HashMap::new();
        choices.insert("fish".into(), fish.to_string_lossy().into_owned());
        choices.insert("bash".into(), env.root.join("bash").to_string_lossy().into_owned());
        let got = validate_shell_choice("fish", &choices, shells.to_str().unwrap()).unwrap();
        assert_eq!(got, fish.to_string_lossy());
        assert!(validate_shell_choice("bash", &choices, shells.to_str().unwrap()).is_err());
        assert!(validate_shell_choice("sh", &choices, shells.to_str().unwrap()).is_err());
    }

    #[test]
    fn test_zsh_prompt_defaults_and_persists() {
        let env = TestEnv::new();
        let home = env.root.to_str().unwrap();
        assert_eq!(zsh_prompt(home).unwrap(), "starship");
        set_zsh_prompt(home, "oh-my-zsh").unwrap();
        assert_eq!(zsh_prompt(home).unwrap(), "oh-my-zsh");
        assert!(set_zsh_prompt(home, "invalid").is_err());
    }

    #[test]
    fn test_sync_session_shell_updates_launch_environments() {
        let _env = TestEnv::new();
        CALLS.lock().unwrap().clear();
        set_run_session_command(stub_session);
        sync_session_shell("/usr/bin/zsh");
        reset_run_session_command();
        let joined = CALLS.lock().unwrap().join("\n");
        for want in [
            "systemctl --user set-environment SHELL=/usr/bin/zsh",
            "dbus-update-activation-environment --systemd SHELL=/usr/bin/zsh",
            "toren reload",
        ] {
            assert!(joined.contains(want), "missing {want}:\n{joined}");
        }
        let d = read_json_map(desktop_store_path());
        let env = d["desktop"]["env"].as_array().cloned().unwrap_or_default();
        let found = env.iter().any(|e| e["key"] == "SHELL" && e["value"] == "/usr/bin/zsh");
        assert!(found, "SHELL not persisted: {env:?}");
    }
}
