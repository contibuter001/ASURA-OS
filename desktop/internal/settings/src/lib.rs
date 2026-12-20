//! The catalogue of everything a user can change about Toren, and the commands
//! that change it.
//!
//! It exists so that "every setting that has a command also has a page, and vice
//! versa" can be checked rather than asserted. That sentence in
//! docs/architecture.md is a claim about two lists — the keys the control tool
//! can reach, and the pages the Hub draws — and a claim about two lists is only
//! true if somebody compares them.
//!
//! The comparison is the point. A key with a command and no page is a setting the
//! user can only change by remembering a command line, and a page with no
//! command is a control that either does nothing or writes dconf behind the
//! tool's back. Both are silent.

use std::env;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use toren_gschema as gschema;

/// Names one setting: a schema and a key.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Ref {
    pub schema: String,
    pub key: String,
}

impl Ref {
    pub fn new(schema: impl Into<String>, key: impl Into<String>) -> Self {
        Ref {
            schema: schema.into(),
            key: key.into(),
        }
    }
}

impl fmt::Display for Ref {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {}", self.schema, self.key)
    }
}

/// Every setting Toren ships, plus the command that reaches it.
#[derive(Debug, Clone)]
pub struct Catalogue {
    schemas: Vec<gschema::Schema>,
}

/// The id prefix Toren owns.
///
/// Load keeps only these, and the filter is the point rather than a
/// convenience.
///
/// The schema directory on a real machine is /usr/share/glib-2.0/schemas, and it
/// holds every schema the desktop has: GTK, dconf, gsettings-desktop-schemas,
/// Firefox. Reading all of it produces a catalogue of several hundred settings
/// that have nothing to do with Toren — and the Hub's page registry would then
/// be checked against GNOME's preferences, which says nothing about whether
/// Toren's own settings have pages.
///
/// It also means `toren config list` on a machine with GNOME installed lists
/// GNOME's settings, which is not a tool anybody asked for.
pub const TOREN_SCHEMA_PREFIX: &str = "org.toren.";

/// An error from the settings catalogue.
#[derive(Debug)]
pub enum Error {
    Gschema(gschema::Error),
    NoSchemas(String),
    NoSchema { schema: String, shipped: String },
    NoKey { schema: String, key: String },
    Invalid(String),
    Gsettings(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Gschema(source) => write!(f, "{source}"),
            Error::NoSchemas(dir) => write!(f, "no org.toren.* schemas in {dir}"),
            Error::NoSchema { schema, shipped } => {
                write!(f, "no schema {}; Toren ships {shipped}", quote(schema))
            }
            Error::NoKey { schema, key } => {
                write!(f, "{schema} has no key {}", quote(key))
            }
            Error::Invalid(message) => write!(f, "{message}"),
            Error::Gsettings(message) => write!(f, "gsettings: {message}"),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Error::Gschema(source) => Some(source),
            _ => None,
        }
    }
}

impl From<gschema::Error> for Error {
    fn from(source: gschema::Error) -> Self {
        Error::Gschema(source)
    }
}

fn quote(value: &str) -> String {
    format!("{value:?}")
}

/// Reads Toren's own schemas from a directory of .gschema.xml files.
pub fn load<P: AsRef<Path>>(dir: P) -> Result<Catalogue, Error> {
    let dir = dir.as_ref();
    let schemas = gschema::load_dir(dir)?;

    let own: Vec<gschema::Schema> = schemas
        .into_iter()
        .filter(|schema| schema.id.starts_with(TOREN_SCHEMA_PREFIX))
        .collect();
    if own.is_empty() {
        return Err(Error::NoSchemas(dir.to_string_lossy().into_owned()));
    }
    Ok(Catalogue { schemas: own })
}

impl Catalogue {
    /// Returns the schemas, sorted by id.
    pub fn schemas(&self) -> &[gschema::Schema] {
        &self.schemas
    }

    /// Finds a setting and returns the schema it belongs to.
    pub fn lookup(
        &self,
        reference: &Ref,
    ) -> Result<(&gschema::Key, &gschema::Schema), Error> {
        for schema in &self.schemas {
            if schema.id != reference.schema {
                continue;
            }
            return match schema.key(&reference.key) {
                Some(key) => Ok((key, schema)),
                None => Err(Error::NoKey {
                    schema: reference.schema.clone(),
                    key: reference.key.clone(),
                }),
            };
        }
        Err(Error::NoSchema {
            schema: reference.schema.clone(),
            shipped: self.schema_ids(),
        })
    }

    fn schema_ids(&self) -> String {
        self.schemas
            .iter()
            .map(|schema| schema.id.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    }

    /// Returns every setting, sorted.
    pub fn refs(&self) -> Vec<Ref> {
        let mut refs = Vec::new();
        for schema in &self.schemas {
            for key in &schema.keys {
                refs.push(Ref {
                    schema: schema.id.clone(),
                    key: key.name.clone(),
                });
            }
        }
        refs.sort();
        refs
    }

    /// Reports whether a setting exists.
    pub fn has(&self, reference: &Ref) -> bool {
        self.lookup(reference).is_ok()
    }

    /// Checks a value against the key's type, range and enum.
    ///
    /// It is checked here rather than left to GSettings at write time because a
    /// rejected write is a message on stderr after the user has typed it, and a
    /// value that fails a range has already been committed to dconf by the time
    /// anyone notices.
    pub fn validate_value(&self, reference: &Ref, value: &str) -> Result<(), Error> {
        let (key, schema) = self.lookup(reference)?;

        if !key.r#enum.is_empty() {
            let nicks = schema.nicks(&key.r#enum);
            if nicks.iter().any(|nick| nick == value) {
                return Ok(());
            }
            return Err(Error::Invalid(format!(
                "{reference} must be one of {}",
                nicks.join(", ")
            )));
        }

        match key.r#type.as_str() {
            "i" => {
                let number: i64 = value.parse().map_err(|_| {
                    Error::Invalid(format!(
                        "{reference} is an integer, not {}",
                        quote(value)
                    ))
                })?;
                if key.has_range && (number < key.min || number > key.max) {
                    return Err(Error::Invalid(format!(
                        "{reference} must be between {} and {}, not {number}",
                        key.min, key.max
                    )));
                }
            }
            "b" => {
                if value != "true" && value != "false" {
                    return Err(Error::Invalid(format!(
                        "{reference} is true or false, not {}",
                        quote(value)
                    )));
                }
            }
            "as" => {
                if !value.starts_with('[') || !value.ends_with(']') {
                    return Err(Error::Invalid(format!(
                        "{reference} is a list, written as ['a', 'b'], not {}",
                        quote(value)
                    )));
                }
            }
            "s" => {}
            other => {
                return Err(Error::Invalid(format!(
                    "{reference} has type {}, which this tool does not know how to validate",
                    quote(other)
                )));
            }
        }
        Ok(())
    }

    /// Reads a setting's current value.
    pub fn get(&self, reference: &Ref) -> Result<String, Error> {
        self.lookup(reference)?;
        gsettings(&["get", &reference.schema, &reference.key])
    }

    /// Writes a setting, after checking the value against the key.
    ///
    /// The check happens before the write rather than after, because a GVariant
    /// parse failure is reported by gsettings and leaves nothing behind — but a
    /// value that is well-formed GVariant and outside a declared range is
    /// accepted, and then the shell reads it and does something nobody asked
    /// for.
    pub fn set(&self, reference: &Ref, value: &str) -> Result<(), Error> {
        self.validate_value(reference, value)?;
        gsettings(&["set", &reference.schema, &reference.key, value])?;
        Ok(())
    }

    /// Returns a setting to its default.
    pub fn reset(&self, reference: &Ref) -> Result<(), Error> {
        self.lookup(reference)?;
        gsettings(&["reset", &reference.schema, &reference.key])?;
        Ok(())
    }
}

/// The tool used to read and write values.
///
/// GSettings rather than a binding because `gsettings` is the interface GLib
/// documents: it reads the same dconf the shell reads, it honours the same
/// schemas, and it is the thing someone can run by hand when the tool and dconf
/// disagree. Shelling out to the documented interface beats linking a C library
/// this project has committed to not carrying.
fn gsettings(args: &[&str]) -> Result<String, Error> {
    let output = Command::new("gsettings")
        .args(args)
        .output()
        .map_err(|error| Error::Gsettings(error.to_string()))?;

    if output.status.success() {
        return Ok(String::from_utf8_lossy(&output.stdout).trim().to_string());
    }

    let message = String::from_utf8_lossy(&output.stderr).trim().to_string();
    if !message.is_empty() {
        return Err(Error::Gsettings(message));
    }
    Err(Error::Gsettings(exit_status(&output.status)))
}

fn exit_status(status: &std::process::ExitStatus) -> String {
    match status.code() {
        Some(code) => format!("exit status {code}"),
        None => "process terminated by signal".to_string(),
    }
}

/// Reports whether gsettings is installed.
///
/// It is checked rather than assumed because the control tool is built and
/// tested on machines that are not Toren, and `toren config` on such a machine
/// should say what is missing rather than reporting a missing schema.
pub fn available() -> bool {
    find_in_path("gsettings").is_some()
}

fn find_in_path(name: &str) -> Option<PathBuf> {
    if name.contains('/') {
        let path = PathBuf::from(name);
        return is_executable(&path).then_some(path);
    }
    let path = env::var_os("PATH")?;
    for dir in env::split_paths(&path) {
        let candidate = dir.join(name);
        if is_executable(&candidate) {
            return Some(candidate);
        }
    }
    None
}

fn is_executable(path: &Path) -> bool {
    let metadata = match fs::metadata(path) {
        Ok(metadata) => metadata,
        Err(_) => return false,
    };
    if !metadata.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        metadata.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        true
    }
}

#[cfg(test)]
mod tests;
