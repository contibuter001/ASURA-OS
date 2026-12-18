use serde::Serialize;
use std::env;
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

pub const SKILL_NAMES: [&str; 5] = ["toren", "toren-create", "toren-prowl", "systemd-bridge", "skill-creator"];

#[derive(Clone, Debug, Serialize)]
pub struct AgentInfo {
    pub id: String,
    pub name: String,
    pub binaries: Vec<String>,
    #[serde(rename = "inPath")]
    pub in_path: bool,
    #[serde(rename = "skillPath")]
    pub skill_path: String,
    #[serde(rename = "skillPaths")]
    pub skill_paths: std::collections::BTreeMap<String, String>,
    pub wired: bool,
}

#[derive(Clone)]
pub struct AgentDef {
    pub id: &'static str,
    pub name: &'static str,
    pub binaries: &'static [&'static str],
    pub skills_root: PathBuf,
}

pub fn get_home() -> String {
    env::var("HOME").ok().filter(|home| !home.is_empty()).unwrap_or_else(|| "/root".to_string())
}

pub fn get_config_home() -> PathBuf {
    env::var_os("XDG_CONFIG_HOME").filter(|path| !path.is_empty()).map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(get_home()).join(".config"))
}

pub fn supported_agents() -> Vec<AgentDef> {
    let home = PathBuf::from(get_home());
    let config = get_config_home();
    vec![
        AgentDef { id: "opencode", name: "OpenCode CLI", binaries: &["opencode"], skills_root: config.join("opencode/skills") },
        AgentDef { id: "pi", name: "Pi coding agent", binaries: &["pi"], skills_root: home.join(".pi/agent/skills") },
        AgentDef { id: "claude", name: "Claude Code", binaries: &["claude"], skills_root: home.join(".claude/skills") },
        AgentDef { id: "gemini", name: "Gemini CLI / Antigravity", binaries: &["gemini", "antigravity", "agy"], skills_root: home.join(".gemini/skills") },
    ]
}

pub fn skill_path_for(agent: &AgentDef, name: &str) -> PathBuf {
    agent.skills_root.join(name)
}

fn lexical_clean(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                if !out.pop() && !path.is_absolute() {
                    out.push(component.as_os_str());
                }
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

fn has_skill_dir(root: &Path, name: &str) -> bool {
    root.join(name).join("SKILL.md").metadata().is_ok()
}

pub fn resolve_skills_root() -> Result<PathBuf, String> {
    for key in ["TOREN_SKILLS_DIR", "ASURA_SKILLS_DIR"] {
        let Some(value) = env::var_os(key).filter(|value| !value.is_empty()) else { continue };
        let root = PathBuf::from(value);
        if has_skill_dir(&root, "toren") {
            return Ok(root);
        }
        if let Some(parent) = root.parent() {
            if has_skill_dir(parent, "toren") {
                return Ok(parent.to_path_buf());
            }
        }
    }

    for root in [PathBuf::from("/usr/share/toren/shell/agent/skills"), PathBuf::from("/usr/share/toren/skills")] {
        if has_skill_dir(&root, "toren") {
            return Ok(root);
        }
    }

    let mut roots = vec![
        PathBuf::from("shell/agent/skills"),
        PathBuf::from("../shell/agent/skills"),
        PathBuf::from("../../shell/agent/skills"),
    ];
    if let Ok(pwd) = env::current_dir() {
        roots.extend([
            pwd.join("shell/agent/skills"),
            pwd.join("../shell/agent/skills"),
            pwd.join("../../shell/agent/skills"),
        ]);
    }
    if let Ok(exe) = env::current_exe() {
        if let Some(exe_dir) = exe.parent() {
            roots.extend([
                exe_dir.join("../shell/agent/skills"),
                exe_dir.join("../../shell/agent/skills"),
                exe_dir.join("../../../shell/agent/skills"),
            ]);
        }
    }
    for root in roots {
        let clean = lexical_clean(&root);
        if has_skill_dir(&clean, "toren") {
            return Ok(env::current_dir().map(|pwd| lexical_clean(&pwd.join(clean.clone()))).unwrap_or(clean));
        }
    }
    Err("could not locate Toren skills root (checked /usr/share/toren/shell/agent/skills and repo fallbacks)".to_string())
}

fn is_valid_skill_dir(dir: &Path) -> bool {
    dir.join("SKILL.md").metadata().is_ok()
}

fn is_our_skill_link(link: &Path) -> bool {
    let Ok(meta) = fs::symlink_metadata(link) else { return false };
    if !meta.file_type().is_symlink() { return false; }
    let Ok(dest) = fs::read_link(link) else { return false };
    let dest = if dest.is_absolute() { dest } else { link.parent().unwrap_or(Path::new(".")).join(dest) };
    is_valid_skill_dir(&lexical_clean(&dest))
}

fn is_stale_skill_link(link: &Path, name: &str) -> bool {
    let Ok(meta) = fs::symlink_metadata(link) else { return false };
    if !meta.file_type().is_symlink() { return false; }
    let Ok(dest) = fs::read_link(link) else { return false };
    let dest = lexical_clean(&if dest.is_absolute() { dest } else { link.parent().unwrap_or(Path::new(".")).join(dest) });
    if !matches!(fs::metadata(&dest), Err(ref err) if err.kind() == io::ErrorKind::NotFound)
        || dest.file_name().and_then(|name| name.to_str()) != Some(name)
    { return false; }
    dest.parent().is_some_and(|parent| parent.ends_with(Path::new("agent/skills")))
}

fn is_old_copy_of(dir: &Path, src: &Path) -> bool {
    if !dir.is_dir() { return false; }
    let Some((name, _)) = crate::handoff::skill_header(&dir.join("SKILL.md")) else { return false };
    if name.is_empty() || Some(name.as_str()) != src.file_name().and_then(|name| name.to_str()) { return false; }
    fn visit(root: &Path, dir: &Path, src: &Path, ours: &mut bool) {
        if !*ours { return; }
        let Ok(entries) = fs::read_dir(dir) else { *ours = false; return };
        for entry in entries {
            let Ok(entry) = entry else { *ours = false; return };
            let path = entry.path();
            if entry.file_type().map(|kind| kind.is_dir()).unwrap_or(false) {
                visit(root, &path, src, ours);
            } else {
                let Ok(rel) = path.strip_prefix(root) else { *ours = false; return };
                if fs::metadata(src.join(rel)).is_err() { *ours = false; return; }
            }
            if !*ours { return; }
        }
    }
    let mut ours = true;
    visit(dir, dir, src, &mut ours);
    ours
}

fn set_aside(dir: &Path) -> io::Result<()> {
    let backups = PathBuf::from(get_home()).join(".local/state/toren/skill-backups");
    fs::create_dir_all(&backups)?;
    let parent = dir.parent().and_then(Path::parent).and_then(Path::file_name).and_then(|name| name.to_str()).unwrap_or("");
    let prefix = format!("{}-{}-", parent.trim_start_matches('.'), dir.file_name().and_then(|name| name.to_str()).unwrap_or(""));
    let dest = create_temp_dir(&backups, &prefix)?;
    fs::rename(dir, dest.join(dir.file_name().unwrap_or_default()))
}

fn create_temp_dir(parent: &Path, prefix: &str) -> io::Result<PathBuf> {
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    for _ in 0..100 {
        let id = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let path = parent.join(format!("{prefix}{}-{id}", std::process::id()));
        match fs::create_dir(&path) {
            Ok(()) => return Ok(path),
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(err) => return Err(err),
        }
    }
    Err(io::Error::new(io::ErrorKind::AlreadyExists, "could not create a unique temporary directory"))
}

fn symlink_force(link: &Path, target: &Path) -> io::Result<bool> {
    let mut meta = fs::symlink_metadata(link);
    if let Ok(info) = &meta {
        if !info.file_type().is_symlink() && is_old_copy_of(link, target) {
            set_aside(link)?;
            meta = fs::symlink_metadata(link);
        }
    }
    match meta {
        Ok(info) => {
            if !info.file_type().is_symlink() {
                return Err(io::Error::new(io::ErrorKind::AlreadyExists, format!("{} exists and is a regular file/directory, refusing to overwrite", link.display())));
            }
            if let Ok(dest) = fs::read_link(link) {
                let dest = if dest.is_absolute() { dest } else { link.parent().unwrap_or(Path::new(".")).join(dest) };
                if lexical_clean(&dest) == lexical_clean(target) { return Ok(false); }
            }
            fs::remove_file(link)?;
        }
        Err(err) if err.kind() == io::ErrorKind::NotFound => {}
        Err(err) => return Err(err),
    }
    if let Some(parent) = link.parent() { fs::create_dir_all(parent)?; }
    #[cfg(unix)]
    std::os::unix::fs::symlink(target, link)?;
    #[cfg(not(unix))]
    return Err(io::Error::new(io::ErrorKind::Unsupported, "symlinks are only supported on Unix"));
    Ok(true)
}

pub fn detect_agents() -> Vec<AgentInfo> {
    supported_agents().into_iter().map(|agent| {
        let in_path = agent.binaries.iter().any(|bin| crate::handoff::look_path(bin).is_some());
        let mut skill_paths = std::collections::BTreeMap::new();
        let mut wired = true;
        for name in SKILL_NAMES {
            let path = skill_path_for(&agent, name);
            skill_paths.insert(name.to_string(), path.to_string_lossy().into_owned());
            if !is_our_skill_link(&path) { wired = false; }
        }
        AgentInfo {
            id: agent.id.to_string(), name: agent.name.to_string(), binaries: agent.binaries.iter().map(|s| s.to_string()).collect(),
            in_path, skill_path: agent.skills_root.join("toren").to_string_lossy().into_owned(), skill_paths, wired,
        }
    }).collect()
}

fn path_error(err: &io::Error) -> String {
    let message = err.to_string();
    if message.contains("exists and is a regular file/directory, refusing to overwrite") {
        return message;
    }
    match err.raw_os_error() {
        Some(17) => "file exists".to_string(),
        Some(2) => "no such file or directory".to_string(),
        Some(13) => "permission denied".to_string(),
        _ => err.to_string(),
    }
}

pub fn wire(agent_id: &str) -> Result<usize, String> {
    let root = resolve_skills_root()?;
    let defs = supported_agents();
    let mut count = 0;
    let mut errors = Vec::new();
    for agent in defs {
        if !agent_id.is_empty() && agent.id != agent_id { continue; }
        let mut any_new = false;
        for name in SKILL_NAMES {
            let src = root.join(name);
            let link = skill_path_for(&agent, name);
            match symlink_force(&link, &src) {
                Ok(created) => {
                    if created {
                        println!("  wired   {}/{:<18} -> {}", agent.id, name, tilde_abbrev(&link.to_string_lossy()));
                        any_new = true;
                    } else {
                        println!("  current {}/{:<18} -> {}", agent.id, name, tilde_abbrev(&link.to_string_lossy()));
                    }
                }
                Err(err) => {
                    println!("  skipped {}/{:<18} -> {} ({})", agent.id, name, tilde_abbrev(&link.to_string_lossy()), path_error(&err));
                    errors.push(format!("wiring {}/{} ({}): {}", agent.id, name, link.display(), path_error(&err)));
                }
            }
        }
        if any_new { println!("wired {} ({} skills)", agent.id, SKILL_NAMES.len()); }
        else { println!("already wired {} ({} skills)", agent.id, SKILL_NAMES.len()); }
        count += 1;
    }
    if !agent_id.is_empty() && count == 0 {
        return Err(format!("unknown agent \"{agent_id}\" (supported: opencode, pi, claude, gemini)"));
    }
    if errors.is_empty() { Ok(count) } else { Err(errors.join("\n")) }
}

pub fn wire_installed() -> Result<usize, String> {
    let mut count = 0;
    let mut errors = Vec::new();
    for agent in detect_agents() {
        if !agent.in_path { continue; }
        match wire(&agent.id) {
            Ok(_) => count += 1,
            Err(err) => errors.push(err),
        }
    }
    if errors.is_empty() { Ok(count) } else { Err(errors.join("\n")) }
}

pub fn unwire(agent_id: &str) -> Result<usize, String> {
    let defs = supported_agents();
    let mut count = 0;
    for agent in defs {
        if !agent_id.is_empty() && agent.id != agent_id { continue; }
        let mut removed = 0;
        for name in SKILL_NAMES {
            let link = skill_path_for(&agent, name);
            if is_our_skill_link(&link) || is_stale_skill_link(&link, name) {
                fs::remove_file(&link).map_err(|err| format!("unwiring {}/{} ({}): {}", agent.id, name, link.display(), path_error(&err)))?;
                println!("  removed {}/{} ({})", agent.id, name, tilde_abbrev(&link.to_string_lossy()));
                removed += 1;
            }
        }
        if removed > 0 { println!("unwired {} ({} skills removed)", agent.id, removed); count += 1; }
        else { println!("not wired {}", agent.id); }
    }
    if !agent_id.is_empty() && count == 0 && !is_valid_agent_id(agent_id) {
        return Err(format!("unknown agent \"{agent_id}\" (supported: opencode, pi, claude, gemini)"));
    }
    Ok(count)
}

fn is_valid_agent_id(id: &str) -> bool {
    supported_agents().iter().any(|agent| agent.id == id)
}

pub fn tilde_abbrev(path: &str) -> String {
    let home = get_home();
    if path.starts_with(&home) { format!("~{}", &path[home.len()..]) } else { path.to_string() }
}

pub fn status(as_json: bool) -> Result<(), String> {
    let agents = detect_agents();
    if as_json {
        println!("{}", serde_json::to_string_pretty(&agents).map_err(|err| err.to_string())?);
        return Ok(());
    }
    println!("{:10} {:25} {:9} {:7} {}", "AGENT", "NAME", "IN PATH", "WIRED", "SKILLS ROOT");
    for agent in &agents {
        let in_path = if agent.in_path { "yes" } else { "no" };
        let mut wired = if agent.wired { "yes (all)".to_string() } else { "no".to_string() };
        if !agent.wired {
            let n = agent.skill_paths.values().filter(|path| is_our_skill_link(Path::new(path))).count();
            if n > 0 { wired = format!("partial ({n}/{})", SKILL_NAMES.len()); }
        }
        let root = Path::new(&agent.skill_path).parent().unwrap_or(Path::new(""));
        println!("{:10} {:25} {:9} {:16} {}", agent.id, agent.name, in_path, wired, tilde_abbrev(&root.to_string_lossy()));
    }
    Ok(())
}
