//! Checks the shell's source without running it.

use crate::binds::{check_binds, read_compositor_config};
use crate::inherited::{is_vendored, OVERLAY_FILES};
use crate::path::{base as path_base, join as path_join, rel as path_rel};
use quick_xml::events::{BytesStart, Event};
use quick_xml::Reader;
use regex::Regex;
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::fs;
use std::path::Path;
use std::sync::LazyLock;

/// Finding is one problem with the shell's source.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Finding {
    /// Rule is the check that failed, so a report groups by cause rather than
    /// listing the same fault once per file.
    pub rule: String,
    /// Path is the file it is in.
    pub path: String,
    /// Detail says what is wrong.
    pub detail: String,
}

impl fmt::Display for Finding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}: {}", self.path, self.rule, self.detail)
    }
}

/// Env is what the checks read.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Env {
    /// Root prefixes every path, so the whole surface runs against a fixture.
    pub root: String,
    /// Dir is the shell's source directory, without Root.
    pub dir: String,
    /// EntryPoint is the file `quickshell -p` is expected to find.
    pub entry_point: String,
    /// OwnsSettings says this tree is the one that reads GSettings.
    pub owns_settings: bool,
    /// SchemaDir is where the tree's .gschema.xml files live, without Root.
    pub schema_dir: String,
    /// HyprlandConfig is the compositor's configuration, relative to Root.
    pub hyprland_config: String,
    /// BindsCatalogue is the keybinding catalogue, relative to Root.
    pub binds_catalogue: String,
}

impl Env {
    pub(crate) fn path(&self, relative: &str) -> String {
        path_join(&[&self.root, &self.dir, relative])
    }

    fn schema_dir_name(&self) -> &str {
        if self.schema_dir.is_empty() {
            &self.dir
        } else {
            &self.schema_dir
        }
    }

    fn schema_path(&self, relative: &str) -> String {
        path_join(&[&self.root, self.schema_dir_name(), relative])
    }
}

/// Schema is the parsed form of a gschema file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Schema {
    /// ID is the schema id, e.g. org.toren.shell.
    pub id: String,
    /// Keys are the key names, in file order.
    pub keys: Vec<String>,
    /// Enums are the enum ids declared in the file.
    pub enums: Vec<String>,
    /// KeyTypes maps a key name to its type, or for an enum-typed key to the enum
    /// id.
    pub key_types: HashMap<String, String>,
}

/// ParseSchema reads a gschema file.
pub fn parse_schema_file(path: &str) -> Result<Schema, String> {
    let data = fs::read(path).map_err(|err| err.to_string())?;
    parse_schema_bytes(&data)
}

#[derive(Default)]
struct RawKey {
    name: String,
    type_name: String,
    enum_name: String,
}

#[derive(Default)]
struct RawSchema {
    id: String,
    keys: Vec<RawKey>,
}

fn xml_error(error: impl fmt::Display) -> String {
    format!("not well-formed XML: {error}")
}

fn local_name(name: quick_xml::name::QName<'_>) -> String {
    String::from_utf8_lossy(name.local_name().as_ref()).into_owned()
}

fn xml_attribute(start: &BytesStart<'_>, wanted: &[u8]) -> Result<Option<String>, String> {
    for attribute in start.attributes() {
        let attribute = attribute.map_err(xml_error)?;
        if attribute.key.local_name().as_ref() == wanted {
            let value = attribute.unescape_value().map_err(xml_error)?;
            return Ok(Some(value.into_owned()));
        }
    }
    Ok(None)
}

fn parse_key_xml(start: &BytesStart<'_>) -> Result<RawKey, String> {
    Ok(RawKey {
        name: xml_attribute(start, b"name")?.unwrap_or_default(),
        type_name: xml_attribute(start, b"type")?.unwrap_or_default(),
        enum_name: xml_attribute(start, b"enum")?.unwrap_or_default(),
    })
}

pub(crate) fn parse_schema_bytes(data: &[u8]) -> Result<Schema, String> {
    let mut reader = Reader::from_reader(data);
    reader.config_mut().trim_text(false);

    let mut buffer = Vec::new();
    let mut stack: Vec<String> = Vec::new();
    let mut raw_schemas: Vec<RawSchema> = Vec::new();
    let mut raw_enums: Vec<String> = Vec::new();
    let mut current_schema: Option<RawSchema> = None;

    loop {
        let event = reader.read_event_into(&mut buffer).map_err(xml_error)?;
        match event {
            Event::Start(ref start) => {
                let name = local_name(start.name());
                stack.push(name.clone());
                let depth = stack.len();
                match (depth, name.as_str()) {
                    (2, "schema") => {
                        current_schema = Some(RawSchema {
                            id: xml_attribute(start, b"id")?.unwrap_or_default(),
                            keys: Vec::new(),
                        });
                    }
                    (2, "enum") => {
                        raw_enums.push(xml_attribute(start, b"id")?.unwrap_or_default());
                    }
                    (3, "key") => {
                        if let Some(schema) = current_schema.as_mut() {
                            schema.keys.push(parse_key_xml(start)?);
                        }
                    }
                    _ => {}
                }
            }
            Event::Empty(ref start) => {
                let name = local_name(start.name());
                let depth = stack.len() + 1;
                match (depth, name.as_str()) {
                    (2, "schema") => {
                        raw_schemas.push(RawSchema {
                            id: xml_attribute(start, b"id")?.unwrap_or_default(),
                            keys: Vec::new(),
                        });
                    }
                    (2, "enum") => {
                        raw_enums.push(xml_attribute(start, b"id")?.unwrap_or_default());
                    }
                    (3, "key") => {
                        if let Some(schema) = current_schema.as_mut() {
                            schema.keys.push(parse_key_xml(start)?);
                        }
                    }
                    _ => {}
                }
            }
            Event::End(ref end) => {
                let name = local_name(end.name());
                let depth = stack.len();
                if depth == 2 && name == "schema" {
                    if let Some(schema) = current_schema.take() {
                        raw_schemas.push(schema);
                    }
                }
                match stack.pop() {
                    Some(open) if open == name => {}
                    _ => return Err(xml_error(format!("mismatched end tag: {name}"))),
                }
            }
            Event::Eof => break,
            _ => {}
        }
        buffer.clear();
    }

    if !stack.is_empty() {
        return Err(xml_error("unexpected EOF"));
    }

    let mut schema = Schema {
        id: String::new(),
        keys: Vec::new(),
        enums: raw_enums,
        key_types: HashMap::new(),
    };
    for raw in raw_schemas {
        schema.id = raw.id;
        for key in raw.keys {
            schema.keys.push(key.name.clone());
            if !key.enum_name.is_empty() {
                schema.key_types.insert(key.name, key.enum_name);
            } else if !key.type_name.is_empty() {
                schema.key_types.insert(key.name, key.type_name);
            }
        }
    }
    Ok(schema)
}

/// stripComments removes QML comments from a line of source.
pub(crate) fn strip_comments(line: &str) -> String {
    let bytes = line.as_bytes();
    let mut out = String::new();
    let mut quote: Option<char> = None;
    let mut escaped = false;

    for (i, r) in line.char_indices() {
        if escaped {
            escaped = false;
        } else if r == '\\' && quote.is_some() {
            escaped = true;
        } else if quote.is_some() {
            if Some(r) == quote {
                quote = None;
            }
        } else if r == '"' || r == '\'' {
            quote = Some(r);
        } else if r == '/' && i + 1 < line.len() && bytes[i + 1] == b'/' {
            return out;
        } else if r == '/' && i + 1 < line.len() && bytes[i + 1] == b'*' {
            return out;
        }
        out.push(r);
    }
    out
}

/// source returns a file's code with comments removed.
fn source(env: &Env, relative: &str) -> Result<String, std::io::Error> {
    let body = fs::read_to_string(env.path(relative))?;
    let lines: Vec<String> = body.split('\n').map(strip_comments).collect();
    Ok(lines.join("\n"))
}

static CATALOGUE_ENTRY: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#""([A-Za-z0-9_-]+)"\s*:\s*"([A-Za-z0-9_-]+)""#).expect("catalogue entry")
});

static SETTINGS_READ: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\b([A-Za-z_][A-Za-z0-9_]*)\.([A-Za-z][A-Za-z0-9-]*)\b")
        .expect("settings read")
});

/// Check runs every check that does not need a QML engine, and returns what it
/// found.
pub fn check(env: &Env) -> Vec<Finding> {
    let mut findings = Vec::new();

    let files = match qml_files(env) {
        Ok(files) => files,
        Err(_) => Vec::new(),
    };

    if files.is_empty() {
        return vec![Finding {
            rule: "entry point".to_string(),
            path: env.path(&env.entry_point),
            detail: "no QML files found; the window would start and immediately exit".to_string(),
        }];
    }

    let (own, _vendored) = partition(&files);

    findings.extend(check_entry_point(env, &own));

    if env.owns_settings {
        let (schemas, schema_findings) = load_schemas(env);
        let declared: HashSet<String> = schemas.keys().cloned().collect();
        findings.extend(schema_findings);
        findings.extend(check_schema_ids(env, &own, &declared));
        findings.extend(check_catalogue(env, &own));
        findings.extend(check_settings_reads(env, &own, &schemas));
        findings.extend(check_unused_wrapper_properties(env, &own));
        findings.extend(check_glyphs(env, &own));
        findings.extend(check_property_assignments(env, &own));
    }

    findings.extend(check_commands(env, &own));
    findings.extend(check_hardcoded_colours(env, &own));
    findings.extend(check_imports(env, &own));
    findings.extend(check_boundaries(env, &own));
    findings.extend(check_ipc_targets(env, &own));
    findings.extend(check_ipc_functions(env, &own));
    findings.extend(check_binds(env));

    findings.sort_by(|a, b| {
        a.path
            .cmp(&b.path)
            .then_with(|| a.rule.cmp(&b.rule))
    });
    findings
}

/// partition splits the tree's files into the ones Toren owns and the ones
/// the vendored upstream tree holds.
fn partition(files: &[String]) -> (Vec<String>, Vec<String>) {
    let mut own = Vec::new();
    let mut vendored = Vec::new();
    for file in files {
        if is_vendored(file) {
            vendored.push(file.clone());
        } else {
            own.push(file.clone());
        }
    }
    (own, vendored)
}

static IPC_TARGET_PATTERN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"target:\s*"([^"]+)""#).expect("ipc target pattern"));

static IPC_CALL_PATTERN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"\bipc\b.*?\bcall\s+([A-Za-z0-9_.-]+)\s+([A-Za-z0-9_]+)(?:\s+([A-Za-z0-9_.-]+))?",
    )
    .expect("ipc call pattern")
});

pub(crate) fn ipc_call_pattern() -> &'static Regex {
    &IPC_CALL_PATTERN
}

/// checkIPCTargets checks the compositor's keybinds against the shell's IPC
/// surface.
pub(crate) fn check_ipc_targets(env: &Env, files: &[String]) -> Vec<Finding> {
    if env.hyprland_config.is_empty() {
        return Vec::new();
    }

    let mut registered: HashSet<String> = HashSet::new();
    for file in files {
        let Ok(data) = fs::read_to_string(env.path(file)) else {
            continue;
        };
        if !data.contains("IpcHandler") {
            continue;
        }
        for captures in IPC_TARGET_PATTERN.captures_iter(&data) {
            if let Some(target) = captures.get(1) {
                registered.insert(target.as_str().to_string());
            }
        }
    }

    let config_path = path_join(&[&env.root, &env.hyprland_config]);
    let Ok(data) = read_compositor_config(&config_path) else {
        return Vec::new();
    };

    let mut findings = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for captures in IPC_CALL_PATTERN.captures_iter(&data) {
        let Some(target_match) = captures.get(1) else {
            continue;
        };
        let target = target_match.as_str();
        if registered.contains(target) || seen.contains(target) {
            continue;
        }
        seen.insert(target.to_string());
        findings.push(Finding {
            rule: "ipc target".to_string(),
            path: config_path.clone(),
            detail: format!(
                "the compositor calls the IPC target \"{target}\", and the shell does not register it; the keybind would run and do nothing"
            ),
        });
    }
    findings
}

static IPC_HANDLER: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\bIpcHandler\s*\{" ).expect("ipc handler"));
static IPC_FUNCTION: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\bfunction\s+([A-Za-z_][A-Za-z0-9_]*)\s*\(").expect("ipc function")
});

/// ipcFunctions returns the functions the shell's IPC handler defines.
fn ipc_functions(env: &Env, files: &[String]) -> HashSet<String> {
    let mut functions = HashSet::new();
    for file in files {
        let Ok(body) = source(env, file) else {
            continue;
        };
        for block in ipc_blocks(&body) {
            for captures in IPC_FUNCTION.captures_iter(&block) {
                if let Some(name) = captures.get(1) {
                    functions.insert(name.as_str().to_string());
                }
            }
        }
    }
    functions
}

/// ipcBlocks returns the bodies of the shell's IPC handlers.
fn ipc_blocks(body: &str) -> Vec<String> {
    let mut blocks = Vec::new();
    for match_ in IPC_HANDLER.find_iter(body) {
        let open = match_.end() - 1;
        let Some(end) = brace_end(body, open) else {
            continue;
        };
        blocks.push(body[open..end].to_string());
    }
    blocks
}

/// checkIPCFunctions checks the compositor's calls against the shell's own
/// surface.
pub(crate) fn check_ipc_functions(env: &Env, files: &[String]) -> Vec<Finding> {
    if env.hyprland_config.is_empty() {
        return Vec::new();
    }

    let config_path = path_join(&[&env.root, &env.hyprland_config]);
    let Ok(data) = read_compositor_config(&config_path) else {
        return Vec::new();
    };

    let functions = ipc_functions(env, files);
    if functions.is_empty() {
        return Vec::new();
    }

    let mut findings = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for captures in IPC_CALL_PATTERN.captures_iter(&data) {
        let Some(name_match) = captures.get(2) else {
            continue;
        };
        let name = name_match.as_str();
        if name.is_empty() || functions.contains(name) || seen.contains(name) {
            continue;
        }
        seen.insert(name.to_string());
        findings.push(Finding {
            rule: "ipc function".to_string(),
            path: config_path.clone(),
            detail: format!(
                "the compositor calls the shell's {name:?}, and the shell's IpcHandler does not define it; the keybind would run and do nothing"
            ),
        });
    }
    findings
}

pub(crate) fn qml_files(env: &Env) -> Result<Vec<String>, std::io::Error> {
    let root = env.path(".");
    let mut files = Vec::new();
    walk_qml(Path::new(&root), &root, &mut files)?;
    Ok(files)
}

fn walk_qml(
    directory: &Path,
    root: &str,
    files: &mut Vec<String>,
) -> Result<(), std::io::Error> {
    let mut entries: Vec<fs::DirEntry> = fs::read_dir(directory)?.collect::<Result<_, _>>()?;
    entries.sort_by_key(|entry| entry.file_name());
    for entry in entries {
        let path = entry.path();
        let file_type = entry.file_type()?;
        if file_type.is_dir() {
            walk_qml(&path, root, files)?;
        } else {
            let path_string = path.to_string_lossy().into_owned();
            if path_string.ends_with(".qml") {
                let relative = path_rel(root, &path_string);
                files.push(relative);
            }
        }
    }
    Ok(())
}

/// torenSchemaPrefix is the id prefix Toren owns.
pub const TOREN_SCHEMA_PREFIX: &str = "org.toren.";

/// loadSchemas parses the schema files the tree owns, keyed by the id they
/// declare.
fn load_schemas(env: &Env) -> (HashMap<String, Schema>, Vec<Finding>) {
    let dir = env.schema_dir_name().to_string();
    let entries = match fs::read_dir(path_join(&[&env.root, env.schema_dir_name()])) {
        Ok(entries) => entries,
        Err(_) => {
            return (
                HashMap::new(),
                vec![Finding {
                    rule: "schema".to_string(),
                    path: path_join(&[&env.root, &dir]),
                    detail: "no such directory; schema keys cannot be checked".to_string(),
                }],
            )
        }
    };

    let mut entries: Vec<fs::DirEntry> = entries.flatten().collect();
    entries.sort_by_key(|entry| entry.file_name());

    let mut schemas: HashMap<String, Schema> = HashMap::new();
    let mut findings = Vec::new();
    let mut found = 0usize;

    for entry in entries {
        let name = entry.file_name().to_string_lossy().into_owned();
        let is_dir = entry.file_type().map(|kind| kind.is_dir()).unwrap_or(false);
        if is_dir || !name.ends_with(".gschema.xml") {
            continue;
        }
        if !name.starts_with(TOREN_SCHEMA_PREFIX) {
            continue;
        }
        let path = env.schema_path(&name);
        let schema = match parse_schema_file(&path) {
            Ok(schema) => schema,
            Err(err) => {
                findings.push(Finding {
                    rule: "schema".to_string(),
                    path,
                    detail: err,
                });
                continue;
            }
        };
        if schema.id.is_empty() {
            findings.push(Finding {
                rule: "schema".to_string(),
                path,
                detail: "declares no schema id".to_string(),
            });
            continue;
        }
        if let Some(previous) = schemas.get(&schema.id) {
            findings.push(Finding {
                rule: "schema".to_string(),
                path,
                detail: format!(
                    "redeclares id {:?}, which declares {} key(s); a schema id may only be defined once",
                    schema.id,
                    previous.keys.len()
                ),
            });
            continue;
        }

        found += 1;
        let mut seen: HashSet<String> = HashSet::new();
        for key in &schema.keys {
            if !seen.insert(key.clone()) {
                findings.push(Finding {
                    rule: "schema".to_string(),
                    path: path.clone(),
                    detail: format!("key {key:?} is declared twice"),
                });
            }
        }
        schemas.insert(schema.id.clone(), schema);
    }

    if found == 0 {
        findings.push(Finding {
            rule: "schema".to_string(),
            path: path_join(&[&env.root, &dir]),
            detail: "contains no org.toren.*.gschema.xml, so no Toren key can be checked".to_string(),
        });
    }
    (schemas, findings)
}

static SCHEMA_ID: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"schemaId\s*:\s*"([A-Za-z0-9_.-]+)""#).expect("schema id")
});

/// checkSchemaIds asserts that every schema the QML names has a schema file in
/// the tree.
fn check_schema_ids(env: &Env, files: &[String], declared: &HashSet<String>) -> Vec<Finding> {
    let mut findings = Vec::new();

    for file in files {
        let Ok(body) = source(env, file) else {
            continue;
        };
        for captures in SCHEMA_ID.captures_iter(&body) {
            let Some(schema_match) = captures.get(1) else {
                continue;
            };
            let schema = schema_match.as_str();
            if declared.contains(schema) {
                continue;
            }
            findings.push(Finding {
                rule: "schema id".to_string(),
                path: env.path(file),
                detail: format!(
                    "binds schemaId {schema:?}, and no .gschema.xml in the tree declares it; every read off that Settings object will be undefined"
                ),
            });
        }
    }
    findings
}

/// checkEntryPoint asserts that shell.qml exists, because `quickshell -p` is
/// pointed at the directory and not at a file.
fn check_entry_point(env: &Env, files: &[String]) -> Vec<Finding> {
    for file in files {
        if file == &env.entry_point {
            return Vec::new();
        }
    }
    vec![Finding {
        rule: "entry point".to_string(),
        path: env.path(&env.entry_point),
        detail: "missing; `quickshell -p` names the directory, and nothing names the file inside it"
            .to_string(),
    }]
}

/// checkCatalogue asserts that every widget name in the bar's catalogue maps to a
/// QML file that exists.
fn check_catalogue(env: &Env, files: &[String]) -> Vec<Finding> {
    let present: HashSet<String> = files.iter().cloned().collect();

    let mut findings = Vec::new();
    for file in files {
        if path_base(file) != "Bar.qml" {
            continue;
        }
        let Ok(body) = source(env, file) else {
            continue;
        };
        for captures in CATALOGUE_ENTRY.captures_iter(&body) {
            let name = captures.get(1).map(|m| m.as_str()).unwrap_or("");
            let widget = captures.get(2).map(|m| m.as_str()).unwrap_or("");
            let target = format!("Widgets/{widget}.qml");
            if !present.contains(&target) {
                findings.push(Finding {
                    rule: "widget catalogue".to_string(),
                    path: env.path(file),
                    detail: format!(
                        "catalogue entry {name:?} maps to {target}, which does not exist"
                    ),
                });
            }
        }
    }
    findings
}

/// normalise folds a name so that a schema key and the QML property standing in
/// for it compare equal.
pub(crate) fn normalise(name: &str) -> String {
    name.replace('-', "").to_lowercase()
}

/// checkSettingsReads splits the settings check in two.
fn check_settings_reads(
    env: &Env,
    files: &[String],
    schemas: &HashMap<String, Schema>,
) -> Vec<Finding> {
    let wrapper = wrapper_properties(env, files);

    let mut reachable = String::new();
    for file in files {
        if file == "Config.qml" {
            if let Ok(body) = source(env, file) {
                reachable.push_str(&body);
            }
        }
    }
    let lowered = reachable.to_lowercase();

    let mut ids: Vec<String> = schemas.keys().cloned().collect();
    ids.sort();

    let mut findings = Vec::new();
    for id in ids {
        let schema = &schemas[&id];
        let object = wrapper_object(&id);

        for key in &schema.keys {
            let needle = format!("{}.{}", object, normalise(key));
            if !lowered.contains(&needle) {
                findings.push(Finding {
                    rule: "settings unreachable".to_string(),
                    path: env.path("Config.qml"),
                    detail: format!(
                        "{id} declares {key:?}, and Config.qml never reads it, so no surface can reach it"
                    ),
                });
            }
        }
    }

    for file in files {
        if path_base(file) == "Config.qml" {
            continue;
        }
        if file == "shot.qml" || file == "wallpaper-ui.qml" {
            continue;
        }
        let Ok(body) = source(env, file) else {
            continue;
        };
        for captures in SETTINGS_READ.captures_iter(&body) {
            let object = captures.get(1).map(|m| m.as_str()).unwrap_or("");
            let key = captures.get(2).map(|m| m.as_str()).unwrap_or("");
            if !object.eq_ignore_ascii_case("config") {
                continue;
            }
            if wrapper.contains(key) {
                continue;
            }
            findings.push(Finding {
                rule: "settings read".to_string(),
                path: env.path(file),
                detail: format!(
                    "reads config.{key}, which Config.qml does not declare; in QML that is undefined rather than an error"
                ),
            });
        }
    }
    findings
}

/// wrapperObject is the property name Config.qml reads a schema off: the last
/// label of the schema id.
pub(crate) fn wrapper_object(schema_id: &str) -> String {
    schema_id
        .split('.')
        .last()
        .unwrap_or("")
        .to_string()
}

static WRAPPER_PATTERNS: LazyLock<Vec<Regex>> = LazyLock::new(|| {
    vec![
        Regex::new(r"(?:readonly\s+)?property\s+[A-Za-z0-9_]+\s+([A-Za-z_][A-Za-z0-9_]*)\s*:")
            .expect("wrapper property"),
        Regex::new(r"\bfunction\s+([A-Za-z_][A-Za-z0-9_]*)\s*\(").expect("wrapper function"),
    ]
});

/// wrapperProperties collects the property names Config.qml declares.
fn wrapper_properties(env: &Env, files: &[String]) -> HashSet<String> {
    let mut wrapper = HashSet::new();
    for file in files {
        if file != "Config.qml" {
            continue;
        }
        let Ok(body) = source(env, file) else {
            continue;
        };
        for pattern in WRAPPER_PATTERNS.iter() {
            for captures in pattern.captures_iter(&body) {
                if let Some(name) = captures.get(1) {
                    wrapper.insert(name.as_str().to_string());
                }
            }
        }
    }
    wrapper
}

/// wrapperExempt are properties Config.qml owns for itself rather than as a
/// bridge to a setting.
pub(crate) const WRAPPER_EXEMPT: &[&str] = &["shell", "desktop", "locker", "colorScheme"];

static CONFIG_READ: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\bConfig\.([A-Za-z_][A-Za-z0-9_]*)").expect("config read")
});

/// checkUnusedWrapperProperties asserts that every property Config.qml
/// re-exports is read somewhere else.
fn check_unused_wrapper_properties(env: &Env, files: &[String]) -> Vec<Finding> {
    let declared = wrapper_properties(env, files);
    if declared.is_empty() {
        return Vec::new();
    }

    let mut used: HashSet<String> = HashSet::new();
    for file in files {
        if file == "Config.qml" {
            continue;
        }
        let Ok(body) = source(env, file) else {
            continue;
        };
        for captures in CONFIG_READ.captures_iter(&body) {
            if let Some(name) = captures.get(1) {
                used.insert(name.as_str().to_string());
            }
        }
    }

    for (path, _) in OVERLAY_FILES {
        let Ok(body) = source(env, path) else {
            continue;
        };
        for captures in CONFIG_READ.captures_iter(&body) {
            if let Some(name) = captures.get(1) {
                used.insert(name.as_str().to_string());
            }
        }
    }

    let mut names: Vec<String> = declared.into_iter().collect();
    names.sort();
    let mut findings = Vec::new();
    for name in names {
        if used.contains(&name) || WRAPPER_EXEMPT.contains(&name.as_str()) {
            continue;
        }
        findings.push(Finding {
            rule: "unused setting".to_string(),
            path: env.path("Config.qml"),
            detail: format!(
                "config.{name} is declared and read by nothing outside Config.qml; a setting nothing reads is a setting that does nothing"
            ),
        });
    }
    findings
}

static PRIVATE_USE_GLYPH: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"[\x{E000}-\x{F8FF}\x{F0000}-\x{FFFFD}\x{100000}-\x{10FFFD}]")
        .expect("private use glyph")
});

static DECLARED_GLYPH: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#""([A-Za-z0-9-]+)"\s*:\s*"(\S+?)""#).expect("declared glyph")
});

static ESCAPED_GLYPH: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^\\u([0-9A-Fa-f]{4,6})$").expect("escaped glyph")
});

static RAW_ESCAPE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[\x{E000}-\x{F8FF}]").expect("raw escape"));

/// iconFamilyRanges is the private use range each icon family actually draws in.
pub(crate) const ICON_FAMILY_RANGES: &[(&str, u32, u32)] = &[
    ("Font Awesome 4.7", 0xf000, 0xf2e0),
    ("PowerlineSymbols", 0xe0a0, 0xe0d4),
];

const GLYPH_MAP_FILE: &str = "Icons.qml";

static HEX_COLOUR: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r##""#[0-9a-fA-F]{6}""##).expect("hex colour"));

/// colourExemptions are the files allowed to name a colour, and why.
pub(crate) const COLOUR_EXEMPTIONS: &[(&str, &str)] = &[
    ("Theme.qml", "the theme itself"),
    (
        "screensaver.qml",
        "the idle curtain, which has to be black whatever the theme is",
    ),
];

static COMMAND_MAP: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?s)var commands = map\[string\]func\(args \[\]string\) int\{.*?\n\}")
        .expect("command map")
});
static COMMAND_KEY: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#""([a-z][a-z-]*)"\s*:"#).expect("command key"));
static TOREN_CALL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#""toren"\s*,\s*"([a-z][a-z-]*)""#).expect("toren call")
});
static OBJECT_ID: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\bid:\s*([A-Za-z_][A-Za-z0-9_]*)").expect("object id"));
static OBJECT_DECL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\b([A-Za-z_][A-Za-z0-9_]*)\s*\{[^{}]*\bid:\s*([A-Za-z_][A-Za-z0-9_]*)")
        .expect("object decl")
});
static PROPERTY_DECL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\bproperty\s+[A-Za-z_][A-Za-z0-9_]*\s+([A-Za-z_][A-Za-z0-9_]*)")
        .expect("property decl")
});
static READONLY_PROPERTY: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\breadonly\s+property\s+[A-Za-z_][A-Za-z0-9_]*\s+([A-Za-z_][A-Za-z0-9_]*)")
        .expect("readonly property")
});
static PROPERTY_ASSIGN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\b([A-Za-z_][A-Za-z0-9_]*)\.([A-Za-z_][A-Za-z0-9_]*)\s*=[^=]")
        .expect("property assign")
});

/// checkCommands reports a shell calling a subcommand the CLI does not have.
fn check_commands(env: &Env, files: &[String]) -> Vec<Finding> {
    let entry_path = path_join(&[&env.root, "desktop", "cmd", "toren", "main.go"]);
    let Ok(entry) = fs::read_to_string(&entry_path) else {
        return Vec::new();
    };

    let Some(block) = COMMAND_MAP.find(&entry) else {
        return Vec::new();
    };
    let block = block.as_str();

    let mut known: HashSet<String> = HashSet::new();
    for captures in COMMAND_KEY.captures_iter(block) {
        if let Some(name) = captures.get(1) {
            known.insert(name.as_str().to_string());
        }
    }
    if known.is_empty() {
        return Vec::new();
    }

    let mut findings = Vec::new();
    for file in files {
        let Ok(body) = source(env, file) else {
            continue;
        };
        for captures in TOREN_CALL.captures_iter(&body) {
            let Some(name_match) = captures.get(1) else {
                continue;
            };
            let name = name_match.as_str();
            if known.contains(name) {
                continue;
            }
            findings.push(Finding {
                rule: "unknown command".to_string(),
                path: env.path(file),
                detail: format!(
                    "runs `toren {name}`, which is not in the commands table in cmd/toren/main.go; the call would fail at runtime and the surface would silently stay empty"
                ),
            });
        }
    }
    findings
}

/// assignsToProperty reports whether a source assigns to a bare name.
pub(crate) fn assigns_to_property(body: &str, name: &str) -> bool {
    let pattern = format!(r"{}\s*=[^=]", regex::escape(name));
    let write = Regex::new(&pattern).expect("write regex");
    let bytes = body.as_bytes();
    for match_ in write.find_iter(body) {
        let start = match_.start();
        if start > 0 {
            let previous = bytes[start - 1];
            if previous == b'.'
                || previous == b'\''
                || previous == b'"'
                || is_word_byte(previous)
            {
                continue;
            }
        }
        if declares(&body[..start]) {
            continue;
        }
        return true;
    }
    false
}

/// declares reports whether the text before a name ends in a declaration.
fn declares(before: &str) -> bool {
    let trimmed = before.trim_end_matches([' ', '\t']);
    for keyword in ["const", "let", "var"] {
        if !trimmed.ends_with(keyword) {
            continue;
        }
        if trimmed.len() == keyword.len() {
            return true;
        }
        let previous = trimmed.as_bytes()[trimmed.len() - keyword.len() - 1];
        return !is_word_byte(previous);
    }
    false
}

/// isWordByte reports whether a byte is part of an identifier.
fn is_word_byte(byte: u8) -> bool {
    byte == b'_'
        || (b'a'..=b'z').contains(&byte)
        || (b'A'..=b'Z').contains(&byte)
        || (b'0'..=b'9').contains(&byte)
}

/// braceEnd is the index of the brace closing the one at open.
fn brace_end(body: &str, open: usize) -> Option<usize> {
    let mut depth = 0i32;
    let bytes = body.as_bytes();
    for (i, byte) in bytes.iter().enumerate().skip(open) {
        match byte {
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
    }
    None
}

/// frameworkProperties are standard writable properties provided by QML and
/// Quickshell window / item types.
const FRAMEWORK_PROPERTIES: &[&str] = &[
    "visible", "opacity", "enabled", "focus", "width", "height", "x", "y",
];

struct ObjectBlock {
    name: String,
    open: usize,
    end: usize,
}

#[derive(Default)]
struct ObjectProperties {
    read_only: HashSet<String>,
    writable: HashSet<String>,
}

/// checkPropertyAssignments reports two mistakes that QML turns into a broken
/// surface rather than an error anybody reads.
pub(crate) fn check_property_assignments(env: &Env, files: &[String]) -> Vec<Finding> {
    let mut findings = Vec::new();
    for file in files {
        let Ok(body) = source(env, file) else {
            continue;
        };

        let mut owned: HashSet<String> = HashSet::new();
        for captures in OBJECT_ID.captures_iter(&body) {
            if let Some(name) = captures.get(1) {
                owned.insert(name.as_str().to_string());
            }
        }
        if owned.is_empty() {
            continue;
        }

        let mut readonly: HashSet<String> = HashSet::new();
        for captures in READONLY_PROPERTY.captures_iter(&body) {
            if let Some(name) = captures.get(1) {
                readonly.insert(name.as_str().to_string());
            }
        }

        let mut objects: Vec<ObjectBlock> = Vec::new();
        for captures in OBJECT_DECL.captures_iter(&body) {
            let Some(type_match) = captures.get(1) else {
                continue;
            };
            let Some(name_match) = captures.get(2) else {
                continue;
            };
            let name = name_match.as_str().to_string();
            let span = &body[type_match.end()..name_match.start()];
            let Some(offset) = span.find('{') else {
                continue;
            };
            let open = type_match.end() + offset;
            let Some(end) = brace_end(&body, open) else {
                continue;
            };
            objects.push(ObjectBlock { name, open, end });
        }

        let owner = |position: usize| -> String {
            let mut name = String::new();
            let mut span = 0usize;
            for object in &objects {
                if position < object.open || position > object.end {
                    continue;
                }
                let length = object.end - object.open;
                if span == 0 || length < span {
                    name = object.name.clone();
                    span = length;
                }
            }
            name
        };

        let mut blocks: HashMap<String, ObjectProperties> = HashMap::new();
        for captures in READONLY_PROPERTY.captures_iter(&body) {
            let Some(match_) = captures.get(0) else {
                continue;
            };
            let name = owner(match_.start());
            if name.is_empty() {
                continue;
            }
            let property = captures.get(1).map(|m| m.as_str()).unwrap_or("");
            blocks
                .entry(name)
                .or_default()
                .read_only
                .insert(property.to_string());
        }
        for captures in PROPERTY_DECL.captures_iter(&body) {
            let Some(match_) = captures.get(0) else {
                continue;
            };
            let name = owner(match_.start());
            if name.is_empty() {
                continue;
            }
            let property = captures.get(1).map(|m| m.as_str()).unwrap_or("");
            let block = blocks.entry(name).or_default();
            if !block.read_only.contains(property) {
                block.writable.insert(property.to_string());
            }
        }

        let report = |findings: &mut Vec<Finding>, rule: &str, detail: String| {
            findings.push(Finding {
                rule: rule.to_string(),
                path: env.path(file),
                detail,
            });
        };

        for captures in PROPERTY_ASSIGN.captures_iter(&body) {
            let object = captures.get(1).map(|m| m.as_str()).unwrap_or("");
            let property = captures.get(2).map(|m| m.as_str()).unwrap_or("");
            if !owned.contains(object) {
                continue;
            }
            let Some(block) = blocks.get(object) else {
                continue;
            };
            if block.read_only.contains(property) {
                report(
                    &mut findings,
                    "readonly assignment",
                    format!(
                        "assigns {object}.{property}, which this file declares readonly; the assignment throws, and everything after it in the same function is silently skipped"
                    ),
                );
                continue;
            }
            if block.writable.contains(property)
                || FRAMEWORK_PROPERTIES.contains(&property)
            {
                continue;
            }
            report(
                &mut findings,
                "property assignment",
                format!(
                    "assigns {object}.{property}, which is not a property {object} declares; the assignment fails at runtime and the surface keeps whatever it had"
                ),
            );
        }

        let mut readonly_names: Vec<String> = readonly.into_iter().collect();
        readonly_names.sort();
        for name in readonly_names {
            if assigns_to_property(&body, &name) {
                report(
                    &mut findings,
                    "readonly assignment",
                    format!(
                        "assigns {name}, which this file declares readonly; the assignment throws"
                    ),
                );
            }
        }
    }
    findings
}

fn check_hardcoded_colours(env: &Env, files: &[String]) -> Vec<Finding> {
    let mut findings = Vec::new();

    for file in files {
        let base = path_base(file);
        if COLOUR_EXEMPTIONS
            .iter()
            .any(|(exempt, _)| *exempt == base.as_str())
        {
            continue;
        }
        let Ok(body) = source(env, file) else {
            continue;
        };
        for line in body.split('\n') {
            for match_ in HEX_COLOUR.find_iter(line) {
                findings.push(Finding {
                    rule: "hard-coded colour".to_string(),
                    path: env.path(file),
                    detail: format!(
                        "names {}; every colour the shell draws comes from Palette, and a literal here survives a theme change without being noticed",
                        match_.as_str()
                    ),
                });
            }
        }
    }
    findings
}

/// checkGlyphs asserts that every private-use glyph in the tree is declared in the
/// icon map, and that nothing outside the map names one.
fn check_glyphs(env: &Env, files: &[String]) -> Vec<Finding> {
    let mut declared: HashSet<String> = HashSet::new();
    let mut findings = Vec::new();

    for file in files {
        if path_base(file) != GLYPH_MAP_FILE {
            continue;
        }
        let Ok(body) = source(env, file) else {
            continue;
        };
        for captures in DECLARED_GLYPH.captures_iter(&body) {
            let value = captures.get(2).map(|m| m.as_str()).unwrap_or("");
            if PRIVATE_USE_GLYPH.is_match(value) {
                declared.insert(value.to_string());
            }
        }
        findings.extend(check_glyph_families(&body));
    }

    for file in files {
        if path_base(file) == GLYPH_MAP_FILE {
            continue;
        }
        let Ok(body) = source(env, file) else {
            continue;
        };
        for line in body.split('\n') {
            for glyph in PRIVATE_USE_GLYPH.find_iter(line) {
                let glyph = glyph.as_str();
                if declared.contains(glyph) {
                    continue;
                }
                findings.push(Finding {
                    rule: "glyph".to_string(),
                    path: env.path(file),
                    detail: format!(
                        "uses \"{glyph}\", which {GLYPH_MAP_FILE} does not declare; a glyph the font does not have renders as a box, with no error and nothing in the log"
                    ),
                });
            }
        }
    }
    findings
}

/// checkGlyphFamilies asserts that every glyph in the map is written as a
/// \uXXXX escape and sits in its family's range.
fn check_glyph_families(body: &str) -> Vec<Finding> {
    let mut findings = Vec::new();

    let mut family = "";
    for line in body.split('\n') {
        let trimmed = line.trim();

        if trimmed.contains("separators") {
            family = "PowerlineSymbols";
        } else if trimmed.contains("glyphs") {
            family = "Font Awesome 4.7";
        }

        let Some(captures) = DECLARED_GLYPH.captures(trimmed) else {
            continue;
        };
        let name = captures.get(1).map(|m| m.as_str()).unwrap_or("");
        let value = captures.get(2).map(|m| m.as_str()).unwrap_or("");

        if RAW_ESCAPE.is_match(value) {
            findings.push(Finding {
                rule: "glyph escape".to_string(),
                path: path_join(&[GLYPH_MAP_FILE]),
                detail: format!(
                    "{name:?} is written as a raw character; write it as a \\uXXXX escape so it is readable, diffable and checkable against the font"
                ),
            });
            continue;
        }

        let Some(escape) = ESCAPED_GLYPH.captures(value) else {
            continue;
        };
        let hex = escape.get(1).map(|m| m.as_str()).unwrap_or("");
        let Ok(codepoint) = u32::from_str_radix(hex, 16) else {
            continue;
        };

        let Some((_, low, high)) = ICON_FAMILY_RANGES
            .iter()
            .find(|(family_name, _, _)| *family_name == family)
        else {
            continue;
        };
        if codepoint < *low || codepoint > *high {
            findings.push(Finding {
                rule: "glyph range".to_string(),
                path: path_join(&[GLYPH_MAP_FILE]),
                detail: format!(
                    "{name:?} is U+{codepoint:04X}, outside {family}'s range U+{low:04X}-U+{high:04X}; a codepoint the font does not contain renders as a box, with no error and nothing in the log"
                ),
            });
        }
    }
    findings
}

/// allowedImports is the set of modules the shell may import.
const ALLOWED_IMPORTS: &[&str] = &[
    "Quickshell",
    "Quickshell.Io",
    "Quickshell.Widgets",
    "Quickshell.Hyprland",
    "Quickshell.Services",
    "Quickshell.Services.Notifications",
    "Quickshell.Services.Pipewire",
    "Quickshell.Services.UPower",
    "Quickshell.Services.Mpris",
    "Quickshell.Bluetooth",
    "Quickshell.WindowManager",
    "Quickshell.Networking",
    "Quickshell.Wayland",
    "org.kde.syntaxhighlighting",
    "qs",
    "QtQuick",
    "QtQuick.Controls",
    "QtQuick.Layouts",
    "QtQuick.Window",
    "QtQuick.Effects",
    "QtQuick.Shapes",
    "QtMultimedia",
    "Qt.labs.folderlistmodel",
    "Qt5Compat.GraphicalEffects",
];

static IMPORT_LINE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"^\s*import\s+([A-Za-z0-9_.]+)\s*(?:[0-9.]+\s*)?(?:as\s+[A-Za-z_][A-Za-z0-9_]*\s*)?$",
    )
    .expect("import line")
});

/// shellOwnModule reports whether a module is the shell's own.
fn shell_own_module(module: &str) -> bool {
    module == "qs" || module.starts_with("qs.")
}

fn check_imports(env: &Env, files: &[String]) -> Vec<Finding> {
    let mut findings = Vec::new();
    for file in files {
        let Ok(body) = source(env, file) else {
            continue;
        };
        for line in body.split('\n') {
            let Some(captures) = IMPORT_LINE.captures(line) else {
                continue;
            };
            let module = captures.get(1).map(|m| m.as_str()).unwrap_or("");
            if ALLOWED_IMPORTS.contains(&module) || shell_own_module(module) {
                continue;
            }
            findings.push(Finding {
                rule: "import".to_string(),
                path: env.path(file),
                detail: format!(
                    "imports {module}, which is not on the shell's closed module list"
                ),
            });
        }
    }
    findings
}

static OUTSIDE_BOUNDARY: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"["'](/(?:usr|etc|var|opt)/[A-Za-z0-9_./-]*)["']"#)
        .expect("outside boundary")
});

/// boundaryAllowance is the short list of absolute paths the shell legitimately
/// reaches for outside its own tree.
pub(crate) const BOUNDARY_ALLOWANCE: &[&str] = &["/usr/bin/hyprlock"];

fn check_boundaries(env: &Env, files: &[String]) -> Vec<Finding> {
    let mut findings = Vec::new();
    for file in files {
        let Ok(body) = source(env, file) else {
            continue;
        };
        for captures in OUTSIDE_BOUNDARY.captures_iter(&body) {
            let path = captures.get(1).map(|m| m.as_str()).unwrap_or("");
            if path.starts_with("/usr/share/toren/") || BOUNDARY_ALLOWANCE.contains(&path) {
                continue;
            }
            findings.push(Finding {
                rule: "boundary".to_string(),
                path: env.path(file),
                detail: format!(
                    "names {path}, outside /usr/share/toren/ and not on the sanctioned list"
                ),
            });
        }
    }
    findings
}
