use crate::catalog::{
    build_catalog, is_builtin_catalog_item, is_owned, provider_for, providers, Provider,
};
use crate::catalog_revision::{
    catalog_revision, read_seen_revision, seen_revision_path, write_seen_revision,
};
use crate::catalogdir::catalog_dir_for;
use crate::crashenv::scrub_quickshell_crash_env;
use crate::helpers::{format_unix_utc, Context};
use crate::model::{Catalog, Category, Item, SourceState};
use crate::provider_bars::BarProvider;
use crate::provider_flatpak::{is_flatpak_id, SEED_APPS_FLATPAK};
use crate::provider_plugins::{get_installed_plugins, plugin_dir, plugin_id_re, PluginProvider};
use crate::provider_themes::{get_current_theme, installed_theme_ids, theme_id_re, ThemeProvider};
use crate::provider_xbps::{rank_xbps_search, xbps_pkg_name, XbpsProvider, SEED_APPS_XBPS};
use crate::routing::{
    clear_store_wrapper, has_settings_section, run_open, run_settings, set_store_wrapper,
    settings_section, store_section, store_wrapper, store_wrapper_default,
};
use crate::window_manager::{
    clear_running_window_manager_override, parse_window_manager, product_window_manager_gate,
    running_window_manager, set_running_window_manager_override, window_manager_gate,
};
use crate::{dispatch, run_catalog, run_check, run_install, run_search, ENV_LOCK};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs;
use std::io::{self, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicI32, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

fn lock_env() -> std::sync::MutexGuard<'static, ()> {
    ENV_LOCK.lock().unwrap_or_else(|poison| poison.into_inner())
}

struct EnvGuard {
    saved: Vec<(String, Option<OsString>)>,
}

impl EnvGuard {
    fn new() -> Self {
        EnvGuard { saved: Vec::new() }
    }

    fn remember(&mut self, key: &str) {
        if self.saved.iter().any(|(name, _)| name == key) {
            return;
        }
        self.saved.push((key.to_string(), std::env::var_os(key)));
    }

    fn set(&mut self, key: &str, value: impl AsRef<std::ffi::OsStr>) {
        self.remember(key);
        std::env::set_var(key, value);
    }

    fn remove(&mut self, key: &str) {
        self.remember(key);
        std::env::remove_var(key);
    }
}

impl Drop for EnvGuard {
    fn drop(&mut self) {
        for (key, value) in self.saved.iter().rev() {
            match value {
                Some(value) => std::env::set_var(key, value),
                None => std::env::remove_var(key),
            }
        }
    }
}

static TEMP_COUNTER: AtomicUsize = AtomicUsize::new(0);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new() -> Self {
        let id = TEMP_COUNTER.fetch_add(1, Ordering::SeqCst);
        let path =
            std::env::temp_dir().join(format!("toren-store-test-{}-{}", std::process::id(), id));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("create temp dir");
        TempDir { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

#[derive(Clone)]
struct FakeProvider {
    category: Category,
    items: Vec<Item>,
    state: SourceState,
    err: Option<String>,
}

impl FakeProvider {
    fn new(category: Category) -> Self {
        FakeProvider {
            category,
            items: Vec::new(),
            state: SourceState::default(),
            err: None,
        }
    }
}

impl Provider for FakeProvider {
    fn category(&self) -> Category {
        self.category.clone()
    }

    fn load(&self, _ctx: &Context, _refresh: bool) -> (Vec<Item>, SourceState, Option<String>) {
        (self.items.clone(), self.state.clone(), self.err.clone())
    }

    fn install(&self, _ctx: &Context, _id: &str) -> Result<(), String> {
        Ok(())
    }

    fn remove(&self, _ctx: &Context, _id: &str) -> Result<(), String> {
        Ok(())
    }
}

struct CountingProvider {
    inner: FakeProvider,
    loads: Arc<AtomicI32>,
}

impl Provider for CountingProvider {
    fn category(&self) -> Category {
        self.inner.category()
    }

    fn load(&self, ctx: &Context, refresh: bool) -> (Vec<Item>, SourceState, Option<String>) {
        self.loads.fetch_add(1, Ordering::SeqCst);
        self.inner.load(ctx, refresh)
    }

    fn install(&self, ctx: &Context, id: &str) -> Result<(), String> {
        self.inner.install(ctx, id)
    }

    fn remove(&self, ctx: &Context, id: &str) -> Result<(), String> {
        self.inner.remove(ctx, id)
    }
}

struct FailWriter;

impl Write for FailWriter {
    fn write(&mut self, _buf: &[u8]) -> io::Result<usize> {
        Err(io::Error::new(io::ErrorKind::Other, "write failed"))
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn assert_has_keys(obj: &serde_json::Map<String, Value>, what: &str, keys: &[&str]) {
    for key in keys {
        assert!(
            obj.contains_key(*key),
            "{} JSON missing key {:?}: {}",
            what,
            key,
            Value::Object(obj.clone())
        );
    }
}

fn write_script(dir: &Path, name: &str, body: &str) -> PathBuf {
    let path = dir.join(name);
    fs::write(&path, body).expect("write script");
    let mut perms = fs::metadata(&path).unwrap().permissions();
    perms.set_mode(0o755);
    fs::set_permissions(&path, perms).unwrap();
    path
}

// ---------------------------------------------------------------------------
// catalog_test.go ports
// ---------------------------------------------------------------------------

#[test]
fn build_catalog_isolates_provider_failure() {
    let _lock = lock_env();
    let plugins = FakeProvider {
        category: Category {
            id: "plugins".to_string(),
            name: "Plugins".to_string(),
            group: "extend".to_string(),
            ..Category::default()
        },
        items: vec![Item {
            id: "market".to_string(),
            category: "plugins".to_string(),
            installed: true,
            ..Item::default()
        }],
        ..FakeProvider::new(Category::default())
    };
    let locks = FakeProvider {
        category: Category {
            id: "locks".to_string(),
            name: "Lockscreens".to_string(),
            group: "wear".to_string(),
            ..Category::default()
        },
        err: Some("offline".to_string()),
        ..FakeProvider::new(Category::default())
    };
    let got = build_catalog(&Context::new(), &[plugins, locks], false);
    assert_eq!(got.items.len(), 1);
    assert_eq!(got.items[0].id, "market");
    assert_eq!(got.categories[0].installed_count, 1);
    assert_eq!(got.categories[1].error, "offline");
}

#[test]
fn build_catalog_counts_and_offline() {
    let _lock = lock_env();
    let provider = FakeProvider {
        category: Category {
            id: "rices".to_string(),
            name: "Rices".to_string(),
            group: "wear".to_string(),
            ..Category::default()
        },
        items: vec![
            Item {
                id: "worn".to_string(),
                category: "rices".to_string(),
                installed: true,
                active: true,
                ..Item::default()
            },
            Item {
                id: "running".to_string(),
                category: "rices".to_string(),
                installed: true,
                enabled: true,
                ..Item::default()
            },
            Item {
                id: "starter".to_string(),
                category: "rices".to_string(),
                installed_count: 2,
                total_count: 3,
                ..Item::default()
            },
            Item {
                id: "browse".to_string(),
                category: "rices".to_string(),
                ..Item::default()
            },
        ],
        state: SourceState {
            offline: true,
            cached_at: "2026-07-01T00:00:00Z".to_string(),
        },
        err: None,
    };
    let got = build_catalog(&Context::new(), &[provider], false);
    assert_eq!(got.items.len(), 4);
    let cat = &got.categories[0];
    assert_eq!(cat.count, 4);
    assert_eq!(cat.installed_count, 3);
    assert!(cat.offline);
    assert_eq!(cat.cached_at, "2026-07-01T00:00:00Z");
    assert!(!got.offline);
}

#[test]
fn build_catalog_offline_only_when_empty() {
    let _lock = lock_env();
    let serving = FakeProvider {
        category: Category {
            id: "rices".to_string(),
            ..Category::default()
        },
        items: vec![Item {
            id: "cached".to_string(),
            category: "rices".to_string(),
            ..Item::default()
        }],
        state: SourceState {
            offline: true,
            ..SourceState::default()
        },
        err: None,
    };
    assert!(!build_catalog(&Context::new(), &[serving], false).offline);

    let mut core = BTreeMap::new();
    core.insert("core".to_string(), Value::Bool(true));
    let builtin = FakeProvider {
        category: Category {
            id: "barstyles".to_string(),
            name: "Bars".to_string(),
            group: "wear".to_string(),
            ..Category::default()
        },
        items: vec![Item {
            id: "sumi".to_string(),
            category: "barstyles".to_string(),
            metadata: core,
            ..Item::default()
        }],
        ..FakeProvider::new(Category::default())
    };
    let failing = FakeProvider {
        category: Category {
            id: "rices".to_string(),
            ..Category::default()
        },
        err: Some("source unreachable".to_string()),
        ..FakeProvider::new(Category::default())
    };
    assert!(build_catalog(&Context::new(), &[builtin, failing], false).offline);

    let empty = FakeProvider {
        category: Category {
            id: "rices".to_string(),
            ..Category::default()
        },
        err: Some("source unreachable".to_string()),
        ..FakeProvider::new(Category::default())
    };
    assert!(build_catalog(&Context::new(), &[empty], false).offline);
}

#[test]
fn run_catalog_category_resolves_before_load() {
    let _lock = lock_env();
    let mut env = EnvGuard::new();
    let tmp = TempDir::new();
    env.set("XDG_CACHE_HOME", tmp.path());

    let plugin_loads = Arc::new(AtomicI32::new(0));
    let rice_loads = Arc::new(AtomicI32::new(0));
    let provs = vec![
        CountingProvider {
            inner: FakeProvider {
                category: Category {
                    id: "plugins".to_string(),
                    name: "Plugins".to_string(),
                    ..Category::default()
                },
                items: vec![Item {
                    id: "market".to_string(),
                    category: "plugins".to_string(),
                    ..Item::default()
                }],
                ..FakeProvider::new(Category::default())
            },
            loads: plugin_loads.clone(),
        },
        CountingProvider {
            inner: FakeProvider {
                category: Category {
                    id: "rices".to_string(),
                    name: "Rices".to_string(),
                    ..Category::default()
                },
                items: vec![Item {
                    id: "nord".to_string(),
                    category: "rices".to_string(),
                    ..Item::default()
                }],
                ..FakeProvider::new(Category::default())
            },
            loads: rice_loads.clone(),
        },
    ];
    let reset = || {
        plugin_loads.store(0, Ordering::SeqCst);
        rice_loads.store(0, Ordering::SeqCst);
    };
    let loads = || {
        (
            plugin_loads.load(Ordering::SeqCst),
            rice_loads.load(Ordering::SeqCst),
        )
    };

    let mut buf = Vec::new();
    run_catalog(&mut buf, &provs, &["--category", "plugins"]).unwrap();
    assert_eq!(loads(), (1, 0));
    let got: Catalog = serde_json::from_slice(&buf).unwrap();
    assert_eq!(got.categories.len(), 1);
    assert_eq!(got.categories[0].id, "plugins");
    assert_eq!(got.items.len(), 1);

    reset();
    assert!(run_catalog(&mut FailWriter, &provs, &["--category", "bundles"]).is_err());
    assert_eq!(loads(), (0, 0));

    reset();
    assert!(run_catalog(&mut FailWriter, &provs, &["--category", ""]).is_err());
    assert_eq!(loads(), (0, 0));

    reset();
    let mut sink = Vec::new();
    run_catalog(&mut sink, &provs, &[] as &[&str]).unwrap();
    assert_eq!(loads(), (1, 1));
}

#[test]
fn run_catalog_propagates_write_error() {
    let _lock = lock_env();
    let mut env = EnvGuard::new();
    let tmp = TempDir::new();
    env.set("XDG_CACHE_HOME", tmp.path());
    let provs: Vec<FakeProvider> = Vec::new();
    let err = run_catalog(&mut FailWriter, &provs, &[] as &[&str]).unwrap_err();
    assert!(err.contains("write failed"), "error was {:?}", err);
}

#[test]
fn run_catalog_acknowledges_only_full_catalogue_with_items() {
    let _lock = lock_env();
    let mut env = EnvGuard::new();
    let tmp = TempDir::new();
    env.set("XDG_CACHE_HOME", tmp.path());

    let with_item = FakeProvider {
        category: Category {
            id: "plugins".to_string(),
            ..Category::default()
        },
        items: vec![Item {
            id: "market".to_string(),
            category: "plugins".to_string(),
            ..Item::default()
        }],
        ..FakeProvider::new(Category::default())
    };
    let empty = FakeProvider {
        category: Category {
            id: "plugins".to_string(),
            ..Category::default()
        },
        ..FakeProvider::new(Category::default())
    };

    // A category-scoped query never acknowledges, even with items.
    let mut buf = Vec::new();
    run_catalog(&mut buf, &[with_item.clone()], &["--category", "plugins"]).unwrap();
    assert_eq!(read_seen_revision(), "");

    // An empty full catalogue never becomes the seen baseline.
    let mut buf = Vec::new();
    run_catalog(&mut buf, &[empty], &[] as &[&str]).unwrap();
    assert_eq!(read_seen_revision(), "");

    // A full catalogue with items acknowledges its revision.
    let mut buf = Vec::new();
    run_catalog(&mut buf, &[with_item], &[] as &[&str]).unwrap();
    let got: Catalog = serde_json::from_slice(&buf).unwrap();
    assert_eq!(read_seen_revision(), got.revision);
}

#[test]
fn dispatch_errors() {
    let _lock = lock_env();
    let cases: Vec<(&str, Vec<&str>, &str)> = vec![
        ("no command", vec![], "no command"),
        ("unknown command", vec!["wibble"], "unknown command"),
        (
            "install too few args",
            vec!["install", "plugins"],
            "install needs",
        ),
        (
            "install unknown category",
            vec!["install", "nope", "x"],
            "unknown category",
        ),
        (
            "catalog unknown flag",
            vec!["catalog", "--wat"],
            "unknown catalog flag",
        ),
        (
            "catalog category needs value",
            vec!["catalog", "--category"],
            "needs",
        ),
        (
            "catalog unknown category",
            vec!["catalog", "--category", "nope"],
            "unknown category",
        ),
        (
            "catalog empty category",
            vec!["catalog", "--category", ""],
            "non-empty",
        ),
        (
            "remove too few args",
            vec!["remove", "apps"],
            "remove needs",
        ),
        (
            "open invalid",
            vec!["open", "nope"],
            "open needs a valid section",
        ),
        (
            "settings too many",
            vec!["settings", "rices", "id", "x"],
            "settings needs",
        ),
        (
            "settings unknown category",
            vec!["settings", "nope"],
            "unknown settings category",
        ),
        ("search no args", vec!["search"], "search needs one query"),
    ];
    for (name, args, want) in cases {
        let err = dispatch(&args).expect_err(name);
        assert!(
            err.contains(want),
            "{}: error {:?}, want substring {:?}",
            name,
            err,
            want
        );
    }
}

#[test]
fn catalog_json_contract() {
    let mut cat = Catalog {
        generated_at: "2026-07-29T00:00:00Z".to_string(),
        offline: true,
        categories: vec![Category {
            id: "plugins".to_string(),
            name: "Plugins".to_string(),
            group: "extend".to_string(),
            description: "d".to_string(),
            count: 2,
            installed_count: 1,
            offline: true,
            cached_at: "2026-07-01T00:00:00Z".to_string(),
            error: "boom".to_string(),
        }],
        items: vec![Item {
            id: "market".to_string(),
            category: "plugins".to_string(),
            name: "Market".to_string(),
            summary: "s".to_string(),
            description: "d".to_string(),
            art: "a.png".to_string(),
            author: "me".to_string(),
            version: "1.2.3".to_string(),
            compatibility: "toren>=1".to_string(),
            screenshots: vec!["s.png".to_string()],
            tags: vec!["tag".to_string()],
            installed: true,
            active: true,
            enabled: true,
            installed_count: 1,
            total_count: 3,
            update_available: true,
            ..Item::default()
        }],
        ..Catalog::default()
    };
    let mut metadata = BTreeMap::new();
    metadata.insert("slug".to_string(), Value::String("market".to_string()));
    metadata.insert("nested".to_string(), json!({"list": [1, "two", null]}));
    cat.items[0].metadata = metadata;

    let text = serde_json::to_string(&cat).unwrap();
    let value: Value = serde_json::from_str(&text).unwrap();
    let obj = value.as_object().unwrap();
    assert_has_keys(
        obj,
        "catalog",
        &["generatedAt", "offline", "categories", "items"],
    );
    assert_has_keys(
        obj["categories"].as_array().unwrap()[0]
            .as_object()
            .unwrap(),
        "category",
        &[
            "id",
            "name",
            "group",
            "description",
            "count",
            "installedCount",
            "offline",
            "cachedAt",
            "error",
        ],
    );
    assert_has_keys(
        obj["items"].as_array().unwrap()[0].as_object().unwrap(),
        "item",
        &[
            "id",
            "category",
            "name",
            "summary",
            "description",
            "art",
            "author",
            "version",
            "compatibility",
            "screenshots",
            "tags",
            "installed",
            "active",
            "enabled",
            "installedCount",
            "totalCount",
            "updateAvailable",
            "metadata",
        ],
    );

    // Metadata round-trips arbitrary JSON unchanged.
    let parsed: Catalog = serde_json::from_str(&text).unwrap();
    assert_eq!(parsed.items[0].metadata, cat.items[0].metadata);
    assert_eq!(parsed, cat);

    let empty_text = serde_json::to_string(&build_catalog(
        &Context::new(),
        &[] as &[FakeProvider],
        false,
    ))
    .unwrap();
    assert!(
        empty_text.contains("\"categories\":[]"),
        "empty categories must render []: {}",
        empty_text
    );
    assert!(
        empty_text.contains("\"items\":[]"),
        "empty items must render []: {}",
        empty_text
    );
}

struct BlockingGate {
    started: Mutex<usize>,
    started_cv: Condvar,
    release: Mutex<bool>,
    release_cv: Condvar,
}

struct BlockingProvider {
    category: Category,
    item: Item,
    gate: Arc<BlockingGate>,
}

impl Provider for BlockingProvider {
    fn category(&self) -> Category {
        self.category.clone()
    }

    fn load(&self, _ctx: &Context, _refresh: bool) -> (Vec<Item>, SourceState, Option<String>) {
        {
            let mut started = self.gate.started.lock().unwrap_or_else(|p| p.into_inner());
            *started += 1;
            self.gate.started_cv.notify_all();
        }
        let mut released = self.gate.release.lock().unwrap_or_else(|p| p.into_inner());
        while !*released {
            released = self
                .gate
                .release_cv
                .wait(released)
                .unwrap_or_else(|p| p.into_inner());
        }
        (vec![self.item.clone()], SourceState::default(), None)
    }

    fn install(&self, _ctx: &Context, _id: &str) -> Result<(), String> {
        Ok(())
    }

    fn remove(&self, _ctx: &Context, _id: &str) -> Result<(), String> {
        Ok(())
    }
}

#[test]
fn build_catalog_runs_providers_concurrently() {
    let _lock = lock_env();
    const N: usize = 4;
    let gate = Arc::new(BlockingGate {
        started: Mutex::new(0),
        started_cv: Condvar::new(),
        release: Mutex::new(false),
        release_cv: Condvar::new(),
    });
    let provs: Vec<BlockingProvider> = (0..N)
        .map(|i| BlockingProvider {
            category: Category {
                id: format!("cat{}", i),
                name: format!("cat{}", i),
                ..Category::default()
            },
            item: Item {
                id: format!("item{}", i),
                category: format!("cat{}", i),
                ..Item::default()
            },
            gate: gate.clone(),
        })
        .collect();

    let build_gate = gate.clone();
    let handle = std::thread::spawn(move || build_catalog(&Context::new(), &provs, false));

    let mut started = gate.started.lock().unwrap_or_else(|p| p.into_inner());
    let deadline = Instant::now() + Duration::from_secs(2);
    while *started < N {
        let now = Instant::now();
        if now >= deadline {
            drop(started);
            *gate.release.lock().unwrap_or_else(|p| p.into_inner()) = true;
            gate.release_cv.notify_all();
            let _ = handle.join();
            panic!("providers did not all enter load: fan-out is serialized");
        }
        let (guard, _) = gate
            .started_cv
            .wait_timeout(started, deadline - now)
            .unwrap_or_else(|p| p.into_inner());
        started = guard;
    }
    drop(started);
    *gate.release.lock().unwrap_or_else(|p| p.into_inner()) = true;
    gate.release_cv.notify_all();
    let _ = build_gate;

    let got = handle.join().expect("BuildCatalog did not finish");
    assert_eq!(got.categories.len(), N);
    assert_eq!(got.items.len(), N);
    for i in 0..N {
        assert_eq!(
            got.categories[i].id,
            format!("cat{}", i),
            "category order not preserved"
        );
        assert_eq!(
            got.items[i].id,
            format!("item{}", i),
            "item order not preserved"
        );
    }
}

#[test]
fn catalog_json_zero_state_contract() {
    let top = Catalog {
        categories: vec![],
        items: vec![],
        ..Catalog::default()
    };
    let top_text = serde_json::to_string(&top).unwrap();
    let tm: Value = serde_json::from_str(&top_text).unwrap();
    let tm_obj = tm.as_object().unwrap();
    assert_has_keys(
        tm_obj,
        "catalog",
        &["generatedAt", "offline", "categories", "items"],
    );
    assert!(!tm_obj.contains_key("revision"));
    assert!(!tm_obj.contains_key("windowManager"));

    let item_text = serde_json::to_string(&Item::default()).unwrap();
    let item_value: Value = serde_json::from_str(&item_text).unwrap();
    let im = item_value.as_object().unwrap();
    assert_has_keys(
        im,
        "item",
        &[
            "id",
            "category",
            "name",
            "installed",
            "active",
            "enabled",
            "updateAvailable",
            "installedCount",
            "totalCount",
            "downloadPaused",
            "unavailable",
        ],
    );
    for key in [
        "summary",
        "description",
        "art",
        "author",
        "version",
        "compatibility",
        "screenshots",
        "tags",
        "metadata",
        "artRaw",
        "manifest",
        "manifestSha256",
        "installedVersion",
        "downloadPauseReason",
        "accent",
        "initials",
        "surface",
        "upstream",
        "discord",
        "kind",
        "license",
        "stars",
        "verificationStatus",
        "listedAt",
        "requiredWindowManager",
        "requiredPackageManagers",
        "unavailableEdition",
        "unavailableReason",
        "hasSettings",
    ] {
        assert!(
            !im.contains_key(key),
            "optional item key {:?} must be omitted at zero: {}",
            key,
            item_text
        );
    }

    let cat_text = serde_json::to_string(&Category::default()).unwrap();
    let cat_value: Value = serde_json::from_str(&cat_text).unwrap();
    let cm = cat_value.as_object().unwrap();
    assert_has_keys(
        cm,
        "category",
        &[
            "id",
            "name",
            "group",
            "description",
            "count",
            "installedCount",
        ],
    );
    for key in ["offline", "cachedAt", "error"] {
        assert!(
            !cm.contains_key(key),
            "optional category key {:?} must be omitted at zero: {}",
            key,
            cat_text
        );
    }
}

// ---------------------------------------------------------------------------
// catalog_revision_test.go ports and extra revision checks
// ---------------------------------------------------------------------------

#[test]
fn catalog_revision_stable_and_sensitive() {
    let a = Catalog {
        items: vec![
            Item {
                category: "rices".to_string(),
                id: "nord".to_string(),
                version: "1.0".to_string(),
                ..Item::default()
            },
            Item {
                category: "plugins".to_string(),
                id: "market".to_string(),
                version: "2.0".to_string(),
                ..Item::default()
            },
        ],
        ..Catalog::default()
    };
    let b = Catalog {
        items: vec![a.items[1].clone(), a.items[0].clone()],
        ..Catalog::default()
    };
    assert_eq!(catalog_revision(&a), catalog_revision(&b));
    assert_eq!(catalog_revision(&a).len(), 64);

    let mut c = a.clone();
    c.items[0].version = "1.1".to_string();
    assert_ne!(catalog_revision(&a), catalog_revision(&c));

    let mut d = a.clone();
    d.items[0].upstream = "https://example.com/nord".to_string();
    assert_ne!(catalog_revision(&a), catalog_revision(&d));

    let mut paused = a.clone();
    paused.items[0].download_paused = true;
    assert_ne!(catalog_revision(&a), catalog_revision(&paused));
    let mut paused2 = paused.clone();
    paused2.items[0].download_pause_reason = "maintenance".to_string();
    assert_ne!(catalog_revision(&paused), catalog_revision(&paused2));

    let mut gated = a.clone();
    gated.items[0].required_window_manager = "hyprland".to_string();
    assert_ne!(catalog_revision(&a), catalog_revision(&gated));

    let mut pm = a.clone();
    pm.items[0].required_package_managers = vec!["xbps".to_string(), "flatpak".to_string()];
    let mut pm2 = a.clone();
    pm2.items[0].required_package_managers = vec!["flatpak".to_string(), "xbps".to_string()];
    assert_eq!(catalog_revision(&pm), catalog_revision(&pm2));
    assert_ne!(catalog_revision(&a), catalog_revision(&pm));
}

#[test]
fn seen_revision_roundtrip_and_empty_noop() {
    let _lock = lock_env();
    let mut env = EnvGuard::new();
    let tmp = TempDir::new();
    env.set("XDG_CACHE_HOME", tmp.path());
    env.remove("HOME");
    write_seen_revision("");
    assert!(!seen_revision_path().exists());
    write_seen_revision("abc123");
    assert_eq!(read_seen_revision(), "abc123");
    let raw = fs::read_to_string(seen_revision_path()).unwrap();
    assert_eq!(raw, "abc123\n");
}

#[test]
fn utc_timestamp_rfc3339_format() {
    assert_eq!(format_unix_utc(0), "1970-01-01T00:00:00Z");
    assert_eq!(format_unix_utc(1_700_000_000), "2023-11-14T22:13:20Z");
    let now = crate::helpers::utc_now_rfc3339();
    assert_eq!(now.len(), 20);
    assert!(now.ends_with('Z'));
    assert_eq!(&now[4..5], "-");
    assert_eq!(&now[7..8], "-");
    assert_eq!(&now[10..11], "T");
    assert_eq!(&now[13..14], ":");
    assert_eq!(&now[16..17], ":");
}

// ---------------------------------------------------------------------------
// crashenv_test.go port
// ---------------------------------------------------------------------------

#[test]
fn crash_env_scrub() {
    let _lock = lock_env();
    let mut env = EnvGuard::new();
    let crash_vars = [
        "__QUICKSHELL_CRASH_INFO_FD",
        "__QUICKSHELL_CRASH_DUMP_PID",
        "__QUICKSHELL_CRASH_DUMP_FD",
        "__QUICKSHELL_CRASH_LOG_FD",
        "__QUICKSHELL_CRASH_SIGNAL",
    ];
    for name in crash_vars {
        env.set(name, "7");
    }
    env.set("TOREN_STORE_CRASHENV_KEEP", "keep-me");

    scrub_quickshell_crash_env();

    let out = Command::new("env").output().expect("env");
    assert!(out.status.success());
    let text = String::from_utf8_lossy(&out.stdout);
    let mut child = std::collections::HashMap::new();
    for line in text.split('\n') {
        if let Some((key, value)) = line.split_once('=') {
            child.insert(key.to_string(), value.to_string());
        }
    }
    for name in crash_vars {
        assert!(
            !child.contains_key(name),
            "child still sees {}={:?}; the scrub did not reach the environment",
            name,
            child.get(name)
        );
    }
    assert_eq!(
        child.get("TOREN_STORE_CRASHENV_KEEP").map(String::as_str),
        Some("keep-me"),
        "the scrub was too broad"
    );
}

// ---------------------------------------------------------------------------
// provider_plugins_test.go and provider_themes.go tests
// ---------------------------------------------------------------------------

#[test]
fn plugin_id_grammar() {
    for id in ["a", "pomodoro", "weather-radar", "2fast"] {
        assert!(plugin_id_re().is_match(id), "{:?} should match", id);
    }
    for id in [
        "",
        "-lead",
        "UPPER",
        "has space",
        "snake_case",
        "esc/slash",
        "../escape",
    ] {
        assert!(!plugin_id_re().is_match(id), "{:?} should not match", id);
    }
}

#[test]
fn theme_id_grammar() {
    for id in ["a", "toren-dark", "mocha.luna", "n-2_o.1"] {
        assert!(theme_id_re().is_match(id), "{:?} should match", id);
    }
    for id in [
        "",
        ".hidden",
        "-lead",
        "UPPER",
        "has space",
        "esc/slash",
        "../escape",
    ] {
        assert!(!theme_id_re().is_match(id), "{:?} should not match", id);
    }
}

#[test]
fn plugin_provider_installed() {
    let _lock = lock_env();
    let mut env = EnvGuard::new();
    let tmp = TempDir::new();
    env.set("XDG_DATA_HOME", tmp.path());
    env.set("XDG_CONFIG_HOME", tmp.path().join("config"));
    env.set("TOREN_CATALOG_DIR", tmp.path().join("catalog"));

    let p = PluginProvider::new();
    let (items, _state, err) = p.load(&Context::new(), false);
    assert!(err.is_none(), "unexpected error loading plugins: {:?}", err);
    assert!(
        items.is_empty(),
        "empty install root should list no plugins, got {:?}",
        items
    );

    fs::create_dir_all(plugin_dir().join("realwidget")).unwrap();
    let (items, _state, err) = p.load(&Context::new(), false);
    assert!(err.is_none());
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].id, "realwidget");
    assert!(items[0].installed);
}

#[test]
fn plugin_provider_catalog_merge_and_grammar() {
    let _lock = lock_env();
    let mut env = EnvGuard::new();
    let tmp = TempDir::new();
    env.set("XDG_DATA_HOME", tmp.path());
    env.set("TOREN_CATALOG_DIR", tmp.path());
    env.remove("ASURA_CATALOG_DIR");

    let plugin_cat = tmp.path().join("plugins");
    fs::create_dir_all(&plugin_cat).unwrap();
    fs::write(
        plugin_cat.join("beta.json"),
        r#"{"id":"beta","name":"Alpha Plugin","category":"plugins"}"#,
    )
    .unwrap();
    fs::write(
        plugin_cat.join("alpha.json"),
        r#"{"id":"alpha","name":"Alpha Plugin","category":"plugins"}"#,
    )
    .unwrap();
    fs::write(
        plugin_cat.join("badid.json"),
        r#"{"id":"Bad_ID","name":"Nope"}"#,
    )
    .unwrap();
    fs::write(plugin_cat.join("broken.json"), "{not json").unwrap();
    fs::write(
        plugin_cat.join("ignored.txt"),
        r#"{"id":"txt","name":"Txt"}"#,
    )
    .unwrap();
    fs::create_dir_all(plugin_dir().join("zeta")).unwrap();

    let p = PluginProvider::new();
    let (items, _state, err) = p.load(&Context::new(), false);
    assert!(err.is_none());
    let ids: Vec<&str> = items.iter().map(|i| i.id.as_str()).collect();
    assert_eq!(ids, vec!["alpha", "beta", "zeta"]);
    assert!(items.iter().all(|i| i.category == "plugins"));
    assert_eq!(items[0].name, "Alpha Plugin");
    assert_eq!(items[1].name, "Alpha Plugin");
    assert!(!items[0].installed);
    assert!(items[2].installed);
    assert!(get_installed_plugins().contains_key("zeta"));
}

#[test]
fn plugin_provider_install_and_remove_paths() {
    let _lock = lock_env();
    let mut env = EnvGuard::new();
    let tmp = TempDir::new();
    env.set("XDG_DATA_HOME", tmp.path());
    env.set("TOREN_CATALOG_DIR", tmp.path());
    env.set("PATH", tmp.path().join("bin"));
    fs::create_dir_all(tmp.path().join("plugins")).unwrap();
    fs::write(
        tmp.path().join("plugins").join("withup.json"),
        r#"{"id":"withup","name":"With Upstream","upstream":"https://example.com/up.git"}"#,
    )
    .unwrap();
    fs::create_dir_all(tmp.path().join("bin")).unwrap();

    let p = PluginProvider::new();
    let err = p.install(&Context::new(), "Bad_ID").unwrap_err();
    assert_eq!(err, "invalid plugin id \"Bad_ID\"");
    let err = p.install(&Context::new(), "missing").unwrap_err();
    assert_eq!(
        err,
        "plugin \"missing\" has no upstream to install from and toren is not installed"
    );
    let err = p.install(&Context::new(), "withup").unwrap_err();
    assert_eq!(
        err,
        "toren is not installed; run toren plugin install https://example.com/up.git"
    );

    // With toren available but no upstream, the store points at the CLI.
    write_script(&tmp.path().join("bin"), "toren", "#!/bin/sh\nexit 0\n");
    let err = p.install(&Context::new(), "missing").unwrap_err();
    assert_eq!(
        err,
        "plugin \"missing\" has no upstream to install from; use toren plugin install <git-url|dir>"
    );
    p.install(&Context::new(), "withup").unwrap();

    // Failure output is folded into the error sentence.
    write_script(
        &tmp.path().join("bin"),
        "toren",
        "#!/bin/sh\necho 'clone refused' >&2\nexit 3\n",
    );
    let err = p.install(&Context::new(), "withup").unwrap_err();
    assert_eq!(err, "install failed: clone refused (exit status 3)");
    let err = p.remove(&Context::new(), "withup").unwrap_err();
    assert_eq!(err, "remove failed: clone refused (exit status 3)");

    // Without toren, removal deletes the installed folder.
    env.set("PATH", tmp.path().join("emptybin"));
    fs::create_dir_all(tmp.path().join("emptybin")).unwrap();
    fs::create_dir_all(plugin_dir().join("gone").join("nested")).unwrap();
    p.remove(&Context::new(), "gone").unwrap();
    assert!(!plugin_dir().join("gone").exists());
    p.remove(&Context::new(), "gone").unwrap();
}

#[test]
fn plugin_provider_install_monorepo_subdir() {
    let _lock = lock_env();
    let mut env = EnvGuard::new();
    let tmp = TempDir::new();
    env.set("XDG_DATA_HOME", tmp.path());
    env.set("TOREN_CATALOG_DIR", tmp.path());
    env.set("PATH", tmp.path().join("bin"));
    fs::create_dir_all(tmp.path().join("plugins")).unwrap();
    fs::write(
        tmp.path().join("plugins").join("sysmon-glance.json"),
        r#"{"id":"sysmon-glance","name":"Sysmon Glance","upstream":"https://example.com/monorepo.git"}"#,
    )
    .unwrap();
    fs::create_dir_all(tmp.path().join("bin")).unwrap();

    write_script(
        &tmp.path().join("bin"),
        "toren",
        "#!/bin/sh\nif [ \"$1\" = \"plugin\" ] && [ \"$2\" = \"install\" ]; then\n  if [ -f \"$3/manifest.json\" ]; then\n    exit 0\n  fi\n  echo \"toren plugin install: no manifest.json in /tmp/staging/src\" >&2\n  exit 1\nfi\nexit 1\n",
    );
    write_script(
        &tmp.path().join("bin"),
        "git",
        "#!/bin/sh\nfor last in \"$@\"; do :; done\n/bin/mkdir -p \"$last/plugins/sysmon-glance\"\necho '{\"id\":\"sysmon-glance\"}' > \"$last/plugins/sysmon-glance/manifest.json\"\nexit 0\n",
    );

    let p = PluginProvider::new();
    p.install(&Context::new(), "sysmon-glance").unwrap();
}

#[test]
fn theme_provider_installed_and_active() {
    let _lock = lock_env();
    let mut env = EnvGuard::new();
    let tmp = TempDir::new();
    env.set("XDG_DATA_HOME", tmp.path());
    let cfg = tmp.path().join("config");
    env.set("XDG_CONFIG_HOME", &cfg);
    env.set("TOREN_CATALOG_DIR", tmp.path().join("catalog"));
    env.set("HOME", tmp.path());

    fs::create_dir_all(tmp.path().join("toren").join("themes").join("obsidian")).unwrap();
    fs::create_dir_all(cfg.join("toren").join("current")).unwrap();
    fs::write(
        cfg.join("toren").join("current").join("theme.name"),
        "obsidian\n",
    )
    .unwrap();

    let p = ThemeProvider::new();
    let (items, _state, err) = p.load(&Context::new(), false);
    assert!(err.is_none());
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].id, "obsidian");
    assert!(items[0].installed);
    assert!(items[0].active);
    for item in &items {
        match item.id.as_str() {
            "toren-dark" | "toren-cyber" | "catppuccin-mocha" | "tokyo-night" | "nord-aurora" => {
                panic!("phantom theme {} is offered nowhere in the shell", item.id)
            }
            _ => {}
        }
    }

    let err = p.install(&Context::new(), "not-on-disk").unwrap_err();
    assert_eq!(
        err,
        "theme \"not-on-disk\" is not installed; install its files first"
    );

    // The legacy bare theme.name is honoured as a fallback, never over the
    // current-theme file.
    fs::create_dir_all(tmp.path().join(".config").join("toren")).unwrap();
    fs::write(
        tmp.path().join(".config").join("toren").join("theme.name"),
        "elsewhere\n",
    )
    .unwrap();
    let (items, _state, err) = p.load(&Context::new(), false);
    assert!(err.is_none());
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].id, "obsidian");
    assert!(items[0].active);
    assert_eq!(get_current_theme(), "obsidian");
}

#[test]
fn theme_provider_install_remove_and_catalog_sort() {
    let _lock = lock_env();
    let mut env = EnvGuard::new();
    let tmp = TempDir::new();
    let cfg = tmp.path().join("config");
    env.set("XDG_DATA_HOME", tmp.path());
    env.set("XDG_CONFIG_HOME", &cfg);
    env.set("TOREN_CATALOG_DIR", tmp.path());
    env.set("HOME", tmp.path());
    env.remove("ASURA_CATALOG_DIR");

    let theme_cat = tmp.path().join("themes");
    fs::create_dir_all(&theme_cat).unwrap();
    fs::write(
        theme_cat.join("b.json"),
        r#"{"id":"zeta","name":"Beta","category":"themes"}"#,
    )
    .unwrap();
    fs::write(
        theme_cat.join("a.json"),
        r#"{"id":"alpha","name":"Beta","category":"themes"}"#,
    )
    .unwrap();
    fs::write(
        theme_cat.join("bad.json"),
        r#"{"id":"../bad","name":"Bad"}"#,
    )
    .unwrap();

    fs::create_dir_all(tmp.path().join("toren").join("themes").join("alpha")).unwrap();
    fs::create_dir_all(cfg.join("toren").join("themes").join("installed-only")).unwrap();
    let p = ThemeProvider::new();
    let (items, _state, err) = p.load(&Context::new(), false);
    assert!(err.is_none());
    let ids: Vec<&str> = items.iter().map(|i| i.id.as_str()).collect();
    // sorted by Name then ID: all named Beta/installed-only lower-case? The
    // installed-only item's Name is its id, so "Beta" sorts before "installed-only".
    assert_eq!(ids, vec!["alpha", "zeta", "installed-only"]);
    assert!(items[0].installed);
    assert!(!items[1].installed);
    assert!(items[2].installed);
    assert!(installed_theme_ids().contains_key("alpha"));

    let err = p.remove(&Context::new(), "Bad").unwrap_err();
    assert_eq!(err, "invalid theme id \"Bad\"");
    p.install(&Context::new(), "alpha").unwrap();
    assert_eq!(
        fs::read_to_string(cfg.join("toren").join("current").join("theme.name")).unwrap(),
        "alpha\n"
    );
    assert_eq!(get_current_theme(), "alpha");
    let err = p.remove(&Context::new(), "alpha").unwrap_err();
    assert_eq!(
        err,
        "theme \"alpha\" is active; activate another theme first"
    );

    p.remove(&Context::new(), "installed-only").unwrap();
    assert!(!cfg
        .join("toren")
        .join("themes")
        .join("installed-only")
        .exists());
}

// ---------------------------------------------------------------------------
// provider_xbps_test.go ports and provider behavior checks
// ---------------------------------------------------------------------------

#[test]
fn xbps_provider_category() {
    let p = XbpsProvider::new();
    let cat = p.category();
    assert_eq!(cat.id, "apps");
    assert_eq!(cat.group, "find");
}

#[test]
fn xbps_package_name_validation() {
    for valid in ["vlc", "obs-studio", "libx11", "gcc-14.2.0_1", "linux6.12"] {
        assert!(
            xbps_pkg_name().is_match(valid),
            "expected {:?} to be valid xbps package name",
            valid
        );
    }
    for invalid in ["-vlc", "vlc;rm -rf /", "vlc&foo", "vlc|bar", ""] {
        assert!(
            !xbps_pkg_name().is_match(invalid),
            "expected {:?} to be rejected as xbps package name",
            invalid
        );
    }
}

#[test]
fn flatpak_id_grammar() {
    for valid in [
        "org.mozilla.firefox",
        "com.discordapp.Discord",
        "md.obsidian.Obsidian",
    ] {
        assert!(
            is_flatpak_id(valid),
            "expected {:?} valid flatpak id",
            valid
        );
    }
    for invalid in ["firefox", "vlc", "../bad.id", "two.parts"] {
        assert!(
            !is_flatpak_id(invalid),
            "expected {:?} invalid flatpak id",
            invalid
        );
    }
}

#[test]
fn providers_registry_and_seed_counts() {
    let _lock = lock_env();
    assert_eq!(SEED_APPS_XBPS.len(), 31);
    assert_eq!(SEED_APPS_FLATPAK.len(), 6);
    let provs = providers();
    let ids: Vec<String> = provs.iter().map(|p| p.category().id).collect();
    assert_eq!(ids, vec!["apps", "barstyles", "plugins", "themes"]);
    assert!(provider_for(&provs, "plugins").is_some());
    assert!(provider_for(&provs, "nope").is_none());
    assert!(is_builtin_catalog_item(&Item {
        metadata: {
            let mut map = BTreeMap::new();
            map.insert("core".to_string(), Value::Bool(true));
            map
        },
        ..Item::default()
    }));
    assert!(!is_owned(&Item::default()));
    assert!(is_owned(&Item {
        installed: true,
        ..Item::default()
    }));
    assert!(is_owned(&Item {
        installed_count: 1,
        ..Item::default()
    }));
}

#[test]
fn rank_xbps_search_order() {
    let mk = |id: &str| Item {
        id: id.to_string(),
        ..Item::default()
    };
    let items = vec![
        mk("curl"),
        mk("libcurl"),
        mk("curlpp"),
        mk("curl-tools"),
        mk("libcurl4"),
    ];
    let ranked = rank_xbps_search(items, "curl");
    let ids: Vec<&str> = ranked.iter().map(|i| i.id.as_str()).collect();
    assert_eq!(
        ids,
        vec!["curl", "curlpp", "curl-tools", "libcurl", "libcurl4"]
    );
}

#[test]
fn xbps_load_search_and_install_validation_with_mock() {
    let _lock = lock_env();
    let mut env = EnvGuard::new();
    let tmp = TempDir::new();
    let bin = tmp.path().join("bin");
    fs::create_dir_all(&bin).unwrap();
    env.set("PATH", &bin);
    write_script(
        &bin,
        "xbps-query",
        r#"#!/bin/sh
case "$1" in
  -l)
    echo "ii git-2.48.1_1 Fast version control"
    echo "ii vlc-3.0.21_1 VLC media player"
    ;;
  -S)
    echo "pkgver: $2-1.0.0_1"
    echo "short_desc: Application package for $2"
    echo "homepage: https://example.com/$2"
    exit 0
    ;;
  -Rs)
    echo "[-] curl-8.10.1_1 Command line tool for transferring data"
    echo "[-] libcurl-8.10.1_1 Library for curl"
    echo "[-] curlpp-0.8.1_1 C++ wrapper"
    ;;
esac
"#,
    );

    let ctx = Context::new();
    let p = XbpsProvider::new();
    let (items, _state, err) = p.load(&ctx, false);
    assert!(err.is_none());
    assert!(items.len() >= 2);
    assert!(items
        .iter()
        .any(|it| it.id == "git" && it.installed && it.name == "Git"));
    let vlc = items.iter().find(|it| it.id == "vlc").unwrap();
    assert!(vlc.installed);
    assert_eq!(vlc.version, "1.0.0_1");
    assert_eq!(vlc.summary, "Application package for vlc");
    assert_eq!(vlc.upstream, "https://example.com/vlc");
    assert_eq!(vlc.description, "");
    // Names are sorted ascending.
    let names: Vec<&str> = items.iter().map(|i| i.name.as_str()).collect();
    let mut sorted = names.clone();
    sorted.sort();
    assert_eq!(names, sorted);

    let results = p.search(&ctx, " curl ").unwrap();
    let ids: Vec<&str> = results.iter().map(|i| i.id.as_str()).collect();
    assert_eq!(ids, vec!["curl", "curlpp", "libcurl"]);
    assert!(results[0].installed_version.is_empty());
    assert!(p.search(&ctx, "   ").unwrap().is_empty());

    let err = p.install(&ctx, "-bad").unwrap_err();
    assert_eq!(err, "invalid package name \"-bad\"");
    let err = p.install(&ctx, "com.discordapp.Discord").unwrap_err();
    assert_eq!(err, "flatpak is not installed");
}

// ---------------------------------------------------------------------------
// routing_test.go ports
// ---------------------------------------------------------------------------

#[test]
fn settings_section_routes_store_categories() {
    let cases = [
        ("rices", "appearance"),
        ("themes", "appearance"),
        ("plugins", "addons"),
        ("bundles", "addons"),
        ("barstyles", "bar-studio"),
        ("fastfetch", "fastfetch"),
    ];
    for (category, want) in cases {
        assert_eq!(settings_section(category), Some(want));
        assert!(has_settings_section(category));
    }
    for edit in [
        "today",
        "lockscreens",
        "decors",
        "launcher-images",
        "toren-tunes-skins",
    ] {
        assert_eq!(settings_section(edit), None);
        assert!(!has_settings_section(edit));
    }
}

#[test]
fn store_section_includes_showroom_routes_and_every_category() {
    for section in [
        "discover",
        "library",
        "apps",
        "rices",
        "lockscreens",
        "barstyles",
        "fastfetch",
        "plugins",
        "bundles",
        "decors",
        "launcher-images",
        "fastfetch-emblems",
        "toren-tunes-skins",
        "themes",
        "colorschemes",
    ] {
        assert!(
            store_section(section),
            "storeSection({:?}) = false",
            section
        );
    }
    for section in ["today", "installed", "unknown", "Apps"] {
        assert!(
            !store_section(section),
            "storeSection({:?}) = true",
            section
        );
    }
}

#[test]
fn dispatch_routes_handoff_commands() {
    let _lock = lock_env();
    let mut env = EnvGuard::new();
    let tmp = TempDir::new();
    write_script(tmp.path(), "quickshell", "#!/bin/sh\nexit 0\n");
    write_script(tmp.path(), "toren-shell", "#!/bin/sh\nexit 0\n");
    let old_path = std::env::var("PATH").unwrap_or_default();
    env.set("PATH", format!("{}:{}", tmp.path().display(), old_path));
    let previous = set_store_wrapper(tmp.path().join("quickshell").to_string_lossy().into_owned());
    assert_eq!(
        store_wrapper(),
        tmp.path().join("quickshell").to_string_lossy()
    );

    let open = dispatch(&["open", "library"]);
    let settings = dispatch(&["settings", "rices"]);
    let settings_with_id = dispatch(&["settings", "themes", "toren-void"]);
    let bad_open = dispatch(&["open", "today"]);
    let bad_settings = dispatch(&["settings", "today"]);

    clear_store_wrapper();
    assert_eq!(previous, None);
    assert_eq!(store_wrapper(), store_wrapper_default());
    open.unwrap();
    settings.unwrap();
    settings_with_id.unwrap();
    assert!(bad_open.is_err());
    assert_eq!(
        bad_settings.unwrap_err(),
        "unknown settings category \"today\""
    );
}

#[test]
fn open_starts_configured_wrapper_and_reports_failure() {
    let _lock = lock_env();
    let tmp = TempDir::new();
    let wrapper = write_script(tmp.path(), "wrapper", "#!/bin/sh\nexit 0\n");
    let previous = set_store_wrapper(wrapper.to_string_lossy().into_owned());
    let result = run_open(&["library"]);
    clear_store_wrapper();
    assert_eq!(previous, None);
    // On a host without the real quickshell entry the retry loop errors; if a
    // fake quickshell happens to be on PATH it succeeds. Either way the wrapper
    // started and the call did not panic.
    let _ = result;

    let missing = tmp.path().join("does-not-exist");
    set_store_wrapper(missing.to_string_lossy().into_owned());
    let err = run_open(&["library"]).unwrap_err();
    clear_store_wrapper();
    assert!(err.starts_with("start the store window:"));
}

#[test]
fn settings_requires_valid_args_and_reports_command_error() {
    let _lock = lock_env();
    let mut env = EnvGuard::new();
    let tmp = TempDir::new();
    env.set("PATH", tmp.path());
    assert_eq!(
        run_settings(&[] as &[&str]).unwrap_err(),
        "settings needs <category> [id]"
    );
    assert_eq!(
        run_settings(&["rices", "x", "y"]).unwrap_err(),
        "settings needs <category> [id]"
    );
    assert_eq!(
        run_settings(&["bogus"]).unwrap_err(),
        "unknown settings category \"bogus\""
    );
    let err = run_settings(&["rices"]).unwrap_err();
    assert!(!err.is_empty());
}

// ---------------------------------------------------------------------------
// window_manager_test.go ports
// ---------------------------------------------------------------------------

#[test]
fn parse_window_manager_cases() {
    let cases = [
        ("Provider: hyprland\nLive: true\n", "hyprland"),
        ("Provider: (none)\n", ""),
        ("Capabilities: unavailable\n", ""),
        ("Provider: niri\n", "niri"),
        (" Provider:  Hyprland  \n", "Hyprland"),
    ];
    for (input, want) in cases {
        assert_eq!(parse_window_manager(input), want, "input {:?}", input);
    }
}

#[test]
fn window_manager_gate_cases() {
    let cases = [
        ("", "hyprland", true),
        ("hyprland", "", true),
        ("hyprland", "hyprland", true),
        ("Hyprland", "hyprland", true),
        (" hyprland ", "hyprland", true),
        ("niri", "hyprland", false),
    ];
    for (required, running, want_ok) in cases {
        let (ok, running_name) = window_manager_gate(required, running);
        assert_eq!(
            ok, want_ok,
            "windowManagerGate({:?}, {:?})",
            required, running
        );
        if !ok {
            assert_eq!(running_name, running);
        } else if required.trim().is_empty() || running.is_empty() {
            assert_eq!(running_name, "");
        }
    }
}

#[test]
fn install_respects_window_manager_gate() {
    let _lock = lock_env();
    set_running_window_manager_override("hyprland");
    let result = std::panic::catch_unwind(|| {
        let provider = FakeProvider {
            category: Category {
                id: "themes".to_string(),
                name: "Themes".to_string(),
                group: "wear".to_string(),
                ..Category::default()
            },
            items: vec![
                Item {
                    id: "niri-only".to_string(),
                    name: "Niri Theme".to_string(),
                    category: "themes".to_string(),
                    required_window_manager: "niri".to_string(),
                    ..Item::default()
                },
                Item {
                    id: "for-hypr".to_string(),
                    name: "Hypr Theme".to_string(),
                    category: "themes".to_string(),
                    required_window_manager: "Hyprland".to_string(),
                    ..Item::default()
                },
                Item {
                    id: "anywhere".to_string(),
                    name: "Any Theme".to_string(),
                    category: "themes".to_string(),
                    ..Item::default()
                },
            ],
            ..FakeProvider::new(Category::default())
        };
        let err = run_install(&[provider.clone()], &["themes", "niri-only"]).unwrap_err();
        assert_eq!(
            err,
            "Niri Theme is made for niri, and this session runs hyprland"
        );
        for id in ["for-hypr", "anywhere"] {
            run_install(&[provider.clone()], &["themes", id]).unwrap();
        }
        let (ok, running) = product_window_manager_gate("hyprland");
        assert!(ok);
        assert_eq!(running, "hyprland");
        assert_eq!(running_window_manager(), "hyprland");
    });
    clear_running_window_manager_override();
    if let Err(payload) = result {
        std::panic::resume_unwind(payload);
    }
}

// ---------------------------------------------------------------------------
// provider_bars tests
// ---------------------------------------------------------------------------

#[test]
fn bar_provider_builtins_and_selection() {
    let _lock = lock_env();
    let mut env = EnvGuard::new();
    let tmp = TempDir::new();
    env.set("XDG_CONFIG_HOME", tmp.path());
    let p = BarProvider::new();
    let cat = p.category();
    assert_eq!(cat.id, "barstyles");
    assert_eq!(cat.name, "Bar styles");
    assert_eq!(cat.group, "wear");

    let (items, _state, err) = p.load(&Context::new(), false);
    assert!(err.is_none());
    assert_eq!(items.len(), 2);
    assert_eq!(items[0].id, "top");
    assert_eq!(items[0].name, "Top");
    assert_eq!(items[0].summary, "The default top bar");
    assert_eq!(items[0].tags, vec!["top", "horizontal", "built-in"]);
    assert_eq!(items[1].id, "side");
    assert_eq!(items[1].name, "Side");
    assert_eq!(items[1].summary, "Ink spine");
    assert_eq!(items[1].tags, vec!["rail", "vertical", "built-in"]);
    for item in &items {
        assert_eq!(item.category, "barstyles");
        assert!(item.installed);
        assert_eq!(item.metadata.get("core"), Some(&Value::Bool(true)));
    }
    assert!(items[0].active);
    assert!(!items[1].active);

    fs::create_dir_all(tmp.path().join("toren")).unwrap();
    fs::write(
        tmp.path().join("toren").join("shell.json"),
        r#"{"barStyle":"side"}"#,
    )
    .unwrap();
    let (items, _state, _err) = p.load(&Context::new(), false);
    assert!(!items[0].active);
    assert!(items[1].active);

    assert_eq!(
        p.install(&Context::new(), "top").unwrap_err(),
        "the top bar style is built in and already installed"
    );
    assert_eq!(
        p.remove(&Context::new(), "side").unwrap_err(),
        "the side bar style is built in and cannot be removed"
    );
}

// ---------------------------------------------------------------------------
// check command behavior
// ---------------------------------------------------------------------------

#[test]
fn check_probe_reports_update_without_writing_seen() {
    let _lock = lock_env();
    let mut env = EnvGuard::new();
    let tmp = TempDir::new();
    env.set("XDG_CACHE_HOME", tmp.path());
    let provider = FakeProvider {
        category: Category {
            id: "plugins".to_string(),
            ..Category::default()
        },
        items: vec![Item {
            id: "market".to_string(),
            category: "plugins".to_string(),
            version: "1".to_string(),
            ..Item::default()
        }],
        ..FakeProvider::new(Category::default())
    };
    let mut buf = Vec::new();
    run_check(&mut buf, &[provider.clone()]).unwrap();
    let value: Value = serde_json::from_slice(&buf).unwrap();
    assert_eq!(value["updateAvailable"], Value::Bool(false));
    assert_eq!(value["offline"], Value::Bool(false));
    assert_eq!(value["revision"].as_str().unwrap().len(), 64);
    assert_eq!(read_seen_revision(), "");

    // A seen revision equal to the current one reports no update, and check
    // still never writes anything.
    let cat = build_catalog(&Context::new(), &[provider.clone()], true);
    write_seen_revision(&catalog_revision(&cat));
    let mut buf = Vec::new();
    run_check(&mut buf, &[provider.clone()]).unwrap();
    let value: Value = serde_json::from_slice(&buf).unwrap();
    assert_eq!(value["updateAvailable"], Value::Bool(false));

    // Bump version: update becomes available.
    let mut bumped = provider.clone();
    bumped.items[0].version = "2".to_string();
    let mut buf = Vec::new();
    run_check(&mut buf, &[bumped]).unwrap();
    let value: Value = serde_json::from_slice(&buf).unwrap();
    assert_eq!(value["updateAvailable"], Value::Bool(true));
    assert_eq!(value["offline"], Value::Bool(false));
}

#[test]
fn run_search_requires_query_and_catalog_dir_override() {
    let _lock = lock_env();
    let mut env = EnvGuard::new();
    let tmp = TempDir::new();
    env.set("TOREN_CATALOG_DIR", tmp.path());
    fs::create_dir_all(tmp.path().join("plugins")).unwrap();
    assert_eq!(
        catalog_dir_for("plugins"),
        tmp.path().join("plugins").to_string_lossy()
    );
    assert_eq!(catalog_dir_for("themes"), "");
    env.set("ASURA_CATALOG_DIR", tmp.path());
    fs::create_dir_all(tmp.path().join("themes")).unwrap();
    env.remove("TOREN_CATALOG_DIR");
    assert_eq!(
        catalog_dir_for("themes"),
        tmp.path().join("themes").to_string_lossy()
    );

    assert_eq!(
        run_search(&[] as &[&str]).unwrap_err(),
        "search needs one query"
    );
    assert_eq!(
        run_search(&["a", "b"]).unwrap_err(),
        "search needs one query"
    );
}
