pragma ComponentBehavior: Bound

import QtQuick
import Quickshell
import Quickshell.Hyprland
import Quickshell.Wayland
import Quickshell.Widgets
import qs.services
import qs.modules.common
import qs.modules.common.widgets
import qs.toren

// Super+Tab: every workspace in use, each drawn as its whole screen with its
// windows live where they sit, laid out in a grid that fits the screen.
// It opens on the next workspace; each Super+Tab (or arrow) moves along,
// letting go of Super goes there, and Enter or a click does too. Escape
// closes it and stays put. Alt+Tab (WindowSwitcher) is the window switcher.
PanelWindow {
    id: switcher

    anchors { top: true; left: true; right: true; bottom: true }
    color: "transparent"
    visible: false
    WlrLayershell.namespace: "toren:workspaces"
    WlrLayershell.layer: WlrLayer.Overlay
    WlrLayershell.keyboardFocus: switcher.visible ? WlrKeyboardFocus.Exclusive : WlrKeyboardFocus.None
    exclusionMode: ExclusionMode.Ignore

    property int selected: 0
    // [{ id, name, windows: [hyprctl client, oldest focus first] }]
    property var spaces: []

    // ── the screen every tile is drawn as ───────────────────────────────
    readonly property var monitor: {
        const mons = HyprlandData.monitors;
        return mons.find(m => m.focused) ?? mons[0] ?? null;
    }
    // logical size: what window positions are measured in
    readonly property real screenW: {
        const m = switcher.monitor;
        if (!m) return 1920;
        return Math.max(1, ((m.transform % 2 === 1) ? m.height : m.width) / (m.scale || 1));
    }
    readonly property real screenH: {
        const m = switcher.monitor;
        if (!m) return 1080;
        return Math.max(1, ((m.transform % 2 === 1) ? m.width : m.height) / (m.scale || 1));
    }

    function build(): void {
        const current = HyprlandData.activeWorkspace?.id ?? Hyprland.focusedMonitor?.activeWorkspace?.id ?? 1;
        const byId = {};
        for (const w of HyprlandData.windowList) {
            const id = w?.workspace?.id ?? 0;
            if (id <= 0 || id > 1000) continue;       // special and lock-screen workspaces
            if (!byId[id]) byId[id] = { id: id, name: w.workspace.name || String(id), windows: [] };
            byId[id].windows.push(w);
        }
        if (!byId[current] && current > 0 && current <= 1000)
            byId[current] = { id: current, name: String(current), windows: [] };
        const list = Object.values(byId).sort((a, b) => a.id - b.id);
        // older focus underneath, the last focused on top
        for (const s of list)
            s.windows.sort((a, b) => (b.focusHistoryID ?? 0) - (a.focusHistoryID ?? 0));
        switcher.spaces = list;
        const at = list.findIndex(s => s.id === current);
        switcher.selected = list.length > 1 ? (at + 1) % list.length : 0;
    }

    function toplevelFor(address: string): var {
        const tops = ToplevelManager.toplevels.values;
        for (let i = 0; i < tops.length; i++)
            if (`0x${tops[i].HyprlandToplevel?.address}` === address)
                return tops[i];
        return null;
    }

    function iconFor(className: string): string {
        if (!className) return "";
        const icon = (className === "com.mitchellh.ghostty" || className === "ghostty")
            ? "com.mitchellh.ghostty"
            : AppSearch.guessIcon(className);
        const path = Quickshell.iconPath(icon);
        return path ? path : (Quickshell.iconPath("terminal") || "");
    }

    // ── open, move, go ──────────────────────────────────────────────────
    function toggle(): void {
        if (switcher.visible) {
            switcher.step(1);
            return;
        }
        HyprlandData.updateAll();
        switcher.build();
        switcher.visible = true;
        keys.forceActiveFocus();
    }
    function step(direction: int): void {
        const n = switcher.spaces.length;
        if (n > 0)
            switcher.selected = (switcher.selected + direction + n) % n;
    }
    function choose(): void {
        const s = switcher.spaces[switcher.selected];
        switcher.dismiss();
        if (s && s.id !== (HyprlandData.activeWorkspace?.id ?? -1))
            HyprDispatch.run(`workspace ${s.id}`);
    }
    function dismiss(): void {
        switcher.visible = false;
    }

    // ── layout: equal tiles in the screen's shape, as large as fit ──────
    readonly property real outerMargin: 64
    readonly property real gap: 24
    readonly property real titleSpace: 30
    readonly property real areaWidth: Math.max(100, switcher.width - outerMargin * 2)
    readonly property real areaHeight: Math.max(100, switcher.height - outerMargin * 2)
    readonly property var grid: {
        const n = switcher.spaces.length;
        const aspect = switcher.screenW / switcher.screenH;
        let best = { cols: 1, w: 0 };
        for (let c = 1; c <= Math.max(1, n); c++) {
            const rows = Math.ceil(Math.max(1, n) / c);
            const w = Math.min((areaWidth - gap * (c - 1)) / c,
                               ((areaHeight - gap * (rows - 1)) / rows - titleSpace) * aspect,
                               switcher.width * 0.42);
            if (w > best.w) best = { cols: c, w: w };
        }
        return { cols: best.cols, w: best.w, h: best.w / aspect };
    }

    Rectangle {
        anchors.fill: parent
        color: Qt.rgba(0, 0, 0, 0.45)
    }

    TapHandler {
        onTapped: switcher.dismiss()
    }

    Item {
        id: keys
        focus: true
        Keys.onPressed: event => {
            switch (event.key) {
            case Qt.Key_Right:
            case Qt.Key_Tab:
                switcher.step(1);
                break;
            case Qt.Key_Left:
            case Qt.Key_Backtab:
                switcher.step(-1);
                break;
            case Qt.Key_Down:
                switcher.step(switcher.grid.cols);
                break;
            case Qt.Key_Up:
                switcher.step(-switcher.grid.cols);
                break;
            case Qt.Key_Return:
            case Qt.Key_Enter:
            case Qt.Key_Space:
                switcher.choose();
                break;
            case Qt.Key_Escape:
                switcher.dismiss();
                break;
            default:
                if (event.key >= Qt.Key_1 && event.key <= Qt.Key_9) {
                    const i = switcher.spaces.findIndex(s => s.id === event.key - Qt.Key_0);
                    if (i >= 0) {
                        switcher.selected = i;
                        switcher.choose();
                    }
                    break;
                }
                return;
            }
            event.accepted = true;
        }
        // letting go of Super goes to the chosen workspace
        Keys.onReleased: event => {
            if (event.key === Qt.Key_Super_L || event.key === Qt.Key_Super_R || event.key === Qt.Key_Meta) {
                switcher.choose();
                event.accepted = true;
            }
        }
    }

    Grid {
        anchors.centerIn: parent
        columns: switcher.grid.cols
        columnSpacing: switcher.gap
        rowSpacing: switcher.gap

        Repeater {
            model: switcher.spaces

            delegate: Item {
                id: tile
                required property var modelData
                required property int index
                readonly property bool picked: index === switcher.selected
                readonly property bool current: modelData.id === (HyprlandData.activeWorkspace?.id ?? -1)
                readonly property real sx: switcher.grid.w / switcher.screenW
                readonly property real sy: switcher.grid.h / switcher.screenH

                width: switcher.grid.w
                height: switcher.grid.h + switcher.titleSpace

                // the workspace as its screen: wallpaper, then its windows
                Rectangle {
                    id: frame
                    width: tile.width
                    height: switcher.grid.h
                    radius: 12
                    clip: true
                    color: Appearance.colors.colLayer0

                    Image {
                        anchors.fill: parent
                        fillMode: Image.PreserveAspectCrop
                        asynchronous: true
                        sourceSize.width: 640
                        source: {
                            const p = Config.options?.background?.wallpaperPath ?? "";
                            return (p === "" || /\.(mp4|webm|mkv|avi|mov)$/i.test(p))
                                ? (Config.options?.background?.thumbnailPath ?? "") : p;
                        }
                        opacity: 0.85
                    }

                    Repeater {
                        model: tile.modelData.windows

                        delegate: Rectangle {
                            id: win
                            required property var modelData
                            readonly property var mon: HyprlandData.monitors.find(m => m.id === win.modelData.monitor) ?? switcher.monitor
                            x: ((modelData.at?.[0] ?? 0) - (mon?.x ?? 0)) * tile.sx
                            y: ((modelData.at?.[1] ?? 0) - (mon?.y ?? 0)) * tile.sy
                            width: Math.max(8, (modelData.size?.[0] ?? 0) * tile.sx)
                            height: Math.max(8, (modelData.size?.[1] ?? 0) * tile.sy)
                            radius: 4
                            clip: true
                            color: Appearance.colors.colLayer1

                            IconImage {
                                anchors.centerIn: parent
                                implicitSize: Math.min(32, win.width / 3, win.height / 3)
                                source: switcher.iconFor(win.modelData["class"] || "")
                            }
                            ScreencopyView {
                                anchors.fill: parent
                                captureSource: switcher.visible ? switcher.toplevelFor(win.modelData.address) : null
                                live: true
                            }
                        }
                    }

                    // the workspace number, in the corner
                    Rectangle {
                        anchors.top: parent.top
                        anchors.right: parent.right
                        anchors.margins: 8
                        width: Math.max(24, wsText.implicitWidth + 14)
                        height: 24
                        radius: 7
                        color: tile.picked ? Appearance.colors.colOnLayer0 : Appearance.colors.colLayer0
                        Text {
                            id: wsText
                            anchors.centerIn: parent
                            text: tile.modelData.name
                            color: tile.picked ? Appearance.m3colors.m3surface : Appearance.colors.colOnLayer0
                            font.pixelSize: 12
                            font.weight: Font.DemiBold
                        }
                    }

                    // nothing open here
                    Text {
                        visible: tile.modelData.windows.length === 0
                        anchors.centerIn: parent
                        text: qsTr("Empty")
                        color: Appearance.colors.colSubtext
                        font.pixelSize: 13
                    }
                }

                // the chosen workspace: an ink ring, no colour
                Rectangle {
                    anchors.fill: frame
                    anchors.margins: -4
                    radius: 16
                    color: "transparent"
                    border.width: tile.picked ? 2 : 0
                    border.color: Appearance.colors.colOnLayer0
                }

                // its apps under it
                Row {
                    anchors.horizontalCenter: parent.horizontalCenter
                    y: switcher.grid.h + 9
                    spacing: 6
                    Text {
                        anchors.verticalCenter: parent.verticalCenter
                        text: tile.current ? qsTr("Workspace %1 · here").arg(tile.modelData.name)
                                           : qsTr("Workspace %1").arg(tile.modelData.name)
                        color: tile.picked ? Appearance.colors.colOnLayer0 : Appearance.colors.colSubtext
                        font.pixelSize: 12
                        font.weight: tile.picked ? Font.DemiBold : Font.Normal
                    }
                    Repeater {
                        model: tile.modelData.windows.slice(0, 6)
                        delegate: IconImage {
                            required property var modelData
                            anchors.verticalCenter: parent.verticalCenter
                            implicitSize: 16
                            source: switcher.iconFor(modelData["class"] || "")
                        }
                    }
                }

                MouseArea {
                    width: tile.width
                    height: switcher.grid.h
                    hoverEnabled: true
                    cursorShape: Qt.PointingHandCursor
                    onEntered: switcher.selected = tile.index
                    onClicked: {
                        switcher.selected = tile.index;
                        switcher.choose();
                    }
                }
            }
        }
    }
}
