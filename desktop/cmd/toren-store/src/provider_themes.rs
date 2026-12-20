use crate::catalog::Provider;
use crate::catalogdir::catalog_dir_for;
use crate::helpers::{
    emit_stage, env_string, go_filepath_ext, home_dir, read_dir_sorted, remove_path_all, Context,
};
use crate::model::{Category, Item, SourceState};
use regex::Regex;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

/// themeIDRe is the theme id grammar: lowercase alphanumerics, dots and
/// dashes, never starting with a dash or dot, so an id can never escape a
/// theme directory or read as an option.
static THEME_ID_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[a-z0-9][a-z0-9._-]*$").unwrap());

pub fn theme_id_re() -> &'static Regex {
    &THEME_ID_RE
}

pub struct ThemeProvider;

impl ThemeProvider {
    pub fn new() -> Self {
        ThemeProvider
    }
}

impl Default for ThemeProvider {
    fn default() -> Self {
        ThemeProvider::new()
    }
}

impl Provider for ThemeProvider {
    fn category(&self) -> Category {
        Category {
            id: "themes".to_string(),
            name: "Themes & Rices".to_string(),
            group: "customize".to_string(),
            description: "Color palettes, wallpapers, and desktop appearance rices.".to_string(),
            ..Category::default()
        }
    }

    fn load(&self, _ctx: &Context, _refresh: bool) -> (Vec<Item>, SourceState, Option<String>) {
        let current_theme = get_current_theme();
        let installed = installed_theme_ids();

        let mut by_id: HashMap<String, Item> = HashMap::new();
        let mut order: Vec<String> = Vec::new();

        // The shelf is what exists: catalogue entries (themes authored on
        // record) and anything actually installed on disk. A theme dir with no
        // catalogue entry still lists, so an installed theme never vanishes;
        // nothing else is invented here.
        for it in load_theme_catalog() {
            if it.id.is_empty() {
                continue;
            }
            if !by_id.contains_key(&it.id) {
                order.push(it.id.clone());
                by_id.insert(it.id.clone(), it);
            }
        }
        let mut installed_ids: Vec<String> = installed.keys().cloned().collect();
        installed_ids.sort();
        for id in installed_ids {
            if !by_id.contains_key(&id) {
                by_id.insert(
                    id.clone(),
                    Item {
                        id: id.clone(),
                        category: "themes".to_string(),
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
                it.category = "themes".to_string();
                it.installed = installed.get(&id).copied().unwrap_or(false);
                it.active = it.installed && current_theme == id;
                items.push(it);
            }
        }
        items.sort_by(|a, b| a.name.cmp(&b.name).then_with(|| a.id.cmp(&b.id)));
        (items, SourceState::default(), None)
    }

    fn install(&self, _ctx: &Context, id: &str) -> Result<(), String> {
        if !theme_id_re().is_match(id) {
            return Err(format!("invalid theme id {:?}", id));
        }
        // A theme is applied, not downloaded: activation means naming it in
        // the current theme file, which the shell's theme engine picks up
        // live. Only a theme whose files are installed can be activated, so a
        // catalogue-only entry is refused rather than claimed.
        if !installed_theme_ids().contains_key(id) {
            return Err(format!(
                "theme {:?} is not installed; install its files first",
                id
            ));
        }
        let dir = current_theme_dir();
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o755)
            .create(&dir)
            .map_err(|err| err.to_string())?;
        let path = dir.join("theme.name");
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o644)
            .open(&path)
            .map_err(|err| err.to_string())?;
        file.write_all(format!("{}\n", id).as_bytes())
            .map_err(|err| err.to_string())?;
        emit_stage("APPLYING", 100);
        Ok(())
    }

    fn remove(&self, _ctx: &Context, id: &str) -> Result<(), String> {
        if !theme_id_re().is_match(id) {
            return Err(format!("invalid theme id {:?}", id));
        }
        if get_current_theme() == id {
            return Err(format!(
                "theme {:?} is active; activate another theme first",
                id
            ));
        }
        let home = home_dir();
        for base in theme_install_dirs(&home) {
            remove_path_all(&base.join(id)).map_err(|err| err.to_string())?;
        }
        Ok(())
    }
}

pub fn load_theme_catalog() -> Vec<Item> {
    let mut items = Vec::new();
    let cat_dir = catalog_dir_for("themes");
    if cat_dir.is_empty() {
        return items;
    }
    let Ok(entries) = read_dir_sorted(&PathBuf::from(&cat_dir)) else {
        return items;
    };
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
        if !theme_id_re().is_match(&it.id) {
            continue;
        }
        it.category = "themes".to_string();
        items.push(it);
    }
    items.sort_by(|a, b| a.id.cmp(&b.id));
    items
}

/// getCurrentTheme reads the active theme name. The shell's theme engine
/// writes and watches <current>/theme.name; the older bare
/// ~/.config/toren/theme.name is honoured as a fallback for checkouts that
/// still carry it. The value is trimmed: a trailing newline must not leave
/// every theme inactive.
pub fn get_current_theme() -> String {
    let home = home_dir();
    let paths = [
        current_theme_dir().join("theme.name"),
        home.join(".config").join("toren").join("theme.name"),
    ];
    for path in paths {
        if let Ok(bytes) = fs::read(&path) {
            let name = String::from_utf8_lossy(&bytes).trim().to_string();
            if !name.is_empty() {
                return name;
            }
        }
    }
    String::new()
}

pub fn current_theme_dir() -> PathBuf {
    let home = home_dir();
    let config = env_string("XDG_CONFIG_HOME");
    if !config.is_empty() {
        PathBuf::from(config).join("toren").join("current")
    } else {
        home.join(".config").join("toren").join("current")
    }
}

/// themeInstallDirs are the directories a theme copy can live in, in the
/// order the shell's theme carousels scan them.
pub fn theme_install_dirs(home: &Path) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    let data = env_string("XDG_DATA_HOME");
    if !data.is_empty() {
        dirs.push(PathBuf::from(data).join("toren").join("themes"));
    } else {
        dirs.push(
            home.join(".local")
                .join("share")
                .join("toren")
                .join("themes"),
        );
    }
    let config = env_string("XDG_CONFIG_HOME");
    if !config.is_empty() {
        dirs.push(PathBuf::from(config).join("toren").join("themes"));
    } else {
        dirs.push(home.join(".config").join("toren").join("themes"));
    }
    dirs
}

pub fn installed_theme_ids() -> HashMap<String, bool> {
    let home = home_dir();
    let mut set = HashMap::new();
    for base in theme_install_dirs(&home) {
        if let Ok(entries) = fs::read_dir(&base) {
            for entry in entries.flatten() {
                let is_dir = entry.file_type().map(|kind| kind.is_dir()).unwrap_or(false);
                if is_dir {
                    set.insert(entry.file_name().to_string_lossy().into_owned(), true);
                }
            }
        }
    }
    set
}

#[allow(dead_code)]
fn installed_theme_set() -> HashSet<String> {
    installed_theme_ids().into_keys().collect()
}
