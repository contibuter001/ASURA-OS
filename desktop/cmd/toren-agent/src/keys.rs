use serde::{Deserialize, Serialize};
use std::env;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct KeyVar {
    pub name: String,
    pub provider: String,
    #[serde(rename = "set")]
    pub is_set: bool,
    pub sources: Vec<KeySource>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct KeySource {
    pub file: String,
    pub line: usize,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct ToolLogin {
    pub tool: String,
    pub file: String,
    pub present: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct KeyReport {
    pub variables: Vec<KeyVar>,
    pub logins: Vec<ToolLogin>,
}

const KEY_VARS: [(&str, &str); 12] = [
    ("ANTHROPIC_API_KEY", "Anthropic"),
    ("OPENAI_API_KEY", "OpenAI"),
    ("GEMINI_API_KEY", "Google Gemini"),
    ("GOOGLE_API_KEY", "Google"),
    ("OPENROUTER_API_KEY", "OpenRouter"),
    ("GROQ_API_KEY", "Groq"),
    ("MISTRAL_API_KEY", "Mistral"),
    ("DEEPSEEK_API_KEY", "DeepSeek"),
    ("XAI_API_KEY", "xAI"),
    ("PERPLEXITY_API_KEY", "Perplexity"),
    ("HF_TOKEN", "Hugging Face"),
    ("GITHUB_TOKEN", "GitHub"),
];

const KEY_FILES: [&str; 9] = [
    ".config/toren/session/toren-session.env",
    ".profile", ".bash_profile", ".bashrc", ".zshenv", ".zprofile", ".zshrc",
    ".config/fish/config.fish", ".config/environment.d/*.conf",
];

const TOOL_LOGINS: [(&str, &str); 5] = [
    ("Claude Code", ".claude/.credentials.json"),
    ("Codex", ".codex/auth.json"),
    ("Gemini CLI", ".gemini/oauth_creds.json"),
    ("OpenCode", ".local/share/opencode/auth.json"),
    ("GitHub CLI", ".config/gh/hosts.yml"),
];

fn key_files(home: &str) -> Vec<PathBuf> {
    let mut files = Vec::new();
    for entry in KEY_FILES.into_iter().chain([".pam_environment", "/etc/environment"]) {
        let path = if Path::new(entry).is_absolute() { PathBuf::from(entry) } else { PathBuf::from(home).join(entry) };
        if entry.contains('*') || entry.contains('?') || entry.contains('[') {
            let dir = path.parent().unwrap_or(Path::new("."));
            let pattern = path.file_name().and_then(|name| name.to_str()).unwrap_or("");
            if let Ok(entries) = fs::read_dir(dir) {
                let mut matches: Vec<PathBuf> = entries.filter_map(Result::ok).map(|entry| entry.path())
                    .filter(|candidate| candidate.file_name().and_then(|name| name.to_str()).is_some_and(|name| wildcard_match(pattern, name)))
                    .collect();
                matches.sort();
                files.extend(matches);
            }
        } else {
            files.push(path);
        }
    }
    files
}

fn wildcard_match(pattern: &str, value: &str) -> bool {
    if let Some(suffix) = pattern.strip_prefix('*') {
        return value.ends_with(suffix);
    }
    pattern == value
}

fn assignment_matches(line: &str, name: &str) -> bool {
    let mut rest = line.trim_start_matches(is_space);
    if let Some(after) = rest.strip_prefix("export") {
        if after.chars().next().is_some_and(is_space) { rest = after.trim_start_matches(is_space); }
    } else if let Some(after) = rest.strip_prefix("setenv") {
        if after.chars().next().is_some_and(is_space) { rest = after.trim_start_matches(is_space); }
    } else if let Some(after_set) = rest.strip_prefix("set") {
        if after_set.chars().next().is_some_and(is_space) {
            let after_space = after_set.trim_start_matches(is_space);
            if let Some(flags) = after_space.strip_prefix('-') {
                let flag_end = flags.find(|ch: char| !ch.is_ascii_alphabetic()).unwrap_or(flags.len());
                let flag_letters = &flags[..flag_end];
                if flag_letters.contains('x') {
                    let after_flags = &flags[flag_end..];
                    if !after_flags.is_empty() && after_flags.chars().next().is_some_and(is_space) {
                        rest = after_flags.trim_start_matches(is_space);
                    }
                }
            }
        }
    }
    let Some(after_name) = rest.strip_prefix(name) else { return false };
    if after_name.starts_with('=') { return true; }
    if after_name.chars().next().is_some_and(is_space) {
        let token = after_name.trim_start_matches(is_space);
        return !token.is_empty();
    }
    false
}

fn is_space(ch: char) -> bool { matches!(ch, ' ' | '\t' | '\n' | '\r' | '\u{000c}') }

pub fn keys(home: &str) -> KeyReport {
    let files = key_files(home);
    let variables = KEY_VARS.iter().map(|(name, provider)| {
        let mut sources = Vec::new();
        for file in &files {
            for line in matching_lines(file, name) {
                sources.push(KeySource { file: tilde_path(&file.to_string_lossy(), home), line });
            }
        }
        KeyVar {
            name: (*name).to_string(), provider: (*provider).to_string(),
            is_set: env::var_os(name).is_some_and(|value| !value.is_empty()), sources,
        }
    }).collect();
    let logins = TOOL_LOGINS.iter().map(|(tool, file)| ToolLogin {
        tool: (*tool).to_string(), file: format!("~/{file}"), present: PathBuf::from(home).join(file).exists(),
    }).collect();
    KeyReport { variables, logins }
}

fn matching_lines(path: &Path, name: &str) -> Vec<usize> {
    let Ok(contents) = fs::read_to_string(path) else { return Vec::new() };
    contents.lines().enumerate().filter_map(|(index, line)| {
        if line.trim().starts_with('#') { return None; }
        assignment_matches(line, name).then_some(index + 1)
    }).collect()
}

fn tilde_path(path: &str, home: &str) -> String {
    let prefix = format!("{home}/");
    if !home.is_empty() && path.starts_with(&prefix) { format!("~/{}", &path[prefix.len()..]) }
    else { path.to_string() }
}

pub fn keys_main(args: &[String], out: &mut dyn Write) -> i32 {
    let report = keys(&crate::wire::get_home());
    if args.iter().any(|arg| arg == "--json") {
        let body = serde_json::to_string_pretty(&report).unwrap_or_else(|_| "{}".to_string());
        let _ = writeln!(out, "{body}");
        return 0;
    }
    for variable in &report.variables {
        if !variable.is_set && variable.sources.is_empty() { continue; }
        let state = if variable.is_set { "set in this session" } else { "not set in this session" };
        let _ = writeln!(out, "{:<20} {:<14} {state}", variable.name, variable.provider);
        for source in &variable.sources {
            let _ = writeln!(out, "{:>22} {}:{}", "", source.file, source.line);
        }
    }
    for login in &report.logins {
        if login.present { let _ = writeln!(out, "{:<20} signed in ({})", login.tool, login.file); }
    }
    0
}

