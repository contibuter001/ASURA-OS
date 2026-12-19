//! Reads the GSettings schemas Toren ships.
//!
//! One parser, because the shell's source check and the control tool's settings
//! catalogue need to read the same files and must not disagree about what is in
//! them. Two parsers is one schema change handled twice, and the second one is
//! the one nothing tests.
//!
//! It parses the subset of the format this project uses: schemas, keys, their
//! types, enum-typed keys, ranges and defaults. It is not a general gschema
//! parser and does not try to be — glib-compile-schemas is, and it runs at
//! install time. This exists so that Rust code can ask what settings exist
//! without linking GLib.

use quick_xml::events::{BytesStart, Event};
use quick_xml::Reader;
use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::path::Path;

/// One setting.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Key {
    /// The key name, kebab-case, as GSettings knows it.
    pub name: String,
    /// The GVariant type: s, i, b, as, or an enum id.
    pub r#type: String,
    /// Set when the key is enum-typed, and is the enum's id.
    pub r#enum: String,
    /// `min` and `max` bound an integer key. `has_range` says which.
    pub min: i64,
    pub max: i64,
    pub has_range: bool,
    /// The default value, as written in the schema.
    pub default: String,
    /// The schema's own prose.
    pub summary: String,
    pub description: String,
}

/// One schema file's contents.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Schema {
    /// The schema id, e.g. org.toren.shell.
    pub id: String,
    /// The dconf path the schema's keys live at.
    pub path: String,
    /// The keys, in file order.
    pub keys: Vec<Key>,
    /// Maps an enum id to its permitted values, in declaration order.
    pub enums: BTreeMap<String, Vec<EnumValue>>,
}

/// One permitted value of an enum.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnumValue {
    /// The string form, e.g. "prefer-dark".
    pub nick: String,
    /// The integer the enum assigns it.
    pub value: i64,
}

impl Schema {
    /// Returns a schema's key by name.
    pub fn key(&self, name: &str) -> Option<&Key> {
        self.keys.iter().find(|k| k.name == name)
    }

    /// Returns an enum's permitted values as strings, for a message that lists
    /// what a key will accept.
    pub fn nicks(&self, enum_id: &str) -> Vec<String> {
        self.enums
            .get(enum_id)
            .map(|values| values.iter().map(|v| v.nick.clone()).collect())
            .unwrap_or_default()
    }
}

/// An error from reading or parsing a schema.
#[derive(Debug)]
pub enum Error {
    /// The input was not well-formed XML.
    Xml(String),
    /// An enum value was not an integer.
    EnumValue {
        id: String,
        nick: String,
        reason: String,
    },
    /// A parse error from a named file.
    File { name: String, message: String },
    /// An error opening a path.
    Open {
        path: String,
        source: std::io::Error,
    },
    /// An I/O error.
    Io(std::io::Error),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Xml(reason) => write!(f, "not well-formed XML: {reason}"),
            Error::EnumValue { id, nick, reason } => {
                write!(f, "enum {id} value {nick}: {reason}")
            }
            Error::File { name, message } => write!(f, "{name}: {message}"),
            Error::Open { path, source } => write!(f, "open {path}: {source}"),
            Error::Io(source) => write!(f, "{source}"),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Error::Open { source, .. } => Some(source),
            Error::Io(source) => Some(source),
            _ => None,
        }
    }
}

impl From<std::io::Error> for Error {
    fn from(source: std::io::Error) -> Self {
        Error::Io(source)
    }
}

#[derive(Default)]
struct RawEnum {
    id: String,
    values: Vec<RawEnumValue>,
}

struct RawEnumValue {
    nick: String,
    value: String,
}

#[derive(Default)]
struct RawSchema {
    id: String,
    path: String,
    keys: Vec<RawKey>,
}

#[derive(Default)]
struct RawKey {
    name: String,
    r#type: String,
    r#enum: String,
    default: String,
    summary: String,
    description: String,
    range: Option<RawRange>,
}

struct RawRange {
    min: String,
    max: String,
}

fn xml_error(error: impl fmt::Display) -> Error {
    Error::Xml(error.to_string())
}

fn local_name(name: quick_xml::name::QName<'_>) -> String {
    String::from_utf8_lossy(name.local_name().as_ref()).into_owned()
}

fn attribute(start: &BytesStart<'_>, wanted: &[u8]) -> Result<Option<String>, Error> {
    for attribute in start.attributes() {
        let attribute = attribute.map_err(xml_error)?;
        if attribute.key.local_name().as_ref() == wanted {
            let value = attribute.unescape_value().map_err(xml_error)?;
            return Ok(Some(value.into_owned()));
        }
    }
    Ok(None)
}

fn collapse_whitespace(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Parses an integer the way `fmt.Sscanf(s, "%d", &n)` does: skip leading
/// whitespace, take an optional sign and decimal digits, ignore trailing text.
fn scan_int(input: &str) -> Result<i64, String> {
    let trimmed = input.trim_start();
    let bytes = trimmed.as_bytes();
    let mut end = 0usize;
    if end < bytes.len() && (bytes[end] == b'+' || bytes[end] == b'-') {
        end += 1;
    }
    let digits_start = end;
    while end < bytes.len() && bytes[end].is_ascii_digit() {
        end += 1;
    }
    if end == digits_start {
        return Err("expected integer".to_string());
    }
    trimmed[..end]
        .parse::<i64>()
        .map_err(|error| error.to_string())
}

fn parse_key(start: &BytesStart<'_>) -> Result<RawKey, Error> {
    Ok(RawKey {
        name: attribute(start, b"name")?.unwrap_or_default(),
        r#type: attribute(start, b"type")?.unwrap_or_default(),
        r#enum: attribute(start, b"enum")?.unwrap_or_default(),
        ..RawKey::default()
    })
}

fn parse_range(start: &BytesStart<'_>) -> Result<RawRange, Error> {
    Ok(RawRange {
        min: attribute(start, b"min")?.unwrap_or_default(),
        max: attribute(start, b"max")?.unwrap_or_default(),
    })
}

/// Parses one gschema file.
pub fn parse(data: &[u8]) -> Result<Schema, Error> {
    let mut reader = Reader::from_reader(data);
    reader.config_mut().trim_text(false);

    let mut buffer = Vec::new();
    let mut stack: Vec<String> = Vec::new();
    let mut raw_enums: Vec<RawEnum> = Vec::new();
    let mut raw_schemas: Vec<RawSchema> = Vec::new();
    let mut current_enum: Option<RawEnum> = None;
    let mut current_schema: Option<RawSchema> = None;
    let mut current_key: Option<RawKey> = None;
    let mut current_value: Option<RawEnumValue> = None;
    let mut capture: Option<(String, usize, String)> = None;

    loop {
        let event = reader
            .read_event_into(&mut buffer)
            .map_err(|error| Error::Xml(error.to_string()))?;
        match event {
            Event::Start(ref start) => {
                let name = local_name(start.name());
                stack.push(name.clone());
                let depth = stack.len();
                match (depth, name.as_str()) {
                    (2, "enum") => {
                        current_enum = Some(RawEnum {
                            id: attribute(start, b"id")?.unwrap_or_default(),
                            values: Vec::new(),
                        });
                    }
                    (2, "schema") => {
                        current_schema = Some(RawSchema {
                            id: attribute(start, b"id")?.unwrap_or_default(),
                            path: attribute(start, b"path")?.unwrap_or_default(),
                            keys: Vec::new(),
                        });
                    }
                    (3, "value") => {
                        if current_enum.is_some() {
                            current_value = Some(RawEnumValue {
                                nick: attribute(start, b"nick")?.unwrap_or_default(),
                                value: attribute(start, b"value")?.unwrap_or_default(),
                            });
                        }
                    }
                    (3, "key") => {
                        if current_schema.is_some() {
                            current_key = Some(parse_key(start)?);
                        }
                    }
                    (4, "range") => {
                        if let Some(key) = current_key.as_mut() {
                            key.range = Some(parse_range(start)?);
                        }
                    }
                    (4, "default" | "summary" | "description") => {
                        if current_key.is_some() {
                            capture = Some((name.clone(), depth, String::new()));
                        }
                    }
                    _ => {}
                }
            }
            Event::Empty(ref start) => {
                let name = local_name(start.name());
                let depth = stack.len() + 1;
                match (depth, name.as_str()) {
                    (2, "enum") => {
                        raw_enums.push(RawEnum {
                            id: attribute(start, b"id")?.unwrap_or_default(),
                            values: Vec::new(),
                        });
                    }
                    (2, "schema") => {
                        raw_schemas.push(RawSchema {
                            id: attribute(start, b"id")?.unwrap_or_default(),
                            path: attribute(start, b"path")?.unwrap_or_default(),
                            keys: Vec::new(),
                        });
                    }
                    (3, "value") => {
                        if let Some(enumeration) = current_enum.as_mut() {
                            enumeration.values.push(RawEnumValue {
                                nick: attribute(start, b"nick")?.unwrap_or_default(),
                                value: attribute(start, b"value")?.unwrap_or_default(),
                            });
                        }
                    }
                    (3, "key") => {
                        if let Some(schema) = current_schema.as_mut() {
                            schema.keys.push(parse_key(start)?);
                        }
                    }
                    (4, "range") => {
                        if let Some(key) = current_key.as_mut() {
                            key.range = Some(parse_range(start)?);
                        }
                    }
                    _ => {}
                }
            }
            Event::Text(ref text) => {
                if let Some((_, _, captured)) = capture.as_mut() {
                    let unescaped = text.unescape().map_err(xml_error)?;
                    captured.push_str(&unescaped);
                }
            }
            Event::CData(ref text) => {
                if let Some((_, _, captured)) = capture.as_mut() {
                    captured.push_str(&String::from_utf8_lossy(text.as_ref()));
                }
            }
            Event::End(ref end) => {
                let name = local_name(end.name());
                let depth = stack.len();
                if let Some((capture_name, capture_depth, text)) = capture.take() {
                    if capture_name == name && capture_depth == depth {
                        if let Some(key) = current_key.as_mut() {
                            match name.as_str() {
                                "default" => key.default = text,
                                "summary" => key.summary = text,
                                "description" => key.description = text,
                                _ => {}
                            }
                        }
                    } else {
                        capture = Some((capture_name, capture_depth, text));
                    }
                }
                match (depth, name.as_str()) {
                    (2, "enum") => {
                        if let Some(enumeration) = current_enum.take() {
                            raw_enums.push(enumeration);
                        }
                    }
                    (2, "schema") => {
                        if let Some(schema) = current_schema.take() {
                            raw_schemas.push(schema);
                        }
                    }
                    (3, "value") => {
                        if let Some(value) = current_value.take() {
                            if let Some(enumeration) = current_enum.as_mut() {
                                enumeration.values.push(value);
                            }
                        }
                    }
                    (3, "key") => {
                        if let Some(key) = current_key.take() {
                            if let Some(schema) = current_schema.as_mut() {
                                schema.keys.push(key);
                            }
                        }
                    }
                    _ => {}
                }
                match stack.pop() {
                    Some(open) if open == name => {}
                    _ => return Err(Error::Xml(format!("mismatched end tag: {name}"))),
                }
            }
            Event::Eof => break,
            _ => {}
        }
        buffer.clear();
    }

    if !stack.is_empty() {
        return Err(Error::Xml("unexpected EOF".to_string()));
    }

    let mut schema = Schema {
        id: String::new(),
        path: String::new(),
        keys: Vec::new(),
        enums: BTreeMap::new(),
    };

    for enumeration in raw_enums {
        let mut values = Vec::with_capacity(enumeration.values.len());
        for value in enumeration.values {
            let parsed = scan_int(&value.value).map_err(|reason| Error::EnumValue {
                id: enumeration.id.clone(),
                nick: value.nick.clone(),
                reason,
            })?;
            values.push(EnumValue {
                nick: value.nick,
                value: parsed,
            });
        }
        schema.enums.insert(enumeration.id, values);
    }

    for raw in raw_schemas {
        schema.id = raw.id;
        schema.path = raw.path;
        for raw_key in raw.keys {
            let mut key = Key {
                name: raw_key.name,
                r#type: raw_key.r#type,
                r#enum: raw_key.r#enum,
                min: 0,
                max: 0,
                has_range: false,
                default: raw_key.default.trim().to_string(),
                summary: raw_key.summary.trim().to_string(),
                description: collapse_whitespace(&raw_key.description),
            };
            if !key.r#enum.is_empty() && key.r#type.is_empty() {
                key.r#type = key.r#enum.clone();
            }
            if let Some(range) = raw_key.range {
                key.has_range = true;
                key.min = scan_int(&range.min).unwrap_or(0);
                key.max = scan_int(&range.max).unwrap_or(0);
            }
            schema.keys.push(key);
        }
    }

    Ok(schema)
}

/// Reads one gschema file from disk.
pub fn parse_file<P: AsRef<Path>>(path: P) -> Result<Schema, Error> {
    let path = path.as_ref();
    let data = fs::read(path).map_err(|source| Error::Open {
        path: path.to_string_lossy().into_owned(),
        source,
    })?;
    parse(&data).map_err(|error| {
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.to_string_lossy().into_owned());
        Error::File {
            name,
            message: error.to_string(),
        }
    })
}

/// Reads every .gschema.xml in a directory.
///
/// The schemas ship as XML and the Hub needs types, ranges and prose that
/// gschemas.compiled does not carry, so this reads the source rather than
/// querying dconf for values.
pub fn load_dir<P: AsRef<Path>>(dir: P) -> Result<Vec<Schema>, Error> {
    let dir = dir.as_ref();
    let entries = fs::read_dir(dir).map_err(|source| Error::Open {
        path: dir.to_string_lossy().into_owned(),
        source,
    })?;
    let mut schemas = Vec::new();
    for entry in entries {
        let entry = entry?;
        if entry.file_type()?.is_dir() {
            continue;
        }
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if !name.ends_with(".gschema.xml") {
            continue;
        }
        schemas.push(parse_file(entry.path())?);
    }

    // Sorted, because two runs over the same directory must produce the same
    // catalogue and a catalogue that reorders is a diff that lies.
    schemas.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(schemas)
}

#[cfg(test)]
mod tests;
