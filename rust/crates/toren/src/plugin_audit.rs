//! Static plugin and Settings-page audit.

use std::collections::HashSet;
use std::fs;
use std::io::Write;
use std::path::Path;

use regex::Regex;
use serde::Serialize;
use walkdir::WalkDir;

#[derive(Clone, Debug, Serialize)]
pub struct PluginFinding {
    pub rule: String,
    pub path: String,
    pub line: i32,
    pub message: String,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct PluginAuditResult {
    pub blocking: Vec<PluginFinding>,
    pub warnings: Vec<PluginFinding>,
}

const BLOCKING_RULES: &[&str] = &[
    "symlink",
    "escalation",
    "pipe-shell",
    "internal-import",
    "config-write",
    "secret",
    "binary",
];

const COMMAND_ALLOWLIST: &[&str] = &[
    "toren",
    "toren-shell",
    "toren-plugins-place",
    "toren-store",
    "notify-send",
    "xdg-open",
    "wl-copy",
    "wl-paste",
    "sh",
    "bash",
    "jq",
    "cat",
    "grep",
    "sed",
    "awk",
    "head",
    "tail",
    "sleep",
    "date",
    "nmcli",
    "pactl",
    "playerctl",
    "brightnessctl",
    "pkexec",
];

#[derive(Clone, Debug, Default)]
struct AuditManifest {
    privileged: Vec<String>,
    network: Vec<String>,
    commands: Vec<String>,
}

#[derive(Clone, Copy, Default)]
pub struct AuditOptions {
    pub allow_ui_imports: bool,
    pub strict_imports: bool,
    pub block_undeclared_cmd: bool,
}

fn read_audit_manifest(dir: &str) -> AuditManifest {
    let Ok(body) = fs::read(Path::new(dir).join("manifest.json")) else {
        return AuditManifest::default();
    };
    let Ok(raw) = serde_json::from_slice::<serde_json::Value>(&body) else {
        return AuditManifest::default();
    };
    let strings = |v: Option<&serde_json::Value>| -> Vec<String> {
        v.and_then(|x| x.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|i| i.as_str().map(|s| s.to_string()))
                    .collect()
            })
            .unwrap_or_default()
    };
    AuditManifest {
        commands: strings(raw.pointer("/dependencies/commands")),
        network: strings(raw.pointer("/capabilities/network")),
        privileged: strings(raw.pointer("/capabilities/privileged")),
    }
}

pub fn plugin_audit(dir: &str, allow: &HashSet<String>) -> PluginAuditResult {
    plugin_audit_with(dir, allow, AuditOptions::default())
}

pub fn page_audit(dir: &str, allow: &HashSet<String>) -> PluginAuditResult {
    plugin_audit_with(
        dir,
        allow,
        AuditOptions {
            allow_ui_imports: true,
            strict_imports: true,
            block_undeclared_cmd: true,
        },
    )
}

pub fn plugin_audit_with(dir: &str, allow: &HashSet<String>, opts: AuditOptions) -> PluginAuditResult {
    let am = read_audit_manifest(dir);
    let mut findings = Vec::new();
    let mut total = 0u64;
    for entry in WalkDir::new(dir).into_iter().filter_entry(|e| e.file_name() != ".git") {
        let Ok(entry) = entry else { continue };
        let rel = entry
            .path()
            .strip_prefix(dir)
            .map(|p| p.to_string_lossy().replace('\\', "/"))
            .unwrap_or_default();
        if entry.file_type().is_dir() {
            continue;
        }
        if entry.path_is_symlink() {
            findings.push(PluginFinding {
                rule: "symlink".into(),
                path: rel,
                line: 0,
                message: "symlinks are not allowed in a plugin (R2)".into(),
            });
            continue;
        }
        if let Ok(info) = entry.metadata() {
            total += info.len();
        }
        let ext = entry
            .path()
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if matches!(ext.as_str(), "so" | "dylib" | "exe") {
            findings.push(PluginFinding {
                rule: "binary".into(),
                path: rel,
                line: 0,
                message: "a compiled binary; a plugin ships scripts only (R10)".into(),
            });
            continue;
        }
        let Ok(content) = fs::read(entry.path()) else {
            continue;
        };
        if has_binary_magic(&content) {
            findings.push(PluginFinding {
                rule: "binary".into(),
                path: rel,
                line: 0,
                message: "a compiled binary; a plugin ships scripts only (R10)".into(),
            });
            continue;
        }
        audit_file_with(&rel, &content, &am, opts, &mut findings);
    }
    if total > 20 * 1024 * 1024 {
        findings.push(PluginFinding {
            rule: "large-tree".into(),
            path: ".".into(),
            line: 0,
            message: format!(
                "the plugin tree is {} MB; keep it under 20 MB",
                total / (1024 * 1024)
            ),
        });
    }
    let mut result = PluginAuditResult::default();
    for finding in findings {
        let blocking = BLOCKING_RULES.contains(&finding.rule.as_str())
            || (opts.block_undeclared_cmd && finding.rule == "undeclared-command");
        if blocking && !allow.contains(&finding.rule) {
            result.blocking.push(finding);
        } else {
            result.warnings.push(finding);
        }
    }
    sort_findings(&mut result.blocking);
    sort_findings(&mut result.warnings);
    result
}

fn sort_findings(list: &mut [PluginFinding]) {
    list.sort_by(|a, b| {
        a.path
            .cmp(&b.path)
            .then(a.line.cmp(&b.line))
            .then(a.rule.cmp(&b.rule))
    });
}

fn audit_file_with(
    p: &str,
    content: &[u8],
    am: &AuditManifest,
    opts: AuditOptions,
    findings: &mut Vec<PluginFinding>,
) {
    let class = classify(p, content);
    let text = String::from_utf8_lossy(content);
    let raw_lines: Vec<&str> = text.split('\n').collect();
    let secret_re = Regex::new(
        r"(?:sk|ghp|gho|xox[abp])-[A-Za-z0-9_-]{16,}|AKIA[0-9A-Z]{16}|-----BEGIN [A-Z ]*PRIVATE KEY",
    )
    .unwrap();
    for (i, line) in raw_lines.iter().enumerate() {
        if secret_re.is_match(line) {
            findings.push(PluginFinding {
                rule: "secret".into(),
                path: p.into(),
                line: (i + 1) as i32,
                message: "looks like a hardcoded secret or key (R10)".into(),
            });
        }
    }
    if class != "qml" && class != "js" && class != "sh" {
        return;
    }
    if content.contains(&0) {
        return;
    }
    let raw_owned: Vec<String> = raw_lines.iter().map(|s| s.to_string()).collect();
    let code_lines = code_text(&raw_owned, class);
    let qml_like = class == "qml" || class == "js";
    let escalation = Regex::new(r"\b(sudo|doas|su)\b").unwrap();
    let pipe_shell =
        Regex::new(r#"(?:curl|wget)[^|\n]*\|\s*(?:sh|bash|zsh)|eval\s+"\$\(curl"#).unwrap();
    let host_re = Regex::new(r#"https?://([^/"'\s]+)"#).unwrap();
    let outside = Regex::new(r"~/\.config/|\$HOME/\.").unwrap();
    for (i, code) in code_lines.iter().enumerate() {
        let line = (i + 1) as i32;
        if let Some(m) = escalation.find(code) {
            findings.push(PluginFinding {
                rule: "escalation".into(),
                path: p.into(),
                line,
                message: format!(
                    "uses {:?}; a plugin must never escalate privilege (R6)",
                    m.as_str()
                ),
            });
        }
        if let Some(index) = code.find("pkexec") {
            if !pkexec_allowed(&code[index..], &am.privileged) {
                findings.push(PluginFinding {
                    rule: "escalation".into(),
                    path: p.into(),
                    line,
                    message: "runs pkexec without an exact match in capabilities.privileged (R6)"
                        .into(),
                });
            }
        }
        if pipe_shell.is_match(code) {
            findings.push(PluginFinding {
                rule: "pipe-shell".into(),
                path: p.into(),
                line,
                message: "downloads and pipes code into a shell (R7)".into(),
            });
        }
        if qml_like {
            audit_import_with(p, line, code, opts, findings);
        }
        audit_config_write(p, line, code, findings);
        if qml_like {
            for name in extract_commands(code) {
                if !command_allowed(&name, &am.commands) {
                    findings.push(PluginFinding {
                        rule: "undeclared-command".into(),
                        path: p.into(),
                        line,
                        message: format!(
                            "runs {name:?}, not in bin/, dependencies.commands, or the allowlist (R6)"
                        ),
                    });
                }
            }
        }
        for caps in host_re.captures_iter(code) {
            let host = strip_port(&caps[1]);
            if !host.is_empty() && !host_allowed(&host, &am.network) {
                findings.push(PluginFinding {
                    rule: "undeclared-host".into(),
                    path: p.into(),
                    line,
                    message: format!(
                        "contacts {host:?}, not listed in capabilities.network (R7)"
                    ),
                });
            }
        }
        if is_dynamic_shell(code) {
            findings.push(PluginFinding {
                rule: "dynamic-shell".into(),
                path: p.into(),
                line,
                message: "sh/bash -c with a built-up argument invites injection (R9)".into(),
            });
        }
        if outside.is_match(code) {
            findings.push(PluginFinding {
                rule: "outside-write".into(),
                path: p.into(),
                line,
                message: "writes outside the plugin state dir (R8)".into(),
            });
        }
    }
}

fn audit_import_with(
    p: &str,
    line: i32,
    code: &str,
    opts: AuditOptions,
    findings: &mut Vec<PluginFinding>,
) {
    let allow_ui = opts.allow_ui_imports || p.starts_with("hub/");
    let import_shell = Regex::new(r"^\s*import\s+shell\.").unwrap();
    let import_kit = Regex::new(
        r"^\s*import\s+(qs(?:\.[A-Za-z]+)*|[A-Z][A-Za-z]*\.PluginKit(?:\.Singletons)?)\b",
    )
    .unwrap();
    let import_rel = Regex::new(r#"^\s*import\s+"(\.\./[^"]*)""#).unwrap();
    let import_named = Regex::new(r"^\s*import\s+([A-Za-z_][A-Za-z0-9_.]*)\b").unwrap();
    if import_shell.is_match(code) {
        let want = if allow_ui { "qs.Ui" } else { "qs.PluginKit" };
        findings.push(PluginFinding {
            rule: "internal-import".into(),
            path: p.into(),
            line,
            message: format!("imports shell internals; only {want} is allowed (R4)"),
        });
        return;
    }
    if let Some(caps) = import_kit.captures(code) {
        let module = &caps[1];
        if allow_ui && (module == "qs.Ui" || module == "qs.Ui.Singletons") {
            // ok
        } else if !allow_ui && (module == "qs.PluginKit" || module == "qs.PluginKit.Singletons") {
            // ok
        } else if !module.starts_with("qs.") {
            let fixed = format!("qs.{}", module.split_once('.').map(|(_, r)| r).unwrap_or(module));
            findings.push(PluginFinding {
                rule: "internal-import".into(),
                path: p.into(),
                line,
                message: format!("{module} was renamed: use `import {fixed}` (R4)"),
            });
        } else {
            let want = if allow_ui { "qs.Ui" } else { "qs.PluginKit" };
            findings.push(PluginFinding {
                rule: "internal-import".into(),
                path: p.into(),
                line,
                message: format!("imports shell internals ({module}); only {want} is allowed (R4)"),
            });
        }
        return;
    }
    if let Some(caps) = import_rel.captures(code) {
        if import_escapes(p, &caps[1]) {
            findings.push(PluginFinding {
                rule: "internal-import".into(),
                path: p.into(),
                line,
                message: "a relative import climbs out of the folder (R4)".into(),
            });
            return;
        }
    }
    if opts.strict_imports {
        if let Some(caps) = import_named.captures(code) {
            let module = &caps[1];
            if module != "QtQuick"
                && !module.starts_with("QtQuick.")
                && module != "Quickshell"
                && !module.starts_with("Quickshell.")
                && module != "qs.Ui"
                && module != "qs.Ui.Singletons"
            {
                findings.push(PluginFinding {
                    rule: "internal-import".into(),
                    path: p.into(),
                    line,
                    message: format!(
                        "disallowed import {module:?}; pages may only import qs.Ui, QtQuick, or Quickshell"
                    ),
                });
            }
        }
    }
}

fn classify(p: &str, content: &[u8]) -> &'static str {
    let ext = Path::new(p)
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    match ext.as_str() {
        "qml" => "qml",
        "js" | "mjs" => "js",
        "sh" | "bash" | "zsh" => "sh",
        "json" => "json",
        "md" | "markdown" => "md",
        _ => {
            if content.starts_with(b"#!") {
                let first = content.split(|b| *b == b'\n').next().unwrap_or(content);
                if first.windows(2).any(|w| w == b"sh") {
                    return "sh";
                }
            }
            "other"
        }
    }
}

fn has_binary_magic(b: &[u8]) -> bool {
    if b.len() < 4 {
        return false;
    }
    if b.starts_with(&[0x7f, b'E', b'L', b'F']) {
        return true;
    }
    const MAGICS: &[[u8; 4]] = &[
        [0xFE, 0xED, 0xFA, 0xCE],
        [0xFE, 0xED, 0xFA, 0xCF],
        [0xCE, 0xFA, 0xED, 0xFE],
        [0xCF, 0xFA, 0xED, 0xFE],
        [0xCA, 0xFE, 0xBA, 0xBE],
        [0xBE, 0xBA, 0xFE, 0xCA],
    ];
    MAGICS.iter().any(|m| b.starts_with(m))
}

fn code_text(raw_lines: &[String], class: &str) -> Vec<String> {
    if class == "sh" {
        return raw_lines.iter().map(|l| strip_shell_comment(l)).collect();
    }
    let mut out = Vec::new();
    let mut in_block = false;
    for line in raw_lines {
        let (stripped, next) = strip_c_line(line, in_block);
        out.push(stripped);
        in_block = next;
    }
    out
}

fn strip_shell_comment(line: &str) -> String {
    let bytes = line.as_bytes();
    let mut out = String::new();
    let mut quote = 0u8;
    let mut prev_space = true;
    let mut i = 0;
    while i < bytes.len() {
        let c = bytes[i];
        if quote != 0 {
            out.push(c as char);
            if c == quote {
                quote = 0;
            }
            prev_space = false;
        } else if c == b'\'' || c == b'"' {
            quote = c;
            out.push(c as char);
            prev_space = false;
        } else if c == b'#' && prev_space {
            out.push_str(&" ".repeat(bytes.len() - i));
            return out;
        } else {
            out.push(c as char);
            prev_space = c == b' ' || c == b'\t';
        }
        i += 1;
    }
    out
}

fn strip_c_line(line: &str, mut in_block: bool) -> (String, bool) {
    let bytes = line.as_bytes();
    let mut out = String::new();
    let mut quote = 0u8;
    let mut i = 0;
    while i < bytes.len() {
        let c = bytes[i];
        if in_block {
            if c == b'*' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
                out.push_str("  ");
                i += 1;
                in_block = false;
            } else {
                out.push(' ');
            }
        } else if quote != 0 {
            out.push(c as char);
            if c == b'\\' && i + 1 < bytes.len() {
                i += 1;
                out.push(bytes[i] as char);
            } else if c == quote {
                quote = 0;
            }
        } else if c == b'"' || c == b'\'' || c == b'`' {
            quote = c;
            out.push(c as char);
        } else if c == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
            out.push_str(&" ".repeat(bytes.len() - i));
            return (out, false);
        } else if c == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'*' {
            out.push_str("  ");
            i += 1;
            in_block = true;
        } else {
            out.push(c as char);
        }
        i += 1;
    }
    (out, in_block)
}

fn pkexec_allowed(from_pkexec: &str, privileged: &[String]) -> bool {
    let normal = normalize_cmd(from_pkexec);
    privileged.iter().any(|declared| {
        let declared = normalize_cmd(declared);
        !declared.is_empty() && normal.starts_with(&declared)
    })
}

fn normalize_cmd(s: &str) -> String {
    let punct = Regex::new(r#"["'\[\](),+]"#).unwrap();
    punct
        .replace_all(s, " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn audit_config_write(p: &str, line: i32, code: &str, findings: &mut Vec<PluginFinding>) {
    let mut add = |msg: String| {
        findings.push(PluginFinding {
            rule: "config-write".into(),
            path: p.into(),
            line,
            message: msg,
        });
    };
    if code.contains("shell.json") {
        add("references shell.json; settings go through pluginApi.saveSetting (R5)".into());
    }
    if code.contains("plugins.json") && !code.contains("toren-plugins-place") {
        add("references plugins.json; settings go through pluginApi.saveSetting (R5)".into());
    }
    if code.contains("~/.ssh") {
        add("touches ~/.ssh; write only under stateDir (R8)".into());
    }
    if code.contains("/etc/") {
        add("writes under /etc; write only under stateDir (R8)".into());
    }
    for rc in [".bashrc", ".zshrc", "config.fish"] {
        if code.contains(rc) {
            add(format!(
                "touches a shell rc file ({rc}); write only under stateDir (R8)"
            ));
            break;
        }
    }
}

fn extract_commands(code: &str) -> Vec<String> {
    let cmd_array = Regex::new(r"command\s*:\s*\[\s*([^,\]\n]+)").unwrap();
    let exec_detached = Regex::new(r"execDetached\s*\(\s*\[\s*([^,\]\n]+)").unwrap();
    let mut names = Vec::new();
    for re in [&cmd_array, &exec_detached] {
        for caps in re.captures_iter(code) {
            let first = caps[1].trim();
            if first.contains("pluginDir") {
                continue;
            }
            let Some(value) = unquote(first) else { continue };
            if value.is_empty() {
                continue;
            }
            if value.starts_with("bin/") || value.starts_with("./bin/") {
                continue;
            }
            let name = Path::new(&value)
                .file_name()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or(value);
            names.push(name);
        }
    }
    names
}

fn unquote(s: &str) -> Option<String> {
    let s = s.trim();
    let bytes = s.as_bytes();
    if bytes.len() >= 2 && (bytes[0] == b'"' || bytes[0] == b'\'') {
        let quote = bytes[0];
        if let Some(end) = s[1..].find(quote as char) {
            return Some(s[1..1 + end].to_string());
        }
    }
    None
}

fn command_allowed(name: &str, deps: &[String]) -> bool {
    COMMAND_ALLOWLIST.contains(&name) || deps.iter().any(|d| d == name)
}

fn strip_port(host: &str) -> String {
    host.split(':').next().unwrap_or(host).to_string()
}

fn host_allowed(host: &str, network: &[String]) -> bool {
    let host = host.to_ascii_lowercase();
    network
        .iter()
        .any(|d| d.trim().eq_ignore_ascii_case(&host))
}

fn is_dynamic_shell(code: &str) -> bool {
    let array = Regex::new(r#"["'](?:sh|bash)["']\s*,\s*["']-c["']\s*,\s*([^\]\)]+)"#).unwrap();
    let inline = Regex::new(r"\b(?:sh|bash)\s+-c\b(.*)").unwrap();
    for caps in array.captures_iter(code) {
        let arg = caps[1].trim().trim_end_matches([' ', ')', ']']);
        if !is_single_string_literal(arg) {
            return true;
        }
    }
    if let Some(caps) = inline.captures(code) {
        if caps[1].contains('+') {
            return true;
        }
    }
    false
}

fn is_single_string_literal(s: &str) -> bool {
    let s = s.trim();
    if s.len() < 2 {
        return false;
    }
    let bytes = s.as_bytes();
    let quote = bytes[0];
    if quote != b'"' && quote != b'\'' {
        return false;
    }
    if bytes[bytes.len() - 1] != quote {
        return false;
    }
    !s[1..s.len() - 1].contains(quote as char)
}

fn import_escapes(file_path: &str, imp: &str) -> bool {
    let dir = Path::new(file_path)
        .parent()
        .unwrap_or(Path::new("."))
        .to_string_lossy()
        .replace('\\', "/");
    let joined = format!("{dir}/{imp}");
    let mut parts = Vec::new();
    for part in joined.split('/') {
        if part.is_empty() || part == "." {
            continue;
        }
        if part == ".." {
            if parts.pop().is_none() {
                return true;
            }
        } else {
            parts.push(part);
        }
    }
    false
}

pub fn plugin_print_audit(w: &mut dyn Write, result: &PluginAuditResult, as_json: bool) {
    if as_json {
        if let Ok(body) = serde_json::to_string(result) {
            let _ = writeln!(w, "{body}");
        }
        return;
    }
    for finding in &result.blocking {
        let _ = writeln!(
            w,
            "{}  {}:{}  {}",
            finding.rule, finding.path, finding.line, finding.message
        );
    }
    for finding in &result.warnings {
        let _ = writeln!(
            w,
            "{}  {}:{}  {}",
            finding.rule, finding.path, finding.line, finding.message
        );
    }
    let _ = writeln!(
        w,
        "{} blocking, {} warnings",
        result.blocking.len(),
        result.warnings.len()
    );
}

pub fn plugin_rule_blocks(result: &PluginAuditResult, rule: &str) -> bool {
    result.blocking.iter().any(|f| f.rule == rule)
}

pub fn plugin_has_rule(result: &PluginAuditResult, rule: &str) -> bool {
    result
        .blocking
        .iter()
        .chain(result.warnings.iter())
        .any(|f| f.rule == rule)
}
