//! Catalog loading, providers, revisions and the CLI data plane.

pub mod catalog;
pub mod catalog_revision;
pub mod catalogdir;
pub mod context;
pub mod crashenv;
pub mod helpers;
pub mod model;
pub mod provider_bars;
pub mod provider_flatpak;
pub mod provider_plugins;
pub mod provider_themes;
pub mod provider_xbps;
pub mod routing;
pub mod window_manager;

pub use catalog::{
    build_catalog, is_builtin_catalog_item, is_owned, provider_for, providers, Provider,
};
pub use catalog_revision::{
    catalog_revision, gate_fingerprint, pause_fingerprint, provenance_fingerprint,
    read_seen_revision, seen_revision_path, write_seen_revision,
};
pub use catalogdir::catalog_dir_for;
pub use context::transaction_context;
pub use crashenv::scrub_quickshell_crash_env;
pub use helpers::{emit_stage, have, utc_now_rfc3339, Context};
pub use model::{Catalog, Category, Item, Metadata, SourceState};
pub use provider_bars::{builtin_bar_styles, read_bar_style_selection, BarProvider};
pub use provider_flatpak::{
    flatpak_install, flatpak_installed, flatpak_remove, flatpak_search, is_flatpak_id,
    SEED_APPS_FLATPAK,
};
pub use provider_plugins::{
    get_installed_plugins, plugin_dir, plugin_id_re, with_output, PluginProvider,
};
pub use provider_themes::{
    current_theme_dir, get_current_theme, installed_theme_ids, load_theme_catalog, theme_id_re,
    theme_install_dirs, ThemeProvider,
};
pub use provider_xbps::{
    rank_xbps_search, run_xbps_transaction, xbps_installed, xbps_package_show, xbps_pkg_name,
    XbpsProvider, SEED_APPS_XBPS,
};
pub use routing::{
    clear_store_wrapper, has_settings_section, run_open, run_settings, set_store_wrapper,
    settings_section, store_section, store_wrapper, store_wrapper_default, STORE_ENTRY,
    STORE_WRAPPER,
};
pub use window_manager::{
    clear_running_window_manager_override, parse_window_manager, product_window_manager_gate,
    running_window_manager, set_running_window_manager_override, window_manager_gate,
};

// CLI entry points live in the library so tests and integration probes can
// exercise dispatch and the per-command runners directly.
mod cli;
pub use cli::{
    check_window_manager_gate, dispatch, run_catalog, run_check, run_install, run_remove,
    run_search, search_timeout, usage,
};

/// Serializes tests that mutate process-wide environment variables or global
/// test seams. Public only so the crate's own unit tests in every module share
/// one lock.
#[doc(hidden)]
pub static ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(test)]
mod tests;
