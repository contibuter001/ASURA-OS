import QtQuick
import qs.modules.common

// Resolves the lock wallpaper choice to one still picture and hands it to
// Wallpaper.qml, the same component the portable lock surface ships with.
//
// A lock screen must never animate the desktop wallpaper: a video wallpaper
// that kept playing behind the password field would show whatever the session
// was doing, and a GIF would be a moving thing to look at while unlocking. So
// this draws exactly one still frame:
//
//   mode "desktop"  the current wallpaper; when that is a clip, its recorded
//                   thumbnail, so unlocking shows the same frame every time.
//   mode "custom"   the file at lock.wallpaper.path, for a lock that differs
//                   from the desktop.
//
// Either choice can be missing or unreadable (a removed picture, a path from
// another machine). Image.Error then falls back to the picture Toren ships,
// so the lock surface still has a background rather than a bare colour.
Item {
    id: root

    readonly property string fallbackPath: "/usr/share/toren/backgrounds/eva-berserk.jpg"
    readonly property string mode: Config.options.lock.wallpaper.mode
    readonly property string customPath: Config.options.lock.wallpaper.path
    readonly property string desktopPath: Config.options.background.wallpaperPath
    readonly property string desktopStill: Config.options.background.thumbnailPath

    readonly property bool desktopIsVideo: /\.(mp4|webm|mkv|avi|mov|m4v)$/i.test(desktopPath)

    readonly property string wantedPath: {
        if (mode === "custom" && customPath !== "")
            return customPath;
        if (mode === "desktop" && desktopPath !== "")
            return desktopIsVideo ? (desktopStill !== "" ? desktopStill : fallbackPath) : desktopPath;
        return fallbackPath;
    }

    readonly property alias imageItem: wallpaper.imageItem

    Wallpaper {
        id: wallpaper
        anchors.fill: parent
        path: root.wantedPath
        fallback: root.fallbackPath
    }
}
