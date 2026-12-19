//! Marked, reversible PAM blocks used by fingerprint and passkey sign-in.

use std::fs;
use std::path::Path;
use std::sync::Mutex;

use regex::Regex;

use crate::helpers::{EXIT_FAIL, EXIT_OK, EXIT_USAGE};
use crate::sys::run_privileged;

pub const PAMBLOCK_USAGE: &str = r#"Usage: toren pamblock

PAM block helpers. Fingerprint and passkey sign-in each own one marked,
reversible block of PAM lines. The block only ever adds a "sufficient" line,
so the password keeps working; the file is backed up before the first change,
and removing the block restores the backup byte for byte when nothing else
changed. Applying twice changes nothing.

  toren fingerprint   manage fingerprint reader, enrolment, and PAM authentication
  toren passkey       sign in with a FIDO2 security key
"#;

static PRIV: Mutex<Option<fn(&[&str]) -> Result<(), String>>> = Mutex::new(None);

pub fn set_pamblock_privileged(f: Option<fn(&[&str]) -> Result<(), String>>) {
    *PRIV.lock().unwrap_or_else(|e| e.into_inner()) = f;
}

fn privileged(args: &[&str]) -> Result<(), String> {
    if let Some(f) = *PRIV.lock().unwrap_or_else(|e| e.into_inner()) {
        return f(args);
    }
    run_privileged(args)
}

pub fn pam_password_line_re() -> Regex {
    Regex::new(
        r#"(?m)^([ \t]*(?:auth\s+(?:(?:sufficient|required|requisite|include)\s+\S+|\[[^\]]+\]\s+pam_unix\.so)|@include\s+(?:common-auth|system-auth)).*)$"#,
    )
    .expect("pam password line")
}

#[derive(Clone)]
pub struct PamBlock {
    pub begin: String,
    pub end: String,
    pub lines: Vec<String>,
    pub backup_suffix: String,
}

impl PamBlock {
    pub fn new(begin: &str, end: &str, lines: &[&str], backup_suffix: &str) -> Self {
        Self {
            begin: begin.to_string(),
            end: end.to_string(),
            lines: lines.iter().map(|s| s.to_string()).collect(),
            backup_suffix: backup_suffix.to_string(),
        }
    }

    pub fn text(&self) -> String {
        format!("{}\n{}\n{}\n", self.begin, self.lines.join("\n"), self.end)
    }

    pub fn inject(&self, content: &str) -> String {
        if content.contains(&self.begin) {
            return content.to_string();
        }
        if let Some(m) = pam_password_line_re().find(content) {
            format!("{}{}{}", &content[..m.start()], self.text(), &content[m.start()..])
        } else {
            format!("{}{content}", self.text())
        }
    }

    pub fn remove(&self, content: &str) -> String {
        if !content.contains(&self.begin) {
            return content.to_string();
        }
        let re = Regex::new(&format!(
            r"(?s){}\r?\n.*?{}\r?\n?",
            regex::escape(&self.begin),
            regex::escape(&self.end)
        ))
        .expect("pam block");
        re.replace_all(content, "").into_owned()
    }

    pub fn present(&self, path: &str) -> bool {
        fs::read_to_string(path)
            .map(|s| s.contains(&self.begin))
            .unwrap_or(false)
    }

    pub fn apply(&self, path: &str) -> Result<(), String> {
        let data = match fs::read(path) {
            Ok(d) => d,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(err) => return Err(err.to_string()),
        };
        let orig = String::from_utf8_lossy(&data).into_owned();
        if orig.contains(&self.begin) {
            return Ok(());
        }
        let tmp_dir = std::env::temp_dir().join(format!(
            "toren-pam-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        fs::create_dir_all(&tmp_dir).map_err(|e| format!("creating staging dir: {e}"))?;
        let backup = format!("{path}{}", self.backup_suffix);
        if !Path::new(&backup).exists() {
            if fs::write(&backup, &data).is_err() {
                let tmp_bak = tmp_dir.join(Path::new(&backup).file_name().unwrap_or_default());
                if fs::write(&tmp_bak, &data).is_ok() {
                    let _ = privileged(&["cp", tmp_bak.to_str().unwrap_or(""), &backup]);
                }
            }
        }
        let tmp = tmp_dir.join(Path::new(path).file_name().unwrap_or_default());
        fs::write(&tmp, self.inject(&orig).as_bytes())
            .map_err(|e| format!("writing temp PAM file: {e}"))?;
        privileged(&["cp", tmp.to_str().unwrap_or(""), path])
            .map_err(|e| format!("updating {path}: {e}"))?;
        let _ = fs::remove_dir_all(&tmp_dir);
        Ok(())
    }

    pub fn revert(&self, path: &str) -> Result<(), String> {
        let data = match fs::read(path) {
            Ok(d) => d,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(err) => return Err(err.to_string()),
        };
        let orig = String::from_utf8_lossy(&data).into_owned();
        if !orig.contains(&self.begin) {
            return Ok(());
        }
        let cleaned = self.remove(&orig);
        let backup = format!("{path}{}", self.backup_suffix);
        if let Ok(backup_data) = fs::read(&backup) {
            if backup_data == cleaned.as_bytes() {
                privileged(&["cp", &backup, path])
                    .map_err(|e| format!("restoring {path} from backup: {e}"))?;
                let _ = privileged(&["rm", "-f", &backup]);
                return Ok(());
            }
        }
        let tmp_dir = std::env::temp_dir().join(format!(
            "toren-pam-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        fs::create_dir_all(&tmp_dir).map_err(|e| format!("creating staging dir: {e}"))?;
        let tmp = tmp_dir.join(Path::new(path).file_name().unwrap_or_default());
        fs::write(&tmp, cleaned.as_bytes()).map_err(|e| e.to_string())?;
        privileged(&["cp", tmp.to_str().unwrap_or(""), path])
            .map_err(|e| format!("updating {path}: {e}"))?;
        if Path::new(&backup).exists() {
            let _ = privileged(&["rm", "-f", &backup]);
        }
        let _ = fs::remove_dir_all(&tmp_dir);
        Ok(())
    }
}

pub fn toren_pamblock(args: &[String]) -> i32 {
    if args.is_empty() || matches!(args[0].as_str(), "-h" | "--help" | "help") {
        print!("{PAMBLOCK_USAGE}");
        return if args.is_empty() { EXIT_OK } else { EXIT_OK };
    }
    eprint!("{PAMBLOCK_USAGE}");
    let _ = EXIT_FAIL;
    EXIT_USAGE
}
