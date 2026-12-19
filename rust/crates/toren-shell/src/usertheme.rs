//! Installed (Toren Store) colour schemes projected into the static-theme
//! catalog, ported from Go usertheme.go.

use crate::support::{hex_luma, matugen_data_home, mix_hex};
use crate::themecatalog::{ThemeCard, THEME_SWATCH_ROLES};
use crate::themes_gen::{theme_palettes, theme_theme_values};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;

/// The install root Toren Store writes to and this reads.
pub fn user_theme_dir() -> PathBuf {
    matugen_data_home().join("toren").join("themes")
}

/// The reduced Material set each Noctalia block carries.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NoctaliaColors {
    #[serde(default, rename = "mPrimary")]
    pub primary: String,
    #[serde(default, rename = "mOnPrimary")]
    pub on_primary: String,
    #[serde(default, rename = "mSecondary")]
    pub secondary: String,
    #[serde(default, rename = "mOnSecondary")]
    pub on_secondary: String,
    #[serde(default, rename = "mTertiary")]
    pub tertiary: String,
    #[serde(default, rename = "mOnTertiary")]
    pub on_tertiary: String,
    #[serde(default, rename = "mError")]
    pub error: String,
    #[serde(default, rename = "mOnError")]
    pub on_error: String,
    #[serde(default, rename = "mSurface")]
    pub surface: String,
    #[serde(default, rename = "mOnSurface")]
    pub on_surface: String,
    #[serde(default, rename = "mSurfaceVariant")]
    pub surface_variant: String,
    #[serde(default, rename = "mOnSurfaceVariant")]
    pub on_surface_variant: String,
    #[serde(default, rename = "mOutline")]
    pub outline: String,
    #[serde(default, rename = "mShadow")]
    pub shadow: String,
}

/// The on-disk scheme.json: a dark and/or light block.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NoctaliaScheme {
    #[serde(default)]
    pub dark: Option<NoctaliaColors>,
    #[serde(default)]
    pub light: Option<NoctaliaColors>,
}

/// The on-disk meta.json: display label and provider.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UserThemeMeta {
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub provider: String,
}

/// One installed scheme resolved to the catalog's role palette.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UserTheme {
    pub id: String,
    pub label: String,
    pub provider: String,
    pub palette: HashMap<String, String>,
}

/// Load and convert every installed scheme, id-sorted. Malformed entries and
/// directories using a built-in id are skipped.
pub fn user_themes() -> Vec<UserTheme> {
    let root = user_theme_dir();
    let Ok(entries) = fs::read_dir(&root) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in entries.flatten() {
        if !entry.file_type().map(|t| t.is_dir()).unwrap_or(false) {
            continue;
        }
        let Some(id) = entry.file_name().to_str().map(str::to_string) else {
            continue;
        };
        if theme_palettes().contains_key(id.as_str()) {
            continue;
        }
        let dir = root.join(&id);
        let Ok(scheme_raw) = fs::read(dir.join("scheme.json")) else {
            continue;
        };
        let Ok(scheme) = serde_json::from_slice::<NoctaliaScheme>(&scheme_raw) else {
            continue;
        };
        let block = scheme.dark.as_ref().or(scheme.light.as_ref());
        let Some(block) = block else {
            continue;
        };
        let Some(palette) = noctalia_to_34(block) else {
            continue;
        };
        let meta = fs::read(dir.join("meta.json"))
            .ok()
            .and_then(|b| serde_json::from_slice::<UserThemeMeta>(&b).ok())
            .unwrap_or_default();
        let label = if meta.label.is_empty() {
            id.clone()
        } else {
            meta.label
        };
        out.push(UserTheme {
            id,
            label,
            provider: meta.provider,
            palette,
        });
    }
    out.sort_by(|a, b| a.id.cmp(&b.id));
    out
}

/// Convert one Noctalia block into the 34-role catalog palette.
pub fn noctalia_to_34(c: &NoctaliaColors) -> Option<HashMap<String, String>> {
    if c.surface.is_empty() || c.on_surface.is_empty() || c.primary.is_empty() {
        return None;
    }
    let role = |v: &str, fallback: String| -> String {
        if !v.is_empty() {
            v.to_string()
        } else {
            fallback
        }
    };
    let sv = role(
        &c.surface_variant,
        mix_hex(&c.surface, &c.on_surface, 0.12),
    );
    let outline = role(&c.outline, mix_hex(&c.surface, &c.on_surface, 0.4));
    let shadow = role(&c.shadow, "#000000".to_string());
    let mut out = HashMap::with_capacity(34);
    let mut put = |k: &str, v: String| {
        out.insert(k.to_string(), v);
    };
    put("surface", c.surface.clone());
    put("background", c.surface.clone());
    put("scrim", shadow.clone());
    put("shadow", shadow);
    put("surfaceContainerLowest", c.surface.clone());
    put("inverseOnSurface", c.surface.clone());
    put("onSurface", c.on_surface.clone());
    put("onBackground", c.on_surface.clone());
    put("inverseSurface", c.on_surface.clone());
    put("surfaceVariant", sv.clone());
    put(
        "onSurfaceVariant",
        role(&c.on_surface_variant, c.on_surface.clone()),
    );
    put(
        "surfaceContainerLow",
        mix_hex(&c.surface, &sv, 0.5),
    );
    put("surfaceContainer", sv.clone());
    put(
        "surfaceContainerHigh",
        mix_hex(&sv, &outline, 0.35),
    );
    put(
        "surfaceContainerHighest",
        mix_hex(&sv, &outline, 0.6),
    );
    put("surfaceTint", c.primary.clone());
    put("primary", c.primary.clone());
    put("onPrimary", role(&c.on_primary, c.surface.clone()));
    put("primaryContainer", sv.clone());
    put("onPrimaryContainer", c.primary.clone());
    put(
        "secondary",
        role(&c.secondary, c.primary.clone()),
    );
    put("onSecondary", role(&c.on_secondary, c.surface.clone()));
    put("secondaryContainer", sv.clone());
    put(
        "onSecondaryContainer",
        role(&c.secondary, c.primary.clone()),
    );
    put("tertiary", role(&c.tertiary, c.primary.clone()));
    put("onTertiary", role(&c.on_tertiary, c.surface.clone()));
    put("tertiaryContainer", sv.clone());
    put(
        "onTertiaryContainer",
        role(&c.tertiary, c.primary.clone()),
    );
    put("error", role(&c.error, c.primary.clone()));
    put("onError", role(&c.on_error, c.surface.clone()));
    put("errorContainer", sv);
    put(
        "onErrorContainer",
        role(&c.error, c.primary.clone()),
    );
    put("outline", outline.clone());
    put(
        "outlineVariant",
        mix_hex(&outline, &c.surface, 0.5),
    );
    Some(out)
}

/// Resolve a theme.theme value to its 34-role palette: built-ins first, then
/// the installed library.
pub fn lookup_theme_palette(name: &str) -> Option<HashMap<String, String>> {
    if let Some(pal) = theme_palettes().get(name) {
        return Some(
            pal.iter()
                .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
                .collect(),
        );
    }
    for theme in user_themes() {
        if theme.id == name {
            return Some(theme.palette);
        }
    }
    None
}

/// Installed scheme ids, for theme.theme validation.
pub fn user_theme_ids() -> Vec<String> {
    user_themes().into_iter().map(|t| t.id).collect()
}

/// Delete an installed library scheme's directory. Membership is required, so
/// a built-in name, unknown id, or traversal id is refused.
pub fn remove_user_theme(id: &str) -> Result<(), String> {
    if id.is_empty() {
        return Err("expected a scheme id".to_string());
    }
    for existing in user_theme_ids() {
        if existing == id {
            return fs::remove_dir_all(user_theme_dir().join(id)).map_err(|e| e.to_string());
        }
    }
    Err(format!("{id:?} is not an installed scheme"))
}

/// The set theme.theme accepts: built-in names plus every installed id.
pub fn effective_theme_theme_values() -> Vec<String> {
    let mut vals: Vec<String> = theme_theme_values()
        .into_iter()
        .map(str::to_string)
        .collect();
    let ids = user_theme_ids();
    if !ids.is_empty() {
        vals.extend(ids);
    }
    vals
}

/// Project installed schemes into catalog cards, with preview art when present.
pub fn user_theme_cards() -> Vec<ThemeCard> {
    let themes = user_themes();
    let mut cards = Vec::with_capacity(themes.len());
    for t in themes {
        let sw = THEME_SWATCH_ROLES
            .iter()
            .map(|r| t.palette.get(*r).cloned().unwrap_or_default())
            .collect();
        let surface = t.palette.get("surface").map(String::as_str).unwrap_or("");
        let dark = match hex_luma(surface) {
            Some(luma) => luma < 0.5,
            None => true,
        };
        cards.push(ThemeCard {
            id: t.id.clone(),
            label: t.label,
            provider: t.provider,
            dark,
            sw,
            preview: user_theme_preview(&t.id),
            ..Default::default()
        });
    }
    cards
}

/// The preview image beside an installed scheme, or "" when absent. Accepted
/// names match colorschemes/AUTHORING.md.
pub fn user_theme_preview(id: &str) -> String {
    for name in [
        "preview.jpg",
        "preview.png",
        "preview.jpeg",
        "preview.webp",
    ] {
        let p = user_theme_dir().join(id).join(name);
        if fs::metadata(&p).map(|m| m.is_file()).unwrap_or(false) {
            return p.to_string_lossy().into_owned();
        }
    }
    String::new()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{temp_dir, test_lock};
    use crate::themes_gen::{theme_roles, THEME_CATALOG_NAMES};
    use std::path::PathBuf;

    struct EnvGuard {
        saved: Vec<(&'static str, Option<std::ffi::OsString>)>,
    }

    impl EnvGuard {
        fn new() -> Self {
            Self { saved: Vec::new() }
        }
        fn set(&mut self, key: &'static str, val: impl AsRef<std::ffi::OsStr>) {
            if !self.saved.iter().any(|(k, _)| *k == key) {
                self.saved.push((key, std::env::var_os(key)));
            }
            std::env::set_var(key, val);
        }
    }

    impl Drop for EnvGuard {
        fn drop(&mut self) {
            for (key, val) in self.saved.drain(..) {
                match val {
                    Some(v) => std::env::set_var(key, v),
                    None => std::env::remove_var(key),
                }
            }
        }
    }

    fn sample_block() -> NoctaliaColors {
        NoctaliaColors {
            primary: "#ff0000".into(),
            on_primary: "#000000".into(),
            secondary: "#00ff00".into(),
            on_secondary: "#000000".into(),
            tertiary: "#0000ff".into(),
            on_tertiary: "#000000".into(),
            error: "#ff00ff".into(),
            on_error: "#000000".into(),
            surface: "#000000".into(),
            on_surface: "#ffffff".into(),
            surface_variant: "#101010".into(),
            on_surface_variant: "#cccccc".into(),
            outline: "#808080".into(),
            shadow: "#000000".into(),
        }
    }

    fn install_fixture_theme(id: &str, label: &str, provider: &str, scheme: &NoctaliaScheme) {
        let dir = user_theme_dir().join(id);
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("scheme.json"),
            serde_json::to_vec(scheme).unwrap(),
        )
        .unwrap();
        let meta = UserThemeMeta {
            label: label.into(),
            provider: provider.into(),
        };
        fs::write(dir.join("meta.json"), serde_json::to_vec(&meta).unwrap()).unwrap();
    }

    fn save_data_home(env: &mut EnvGuard) -> PathBuf {
        let data = temp_dir();
        env.set("XDG_DATA_HOME", &data);
        data
    }

    #[test]
    fn noctalia_to_34_golden() {
        let pal = noctalia_to_34(&sample_block()).expect("conversion for complete block");
        assert_eq!(pal.len(), theme_roles().len());
        for role in theme_roles() {
            let v = pal.get(*role).map(String::as_str).unwrap_or("");
            assert!(
                crate::support::parse_hex_rgb(v).is_some(),
                "role {role:?} = {v:?}, not a hex colour"
            );
        }
        let want = [
            ("surface", "#000000"),
            ("background", "#000000"),
            ("onSurface", "#ffffff"),
            ("primary", "#ff0000"),
            ("surfaceTint", "#ff0000"),
            ("onPrimary", "#000000"),
            ("secondary", "#00ff00"),
            ("tertiary", "#0000ff"),
            ("error", "#ff00ff"),
            ("surfaceVariant", "#101010"),
            ("onSurfaceVariant", "#cccccc"),
            ("outline", "#808080"),
            ("surfaceContainerLow", "#080808"),
            ("surfaceContainer", "#101010"),
            ("surfaceContainerHigh", "#373737"),
            ("surfaceContainerHighest", "#535353"),
            ("outlineVariant", "#404040"),
            ("primaryContainer", "#101010"),
            ("scrim", "#000000"),
        ];
        for (role, exp) in want {
            assert_eq!(pal.get(role).map(String::as_str), Some(exp), "role {role:?}");
        }
    }

    #[test]
    fn noctalia_to_34_rejects_incomplete() {
        let c = NoctaliaColors {
            surface: "#000000".into(),
            ..Default::default()
        };
        assert!(noctalia_to_34(&c).is_none());
    }

    #[test]
    fn user_theme_library_flow() {
        let _g = test_lock();
        let mut env = EnvGuard::new();
        let _ = save_data_home(&mut env);
        let mut scheme = NoctaliaScheme::default();
        scheme.dark = Some(sample_block());
        install_fixture_theme("hancore-sample", "Sample", "HANCORE-linux", &scheme);

        let pal = lookup_theme_palette("hancore-sample").expect("installed id resolves");
        assert_eq!(pal.get("primary").map(String::as_str), Some("#ff0000"));
        assert!(lookup_theme_palette("Dracula").is_some());
        assert!(lookup_theme_palette("nope").is_none());

        assert!(effective_theme_theme_values()
            .iter()
            .any(|v| v == "hancore-sample"));

        let cat = crate::themecatalog::theme_catalog();
        let card = cat
            .iter()
            .find(|c| c.id == "hancore-sample")
            .expect("catalog includes installed scheme");
        assert_eq!(card.provider, "HANCORE-linux");
        assert_eq!(card.label, "Sample");
        assert!(card.dark);
        assert_eq!(card.sw.len(), THEME_SWATCH_ROLES.len());
        assert_eq!(card.sw[0], "#000000");
        assert_eq!(card.sw[2], "#ff0000");
    }

    #[test]
    fn user_theme_builtin_id_not_shadowed() {
        let _g = test_lock();
        let mut env = EnvGuard::new();
        let _ = save_data_home(&mut env);
        let scheme = NoctaliaScheme {
            dark: Some(sample_block()),
            light: None,
        };
        install_fixture_theme("Dracula", "Impostor", "x", &scheme);
        let pal = lookup_theme_palette("Dracula").expect("built-in resolves");
        assert_ne!(pal.get("primary").map(String::as_str), Some("#ff0000"));
        assert!(user_themes().iter().all(|t| t.id != "Dracula"));
    }

    #[test]
    fn user_theme_cards_ignore_preview_art_in_swatches() {
        let _g = test_lock();
        let mut env = EnvGuard::new();
        let _ = save_data_home(&mut env);
        let scheme = NoctaliaScheme {
            dark: Some(sample_block()),
            light: None,
        };
        install_fixture_theme("with-art", "With Art", "Toren", &scheme);
        install_fixture_theme("no-art", "No Art", "Toren", &scheme);
        let art = user_theme_dir().join("with-art").join("preview.png");
        fs::write(&art, b"\x89PNG\r\n").unwrap();

        let cards: HashMap<String, ThemeCard> = user_theme_cards()
            .into_iter()
            .map(|c| (c.id.clone(), c))
            .collect();
        for id in ["with-art", "no-art"] {
            let c = cards.get(id).unwrap_or_else(|| panic!("{id} missing"));
            assert_eq!(c.sw.len(), THEME_SWATCH_ROLES.len());
            for (i, s) in c.sw.iter().enumerate() {
                assert!(!s.is_empty(), "{id} swatch {i} is empty");
            }
        }
        assert_eq!(
            cards["with-art"].preview,
            art.to_string_lossy().into_owned()
        );
        assert_eq!(cards["no-art"].preview, "");
    }

    #[test]
    fn remove_user_theme_refuses_unknown_and_traversal() {
        let _g = test_lock();
        let mut env = EnvGuard::new();
        let _ = save_data_home(&mut env);
        let scheme = NoctaliaScheme {
            dark: Some(sample_block()),
            light: None,
        };
        install_fixture_theme("hancore-sample", "Sample", "HANCORE-linux", &scheme);

        remove_user_theme("hancore-sample").expect("remove installed");
        assert!(!user_theme_dir().join("hancore-sample").exists());

        assert!(remove_user_theme("hancore-sample").is_err());
        assert!(remove_user_theme("Dracula").is_err());
        assert!(remove_user_theme("../evil").is_err());
        assert_eq!(remove_user_theme("").unwrap_err(), "expected a scheme id");
        assert_eq!(
            remove_user_theme("../evil").unwrap_err(),
            "\"../evil\" is not an installed scheme"
        );
    }

    #[test]
    fn user_theme_meta_defaults_and_sorted_skip_malformed() {
        let _g = test_lock();
        let mut env = EnvGuard::new();
        let _ = save_data_home(&mut env);
        let scheme = NoctaliaScheme {
            dark: Some(sample_block()),
            light: None,
        };
        // Valid with no meta: label falls back to id.
        let dir = user_theme_dir().join("z-no-meta");
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("scheme.json"),
            serde_json::to_vec(&scheme).unwrap(),
        )
        .unwrap();
        // Malformed scheme: skipped.
        let bad = user_theme_dir().join("m-bad");
        fs::create_dir_all(&bad).unwrap();
        fs::write(bad.join("scheme.json"), b"not json").unwrap();
        // Non-directory entry: skipped.
        fs::write(user_theme_dir().join("a-file"), b"x").unwrap();

        let themes = user_themes();
        let ids: Vec<&str> = themes.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(ids, vec!["z-no-meta"]);
        assert_eq!(themes[0].label, "z-no-meta");
        assert_eq!(themes[0].provider, "");
        // Ensure built-in catalog names are not in installed IDs.
        for name in THEME_CATALOG_NAMES {
            assert!(!ids.contains(name));
        }
    }
}
