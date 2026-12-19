//! The settings application: which settings exist, which page shows them, and
//! the check that the two agree.
//!
//! The check is the reason this package exists. docs/architecture.md states that
//! "every setting that has a command also has a page, and vice versa", and a
//! sentence like that is a claim about two lists that nothing compares. Both
//! directions fail silently and differently:
//!
//! - A key with no page is a setting the user can change only by remembering a
//!   command line. It exists, it works, and it is undiscoverable.
//! - A page with no command is a control the user can see and use. Either it
//!   writes dconf behind the control tool's back, which the architecture record
//!   forbids, or it does nothing at all.
//!
//! The second is the worse one, because the first at least leaves a trace in the
//! tool's help.
//!
//! The one exception is a setting nothing reads (Unread): it has no page on
//! purpose, because a page for it would be the second fault.

use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::LazyLock;
use toren_settings::{Catalogue, Ref};

/// One screen in the Hub.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Page {
    /// The stable name, used in the command line and as the file name.
    pub slug: String,
    /// What the navigation shows.
    pub title: String,
    /// One line of description.
    pub summary: String,
    /// The settings this page owns, as "schema.key".
    pub keys: Vec<String>,
}

fn default_pages() -> Vec<Page> {
    vec![Page {
        slug: "idle".to_string(),
        title: "Idle and Locking".to_string(),
        summary: "When the screen dims, blanks and locks".to_string(),
        keys: vec![
            "org.toren.desktop.idle-dim-seconds".to_string(),
            "org.toren.desktop.idle-blank-seconds".to_string(),
            "org.toren.desktop.idle-lock-seconds".to_string(),
            "org.toren.desktop.idle-screensaver-seconds".to_string(),
            "org.toren.desktop.idle-suspend-seconds".to_string(),
        ],
    }]
}

fn default_unread() -> BTreeMap<String, String> {
    let entries = [
        (
            "org.toren.desktop.color-scheme",
            "read once by toren-wallpaper to pick a fresh account's starting wallpaper, never again",
        ),
        (
            "org.toren.shell.wallpaper-path",
            "read once by toren-wallpaper for a fresh account's starting wallpaper, never again",
        ),
        (
            "org.toren.shell.wallpaper-path-dark",
            "read once by toren-wallpaper for a fresh account's starting wallpaper, never again",
        ),
    ];
    entries
        .into_iter()
        .map(|(key, reason)| (key.to_string(), reason.to_string()))
        .collect()
}

fn default_controls() -> BTreeMap<String, String> {
    [
        ("s", "text"),
        ("i", "spin"),
        ("enum", "choice"),
    ]
    .into_iter()
    .map(|(kind, control)| (kind.to_string(), control.to_string()))
    .collect()
}

/// The registry of pages, unread settings and controls.
///
/// The Go package spells this as three package-level variables. Rust globals
/// cannot be mutated safely, so the same data lives on a value: the free
/// functions below use the default Hub, and tests construct their own without
/// racing each other.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hub {
    pub pages: Vec<Page>,
    pub unread: BTreeMap<String, String>,
    pub controls: BTreeMap<String, String>,
}

impl Default for Hub {
    fn default() -> Self {
        Hub {
            pages: default_pages(),
            unread: default_unread(),
            controls: default_controls(),
        }
    }
}

static DEFAULT_HUB: LazyLock<Hub> = LazyLock::new(Hub::default);

/// The Hub's navigation.
///
/// Declared here rather than discovered from the QML because this list is the
/// thing the invariant is checked against. A registry built by scanning a
/// directory would contain whatever is on disk, which means a stray file becomes
/// a page and a forgotten page is simply absent — the same shape of fault as the
/// shell's widget catalogue, and it is listed explicitly for the same reason.
pub fn pages() -> &'static [Page] {
    &DEFAULT_HUB.pages
}

/// The settings that have a command and no page, because nothing in the running
/// desktop reads them.
pub fn unread() -> &'static BTreeMap<String, String> {
    &DEFAULT_HUB.unread
}

/// The GVariant types and their controls.
pub fn controls() -> &'static BTreeMap<String, String> {
    &DEFAULT_HUB.controls
}

fn quote(value: &str) -> String {
    format!("{value:?}")
}

impl Hub {
    /// Returns the control a key is edited with.
    pub fn control_for(&self, key_type: &str, enum_id: &str) -> Option<&str> {
        let kind = if !enum_id.is_empty() { "enum" } else { key_type };
        self.controls.get(kind).map(String::as_str)
    }

    /// Returns every (type, enum) pair the catalogue actually contains, in
    /// sorted order.
    pub fn used_types(&self, catalogue: &Catalogue) -> Vec<String> {
        let mut seen = BTreeSet::new();
        for reference in catalogue.refs() {
            let key = match catalogue.lookup(&reference) {
                Ok((key, _)) => key,
                Err(_) => continue,
            };
            let kind = if !key.r#enum.is_empty() {
                "enum"
            } else {
                key.r#type.as_str()
            };
            seen.insert(kind.to_string());
        }
        seen.into_iter().collect()
    }

    /// Asserts that every setting type in the schemas has a control, and that
    /// every control is used by some setting.
    ///
    /// The first direction is the one a user meets: a type with no control is a
    /// row that renders and cannot be changed, which looks like a broken Hub
    /// rather than a missing widget.
    pub fn check_controls(&self, catalogue: &Catalogue) -> Vec<Finding> {
        let mut findings = Vec::new();

        let mut used = BTreeSet::new();
        for kind in self.used_types(catalogue) {
            match self.control_for(&kind, "") {
                Some(control) => {
                    used.insert(control.to_string());
                }
                None => findings.push(Finding {
                    page: String::new(),
                    r#ref: kind,
                    reason: "no control is mapped to this setting type, so a page showing one renders the row and leaves it unchangeable".to_string(),
                }),
            }
        }

        for (kind, control) in &self.controls {
            if used.contains(control) {
                continue;
            }
            findings.push(Finding {
                page: String::new(),
                r#ref: kind.clone(),
                reason: format!(
                    "control {} is mapped but no setting uses type {}; it is a widget written for nothing",
                    quote(control),
                    kind
                ),
            });
        }

        findings
    }

    /// Compares every setting against every page, in both directions.
    ///
    /// It returns findings rather than a boolean because the two directions have
    /// different fixes, and a user reading one line needs to know which it was:
    /// add a page, or remove a key from one.
    pub fn check(&self, catalogue: &Catalogue) -> Vec<Finding> {
        let mut findings = Vec::new();

        // "schema.key" is the form the page list uses and the form a user types.
        let mut owned: BTreeMap<String, String> = BTreeMap::new();

        for page in &self.pages {
            for key in &page.keys {
                if let Some(other) = owned.get(key) {
                    findings.push(Finding {
                        page: page.slug.clone(),
                        r#ref: key.clone(),
                        reason: format!(
                            "also owned by page {}; two pages editing one setting is two places for them to disagree",
                            quote(other)
                        ),
                    });
                    continue;
                }
                owned.insert(key.clone(), page.slug.clone());
            }
        }

        // Direction one: a setting with a command and no page.
        for reference in catalogue.refs() {
            let qualified = format!("{}.{}", reference.schema, reference.key);
            let is_unread = self.unread.contains_key(&qualified);
            if !owned.contains_key(&qualified) && !is_unread {
                findings.push(Finding {
                    page: String::new(),
                    r#ref: qualified,
                    reason: "can be changed with `toren config set` but no Hub page shows it, so the only way to change it is to remember a command line".to_string(),
                });
            }
        }

        for qualified in self.unread.keys() {
            if let Some(page) = owned.get(qualified) {
                findings.push(Finding {
                    page: page.clone(),
                    r#ref: qualified.clone(),
                    reason: "is on this page and on the Unread list; a setting with a reader belongs on a page, one without belongs on the list".to_string(),
                });
            }
            if !catalogue.has(&qualified_ref(qualified)) {
                findings.push(Finding {
                    page: String::new(),
                    r#ref: qualified.clone(),
                    reason: "is on the Unread list and no schema declares it; delete the entry".to_string(),
                });
            }
        }

        // Direction two: a page showing a setting with no command. This is the
        // one that matters, because the control would be visible and either
        // inert or writing dconf outside the tool.
        for page in &self.pages {
            for key in &page.keys {
                if !catalogue.has(&qualified_ref(key)) {
                    findings.push(Finding {
                        page: page.slug.clone(),
                        r#ref: key.clone(),
                        reason: "shows a setting that no schema declares, so `toren config` cannot reach it; the control would be inert".to_string(),
                    });
                }
            }
        }

        findings.sort_by(|a, b| {
            a.page
                .cmp(&b.page)
                .then_with(|| a.r#ref.cmp(&b.r#ref))
        });
        findings
    }

    /// Returns the page that owns a setting, if any.
    pub fn page_for(&self, reference: &Ref) -> Option<&Page> {
        let qualified = format!("{}.{}", reference.schema, reference.key);
        for page in &self.pages {
            for key in &page.keys {
                if key == &qualified {
                    return Some(page);
                }
            }
        }
        None
    }

    /// Returns the page slug for a qualified "schema.key" string.
    pub fn slug(&self, qualified: &str) -> Option<&str> {
        for page in &self.pages {
            for key in &page.keys {
                if key == qualified {
                    return Some(&page.slug);
                }
            }
        }
        None
    }

    /// Builds the document the Hub window reads.
    ///
    /// A setting whose value cannot be read is exported with an empty value
    /// rather than being omitted. A window that silently drops a row when dconf
    /// is unavailable is a window whose settings list depends on machine state,
    /// and "the row is missing" is much harder to report than "the row has no
    /// value".
    pub fn export(&self, catalogue: &Catalogue) -> Document {
        let mut document = Document::default();

        for page in &self.pages {
            let mut out = DocumentPage {
                slug: page.slug.clone(),
                title: page.title.clone(),
                summary: page.summary.clone(),
                keys: Vec::new(),
            };

            for qualified in &page.keys {
                let reference = qualified_ref(qualified);
                let (key, schema) = match catalogue.lookup(&reference) {
                    Ok(found) => found,
                    // The invariant check reports this properly; here it means
                    // the window shows the page without the row.
                    Err(_) => continue,
                };

                let control = self
                    .control_for(&key.r#type, &key.r#enum)
                    .unwrap_or("")
                    .to_string();

                let mut entry = DocumentKey {
                    schema: reference.schema.clone(),
                    name: reference.key.clone(),
                    r#type: key.r#type.clone(),
                    control,
                    value: String::new(),
                    default: key.default.clone(),
                    summary: key.summary.clone(),
                    minimum: key.min,
                    maximum: key.max,
                    has_range: key.has_range,
                    choices: schema.nicks(&key.r#enum),
                };
                if let Ok(value) = catalogue.get(&reference) {
                    entry.value = value;
                }
                out.keys.push(entry);
            }
            document.pages.push(out);
        }
        document
    }
}

/// Returns the control a key is edited with.
pub fn control_for(key_type: &str, enum_id: &str) -> Option<&'static str> {
    DEFAULT_HUB.control_for(key_type, enum_id)
}

/// Returns every (type, enum) pair the catalogue actually contains, in sorted
/// order.
pub fn used_types(catalogue: &Catalogue) -> Vec<String> {
    DEFAULT_HUB.used_types(catalogue)
}

/// Asserts that every setting type in the schemas has a control, and that every
/// control is used by some setting.
pub fn check_controls(catalogue: &Catalogue) -> Vec<Finding> {
    DEFAULT_HUB.check_controls(catalogue)
}

/// Compares every setting against every page, in both directions.
pub fn check(catalogue: &Catalogue) -> Vec<Finding> {
    DEFAULT_HUB.check(catalogue)
}

/// Returns the page that owns a setting, if any.
pub fn page_for(reference: &Ref) -> Option<&'static Page> {
    DEFAULT_HUB.page_for(reference)
}

/// Returns the page slug for a qualified "schema.key" string.
pub fn slug(qualified: &str) -> Option<&'static str> {
    DEFAULT_HUB.slug(qualified)
}

/// Builds the document the Hub window reads.
pub fn export(catalogue: &Catalogue) -> Document {
    DEFAULT_HUB.export(catalogue)
}

/// One disagreement between the settings and the pages.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    /// The page involved, or "" for a setting with no page.
    pub page: String,
    /// The setting involved, or "" for a page with no command.
    pub r#ref: String,
    /// What is wrong.
    pub reason: String,
}

impl fmt::Display for Finding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.page.is_empty() {
            write!(f, "{}: {}", self.r#ref, self.reason)
        } else {
            write!(f, "page {}: {}", self.page, self.reason)
        }
    }
}

/// The page registry in the form the Hub window reads.
///
/// The window reads this instead of repeating the registry in QML, and that is
/// the whole reason it exists. A registry written twice is two lists that agree
/// until someone edits one of them, and the failure is a page showing settings
/// it does not own, or a setting with no page — which is the exact thing the
/// invariant above exists to prevent.
///
/// JSON rather than QML rather than a bespoke format: the QML side parses it
/// with one call.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Default)]
pub struct Document {
    pub pages: Vec<DocumentPage>,
}

/// One page and the settings it shows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Default)]
pub struct DocumentPage {
    pub slug: String,
    pub title: String,
    pub summary: String,
    pub keys: Vec<DocumentKey>,
}

fn is_zero(value: &i64) -> bool {
    *value == 0
}

fn is_false(value: &bool) -> bool {
    !*value
}

/// One setting, fully described.
///
/// Everything the window needs to draw a control and to describe it, including
/// the current value — so the window never has to read dconf itself, and the
/// only writer stays `toren config`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Default)]
pub struct DocumentKey {
    pub schema: String,
    pub name: String,
    #[serde(rename = "type")]
    pub r#type: String,
    pub control: String,
    pub value: String,
    pub default: String,
    pub summary: String,
    #[serde(skip_serializing_if = "is_zero")]
    pub minimum: i64,
    #[serde(skip_serializing_if = "is_zero")]
    pub maximum: i64,
    #[serde(rename = "hasRange", skip_serializing_if = "is_false")]
    pub has_range: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub choices: Vec<String>,
}

/// Turns "org.toren.shell.bar-height" back into a Ref.
///
/// Split on the *last* dot rather than the first: schema ids contain dots and
/// key names cannot, so the last one is the separator. Splitting on the first
/// would produce schema "org" and key "toren.shell.bar-height", and the error
/// would be about a schema that does not exist rather than about a typo.
fn qualified_ref(qualified: &str) -> Ref {
    match qualified.rfind('.') {
        Some(index) => Ref {
            schema: qualified[..index].to_string(),
            key: qualified[index + 1..].to_string(),
        },
        None => Ref {
            schema: String::new(),
            key: qualified.to_string(),
        },
    }
}

#[cfg(test)]
mod tests;
