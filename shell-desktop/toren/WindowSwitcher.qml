pragma ComponentBehavior: Bound

import QtQuick
import Quickshell
import Quickshell.Io
import Quickshell.Hyprland
import Quickshell.Wayland
import Quickshell.Widgets
import qs.services
import qs.modules.common
import qs.modules.common.widgets
import qs.toren

PanelWindow {
    id: switcher

    anchors { top: true; left: true; right: true; bottom: true }
    color: "transparent"
    visible: false

    // Super+Tab opens the same grid on the next window; each Super+Tab (or
    // arrow) moves along, letting go of Super goes to the chosen window, and
    // Enter or a click does too. Escape closes it and stays put.
    // Alt+Tab focuses on each step and hides once Alt is let go.
    property bool sticky: false
    property bool chooseWhenLoaded: false
    WlrLayershell.keyboardFocus: switcher.visible && switcher.sticky
        ? WlrKeyboardFocus.Exclusive : WlrKeyboardFocus.None

    property int selected: 1
    property var windows: []
    property string token: ""

    Process {
        id: load
        command: ["toren", "windows"]
        running: switcher.token !== ""

        stdout: StdioCollector {
            onStreamFinished: {
                const t = text.trim();
                if (t === "" || t === "null" || t === "[]") {
                    switcher.token = "";
                    switcher.dismiss();
                    return;
                }
                try {
                    switcher.windows = JSON.parse(text);
                } catch (e) {
                    switcher.token = "";
                    switcher.dismiss();
                    return;
                }
                const last = switcher.windows.length - 1;
                switcher.selected = switcher.selected < 0 ? last : Math.min(switcher.selected, last);
                switcher.token = "";
                if (switcher.sticky) {
                    if (switcher.chooseWhenLoaded)
                        switcher.choose();
                    return;
                }
                dwell.restart();
                switcher.focusSelected();
            }
        }
    }

    function focusSelected(): void {
        const target = switcher.windows[switcher.selected];
        if (!target || !target.address) return;
        HyprDispatch.run(`hl.dsp.focus({ window = "address:${target.address}" })`);
    }

    Timer {
        id: dwell
        interval: 650
        onTriggered: switcher.dismiss()
    }

    function iconFor(className: string): string {
        if (!className) return "";
        const icon = (className === "com.mitchellh.ghostty" || className === "ghostty")
            ? "com.mitchellh.ghostty"
            : AppSearch.guessIcon(className);
        const path = Quickshell.iconPath(icon);
        return path ? path : (Quickshell.iconPath("terminal") || "");
    }

    function advance(): void { press(1); }
    function reverse(): void { press(-1); }

    function press(direction: int): void {
        if (switcher.sticky) {
            // Alt+Tab while Super+Tab's grid is up: carry on as Alt+Tab
            switcher.sticky = false;
            if (switcher.windows.length > 0)
                switcher.selected = (switcher.selected + direction + switcher.windows.length) % switcher.windows.length;
            switcher.focusSelected();
            dwell.restart();
            return;
        }
        dwell.restart();
        if (!switcher.visible) {
            switcher.windows = [];
            switcher.selected = direction > 0 ? 1 : -1;
            switcher.token = "";
            switcher.token = String(Date.now());
            switcher.visible = true;
            return;
        }
        if (switcher.windows.length > 1) {
            switcher.selected = (switcher.selected + direction + switcher.windows.length) % switcher.windows.length;
            switcher.focusSelected();
        }
    }

    function close(): void {
        if (switcher.visible && !switcher.sticky) dwell.restart();
    }

    function dismiss(): void {
        dwell.stop();
        switcher.visible = false;
        switcher.sticky = false;
        switcher.chooseWhenLoaded = false;
    }

    // Super+Tab: open the grid on the next window, or move along if it is up.
    function toggleOverview(): void {
        if (switcher.visible) {
            switcher.step(1);
            return;
        }
        dwell.stop();
        switcher.sticky = true;
        switcher.chooseWhenLoaded = false;
        switcher.windows = [];
        switcher.selected = 1;
        switcher.token = "";
        switcher.token = String(Date.now());
        switcher.visible = true;
        keys.forceActiveFocus();
    }

    function step(direction: int): void {
        if (switcher.windows.length > 0)
            switcher.selected = (switcher.selected + direction + switcher.windows.length) % switcher.windows.length;
    }
    function choose(): void {
        if (switcher.windows.length === 0) {
            // Super let go before the list arrived: go once it has
            switcher.chooseWhenLoaded = true;
            return;
        }
        switcher.focusSelected();
        switcher.dismiss();
    }

    Item {
        id: keys
        focus: true
        Keys.onPressed: event => {
            if (!switcher.sticky)
                return;
            switch (event.key) {
            case Qt.Key_Right:
            case Qt.Key_Down:
            case Qt.Key_Tab:
                switcher.step(1);
                break;
            case Qt.Key_Left:
            case Qt.Key_Up:
            case Qt.Key_Backtab:
                switcher.step(-1);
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
                return;
            }
            event.accepted = true;
        }
        // letting go of Super goes to the chosen window
        Keys.onReleased: event => {
            if (!switcher.sticky)
                return;
            if (event.key === Qt.Key_Super_L || event.key === Qt.Key_Super_R || event.key === Qt.Key_Meta) {
                switcher.choose();
                event.accepted = true;
            }
        }
    }

    // ── Alt+Tab as a grid of live windows that fits the screen ──────────
    // Every window `toren windows` lists, in its order, drawn live
    // (ScreencopyView) and kept to its own shape, laid out in rows. The row
    // count that makes the windows largest is chosen, and no window is drawn
    // larger than it is, so everything fits inside the screen.

    // the toplevel behind each window, for its live picture
    function toplevelFor(address: string): var {
        const tops = ToplevelManager.toplevels.values;
        for (let i = 0; i < tops.length; i++)
            if (`0x${tops[i].HyprlandToplevel?.address}` === address)
                return tops[i];
        return null;
    }
    function sizeFor(w: var): var {
        const d = HyprlandData.windowByAddress[w?.address] ?? w;
        return {
            width: Math.max(1, d?.size?.[0] ?? 16),
            height: Math.max(1, d?.size?.[1] ?? 9)
        };
    }

    readonly property real outerMargin: 64
    readonly property real gap: 20
    readonly property real titleSpace: 28
    readonly property real areaWidth: Math.max(100, switcher.width - outerMargin * 2)
    readonly property real areaHeight: Math.max(100, switcher.height - outerMargin * 2)

    readonly property var cells: {
        const items = switcher.windows.map(w => switcher.sizeFor(w));
        const n = items.length;
        if (n === 0)
            return [];
        let maxNatural = 0;
        for (const it of items)
            maxNatural = Math.max(maxNatural, it.height);
        let best = { rows: [], height: -1 };
        for (let r = 1; r <= n; r++) {
            const perRow = Math.ceil(n / r);
            const rows = [];
            for (let s = 0; s < n; s += perRow) {
                const row = [];
                for (let j = s; j < Math.min(n, s + perRow); j++)
                    row.push(j);
                rows.push(row);
            }
            let h = (areaHeight - gap * (rows.length - 1)) / rows.length - titleSpace;
            for (const row of rows) {
                let aspect = 0;
                for (const j of row)
                    aspect += items[j].width / items[j].height;
                h = Math.min(h, (areaWidth - gap * (row.length - 1)) / aspect);
            }
            h = Math.min(h, maxNatural);
            if (h > best.height)
                best = { rows: rows, height: h };
        }
        const out = new Array(n);
        const rowBlock = best.height + titleSpace;
        const total = best.rows.length * rowBlock + (best.rows.length - 1) * gap;
        let y = outerMargin + (areaHeight - total) / 2;
        for (const row of best.rows) {
            let rowWidth = gap * (row.length - 1);
            for (const j of row)
                rowWidth += items[j].width / items[j].height * best.height;
            let x = outerMargin + (areaWidth - rowWidth) / 2;
            for (const j of row) {
                const w = items[j].width / items[j].height * best.height;
                out[j] = { x: x, y: y, width: w, height: best.height };
                x += w + gap;
            }
            y += rowBlock + gap;
        }
        return out;
    }

    // a light dim behind the windows
    Rectangle {
        anchors.fill: parent
        color: Qt.rgba(0, 0, 0, 0.35)
    }

    Repeater {
        model: switcher.windows

        delegate: Item {
            id: cell
            required property var modelData
            required property int index
            readonly property var rect: switcher.cells[index] ?? ({ x: 0, y: 0, width: 0, height: 0 })
            readonly property bool picked: index === switcher.selected
            readonly property string cls: modelData["class"] || ""
            readonly property string wsName: (modelData.workspace ?? {}).name ?? ""

            x: rect.x
            y: rect.y
            width: rect.width
            height: rect.height + switcher.titleSpace

            // the live window, rounded
            Rectangle {
                id: frame
                width: cell.width
                height: cell.rect.height
                radius: 10
                clip: true
                color: Appearance.colors.colLayer1

                // the app icon while the picture arrives, or if it cannot
                IconImage {
                    anchors.centerIn: parent
                    implicitSize: Math.min(48, frame.height / 3)
                    source: switcher.iconFor(cell.cls)
                }
                ScreencopyView {
                    anchors.fill: parent
                    captureSource: switcher.visible ? switcher.toplevelFor(cell.modelData.address) : null
                    live: true
                }

                // its workspace, in the corner
                Rectangle {
                    visible: cell.wsName !== ""
                    anchors.top: parent.top
                    anchors.right: parent.right
                    anchors.margins: 8
                    width: Math.max(22, wsText.implicitWidth + 12)
                    height: 22
                    radius: 6
                    color: cell.picked ? Appearance.colors.colOnLayer0 : Appearance.colors.colLayer0
                    Text {
                        id: wsText
                        anchors.centerIn: parent
                        text: cell.wsName
                        color: cell.picked ? Appearance.m3colors.m3surface : Appearance.colors.colOnLayer0
                        font.pixelSize: 11
                        font.weight: Font.DemiBold
                    }
                }
            }
            // the chosen window: an ink ring, no colour
            Rectangle {
                anchors.fill: frame
                anchors.margins: -4
                radius: 14
                color: "transparent"
                border.width: cell.picked ? 2 : 0
                border.color: Appearance.colors.colOnLayer0
            }

            // icon and title under it
            Row {
                anchors.horizontalCenter: parent.horizontalCenter
                y: cell.rect.height + 8
                spacing: 6
                IconImage {
                    anchors.verticalCenter: parent.verticalCenter
                    implicitSize: 16
                    source: switcher.iconFor(cell.cls)
                }
                Text {
                    anchors.verticalCenter: parent.verticalCenter
                    width: Math.min(implicitWidth, cell.width - 22)
                    elide: Text.ElideRight
                    text: cell.modelData.title || cell.cls
                    color: cell.picked ? Appearance.colors.colOnLayer0 : Appearance.colors.colSubtext
                    font.pixelSize: 12
                    font.weight: cell.picked ? Font.DemiBold : Font.Normal
                }
            }

            MouseArea {
                width: cell.width
                height: cell.rect.height
                cursorShape: Qt.PointingHandCursor
                hoverEnabled: switcher.sticky
                onEntered: if (switcher.sticky) switcher.selected = cell.index
                onClicked: {
                    switcher.selected = cell.index;
                    switcher.choose();
                }
            }
        }
    }

    Shortcut {
        sequence: "Escape"
        onActivated: switcher.dismiss()
    }

    TapHandler {
        onTapped: switcher.dismiss()
    }
}
