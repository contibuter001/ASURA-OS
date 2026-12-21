use crate::catalog::Provider;
use crate::catalogdir::catalog_dir_for;
use crate::helpers::{
    emit_stage, env_string, go_filepath_ext, have, home_dir, read_dir_sorted, remove_path_all,
    run_command, trimmed_output, Context,
};
use crate::model::{Category, Item, SourceState};
use regex::Regex;
use std::collections::{HashMap, HashSet};
use std::env;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::LazyLock;
use std::time::{SystemTime, UNIX_EPOCH};

/// pluginIDRe is the id grammar `toren plugin` enforces: lowercase
/// alphanumerics and dashes, never starting with a dash, so a store id can
/// never escape the plugins directory or read as an option.
static PLUGIN_ID_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[a-z0-9][a-z0-9-]*$").unwrap());

pub fn plugin_id_re() -> &'static Regex {
    &PLUGIN_ID_RE
}

pub struct PluginProvider;

impl PluginProvider {
    pub fn new() -> Self {
        PluginProvider
    }
}

impl Default for PluginProvider {
    fn default() -> Self {
        PluginProvider::new()
    }
}

impl Provider for PluginProvider {
    fn category(&self) -> Category {
        Category {
            id: "plugins".to_string(),
            name: "Plugins".to_string(),
            group: "customize".to_string(),
            description: "Community widgets, overlays, integrations, and tools for Toren Linux."
                .to_string(),
            ..Category::default()
        }
    }

    fn load(&self, _ctx: &Context, _refresh: bool) -> (Vec<Item>, SourceState, Option<String>) {
        let installed = get_installed_plugins();
        let mut by_id: HashMap<String, Item> = HashMap::new();
        let mut order: Vec<String> = Vec::new();

        let cat_dir = catalog_dir_for("plugins");
        if !cat_dir.is_empty() {
            if let Ok(entries) = read_dir_sorted(&PathBuf::from(&cat_dir)) {
                for entry in entries {
                    let file_name = entry.file_name();
                    let file_name = file_name.to_string_lossy();
                    let is_dir = entry.file_type().map(|kind| kind.is_dir()).unwrap_or(false);
                    if go_filepath_ext(&file_name) != ".json" || is_dir {
                        continue;
                    }
                    let Ok(data) = fs::read(entry.path()) else {
                        continue;
                    };
                    let Ok(mut it) = serde_json::from_slice::<Item>(&data) else {
                        continue;
                    };
                    if !plugin_id_re().is_match(&it.id) {
                        continue;
                    }
                    it.category = "plugins".to_string();
                    if !by_id.contains_key(&it.id) {
                        order.push(it.id.clone());
                    }
                    by_id.insert(it.id.clone(), it);
                }
            }
        }

        // An installed plugin with no catalogue entry still lists, so an
        // installed plugin never vanishes from the shelf.
        let mut installed_ids: Vec<String> = installed.keys().cloned().collect();
        installed_ids.sort();
        for id in installed_ids {
            if !by_id.contains_key(&id) {
                by_id.insert(
                    id.clone(),
                    Item {
                        id: id.clone(),
                        category: "plugins".to_string(),
                        name: id.clone(),
                        ..Item::default()
                    },
                );
                order.push(id);
            }
        }

        let mut items = Vec::with_capacity(order.len());
        for id in order {
            if let Some(mut it) = by_id.remove(&id) {
                it.installed = installed.get(&id).copied().unwrap_or(false);
                items.push(it);
            }
        }
        items.sort_by(|a, b| a.name.cmp(&b.name).then_with(|| a.id.cmp(&b.id)));
        (items, SourceState::default(), None)
    }

    fn install(&self, ctx: &Context, id: &str) -> Result<(), String> {
        if !plugin_id_re().is_match(id) {
            return Err(format!("invalid plugin id {:?}", id));
        }
        // A catalogue entry carries the upstream repo `toren plugin install`
        // clones from. Without that link there is no payload -- an empty
        // folder is not a plugin -- so refuse rather than claim success.
        let mut upstream = String::new();
        let mut meta_path = None;
        let cat_dir = catalog_dir_for("plugins");
        if !cat_dir.is_empty() {
            let path = PathBuf::from(&cat_dir).join(format!("{}.json", id));
            if let Ok(data) = fs::read(path) {
                if let Ok(it) = serde_json::from_slice::<Item>(&data) {
                    if !it.upstream.is_empty() {
                        upstream = it.upstream;
                    }
                    meta_path = it
                        .metadata
                        .get("path")
                        .and_then(|v| v.as_str())
                        .map(|s| s.to_string());
                }
            }
        }
        if !have("toren") {
            if upstream.is_empty() {
                return Err(format!(
                    "plugin {:?} has no upstream to install from and toren is not installed",
                    id
                ));
            }
            return Err(format!(
                "toren is not installed; run toren plugin install {}",
                upstream
            ));
        }
        if upstream.is_empty() {
            // Already installed under a different id, or a local folder
            // install: `toren plugin list` owns the roster; the store never
            // mkdirs empties.
            return Err(format!(
                "plugin {:?} has no upstream to install from; use toren plugin install <git-url|dir>",
                id
            ));
        }
        emit_stage("FETCHING", -1);
        let args = ["plugin", "install", upstream.as_str(), "--yes"];
        match run_command(ctx, "toren", &args, true) {
            Ok(_) => {
                emit_stage("APPLYING", 100);
                Ok(())
            }
            Err(failure) => {
                let output_str = trimmed_output(&failure.output);
                let orig_err = format!(
                    "install failed: {}",
                    with_output(&output_str, &failure.message)
                );
                if output_str.contains("no manifest.json")
                    && have("git")
                    && !Path::new(&upstream).exists()
                {
                    if let Some(res) = install_from_monorepo_subdir(
                        ctx,
                        id,
                        &upstream,
                        meta_path.as_deref(),
                    ) {
                        return res;
                    }
                }
                Err(orig_err)
            }
        }
    }

    fn remove(&self, ctx: &Context, id: &str) -> Result<(), String> {
        if !plugin_id_re().is_match(id) {
            return Err(format!("invalid plugin id {:?}", id));
        }
        if have("toren") {
            let args = ["plugin", "remove", id];
            return match run_command(ctx, "toren", &args, true) {
                Ok(_) => Ok(()),
                Err(failure) => Err(format!(
                    "remove failed: {}",
                    with_output(&trimmed_output(&failure.output), &failure.message)
                )),
            };
        }
        let dest = plugin_dir().join(id);
        remove_path_all(&dest).map_err(|err| err.to_string())
    }
}

/// withOutput folds captured helper output into the error without leaking an
/// empty prefix when the helper was silent.
pub fn with_output(out: &str, err: &str) -> String {
    let trimmed = out.trim();
    if !trimmed.is_empty() {
        format!("{} ({})", trimmed, err)
    } else {
        err.to_string()
    }
}

pub fn plugin_dir() -> PathBuf {
    let home = home_dir();
    let data = env_string("XDG_DATA_HOME");
    if !data.is_empty() {
        PathBuf::from(data).join("toren").join("plugins")
    } else {
        home.join(".local")
            .join("share")
            .join("toren")
            .join("plugins")
    }
}

pub fn get_installed_plugins() -> HashMap<String, bool> {
    let mut res = HashMap::new();
    if let Ok(entries) = fs::read_dir(plugin_dir()) {
        for entry in entries.flatten() {
            let is_dir = entry.file_type().map(|kind| kind.is_dir()).unwrap_or(false);
            if is_dir {
                res.insert(entry.file_name().to_string_lossy().into_owned(), true);
            }
        }
    }
    res
}

// Keep HashSet imported for any downstream parity helper wanting set-shaped
// installed lookups.
#[allow(dead_code)]
fn installed_plugin_set() -> HashSet<String> {
    get_installed_plugins().into_keys().collect()
}

struct TempCloneDir(PathBuf);

impl TempCloneDir {
    fn new(prefix: &str) -> Result<Self, String> {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let base = env::temp_dir();
        let pid = std::process::id();
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = base.join(format!("{prefix}{pid}-{nanos}-{seq}"));
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        Ok(Self(dir))
    }
}

impl Drop for TempCloneDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn is_safe_rel_path(rel: &str) -> bool {
    !rel.is_empty()
        && Path::new(rel)
            .components()
            .all(|c| matches!(c, Component::Normal(_)))
}

fn resolve_plugin_subdir(root: &Path, id: &str, meta_path: Option<&str>) -> Option<PathBuf> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Some(rel) = meta_path {
        if is_safe_rel_path(rel) {
            candidates.push(root.join(rel));
        }
    }
    candidates.push(root.join("plugins").join(id));
    candidates.push(root.join(id));
    candidates
        .into_iter()
        .find(|dir| dir.join("manifest.json").is_file())
}

/// Clones a monorepo upstream into a temporary directory and installs the
/// plugin from its subdirectory when `toren plugin install <url>` failed
/// because `manifest.json` is not at the repository root.
fn install_from_monorepo_subdir(
    ctx: &Context,
    id: &str,
    upstream: &str,
    meta_path: Option<&str>,
) -> Option<Result<(), String>> {
    let temp = match TempCloneDir::new("toren-store-plugin-") {
        Ok(dir) => dir,
        Err(_) => return None,
    };
    let clone_dir = temp.0.join("repo");
    let clone_str = clone_dir.to_string_lossy().into_owned();
    let git_args = [
        "-c",
        "credential.interactive=never",
        "clone",
        "--depth",
        "1",
        "--",
        upstream,
        clone_str.as_str(),
    ];
    if run_command(ctx, "git", &git_args, true).is_err() {
        return None;
    }
    let subdir = resolve_plugin_subdir(&clone_dir, id, meta_path)?;
    let subdir_str = subdir.to_string_lossy().into_owned();
    let args = ["plugin", "install", subdir_str.as_str(), "--yes"];
    Some(match run_command(ctx, "toren", &args, true) {
        Ok(_) => {
            emit_stage("APPLYING", 100);
            Ok(())
        }
        Err(failure) => Err(format!(
            "install failed: {}",
            with_output(&trimmed_output(&failure.output), &failure.message)
        )),
    })
}
