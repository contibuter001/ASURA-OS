//! Colour-scheme catalog projection for the wallpaper switcher's Color-scheme
//! belt, ported from Go themecatalog.go.

use crate::support::hex_luma;
use crate::themes_gen::{theme_catalog_names, theme_palette};
use crate::usertheme::user_theme_cards;
use serde::{Deserialize, Serialize};

/// One entry in the catalog projection.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThemeCard {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub label: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub provider: String,
    #[serde(default, skip_serializing_if = "is_false")]
    pub dynamic: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub icon: String,
    #[serde(default, skip_serializing_if = "is_false")]
    pub dark: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sw: Vec<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub preview: String,
}

fn is_false(v: &bool) -> bool {
    !*v
}

/// The seven palette roles the preview shows, in reference order.
pub const THEME_SWATCH_ROLES: &[&str] = &[
    "surface",
    "onSurface",
    "primary",
    "secondary",
    "tertiary",
    "error",
    "outline",
];

/// Accessor matching the Go slice name.
pub fn theme_swatch_roles() -> &'static [&'static str] {
    THEME_SWATCH_ROLES
}

fn theme_label(name: &str) -> &str {
    match name {
        "Rose Pine" => "Ros\u{e9} Pine",
        _ => name,
    }
}

/// Build the preview projection: the two dynamic variants, then every static
/// theme in catalog order with its seven-swatch preview and dark flag, then
/// installed library schemes.
pub fn theme_catalog() -> Vec<ThemeCard> {
    let names = theme_catalog_names();
    let mut out = Vec::with_capacity(names.len() + 2);
    out.push(ThemeCard {
        id: "Default".into(),
        label: "Default".into(),
        dynamic: true,
        icon: "palette".into(),
        ..Default::default()
    });
    out.push(ThemeCard {
        id: "Wallpaper".into(),
        label: "Wallpaper".into(),
        dynamic: true,
        icon: "wallpaper".into(),
        ..Default::default()
    });
    for &name in names {
        let pal = theme_palette(name);
        let sw = THEME_SWATCH_ROLES
            .iter()
            .map(|role| {
                pal.and_then(|p| p.get(role))
                    .map(|s| (*s).to_string())
                    .unwrap_or_default()
            })
            .collect();
        let surface = pal.and_then(|p| p.get("surface")).copied().unwrap_or("");
        let dark = match hex_luma(surface) {
            Some(luma) => luma < 0.5,
            None => true,
        };
        out.push(ThemeCard {
            id: name.to_string(),
            label: theme_label(name).to_string(),
            dark,
            sw,
            ..Default::default()
        });
    }
    out.extend(user_theme_cards());
    out
}

/// Marshal the projection for the CLI.
pub fn theme_catalog_json() -> String {
    serde_json::to_string(&theme_catalog()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{temp_dir, test_lock};
    use crate::themes_gen::theme_catalog_names;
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

    fn isolated_data_home(env: &mut EnvGuard) -> PathBuf {
        let data = temp_dir();
        env.set("XDG_DATA_HOME", &data);
        data
    }

    #[test]
    fn theme_catalog_projection() {
        let _g = test_lock();
        let mut env = EnvGuard::new();
        let _ = isolated_data_home(&mut env);
        let cat = theme_catalog();
        let names = theme_catalog_names();
        assert_eq!(cat.len(), names.len() + 2);

        assert_eq!(cat[0].id, "Default");
        assert!(cat[0].dynamic);
        assert_eq!(cat[0].icon, "palette");
        assert!(cat[0].sw.is_empty());
        assert_eq!(cat[1].id, "Wallpaper");
        assert!(cat[1].dynamic);
        assert_eq!(cat[1].icon, "wallpaper");
        assert!(cat[1].sw.is_empty());

        for (i, &name) in names.iter().enumerate() {
            let card = &cat[i + 2];
            assert_eq!(card.id, name, "order must match themeCatalogNames");
            assert!(!card.dynamic, "{name}: static theme marked dynamic");
            assert!(!card.label.is_empty(), "{name}: empty label");
            let pal = theme_palette(name).unwrap();
            assert_eq!(
                card.sw.len(),
                THEME_SWATCH_ROLES.len(),
                "{name}: swatch count"
            );
            for (j, role) in THEME_SWATCH_ROLES.iter().enumerate() {
                let got = &card.sw[j];
                assert!(
                    crate::support::parse_hex_rgb(got).is_some(),
                    "{name}: swatch {j} = {got:?} is not a hex colour"
                );
                assert_eq!(
                    got,
                    pal.get(role).copied().unwrap_or(""),
                    "{name}: swatch {j} ({role})"
                );
            }
            let luma = crate::support::hex_luma(pal.get("surface").copied().unwrap_or(""));
            let want_dark = match luma {
                Some(l) => l < 0.5,
                None => true,
            };
            assert_eq!(card.dark, want_dark, "{name}: dark flag");
        }

        let by_id: std::collections::HashMap<&str, &ThemeCard> =
            cat.iter().map(|c| (c.id.as_str(), c)).collect();
        assert_eq!(by_id["Rose Pine"].label, "Ros\u{e9} Pine");
        assert!(by_id["Catppuccin Mocha"].dark);
        assert_eq!(by_id["Catppuccin Mocha"].sw[2], "#b4befe");
    }

    #[test]
    fn theme_catalog_json_valid() {
        let _g = test_lock();
        let mut env = EnvGuard::new();
        let _ = isolated_data_home(&mut env);
        let cards: Vec<ThemeCard> =
            serde_json::from_str(&theme_catalog_json()).expect("catalog JSON round-trips");
        assert_eq!(cards.len(), theme_catalog_names().len() + 2);
    }

    #[test]
    fn theme_catalog_omitempty_fields() {
        let _g = test_lock();
        let mut env = EnvGuard::new();
        let _ = isolated_data_home(&mut env);
        let cards = theme_catalog();
        let dynamic = serde_json::to_value(&cards[0]).unwrap();
        assert_eq!(dynamic["id"], "Default");
        assert_eq!(dynamic["dynamic"], true);
        assert_eq!(dynamic["icon"], "palette");
        assert!(dynamic.get("sw").is_none());
        assert!(dynamic.get("provider").is_none());
        assert!(dynamic.get("preview").is_none());
        assert!(dynamic.get("dark").is_none());

        let static_card = serde_json::to_value(&cards[2]).unwrap();
        assert!(static_card.get("dynamic").is_none());
        assert!(static_card.get("icon").is_none());
        assert!(static_card.get("provider").is_none());
        assert!(static_card.get("preview").is_none());
        assert!(static_card.get("sw").is_some());
    }
}
