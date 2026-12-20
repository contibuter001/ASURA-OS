use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug)]
pub struct VaultFile {
    pub name: &'static str,
    pub title: &'static str,
    pub body: &'static str,
}

pub const VAULT_FILES: [VaultFile; 5] = [
    VaultFile { name: "index.md", title: "Toren Linux knowledge vault", body: r#"# Toren Linux knowledge vault

Index over the machine knowledge the resident agent reads before answering.
Each document is one knowledge area, in the Google Open Knowledge Format (OKF
v0.1) markdown shape: front matter, then sections.

## Documents

- [system.md](system.md): what this machine runs, and how it runs it.
- [desktop.md](desktop.md): the default desktop, its settings and compositor.
- [packages.md](packages.md): software, installed and installable.
- [habits.md](habits.md): what the agent has learned about its user.

## Use

The resident agent reads the documents a question needs from this index instead
of re-deriving the answer from scratch, and appends what it learns to the
matching document.
"# },
    VaultFile { name: "system.md", title: "Toren Linux system knowledge", body: r#"# Toren Linux system knowledge

## The base
Toren Linux is a Linux desktop built on a rolling Void Linux base: runit
supervises the session services, not systemd. "systemctl" and "journalctl" are
bridges over "sv" and the systemd-bridge skill.

## State
- logs: ~/.local/state/toren/*.log
- machine map: ~/.local/share/toren/machine/

## Checks
"toren doctor --json" reports drift, services and the session; it exits
non-zero when a check fails. A desktop that will not load is triaged from
"toren doctor" plus the logs under ~/.local/state/toren/.
"# },
    VaultFile { name: "desktop.md", title: "Toren Linux desktop knowledge", body: r#"# Toren Linux desktop knowledge

## The default desktop
- settings: ~/.config/toren/desktop/config.json
- compositor: session/hyprland (Hyprland)
- shell: /usr/share/toren/shell-desktop (the one desktop shell)
- overlay: /usr/share/toren/shell-desktop/

## When the desktop will not load
- "tail -n 60 ~/.local/state/toren/quickshell.log" and "sv status ~/.config/service/quickshell"
- a "Reload failed" / "Failed to load configuration" names a QML file and line;
  the file in /usr/share/toren/shell-desktop/ is broken, do not edit it in place
- clear the crash guard and restart: "rm -f ~/.local/state/toren/desktop-quick-exits" then "sv restart ~/.config/service/quickshell"

## When a setting does nothing
the desktop ignores a settings file that is not valid JSON; check with "jq . ~/.config/toren/desktop/config.json".
"# },
    VaultFile { name: "packages.md", title: "Toren Linux package knowledge", body: r#"# Toren Linux package knowledge

## Listing
"toren pkg search NAME" searches the package sources; "toren bundle" lists the curated
app sets (gaming, dev, editors, apps, creative, office), and "toren-store
search QUERY" searches the store.

## Installing
"toren pkg install NAME..." installs through XBPS; an org.example.Name id goes
to Flatpak. "toren bundle install NAME..." installs a curated set, snapshotting
first. "toren update" updates packages and refreshes the desktop.
"# },
    VaultFile { name: "habits.md", title: "Toren Linux agent habits", body: r#"# Toren Linux agent habits

## Recording
The resident agent records what it learns about the user as dated entries in the
matching document of this vault, and indexes them from "index.md".

## Privacy
The vault lives under the user's own data directory; nothing here is shipped
content and nothing here is read from the machine without the user asking.
"# },
];

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct EngineConfig {
    #[serde(default)]
    pub command: String,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct AgentConfig {
    #[serde(default)]
    pub engine: EngineConfig,
}

pub fn vault_dir(home: &str) -> PathBuf {
    let home = if home.is_empty() { crate::wire::get_home() } else { home.to_string() };
    PathBuf::from(home).join(".local/share/toren/agent")
}

#[cfg(test)]
pub fn vault_file_path(home: &str, name: &str) -> PathBuf {
    vault_dir(home).join(name)
}

pub fn acp_config_path(home: &str) -> PathBuf {
    let home = if home.is_empty() { crate::wire::get_home() } else { home.to_string() };
    PathBuf::from(home).join(".config/toren/agent/config.json")
}

pub fn generate_vault(home: &str) -> Result<Vec<PathBuf>, String> {
    let dir = vault_dir(home);
    fs::create_dir_all(&dir).map_err(|err| format!("creating vault dir {}: {err}", dir.display()))?;
    let mut paths = Vec::new();
    for file in &VAULT_FILES {
        let path = dir.join(file.name);
        if fs::symlink_metadata(&path).is_ok() {
            paths.push(path);
            continue;
        }
        fs::write(&path, render_vault_file(file).as_bytes()).map_err(|err| format!("writing vault document {}: {err}", path.display()))?;
        paths.push(path);
    }
    Ok(paths)
}

pub fn generate_resident(home: &str) -> Result<Vec<PathBuf>, String> {
    let paths = generate_vault(home)?;
    write_agent_config(home)?;
    Ok(paths)
}

pub fn render_vault_file(file: &VaultFile) -> String {
    let mut out = String::new();
    out.push_str("---\ntype: knowledge\ntitle: ");
    out.push_str(file.title);
    out.push_str("\nagent: toren-agent\nokf: v0.1\n---\n\n");
    out.push_str(file.body);
    if !file.body.ends_with('\n') { out.push('\n'); }
    out
}

pub fn default_agent_config() -> AgentConfig {
    AgentConfig { engine: EngineConfig { command: "opencode".to_string() } }
}

pub fn write_agent_config(home: &str) -> Result<(), String> {
    let path = acp_config_path(home);
    if fs::symlink_metadata(&path).is_ok() { return Ok(()); }
    let body = serde_json::to_string_pretty(&default_agent_config()).map_err(|err| err.to_string())? + "\n";
    let parent = path.parent().unwrap_or(Path::new("."));
    fs::create_dir_all(parent).map_err(|err| err.to_string())?;
    fs::write(path, body.as_bytes()).map_err(|err| err.to_string())
}

#[cfg(test)]
pub fn load_agent_config(home: &str) -> Result<AgentConfig, String> {
    let path = acp_config_path(home);
    let body = match fs::read(&path) {
        Ok(body) => body,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(default_agent_config()),
        Err(err) => return Err(err.to_string()),
    };
    serde_json::from_slice(&body).map_err(|err| format!("{} is not valid JSON: {err}", path.display()))
}
