import QtQuick

// One still picture, full-bleed. The lock screen never asks the compositor for
// a live wallpaper: a video or GIF behind the password field would show the
// session moving, and would keep decoding while the machine is meant to be
// still. When the chosen file cannot be read, the picture Toren ships is used.
Item {
    id: root

    property string path: ""
    property string fallback: "/usr/share/toren/backgrounds/eva-berserk.jpg"
    property string shown: path !== "" ? path : fallback
    readonly property alias imageItem: image

    onPathChanged: shown = path !== "" ? path : fallback

    function asUrl(p) {
        return p.indexOf("file://") === 0 ? p : "file://" + p;
    }

    Image {
        id: image
        objectName: "wallpaperImage"
        anchors.fill: parent
        source: root.asUrl(root.shown)
        fillMode: Image.PreserveAspectCrop
        asynchronous: true
        smooth: true
        cache: false
        onStatusChanged: {
            if (status === Image.Error && root.shown !== root.fallback)
                root.shown = root.fallback;
        }
    }
}
