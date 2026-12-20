use crate::helpers::{utc_now_rfc3339, Context};
use crate::model::{Catalog, Category, Item, SourceState};
use crate::provider_bars::BarProvider;
use crate::provider_plugins::PluginProvider;
use crate::provider_themes::ThemeProvider;
use crate::provider_xbps::XbpsProvider;
use crate::routing::has_settings_section;
use crate::window_manager::running_window_manager;
use serde_json::Value;

/// Provider is one product catalogue. Load fetches and normalizes the
/// category's items, reporting its source state and an error that stays
/// isolated to that category. Install and Remove change an item without
/// activating or applying it. refresh bypasses any fresh in-process cache.
pub trait Provider: Send + Sync {
    fn category(&self) -> Category;
    fn load(&self, ctx: &Context, refresh: bool) -> (Vec<Item>, SourceState, Option<String>);
    fn install(&self, ctx: &Context, id: &str) -> Result<(), String>;
    fn remove(&self, ctx: &Context, id: &str) -> Result<(), String>;
}

impl<T: Provider + ?Sized> Provider for Box<T> {
    fn category(&self) -> Category {
        (**self).category()
    }

    fn load(&self, ctx: &Context, refresh: bool) -> (Vec<Item>, SourceState, Option<String>) {
        (**self).load(ctx, refresh)
    }

    fn install(&self, ctx: &Context, id: &str) -> Result<(), String> {
        (**self).install(ctx, id)
    }

    fn remove(&self, ctx: &Context, id: &str) -> Result<(), String> {
        (**self).remove(ctx, id)
    }
}

/// providers is the ordered catalogue registry in rail order.
pub fn providers() -> Vec<Box<dyn Provider>> {
    vec![
        Box::new(XbpsProvider::new()),
        Box::new(BarProvider::new()),
        Box::new(PluginProvider::new()),
        Box::new(ThemeProvider::new()),
    ]
}

/// owned reports whether the item is present on the machine: fully installed,
/// or a partially installed bundle. A category's InstalledCount tallies its
/// owned items.
pub fn is_owned(item: &Item) -> bool {
    item.installed || item.installed_count > 0
}

/// BuildCatalog probes every provider concurrently and folds the results into
/// one catalogue in provider order. Each thread writes only its own result
/// slot, so a slow or failing source neither blocks nor aborts the others: its
/// error lands in that one category and the rest still render. Counts are
/// derived after all sources settle.
pub fn build_catalog<P: Provider>(ctx: &Context, provs: &[P], refresh: bool) -> Catalog {
    let results: Vec<(Vec<Item>, SourceState, Option<String>)> = std::thread::scope(|scope| {
        let handles: Vec<_> = provs
            .iter()
            .map(|p| scope.spawn(move || p.load(ctx, refresh)))
            .collect();
        handles
            .into_iter()
            .map(|handle| {
                handle.join().unwrap_or_else(|_| {
                    (
                        Vec::new(),
                        SourceState::default(),
                        Some("provider panicked".to_string()),
                    )
                })
            })
            .collect()
    });

    let mut cat = Catalog {
        generated_at: utc_now_rfc3339(),
        revision: String::new(),
        window_manager: running_window_manager(),
        offline: false,
        categories: Vec::with_capacity(provs.len()),
        items: Vec::new(),
    };
    let mut any_failure = false;
    let mut has_remote_items = false;
    for (p, (mut items, state, err)) in provs.iter().zip(results.into_iter()) {
        let mut c = p.category();
        c.offline = state.offline;
        c.cached_at = state.cached_at;
        if let Some(err) = err {
            c.error = err;
        } else {
            c.count = items.len() as i32;
            let settings = has_settings_section(&c.id);
            for item in &mut items {
                item.has_settings = settings;
                if is_owned(item) {
                    c.installed_count += 1;
                }
                if !is_builtin_catalog_item(item) {
                    has_remote_items = true;
                }
            }
            cat.items.append(&mut items);
        }
        if c.offline || !c.error.is_empty() {
            any_failure = true;
        }
        cat.categories.push(c);
    }
    // Built-ins ship with the app, so they do not prove that a remote source
    // or its cache was reachable. Cached remote items still count as usable
    // data.
    cat.offline = any_failure && !has_remote_items;
    cat
}

pub fn is_builtin_catalog_item(item: &Item) -> bool {
    item.metadata.get("core").and_then(Value::as_bool) == Some(true)
}

/// provider_for returns the provider owning category id, or None when none
/// does, so an unknown category is rejected before any source loads.
pub fn provider_for<'a, P: Provider>(provs: &'a [P], id: &str) -> Option<&'a P> {
    provs.iter().find(|p| p.category().id == id)
}
