//! Generated palette catalog ported from Go themes_gen.go.
use std::collections::HashMap;
use std::sync::OnceLock;

pub const THEME_CATALOG_NAMES: &[&str] = &[
    "Catppuccin Mocha",
    "Dracula",
    "Everforest Dark Medium",
    "Gruvbox Dark Medium",
    "Kanagawa Wave",
    "Nord Dark",
    "One Dark",
    "Rose Pine",
    "Solarized Dark",
    "Tokyo Night",
];

pub const THEME_ROLES: &[&str] = &[
    "surface", "onSurface", "surfaceVariant", "onSurfaceVariant",
    "surfaceContainerLowest", "surfaceContainerLow", "surfaceContainer", "surfaceContainerHigh",
    "surfaceContainerHighest", "inverseSurface", "inverseOnSurface", "surfaceTint",
    "primary", "onPrimary", "primaryContainer", "onPrimaryContainer",
    "secondary", "onSecondary", "secondaryContainer", "onSecondaryContainer",
    "tertiary", "onTertiary", "tertiaryContainer", "onTertiaryContainer",
    "error", "onError", "errorContainer", "onErrorContainer",
    "outline", "outlineVariant", "background", "onBackground",
    "shadow", "scrim",
];

fn build_palettes() -> HashMap<&'static str, HashMap<&'static str, &'static str>> {
    let mut m = HashMap::new();
    {
        let mut p = HashMap::new();
        p.insert("surface", "#1e1e2e");
        p.insert("onSurface", "#cdd6f4");
        p.insert("surfaceVariant", "#313244");
        p.insert("onSurfaceVariant", "#bac2de");
        p.insert("surfaceContainerLowest", "#11111b");
        p.insert("surfaceContainerLow", "#181825");
        p.insert("surfaceContainer", "#313244");
        p.insert("surfaceContainerHigh", "#45475a");
        p.insert("surfaceContainerHighest", "#585b70");
        p.insert("inverseSurface", "#cdd6f4");
        p.insert("inverseOnSurface", "#313244");
        p.insert("surfaceTint", "#b4befe");
        p.insert("primary", "#b4befe");
        p.insert("onPrimary", "#313244");
        p.insert("primaryContainer", "#313244");
        p.insert("onPrimaryContainer", "#b4befe");
        p.insert("secondary", "#f2cdcd");
        p.insert("onSecondary", "#313244");
        p.insert("secondaryContainer", "#313244");
        p.insert("onSecondaryContainer", "#f2cdcd");
        p.insert("tertiary", "#94e2d5");
        p.insert("onTertiary", "#313244");
        p.insert("tertiaryContainer", "#313244");
        p.insert("onTertiaryContainer", "#94e2d5");
        p.insert("error", "#f38ba8");
        p.insert("onError", "#313244");
        p.insert("errorContainer", "#313244");
        p.insert("onErrorContainer", "#f38ba8");
        p.insert("outline", "#a6adc8");
        p.insert("outlineVariant", "#6c7086");
        p.insert("background", "#1e1e2e");
        p.insert("onBackground", "#cdd6f4");
        p.insert("shadow", "#11111b");
        p.insert("scrim", "#11111b");
        m.insert("Catppuccin Mocha", p);
    }
    {
        let mut p = HashMap::new();
        p.insert("surface", "#282A36");
        p.insert("onSurface", "#F8F8F2");
        p.insert("surfaceVariant", "#44475A");
        p.insert("onSurfaceVariant", "#F8F8F2");
        p.insert("surfaceContainerLowest", "#282A36");
        p.insert("surfaceContainerLow", "#282A36");
        p.insert("surfaceContainer", "#44475A");
        p.insert("surfaceContainerHigh", "#44475A");
        p.insert("surfaceContainerHighest", "#6272A4");
        p.insert("inverseSurface", "#F8F8F2");
        p.insert("inverseOnSurface", "#282A36");
        p.insert("surfaceTint", "#BD93F9");
        p.insert("primary", "#BD93F9");
        p.insert("onPrimary", "#282A36");
        p.insert("primaryContainer", "#44475A");
        p.insert("onPrimaryContainer", "#BD93F9");
        p.insert("secondary", "#FF79C6");
        p.insert("onSecondary", "#282A36");
        p.insert("secondaryContainer", "#44475A");
        p.insert("onSecondaryContainer", "#FF79C6");
        p.insert("tertiary", "#8BE9FD");
        p.insert("onTertiary", "#282A36");
        p.insert("tertiaryContainer", "#44475A");
        p.insert("onTertiaryContainer", "#8BE9FD");
        p.insert("error", "#FF5555");
        p.insert("onError", "#282A36");
        p.insert("errorContainer", "#44475A");
        p.insert("onErrorContainer", "#FF5555");
        p.insert("outline", "#6272A4");
        p.insert("outlineVariant", "#44475A");
        p.insert("background", "#282A36");
        p.insert("onBackground", "#F8F8F2");
        p.insert("shadow", "#282A36");
        p.insert("scrim", "#282A36");
        m.insert("Dracula", p);
    }
    {
        let mut p = HashMap::new();
        p.insert("surface", "#232A2E");
        p.insert("onSurface", "#D3C6AA");
        p.insert("surfaceVariant", "#343F44");
        p.insert("onSurfaceVariant", "#9DA9A0");
        p.insert("surfaceContainerLowest", "#232A2E");
        p.insert("surfaceContainerLow", "#2D353B");
        p.insert("surfaceContainer", "#343F44");
        p.insert("surfaceContainerHigh", "#3D484D");
        p.insert("surfaceContainerHighest", "#475258");
        p.insert("inverseSurface", "#D3C6AA");
        p.insert("inverseOnSurface", "#232A2E");
        p.insert("surfaceTint", "#7FBBB3");
        p.insert("primary", "#A7C080");
        p.insert("onPrimary", "#232A2E");
        p.insert("primaryContainer", "#425047");
        p.insert("onPrimaryContainer", "#A7C080");
        p.insert("secondary", "#7FBBB3");
        p.insert("onSecondary", "#232A2E");
        p.insert("secondaryContainer", "#3A515D");
        p.insert("onSecondaryContainer", "#7FBBB3");
        p.insert("tertiary", "#83C092");
        p.insert("onTertiary", "#232A2E");
        p.insert("tertiaryContainer", "#425047");
        p.insert("onTertiaryContainer", "#83C092");
        p.insert("error", "#E67E80");
        p.insert("onError", "#232A2E");
        p.insert("errorContainer", "#514045");
        p.insert("onErrorContainer", "#E67E80");
        p.insert("outline", "#7A8478");
        p.insert("outlineVariant", "#3D484D");
        p.insert("background", "#232A2E");
        p.insert("onBackground", "#D3C6AA");
        p.insert("shadow", "#232A2E");
        p.insert("scrim", "#232A2E");
        m.insert("Everforest Dark Medium", p);
    }
    {
        let mut p = HashMap::new();
        p.insert("surface", "#282828");
        p.insert("onSurface", "#EBDBB2");
        p.insert("surfaceVariant", "#3C3836");
        p.insert("onSurfaceVariant", "#D5C4A1");
        p.insert("surfaceContainerLowest", "#282828");
        p.insert("surfaceContainerLow", "#3C3836");
        p.insert("surfaceContainer", "#504945");
        p.insert("surfaceContainerHigh", "#665C54");
        p.insert("surfaceContainerHighest", "#7C6F64");
        p.insert("inverseSurface", "#EBDBB2");
        p.insert("inverseOnSurface", "#282828");
        p.insert("surfaceTint", "#83A598");
        p.insert("primary", "#83A598");
        p.insert("onPrimary", "#282828");
        p.insert("primaryContainer", "#504945");
        p.insert("onPrimaryContainer", "#83A598");
        p.insert("secondary", "#B8BB26");
        p.insert("onSecondary", "#282828");
        p.insert("secondaryContainer", "#504945");
        p.insert("onSecondaryContainer", "#B8BB26");
        p.insert("tertiary", "#8EC07C");
        p.insert("onTertiary", "#282828");
        p.insert("tertiaryContainer", "#504945");
        p.insert("onTertiaryContainer", "#8EC07C");
        p.insert("error", "#FB4934");
        p.insert("onError", "#282828");
        p.insert("errorContainer", "#504945");
        p.insert("onErrorContainer", "#FB4934");
        p.insert("outline", "#928374");
        p.insert("outlineVariant", "#504945");
        p.insert("background", "#282828");
        p.insert("onBackground", "#EBDBB2");
        p.insert("shadow", "#282828");
        p.insert("scrim", "#282828");
        m.insert("Gruvbox Dark Medium", p);
    }
    {
        let mut p = HashMap::new();
        p.insert("surface", "#1F1F28");
        p.insert("onSurface", "#DCD7BA");
        p.insert("surfaceVariant", "#2A2A37");
        p.insert("onSurfaceVariant", "#C8C093");
        p.insert("surfaceContainerLowest", "#16161D");
        p.insert("surfaceContainerLow", "#181820");
        p.insert("surfaceContainer", "#2A2A37");
        p.insert("surfaceContainerHigh", "#363646");
        p.insert("surfaceContainerHighest", "#54546D");
        p.insert("inverseSurface", "#DCD7BA");
        p.insert("inverseOnSurface", "#2A2A37");
        p.insert("surfaceTint", "#7E9CD8");
        p.insert("primary", "#7E9CD8");
        p.insert("onPrimary", "#2A2A37");
        p.insert("primaryContainer", "#223249");
        p.insert("onPrimaryContainer", "#7FB4CA");
        p.insert("secondary", "#957FB8");
        p.insert("onSecondary", "#2A2A37");
        p.insert("secondaryContainer", "#2A2A37");
        p.insert("onSecondaryContainer", "#938AA9");
        p.insert("tertiary", "#7AA89F");
        p.insert("onTertiary", "#2A2A37");
        p.insert("tertiaryContainer", "#2A2A37");
        p.insert("onTertiaryContainer", "#6A9589");
        p.insert("error", "#E82424");
        p.insert("onError", "#2A2A37");
        p.insert("errorContainer", "#43242B");
        p.insert("onErrorContainer", "#E46876");
        p.insert("outline", "#938AA9");
        p.insert("outlineVariant", "#54546D");
        p.insert("background", "#1F1F28");
        p.insert("onBackground", "#DCD7BA");
        p.insert("shadow", "#16161D");
        p.insert("scrim", "#16161D");
        m.insert("Kanagawa Wave", p);
    }
    {
        let mut p = HashMap::new();
        p.insert("surface", "#2E3440");
        p.insert("onSurface", "#ECEFF4");
        p.insert("surfaceVariant", "#3B4252");
        p.insert("onSurfaceVariant", "#D8DEE9");
        p.insert("surfaceContainerLowest", "#2E3440");
        p.insert("surfaceContainerLow", "#2E3440");
        p.insert("surfaceContainer", "#3B4252");
        p.insert("surfaceContainerHigh", "#434C5E");
        p.insert("surfaceContainerHighest", "#4C566A");
        p.insert("inverseSurface", "#ECEFF4");
        p.insert("inverseOnSurface", "#2E3440");
        p.insert("surfaceTint", "#88C0D0");
        p.insert("primary", "#88C0D0");
        p.insert("onPrimary", "#2E3440");
        p.insert("primaryContainer", "#3B4252");
        p.insert("onPrimaryContainer", "#88C0D0");
        p.insert("secondary", "#81A1C1");
        p.insert("onSecondary", "#2E3440");
        p.insert("secondaryContainer", "#3B4252");
        p.insert("onSecondaryContainer", "#81A1C1");
        p.insert("tertiary", "#8FBCBB");
        p.insert("onTertiary", "#2E3440");
        p.insert("tertiaryContainer", "#3B4252");
        p.insert("onTertiaryContainer", "#8FBCBB");
        p.insert("error", "#BF616A");
        p.insert("onError", "#2E3440");
        p.insert("errorContainer", "#3B4252");
        p.insert("onErrorContainer", "#BF616A");
        p.insert("outline", "#4C566A");
        p.insert("outlineVariant", "#434C5E");
        p.insert("background", "#2E3440");
        p.insert("onBackground", "#ECEFF4");
        p.insert("shadow", "#2E3440");
        p.insert("scrim", "#2E3440");
        m.insert("Nord Dark", p);
    }
    {
        let mut p = HashMap::new();
        p.insert("surface", "#282C34");
        p.insert("onSurface", "#ABB2BF");
        p.insert("surfaceVariant", "#31363F");
        p.insert("onSurfaceVariant", "#828997");
        p.insert("surfaceContainerLowest", "#16181D");
        p.insert("surfaceContainerLow", "#1F2228");
        p.insert("surfaceContainer", "#31363F");
        p.insert("surfaceContainerHigh", "#3A3F4B");
        p.insert("surfaceContainerHighest", "#434956");
        p.insert("inverseSurface", "#ABB2BF");
        p.insert("inverseOnSurface", "#31363F");
        p.insert("surfaceTint", "#61AFEF");
        p.insert("primary", "#61AFEF");
        p.insert("onPrimary", "#31363F");
        p.insert("primaryContainer", "#31363F");
        p.insert("onPrimaryContainer", "#61AFEF");
        p.insert("secondary", "#C678DD");
        p.insert("onSecondary", "#31363F");
        p.insert("secondaryContainer", "#31363F");
        p.insert("onSecondaryContainer", "#C678DD");
        p.insert("tertiary", "#56B6C2");
        p.insert("onTertiary", "#31363F");
        p.insert("tertiaryContainer", "#31363F");
        p.insert("onTertiaryContainer", "#56B6C2");
        p.insert("error", "#E06C75");
        p.insert("onError", "#31363F");
        p.insert("errorContainer", "#31363F");
        p.insert("onErrorContainer", "#E06C75");
        p.insert("outline", "#636D83");
        p.insert("outlineVariant", "#5C6370");
        p.insert("background", "#282C34");
        p.insert("onBackground", "#ABB2BF");
        p.insert("shadow", "#16181D");
        p.insert("scrim", "#16181D");
        m.insert("One Dark", p);
    }
    {
        let mut p = HashMap::new();
        p.insert("surface", "#191724");
        p.insert("onSurface", "#E0DEF4");
        p.insert("surfaceVariant", "#1F1D2E");
        p.insert("onSurfaceVariant", "#908CAA");
        p.insert("surfaceContainerLowest", "#191724");
        p.insert("surfaceContainerLow", "#1F1D2E");
        p.insert("surfaceContainer", "#26233A");
        p.insert("surfaceContainerHigh", "#403D52");
        p.insert("surfaceContainerHighest", "#524F67");
        p.insert("inverseSurface", "#E0DEF4");
        p.insert("inverseOnSurface", "#191724");
        p.insert("surfaceTint", "#C4A7E7");
        p.insert("primary", "#C4A7E7");
        p.insert("onPrimary", "#191724");
        p.insert("primaryContainer", "#26233A");
        p.insert("onPrimaryContainer", "#C4A7E7");
        p.insert("secondary", "#9CCFD8");
        p.insert("onSecondary", "#191724");
        p.insert("secondaryContainer", "#26233A");
        p.insert("onSecondaryContainer", "#9CCFD8");
        p.insert("tertiary", "#EBBCBA");
        p.insert("onTertiary", "#191724");
        p.insert("tertiaryContainer", "#26233A");
        p.insert("onTertiaryContainer", "#EBBCBA");
        p.insert("error", "#EB6F92");
        p.insert("onError", "#191724");
        p.insert("errorContainer", "#26233A");
        p.insert("onErrorContainer", "#EB6F92");
        p.insert("outline", "#6E6A86");
        p.insert("outlineVariant", "#403D52");
        p.insert("background", "#191724");
        p.insert("onBackground", "#E0DEF4");
        p.insert("shadow", "#191724");
        p.insert("scrim", "#191724");
        m.insert("Rose Pine", p);
    }
    {
        let mut p = HashMap::new();
        p.insert("surface", "#002b36");
        p.insert("onSurface", "#93a1a1");
        p.insert("surfaceVariant", "#073642");
        p.insert("onSurfaceVariant", "#839496");
        p.insert("surfaceContainerLowest", "#00212b");
        p.insert("surfaceContainerLow", "#003847");
        p.insert("surfaceContainer", "#073642");
        p.insert("surfaceContainerHigh", "#586e75");
        p.insert("surfaceContainerHighest", "#657b83");
        p.insert("inverseSurface", "#eee8d5");
        p.insert("inverseOnSurface", "#073642");
        p.insert("surfaceTint", "#268bd2");
        p.insert("primary", "#268bd2");
        p.insert("onPrimary", "#073642");
        p.insert("primaryContainer", "#073642");
        p.insert("onPrimaryContainer", "#268bd2");
        p.insert("secondary", "#2aa198");
        p.insert("onSecondary", "#073642");
        p.insert("secondaryContainer", "#073642");
        p.insert("onSecondaryContainer", "#2aa198");
        p.insert("tertiary", "#b58900");
        p.insert("onTertiary", "#073642");
        p.insert("tertiaryContainer", "#073642");
        p.insert("onTertiaryContainer", "#b58900");
        p.insert("error", "#dc322f");
        p.insert("onError", "#073642");
        p.insert("errorContainer", "#073642");
        p.insert("onErrorContainer", "#dc322f");
        p.insert("outline", "#839496");
        p.insert("outlineVariant", "#586e75");
        p.insert("background", "#002b36");
        p.insert("onBackground", "#93a1a1");
        p.insert("shadow", "#00212b");
        p.insert("scrim", "#00212b");
        m.insert("Solarized Dark", p);
    }
    {
        let mut p = HashMap::new();
        p.insert("surface", "#1a1b26");
        p.insert("onSurface", "#a9b1d6");
        p.insert("surfaceVariant", "#2f3549");
        p.insert("onSurfaceVariant", "#9aa5ce");
        p.insert("surfaceContainerLowest", "#101014");
        p.insert("surfaceContainerLow", "#16161e");
        p.insert("surfaceContainer", "#2f3549");
        p.insert("surfaceContainerHigh", "#414868");
        p.insert("surfaceContainerHighest", "#565f89");
        p.insert("inverseSurface", "#c0caf5");
        p.insert("inverseOnSurface", "#2f3549");
        p.insert("surfaceTint", "#7aa2f7");
        p.insert("primary", "#7aa2f7");
        p.insert("onPrimary", "#2f3549");
        p.insert("primaryContainer", "#2f3549");
        p.insert("onPrimaryContainer", "#7aa2f7");
        p.insert("secondary", "#bb9af7");
        p.insert("onSecondary", "#2f3549");
        p.insert("secondaryContainer", "#2f3549");
        p.insert("onSecondaryContainer", "#bb9af7");
        p.insert("tertiary", "#73daca");
        p.insert("onTertiary", "#2f3549");
        p.insert("tertiaryContainer", "#2f3549");
        p.insert("onTertiaryContainer", "#73daca");
        p.insert("error", "#f7768e");
        p.insert("onError", "#2f3549");
        p.insert("errorContainer", "#2f3549");
        p.insert("onErrorContainer", "#f7768e");
        p.insert("outline", "#9aa5ce");
        p.insert("outlineVariant", "#565f89");
        p.insert("background", "#1a1b26");
        p.insert("onBackground", "#a9b1d6");
        p.insert("shadow", "#101014");
        p.insert("scrim", "#101014");
        m.insert("Tokyo Night", p);
    }
    m
}

pub fn theme_palettes() -> &'static HashMap<&'static str, HashMap<&'static str, &'static str>> {
    static P: OnceLock<HashMap<&'static str, HashMap<&'static str, &'static str>>> = OnceLock::new();
    P.get_or_init(build_palettes)
}

pub fn theme_palette(name: &str) -> Option<&'static HashMap<&'static str, &'static str>> {
    theme_palettes().get(name)
}

pub fn theme_catalog_names() -> &'static [&'static str] {
    THEME_CATALOG_NAMES
}
pub fn theme_roles() -> &'static [&'static str] {
    THEME_ROLES
}
pub fn theme_theme_values() -> Vec<&'static str> {
    let mut v = vec!["Default", "Wallpaper"];
    v.extend_from_slice(THEME_CATALOG_NAMES);
    v
}
