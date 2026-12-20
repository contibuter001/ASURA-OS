//! Friendly package names `toren pkg` resolves.

use std::collections::BTreeMap;
use std::io::Write;

use crate::helpers::EXIT_OK;

#[derive(Clone, Debug)]
pub struct PkgRecipe {
    pub backend: &'static str,
    pub target: &'static str,
}

pub fn pkg_catalog() -> BTreeMap<&'static str, PkgRecipe> {
    let mut m = BTreeMap::new();
    m.insert("obsidian", PkgRecipe { backend: "flatpak", target: "md.obsidian.Obsidian" });
    m.insert("spotify", PkgRecipe { backend: "flatpak", target: "com.spotify.Client" });
    m.insert("discord", PkgRecipe { backend: "flatpak", target: "com.discordapp.Discord" });
    m.insert("cursor", PkgRecipe { backend: "flatpak", target: "com.cursor.Cursor" });
    m.insert("zed", PkgRecipe { backend: "flatpak", target: "dev.zed.Zed" });
    m.insert("bitwarden", PkgRecipe { backend: "flatpak", target: "com.bitwarden.desktop" });
    m.insert("steam", PkgRecipe { backend: "flatpak", target: "com.valvesoftware.Steam" });
    m.insert("vscode", PkgRecipe { backend: "flatpak", target: "com.visualstudio.code" });
    m.insert("libreoffice", PkgRecipe { backend: "flatpak", target: "org.libreoffice.LibreOffice" });
    m.insert("kdenlive", PkgRecipe { backend: "flatpak", target: "org.kde.kdenlive" });
    m.insert("obs", PkgRecipe { backend: "flatpak", target: "com.obsproject.Studio" });
    m.insert("lazygit", PkgRecipe { backend: "mise", target: "lazygit" });
    m.insert("lazydocker", PkgRecipe { backend: "mise", target: "lazydocker" });
    m.insert("uv", PkgRecipe { backend: "mise", target: "uv" });
    m.insert("bun", PkgRecipe { backend: "mise", target: "bun" });
    m.insert("node", PkgRecipe { backend: "mise", target: "node" });
    m.insert("python", PkgRecipe { backend: "mise", target: "python" });
    m.insert("rust", PkgRecipe { backend: "mise", target: "rust" });
    m.insert("go", PkgRecipe { backend: "mise", target: "go" });
    m.insert("toren-prowl", PkgRecipe { backend: "xbps", target: "toren-prowl" });
    m
}

pub fn resolve_pkg_catalog(backend: &str, packages: &[String]) -> (String, Vec<String>, bool) {
    let catalog = pkg_catalog();
    let mut resolved = packages.to_vec();
    let mut chosen = String::new();
    for (i, name) in packages.iter().enumerate() {
        let Some(recipe) = catalog.get(name.as_str()) else {
            continue;
        };
        if chosen.is_empty() {
            chosen = recipe.backend.to_string();
        } else if chosen != recipe.backend {
            return (String::new(), Vec::new(), false);
        }
        resolved[i] = recipe.target.to_string();
    }
    if chosen.is_empty() {
        chosen = backend.to_string();
    }
    (chosen, resolved, true)
}

pub fn pkg_catalog_list<W: Write>(out: &mut W) -> i32 {
    for (alias, recipe) in pkg_catalog() {
        let _ = writeln!(out, "{alias}\t{}\t{}", recipe.backend, recipe.target);
    }
    EXIT_OK
}
