pragma Singleton
pragma ComponentBehavior: Bound

import qs.modules.common
import QtQuick
import Quickshell
import Quickshell.Io
import Quickshell.Hyprland

/**
 * Automatically reloads generated material colors.
 * It is necessary to run reapplyTheme() on startup because Singletons are lazily loaded.
 */
Singleton {
    id: root
    property string filePath: Directories.generatedMaterialThemePath

    function reapplyTheme() {
        themeFileView.reload()
    }

    function applyColors(fileContent) {
        const trimmed = (fileContent || "").trim()
        if (!trimmed)
            return
        let json
        try {
            json = JSON.parse(trimmed)
        } catch (e) {
            return
        }
        for (const key in json) {
            if (json.hasOwnProperty(key)) {
                // Convert snake_case to CamelCase
                const camelCaseKey = key.replace(/_([a-z])/g, (g) => g[1].toUpperCase())
                const m3Key = `m3${camelCaseKey}`
                Appearance.m3colors[m3Key] = json[key]
            }
        }
        
        Appearance.m3colors.darkmode = (Appearance.m3colors.m3background.hslLightness < 0.5)
    }

    function resetFilePathNextTime() {
        resetFilePathNextWallpaperChange.enabled = true
    }

    Connections {
        id: resetFilePathNextWallpaperChange
        enabled: false
        target: Config.options.background
        function onWallpaperPathChanged() {
            root.filePath = ""
            root.filePath = Directories.generatedMaterialThemePath
            resetFilePathNextWallpaperChange.enabled = false
        }
    }

    // Settings -> Desktop -> Look -> Colour scheme writes appearance.palette.type,
    // but switchwall.sh, which turns the wallpaper into colours, reads it only
    // when it runs, and nothing ran it: a new scheme waited for the next
    // wallpaper change. Re-apply the current wallpaper when the scheme really
    // changes. The value the config file loads with is remembered first, so
    // starting the desktop does not regenerate the colours; the short wait lets
    // a few quick clicks through the options run the script once.
    property string appliedPaletteType: ""
    Component.onCompleted: if (Config.ready) root.appliedPaletteType = Config.options.appearance.palette.type
    Connections {
        target: Config
        function onReadyChanged() {
            if (Config.ready)
                root.appliedPaletteType = Config.options.appearance.palette.type;
        }
    }
    Connections {
        target: Config.options.appearance.palette
        function onTypeChanged() {
            if (Config.ready && root.appliedPaletteType !== "")
                paletteTypeApply.restart();
        }
    }
    Timer {
        id: paletteTypeApply
        interval: 400
        onTriggered: {
            const type = Config.options.appearance.palette.type;
            if (type === root.appliedPaletteType)
                return;
            root.appliedPaletteType = type;
            Wallpapers.apply(Config.options.background.wallpaperPath, Appearance.m3colors.darkmode);
        }
    }

    Timer {
        id: delayedFileRead
        interval: Config.options?.hacks?.arbitraryRaceConditionDelay ?? 100
        repeat: false
        running: false
        onTriggered: {
            root.applyColors(themeFileView.text())
        }
    }

	FileView { 
        id: themeFileView
        path: Qt.resolvedUrl(root.filePath)
        watchChanges: true
        onFileChanged: {
            this.reload()
            delayedFileRead.start()
        }
        onLoadedChanged: {
            const fileContent = themeFileView.text()
            root.applyColors(fileContent)
        }
        onLoadFailed: root.resetFilePathNextTime();
    }

    function toggleLightDark() {
        const currentlyDark = Appearance.m3colors.darkmode;
        Quickshell.execDetached([Directories.wallpaperSwitchScriptPath, "--mode", currentlyDark ? "light" : "dark", "--noswitch"]);
    }

    GlobalShortcut {
        name: "toggleLightDark"
        description: "Toggles between dark theme and light theme"

        onPressed: {
            root.toggleLightDark();
        }
    }

    IpcHandler {
        target: "theme"

        function toggleLightDark(): void {
            root.toggleLightDark();
        }
    }
}
