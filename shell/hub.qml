import QtQuick
import Quickshell
import Quickshell.Io
import "hub"
import qs.Ui.Singletons

// Toren Settings entry point. A normal
// floating window (not a layer-shell surface); the Hyprland window rule floats
// and centres it. The file is at the shell root because a Quickshell
// configuration's root is the directory of its entry file, and `qs.*` only
// resolves from there. `session/toren-hub` starts it; `ASURA_HUB_PAGE` names
// the page to open on.
ShellRoot {
    FloatingWindow {
        id: win
        // The literal, not I18n.tr: the compositor's window rule matches this
        // exact title, and a translated one would not match.
        title: "Toren Settings"
        // Toren Settings follows the workspace layout rule (tiled on tiling
        // workspaces, floated on floating workspaces). On floating workspaces
        // it asks for a comfortable window-sized proportion of the screen rather
        // than an edge-to-edge slab, while remaining freely resizable.
        // Guard on a positive width/height, not just a non-null screen: during a
        // monitor switch Quickshell hides/reshows the window and the screen object
        // briefly dangles -- still non-null, but reporting size 0. Unguarded, fitW/
        // fitH go negative and Quickshell forwards them to the compositor as
        // set_min_size/set_max_size, sizing the toplevel to ~0: invisible, no input
        // region (click-dead), while qs keeps running and pins the single-instance
        // lock so reopening no-ops.
        readonly property int barH: 33
        readonly property int fitW: (win.screen && win.screen.width > 0) ? win.screen.width : 1200
        readonly property int fitH: (win.screen && win.screen.height > 0) ? (win.screen.height - barH) : 760
        implicitWidth: Math.max(Math.min(560, win.fitW), Math.min(1360, Math.round(win.fitW * 0.80)))
        implicitHeight: Math.max(Math.min(400, win.fitH), Math.min(860, Math.round(win.fitH * 0.85)))
        minimumSize: Qt.size(Math.min(560, win.fitW), Math.min(400, win.fitH))
        color: Tokens.paper

        // Honour this monitor's Interface scale (Displays page): scale the whole
        // settings UI via Tokens. The window fills its screen, so a smaller scale
        // packs the chrome tighter rather than leaving a margin.
        // The settings window's own look: card rows and one monospace font
        // throughout (Tokens.cards); only this process, not the shell.
        Binding { target: Tokens; property: "cards"; value: true }
        Binding { target: Tokens; property: "ui"; value: Tokens.mono }
        Binding { target: Tokens; property: "display"; value: Tokens.mono }
        // Sharp edges throughout the settings window: cards, fields, buttons
        // and chrome all square. Switches stay pills, and status dots stay
        // round. Scoped to this process via the radius overrides; the shell's
        // own surfaces keep the scaled defaults.
        Binding { target: Tokens; property: "radiusOverride"; value: 0 }
        Binding { target: Tokens; property: "radiusCardOverride"; value: 0 }

        Binding {
            target: Tokens
            property: "uiScale"
            value: Tokens.uiScaleFor(win.screen && win.screen.name ? win.screen.name : "")
        }

        // The launcher guards against a second instance with a lock held for the
        // life of this process. The in-app dismissals (Escape, close button)
        // already route requestQuit(); closing the window through the compositor
        // (Super+Q) only hides it while qs keeps running, which would pin the
        // lock and make Super+, silently no-op until the orphan is killed. Quit
        // on every close so the lock always releases -- through requestQuit, so
        // unsaved live Bar Studio edits are walked back off the desktop first.
        onClosed: hubItem.requestQuit()

        // Window chrome: a thin top bar with the traffic-light dots in the
        // top-right corner, the Settings title centred, and a hairline along
        // the bottom edge.
        Rectangle {
            id: titlebar
            anchors { left: parent.left; right: parent.right; top: parent.top }
            height: Tokens.px(36)
            color: Tokens.tint5

            Rectangle {
                anchors { left: parent.left; right: parent.right; bottom: parent.bottom }
                height: 1
                color: Tokens.line
            }

            Text {
                anchors.horizontalCenter: parent.horizontalCenter
                anchors.verticalCenter: parent.verticalCenter
                width: Math.max(0, parent.width - Tokens.px(96))
                horizontalAlignment: Text.AlignHCenter
                elide: Text.ElideRight
                text: I18n.tr("Toren Settings")
                color: Tokens.inkDim
                font.family: Tokens.ui
                font.pixelSize: Tokens.px(12)
                font.weight: Font.Medium
            }

            // Yellow minimise dot: the traffic-light companion to the close dot.
            Item {
                id: minBtn
                anchors { right: exitBtn.left; verticalCenter: parent.verticalCenter }
                width: Tokens.px(28); height: width
                Accessible.role: Accessible.Button
                Accessible.name: I18n.tr("Minimize")
                Rectangle {
                    anchors.centerIn: parent
                    width: Tokens.px(16); height: width
                    radius: width / 2
                    color: minTap.pressed ? Qt.darker(Tokens.caution, 1.18)
                        : (minHover.hovered ? Qt.lighter(Tokens.caution, 1.12) : Tokens.caution)
                    Behavior on color { ColorAnimation { duration: Tokens.snap } }
                }
                HoverHandler { id: minHover; cursorShape: Qt.PointingHandCursor }
                TapHandler { id: minTap; onTapped: win.minimized = true }
            }

            // Red close dot: the circular attention-red button in the top-right
            // corner, the destructive end of the otherwise monochrome chrome.
            Item {
                id: exitBtn
                anchors { right: parent.right; rightMargin: Tokens.px(4); verticalCenter: parent.verticalCenter }
                width: Tokens.px(28); height: width
                Accessible.role: Accessible.Button
                Accessible.name: I18n.tr("Exit")
                Rectangle {
                    anchors.centerIn: parent
                    width: Tokens.px(16); height: width
                    radius: width / 2
                    color: exitTap.pressed ? Qt.darker(Tokens.alert, 1.18)
                        : (exitHover.hovered ? Qt.lighter(Tokens.alert, 1.12) : Tokens.alert)
                    Behavior on color { ColorAnimation { duration: Tokens.snap } }
                }
                HoverHandler { id: exitHover; cursorShape: Qt.PointingHandCursor }
                TapHandler { id: exitTap; onTapped: hubItem.requestQuit() }
            }
        }

        Hub {
            id: hubItem
            anchors { left: parent.left; right: parent.right; top: titlebar.bottom; bottom: parent.bottom }
            // Right-to-left languages (Arabic, Hebrew, Persian) mirror the whole
            // settings UI from here: Qt flips anchors, rows, layouts and text
            // alignment for every descendant, so this is the one place that has
            // to know, instead of every component. Live, like the language
            // itself, because I18n.rtl is a binding.
            LayoutMirroring.enabled: I18n.rtl
            LayoutMirroring.childrenInherit: true
        }
    }

    // `toren-hub PAGE` hands the page over in the environment: Quickshell takes
    // no arguments of its own for a configuration.
    Component.onCompleted: {
        const page = Quickshell.env("ASURA_HUB_PAGE");
        if (page) hubItem.navigate(page);
    }

    // drive navigation from the CLI (`quickshell ipc -p .../hub.qml call nav open
    // <key>`): scripts jump straight to a section without a relaunch.
    IpcHandler {
        target: "nav"
        function open(section: string): void { hubItem.navigate(section); }
        function section(): string { return hubItem.section; }
    }

    // the daemon's `hub close` verb: same exit as the in-app dismissals (the
    // unsaved-restore then quit), so the lock releases and the next open starts
    // clean.
    IpcHandler {
        target: "hub"
        function close(): void { hubItem.requestQuit(); }
    }
}
