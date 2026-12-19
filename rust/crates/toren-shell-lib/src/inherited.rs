//! The shell's inherited tree: the folders below came from a GPL-3.0
//! Quickshell configuration Toren forked and now maintains as its own code
//! (LICENSING.md carries the notice). Toren's code rules (hard-coded colours,
//! commands, imports, boundaries) are written for the code Toren wrote from
//! scratch and are not applied to these folders, whose conventions differ.

pub(crate) const VENDORED_ROOTS: &[&str] = &[
    "modules",
    "services",
    "Services",
    "Ui",
    "components",
    "Barkit",
    "FrameBars",
    "PluginKit",
    "plugins",
    "hub",
    "shot",
    "pin",
    "welcome",
    "reload-cover",
    "store",
    "wallpaper-ui",
];

/// overlayFiles are files in those folders that Toren rewrote, each with what
/// it changes; the dead-file check treats them as used.
pub(crate) const OVERLAY_FILES: &[(&str, &str)] = &[
    (
        "GlobalStates.qml",
        "the vendored components read these flags by name",
    ),
    (
        "modules/common/Appearance.qml",
        "the vendored components read these tokens by name",
    ),
    (
        "modules/common/Config.qml",
        "the vendored components read these options by name",
    ),
    (
        "modules/common/utils/ScreenshotAction.qml",
        "builds the selector's commands with the OCR engine's base-layer name, tesseract-ocr, which is what the base layer calls it because plain tesseract is a game",
    ),
    (
        "modules/common/widgets/AppIcon.qml",
        "the vendored components read this icon by name",
    ),
    (
        "modules/common/widgets/MaterialSymbol.qml",
        "maps Material Symbol names to Font Awesome 4.7 codepoints; upstream expects a font the base layer does not carry",
    ),
    (
        "modules/ii/regionSelector/RegionSelector.qml",
        "the selector's entry point reaches its one Toren action, text recognition, through the shell's own IPC bridge instead of registering its own",
    ),
    (
        "modules/ii/sessionScreen/SessionScreen.qml",
        "the session menu's entry point reaches its four Toren actions through the shell's own IPC bridge, the daemon's hyprlock and the confirmation dialog instead of registering its own IPC and shortcuts or calling upstream's Session singleton",
    ),
    (
        "modules/ii/screenCorners/ScreenCorners.qml",
        "the corner-panel module reaches its four sidebar-toggle actions through GlobalStates.sidebarLeftOpen / sidebarRightOpen instead of registering its own IPC or shortcuts",
    ),
    (
        "modules/common/functions/Session.qml",
        "provides hibernation readiness check via /run/toren/hibernate.ready without altering upstream Session singleton",
    ),
    (
        "modules/ii/overview/SearchItem.qml",
        "renders search item subtitle and application classification with ASURA styling",
    ),
    (
        "modules/ii/overview/SearchWidget.qml",
        "configures search bar and results sizing and visual hierarchy for ASURA overview",
    ),
    (
        "modules/ii/sidebarRight/quickToggles/androidStyle/AndroidQuickToggleButton.qml",
        "styles quick toggle buttons with ASURA fonts and chevron indicators",
    ),
    (
        "services/AppSearch.qml",
        "deduplicates applications, filters removed packages, and maps ASURA desktop icon substitutions",
    ),
];

/// reports whether a file is in the inherited tree. The path is relative to
/// the shell's own directory, which is what the walk produces and what every
/// rule in this package is written against.
pub(crate) fn is_vendored(relative: &str) -> bool {
    let first = relative.split('/').next().unwrap_or("");
    VENDORED_ROOTS.contains(&first)
}
