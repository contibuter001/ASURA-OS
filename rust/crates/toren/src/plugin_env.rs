//! Plugin CLI surroundings: IO, paths, copy, placement.

use std::env;
use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Command, Stdio};

use walkdir::WalkDir;

use crate::helpers::look_path;

pub struct PluginIo {
    pub out: Box<dyn Write>,
    pub err: Box<dyn Write>,
    pub input: Box<dyn BufRead>,
    pub tty: bool,
    pub colour: bool,
}

impl PluginIo {
    pub fn stdio() -> Self {
        let tty = atty_stdin();
        let colour = atty_stdout()
            && env::var("NO_COLOR").unwrap_or_default().is_empty()
            && env::var("TERM").unwrap_or_default() != "dumb";
        Self {
            out: Box::new(io::stdout()),
            err: Box::new(io::stderr()),
            input: Box::new(BufReader::new(io::stdin())),
            tty,
            colour,
        }
    }

    pub fn buffers() -> (Self, std::sync::Arc<std::sync::Mutex<Vec<u8>>>, std::sync::Arc<std::sync::Mutex<Vec<u8>>>) {
        let out = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let err = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let io = Self {
            out: Box::new(SharedBuf(out.clone())),
            err: Box::new(SharedBuf(err.clone())),
            input: Box::new(BufReader::new(io::empty())),
            tty: false,
            colour: false,
        };
        (io, out, err)
    }

    pub fn paint(&self, code: &str, text: &str) -> String {
        if !self.colour {
            return text.to_string();
        }
        format!("\x1b[{code}m{text}\x1b[0m")
    }

    pub fn green(&self, text: &str) -> String {
        self.paint("32", text)
    }

    pub fn amber(&self, text: &str) -> String {
        self.paint("33", text)
    }

    pub fn confirm(&mut self, prompt: &str) -> bool {
        if !self.tty {
            return false;
        }
        let _ = write!(self.out, "{prompt} [y/N] ");
        let _ = self.out.flush();
        let mut answer = String::new();
        let _ = self.input.read_line(&mut answer);
        let answer = answer.trim().to_ascii_lowercase();
        answer == "y" || answer == "yes"
    }
}

struct SharedBuf(std::sync::Arc<std::sync::Mutex<Vec<u8>>>);

impl Write for SharedBuf {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn atty_stdin() -> bool {
    unsafe { libc::isatty(libc::STDIN_FILENO) == 1 }
}

fn atty_stdout() -> bool {
    unsafe { libc::isatty(libc::STDOUT_FILENO) == 1 }
}

pub fn plugin_home() -> String {
    let home = env::var("HOME").unwrap_or_default();
    if !home.is_empty() {
        return home;
    }
    String::new()
}

pub fn plugin_xdg(env_name: &str, fallback: &str) -> String {
    if let Ok(value) = env::var(env_name) {
        if !value.is_empty() {
            return value;
        }
    }
    Path::new(&plugin_home()).join(fallback).to_string_lossy().into()
}

pub fn plugin_data_root() -> String {
    Path::new(&plugin_xdg("XDG_DATA_HOME", ".local/share"))
        .join("toren/plugins")
        .to_string_lossy()
        .into()
}

pub fn plugin_config_file() -> String {
    Path::new(&plugin_xdg("XDG_CONFIG_HOME", ".config"))
        .join("toren/plugins.json")
        .to_string_lossy()
        .into()
}

pub fn plugin_dev_dirs() -> Vec<String> {
    env::var("ASURA_PLUGINS_DIR")
        .unwrap_or_default()
        .split(':')
        .filter(|d| !d.is_empty())
        .map(|d| d.to_string())
        .collect()
}

pub fn plugin_exists(path: &str) -> bool {
    fs::symlink_metadata(path).is_ok()
}

pub fn plugin_has(command: &str) -> bool {
    look_path(command).is_some()
}

pub fn plugin_output(name: &str, args: &[&str]) -> Result<String, String> {
    let out = Command::new(name)
        .args(args)
        .output()
        .map_err(|e| e.to_string())?;
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

pub fn plugin_copy_tree(src: &str, dest: &str) -> Result<(), String> {
    fs::create_dir_all(dest).map_err(|e| e.to_string())?;
    for entry in WalkDir::new(src)
        .into_iter()
        .filter_entry(|e| !(e.file_type().is_dir() && e.file_name() == ".git"))
    {
        let entry = entry.map_err(|e| e.to_string())?;
        let rel = entry
            .path()
            .strip_prefix(src)
            .map_err(|e| e.to_string())?;
        if rel.as_os_str().is_empty() {
            continue;
        }
        if entry.file_type().is_dir() {
            fs::create_dir_all(Path::new(dest).join(rel)).map_err(|e| e.to_string())?;
            continue;
        }
        if entry.file_type().is_symlink() {
            return Err(format!("symlink in plugin tree: {}", rel.display()));
        }
        if !entry.file_type().is_file() {
            return Err(format!("not a regular file in plugin tree: {}", rel.display()));
        }
        plugin_copy_file(
            &entry.path().to_string_lossy(),
            &Path::new(dest).join(rel).to_string_lossy(),
        )?;
    }
    Ok(())
}

pub fn plugin_copy_file(src: &str, dest: &str) -> Result<(), String> {
    let mut input = File::open(src).map_err(|e| e.to_string())?;
    let info = input.metadata().map_err(|e| e.to_string())?;
    if let Some(parent) = Path::new(dest).parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let mut out = File::create(dest).map_err(|e| e.to_string())?;
    io::copy(&mut input, &mut out).map_err(|e| e.to_string())?;
    fs::set_permissions(dest, fs::Permissions::from_mode(info.permissions().mode()))
        .map_err(|e| e.to_string())?;
    Ok(())
}

pub fn plugin_first_symlink(dir: &str) -> Result<String, String> {
    for entry in WalkDir::new(dir)
        .into_iter()
        .filter_entry(|e| !(e.file_type().is_dir() && e.file_name() == ".git"))
        .filter_map(|e| e.ok())
    {
        if entry.path_is_symlink() {
            let rel = entry
                .path()
                .strip_prefix(dir)
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_default();
            return Ok(rel);
        }
    }
    Ok(String::new())
}

pub fn plugin_place_tool() -> Result<String, String> {
    if let Ok(path) = env::var("ASURA_PLUGINS_PLACE") {
        if !path.is_empty() {
            return Ok(path);
        }
    }
    if let Ok(dir) = env::var("ASURA_SHELL_DIR") {
        if !dir.is_empty() {
            let path = Path::new(&dir).join("scripts/toren-plugins-place");
            if plugin_exists(&path.to_string_lossy()) {
                return Ok(path.to_string_lossy().into());
            }
        }
    }
    if let Some(path) = look_path("toren-plugins-place") {
        return Ok(path.to_string_lossy().into());
    }
    let installed = "/usr/share/toren/shell/scripts/toren-plugins-place";
    if plugin_exists(installed) {
        return Ok(installed.into());
    }
    Err("toren-plugins-place is not installed; it ships with the toren package".into())
}

pub fn plugin_place(args: &[&str]) -> Result<(), String> {
    let tool = plugin_place_tool()?;
    let output = Command::new(&tool)
        .args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .map_err(|e| e.to_string())?;
    if output.status.success() {
        return Ok(());
    }
    let combined = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    Err(format!(
        "toren-plugins-place {}: {}",
        args.join(" "),
        plugin_tail(&combined, "command failed")
    ))
}

pub fn plugin_tail(output: &str, fallback: &str) -> String {
    let lines: Vec<&str> = output.trim().lines().collect();
    if let Some(last) = lines.last() {
        let last = last.trim();
        if !last.is_empty() {
            return last.to_string();
        }
    }
    fallback.to_string()
}

pub fn plugin_git(dir: &str, args: &[&str]) -> Result<String, String> {
    let mut cmd_args = vec!["-C", dir];
    cmd_args.extend(args);
    let output = Command::new("git")
        .args(&cmd_args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .output()
        .map_err(|e| e.to_string())?;
    let text = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if output.status.success() {
        Ok(text)
    } else {
        Err(String::from_utf8_lossy(&output.stderr).trim().to_string())
    }
}

pub fn plugin_commit_as(dir: &str, author: &str, subject: &str) -> Result<(), String> {
    let mut args = vec!["-c", "commit.gpgsign=false"];
    let name_owned;
    let mail_owned;
    if plugin_git(dir, &["config", "user.name"]).is_err() {
        let (name, mail) = plugin_split_author(author);
        name_owned = format!("user.name={name}");
        mail_owned = format!("user.email={mail}");
        args.push("-c");
        args.push(&name_owned);
        args.push("-c");
        args.push(&mail_owned);
    }
    args.extend(["commit", "-q", "-m", subject]);
    plugin_git(dir, &args).map(|_| ())
}

pub fn plugin_mkdir_temp(prefix: &str) -> Result<String, String> {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let dir = env::temp_dir().join(format!("{prefix}{}-{stamp}", std::process::id()));
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir.to_string_lossy().into())
}

pub fn plugin_split_author(author: &str) -> (String, String) {
    let mut name = author.trim().to_string();
    let mut mail = String::new();
    if let Some(i) = name.find('<') {
        mail = name[i..].trim().trim_matches(|c| c == '<' || c == '>').to_string();
        name = name[..i].trim().to_string();
    }
    if name.is_empty() {
        name = "toren".into();
    }
    if mail.is_empty() {
        mail = format!(
            "{}@users.noreply.github.com",
            name.to_ascii_lowercase().replace(' ', "-")
        );
    }
    (name, mail)
}
