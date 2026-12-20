//! toren-store normalizes the product catalogues into one JSON contract the
//! Quickshell app renders without per-category logic. These types are that
//! contract; their field names and JSON tags match docs/store.md and are
//! consumed unchanged by every later task.
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

pub type Metadata = BTreeMap<String, Value>;

fn is_false(value: &bool) -> bool {
    !*value
}

fn is_zero_i32(value: &i32) -> bool {
    *value == 0
}

/// Catalog is one probe of every registered provider: the categories with
/// their derived counts and the flat item list, plus an offline flag raised
/// whenever a source is serving cached data or failed to load.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct Catalog {
    pub generated_at: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub revision: String,
    /// WindowManager is the provider this catalogue was built against, so a
    /// snapshot records which desktop its per-item availability answers belong
    /// to. Empty when no provider could be detected.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub window_manager: String,
    pub offline: bool,
    pub categories: Vec<Category>,
    pub items: Vec<Item>,
}

/// Category is one product kind. Count and InstalledCount are derived by
/// build_catalog once its provider settles; Offline, CachedAt, and Error carry
/// the source's fetch state so the UI can draw an honest running head.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct Category {
    pub id: String,
    pub name: String,
    pub group: String,
    pub description: String,
    pub count: i32,
    pub installed_count: i32,
    #[serde(skip_serializing_if = "is_false")]
    pub offline: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub cached_at: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub error: String,
}

/// Item is one specimen. Its state is explicit: Installed for an owned item,
/// Active or Enabled for the refinement a worn rice or running plugin adds,
/// InstalledCount/TotalCount for a partial bundle, UpdateAvailable when a newer
/// store-managed version exists, and DownloadPaused when the source has paused
/// new downloads (the item stays listed and removable). Unavailable is the same
/// shape for a different cause: the product names a window manager other than
/// the running one, so it is listed and removable but never offered as
/// installable. Metadata carries category-specific facts and stays empty for a
/// provider that has none.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct Item {
    pub id: String,
    pub category: String,
    pub name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub summary: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub description: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub art: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub art_raw: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub author: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub version: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub manifest: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub manifest_sha256: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub installed_version: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub compatibility: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub download_pause_reason: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub accent: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub initials: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub surface: String,
    /// Upstream and Discord carry the product's provenance links from the
    /// registry entry: the project's home (always present) and an optional
    /// community invite. The app renders them as icon actions on the detail
    /// page.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub upstream: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub discord: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub screenshots: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub kind: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub license: String,
    #[serde(skip_serializing_if = "is_zero_i32")]
    pub stars: i32,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub verification_status: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub listed_at: String,
    pub installed: bool,
    pub active: bool,
    pub enabled: bool,
    pub installed_count: i32,
    pub total_count: i32,
    pub update_available: bool,
    pub download_paused: bool,
    /// RequiredWindowManager is the window manager the product was authored
    /// for, empty when it runs on any; RequiredPackageManagers the package
    /// managers (editions) it runs on, empty for all. Unavailable says this
    /// host cannot run it and UnavailableReason carries the catalogue's human
    /// note, if it wrote one. UnavailableEdition names the cause: set when it
    /// is this edition (its package manager, or a bundle with no part to offer
    /// here), clear when it is the window manager.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub required_window_manager: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub required_package_managers: Vec<String>,
    pub unavailable: bool,
    #[serde(skip_serializing_if = "is_false")]
    pub unavailable_edition: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub unavailable_reason: String,
    #[serde(skip_serializing_if = "is_false")]
    pub has_settings: bool,
    #[serde(skip_serializing_if = "Metadata::is_empty")]
    pub metadata: Metadata,
}

/// SourceState is a provider's fetch outcome: whether it fell back to cached
/// data (Offline) and the timestamp of that cache (CachedAt). build_catalog
/// folds it onto the item's Category.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct SourceState {
    #[serde(skip_serializing_if = "is_false")]
    pub offline: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub cached_at: String,
}
