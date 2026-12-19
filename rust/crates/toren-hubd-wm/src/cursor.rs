// The cursor store may name a role instead of a concrete theme. "DYNAMIC" is the
// Hub's "Follow the wallpaper" pick in upstream, where a package recolours a pointer
// set from the palette. Toren ships no such set and is monochrome by design, so
// the sentinel is still understood (an imported rice may carry it) and resolves
// to the default theme rather than reaching the compositor as a name that does
// not exist on disk.

/// Stored sentinel for the wallpaper-following pick.
pub const CURSOR_THEME_DYNAMIC: &str = "DYNAMIC";

/// Theme a fresh install uses and the one the sentinel resolves to.
pub const CURSOR_THEME_DEFAULT: &str = "Adwaita";

/// Maps the stored theme onto one installed on disk. Anything that is not the
/// sentinel passes through untouched.
pub fn resolve_cursor_theme(theme: &str) -> String {
    if theme == CURSOR_THEME_DYNAMIC {
        CURSOR_THEME_DEFAULT.to_string()
    } else {
        theme.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_cursor_theme_cases() {
        let cases = [
            (CURSOR_THEME_DYNAMIC, CURSOR_THEME_DEFAULT),
            ("DMZ-White", "DMZ-White"),
            ("Adwaita", "Adwaita"),
            ("", ""),
        ];
        for (input, want) in cases {
            assert_eq!(resolve_cursor_theme(input), want, "ResolveCursorTheme({input:?})");
        }
    }
}
