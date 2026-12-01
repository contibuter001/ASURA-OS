pragma ComponentBehavior: Bound

// The window switcher.
//
// Bound to Alt+Tab (Super+Tab is the workspace overview), and Alt+Shift+Tab
// walks the list the other way. Each press moves to the next window in
// most-recently-used order and the overlay shows what happened.
//
// The MRU order comes from `toren windows`, never from here. Hyprland already
// tracks it in `focusHistoryID`, and the id is inverted from what it looks like
// — lower is more recent — so it is parsed and sorted in Go where there are
// tests. A sort in QML that is one line and backwards is the worst kind.
//
// It focuses on press rather than on the modifier's release, which is the
// deviation from macOS and it is deliberate. Releasing a modifier after a Tab
// press does not reliably deliver a keybind in Hyprland, and every third-party
// switcher works around it with raw keyboard-event or key-state polling.
// Committing on press needs one bind and no polling. What is given up is
// picking from the whole list before committing, which needs a release the
// compositor does not reliably send.
//
// The release only starts a dwell. The compositor reports the press and the
// release a few milliseconds apart, and an overlay hidden on the release was on
// screen for one frame; every press and release restarts the timer, so the card
// outlives the last of them by `dwell` and a lost release still ends it.
//
// The list is snapshotted once, on the press that opens the overlay. Re-reading
// each press would reshuffle it under the user, because focusing a window
// mutates focusHistoryID — this press would change what the next press means.

import Quickshell
import Quickshell.Io
import Quickshell.Widgets
import QtQuick
import qs.Services

PanelWindow {
    id: switcher

    implicitWidth: Math.min(560, screen.width - 80)
    implicitHeight: Math.min(420, screen.height - 80)

    anchors { top: true; left: true; right: true; bottom: true }

    color: "transparent"
    visible: false

    // Not the most recent window. focusHistoryID 0 is the window you are already
    // in, so starting there would mean the first press appears to do nothing,
    // which is the one case that reads as "the overlay is broken". Reverse starts
    // at -1, "the last window", which is only known once the list has arrived.
    property int selected: 1

    property var windows: []
    property string token: ""
    property string focusToken: ""

    Process {
        id: load
        command: ["toren", "windows"]
        running: switcher.token !== ""

        stdout: StdioCollector {
            onStreamFinished: {
                // Exit codes are not settled when the stream closes (the exit
                // signal lands after this collector), so the guard is content,
                // not exit code: `exitedWithCode` is still undefined here.
                // No compositor, or nothing to switch to: close rather than show
                // an empty card. The keybind fired; there was simply no window
                // behind it.
                var t = text.trim()
                if (t === "" || t === "null" || t === "[]") {
                    switcher.token = ""
                    switcher.dismiss()
                    return
                }
                try {
                    switcher.windows = JSON.parse(text)
                } catch (error) {
                    switcher.token = ""
                    switcher.dismiss()
                    return
                }
                var last = switcher.windows.length - 1
                switcher.selected = switcher.selected < 0 ? last : Math.min(switcher.selected, last)
                // The dwell counts from the card having something to show.
                dwell.restart()
                // Clear the load token so the next press re-runs `toren windows`
                // instead of reusing a process that is already "running".
                switcher.token = ""
                switcher.focusToken = Date.now()
            }
        }
    }

    // Focus is a one-line dispatch, not a CLI subcommand. Unlike the parsers
    // there is nothing to interpret, so nothing to test and nothing to wrap.
    // `address:` is hyprlang syntax and Toren ships Hyprland 0.53.3; 0.55 and
    // later wrap dispatch differently under a Lua Config.
    Process {
        id: focus
        command: {
            var target = switcher.windows[switcher.selected]
            return target
                ? ["hyprctl", "dispatch", "hl.dsp.focus({ window = \"address:" + target.address + "\" })"]
                : []
        }
        running: switcher.focusToken !== ""
        // Clear the token once the dispatch has run, so the next selected
        // change re-triggers the process instead of being swallowed by a
        // process that is already "running".
        onExited: switcher.focusToken = ""
    }

    Timer {
        id: dwell
        interval: 650
        onTriggered: switcher.visible = false
    }

    function iconFor(className) {
        if (!className) return ""
        var desktop = DesktopEntries.heuristicLookup(className)
        var byEntry = (desktop && desktop.icon) ? Icons.path(desktop.icon, true) : ""
        return byEntry !== "" ? byEntry : Icons.path(className.toLowerCase(), true)
    }

    // advance and reverse are what the keybinds call. A press loads the list on
    // the press that opens the overlay — and focuses once the list arrives, since
    // the target cannot be known before then — then walks the frozen snapshot on
    // every press after, forwards or backwards.
    function advance() { press(1) }
    function reverse() { press(-1) }

    function press(direction) {
        dwell.restart()
        if (!switcher.visible) {
            switcher.windows = []
            switcher.selected = direction > 0 ? 1 : -1
            switcher.token = ""
            switcher.focusToken = ""
            switcher.token = Date.now()
            switcher.visible = true
            return
        }
        if (switcher.windows.length > 1) {
            switcher.selected = (switcher.selected + direction + switcher.windows.length) % switcher.windows.length
            switcher.focusToken = Date.now()
        }
    }

    // The key came up: the card stays for the dwell, see the header.
    function close() {
        if (switcher.visible)
            dwell.restart()
    }

    // Escape and click-away leave at once.
    function dismiss() {
        dwell.stop()
        switcher.visible = false
    }

    Rectangle {
        id: card
        anchors.centerIn: parent
        readonly property int tileW: 108
        readonly property int tileH: 112
        readonly property int gap: 8
        readonly property int pad: 16
        readonly property int maxCols: Math.max(1, Math.floor((switcher.width - 80 - pad * 2 + gap) / (tileW + gap)))
        readonly property int cols: Math.max(1, Math.min(switcher.windows.length, maxCols))
        readonly property int rows: Math.max(1, Math.ceil(switcher.windows.length / cols))

        width: cols * tileW + Math.max(0, cols - 1) * gap + pad * 2
        height: Math.min(rows * tileH + Math.max(0, rows - 1) * gap + pad * 2, switcher.height - 80)
        radius: 16
        color: Theme.surface
        border.width: 1
        border.color: Theme.lineDivider

        Flow {
            id: grid
            anchors.centerIn: parent
            width: card.cols * card.tileW + Math.max(0, card.cols - 1) * card.gap
            spacing: card.gap

            Repeater {
                model: switcher.windows

                Rectangle {
                    id: tile
                    required property var modelData
                    required property int index

                    width: card.tileW
                    height: card.tileH
                    radius: 12

                    readonly property string cls: modelData["class"] || ""
                    readonly property string name: modelData.title || cls
                    readonly property string appLabel: cls || modelData.title
                    readonly property string iconSource: switcher.iconFor(cls)
                    readonly property string wsName: (modelData.workspace ?? {}).name ?? ""
                    readonly property bool picked: index === switcher.selected

                    color: picked
                        ? Qt.rgba(Theme.indicator.r, Theme.indicator.g, Theme.indicator.b, 0.22)
                        : "transparent"
                    border.width: picked ? 2 : 0
                    border.color: Theme.indicator

                    // Workspace badge in the top-right corner for cross-workspace clarity
                    Rectangle {
                        visible: tile.wsName !== ""
                        anchors.top: parent.top
                        anchors.right: parent.right
                        anchors.topMargin: 6
                        anchors.rightMargin: 6
                        width: Math.max(18, wsText.implicitWidth + 8)
                        height: 18
                        radius: 9
                        color: tile.picked ? Theme.indicator : Qt.rgba(Theme.inkPrimary.r, Theme.inkPrimary.g, Theme.inkPrimary.b, 0.14)

                        Text {
                            id: wsText
                            anchors.centerIn: parent
                            text: tile.wsName
                            color: tile.picked ? Theme.inkInverse : Theme.inkSecondary
                            font.pixelSize: 10
                            font.weight: Font.DemiBold
                        }
                    }

                    // Centered App Icon (Ubuntu Alt+Tab style)
                    Image {
                        id: appIcon
                        anchors.horizontalCenter: parent.horizontalCenter
                        anchors.top: parent.top
                        anchors.topMargin: 18
                        width: 48
                        height: 48
                        source: tile.iconSource
                        sourceSize.width: 48
                        sourceSize.height: 48
                        smooth: true
                        asynchronous: true
                        visible: source !== "" && status === Image.Ready
                    }

                    Rectangle {
                        anchors.centerIn: appIcon
                        width: 44
                        height: 44
                        radius: 10
                        visible: !appIcon.visible
                        color: Qt.rgba(Theme.inkPrimary.r, Theme.inkPrimary.g, Theme.inkPrimary.b, 0.12)

                        Text {
                            anchors.centerIn: parent
                            text: (tile.appLabel || "?").slice(0, 1).toUpperCase()
                            color: Theme.inkPrimary
                            font.pixelSize: 20
                            font.weight: Font.Bold
                        }
                    }

                    Text {
                        anchors.left: parent.left
                        anchors.right: parent.right
                        anchors.bottom: parent.bottom
                        anchors.leftMargin: 8
                        anchors.rightMargin: 8
                        anchors.bottomMargin: 10
                        text: tile.appLabel
                        color: tile.picked ? Theme.inkPrimary : Theme.inkSecondary
                        font.pixelSize: 12
                        font.weight: tile.picked ? Font.DemiBold : Font.Normal
                        horizontalAlignment: Text.AlignHCenter
                        elide: Text.ElideRight
                    }
                }
            }
        }
    }

    // Escape and click-away, because an overlay dismissed only by pressing the
    // same key again is one the user is stuck in when the list is not what they
    // expected.
    // A shortcut rather than the Keys attached property, because a panel is a
    // window and not an item, and Keys needs an item. The shortcut lives in the
    // window's content, which is where a key press lands anyway.
    Shortcut {
        sequence: "Escape"
        onActivated: switcher.dismiss()
    }

    TapHandler {
        onTapped: switcher.dismiss()
    }
}