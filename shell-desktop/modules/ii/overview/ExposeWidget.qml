pragma ComponentBehavior: Bound
import qs
import qs.services
import qs.modules.common
import qs.modules.common.functions
import qs.modules.common.widgets
import qs.toren
import QtQuick
import QtQuick.Layouts
import Quickshell
import Quickshell.Hyprland
import Quickshell.Wayland
import Quickshell.Widgets

// Super+Tab: every window on the current workspace, live, scaled into a grid
// that always fits inside the screen. The row count is chosen to make the
// windows as large as they can be, and no window is drawn larger than it is.
// A row of workspace chips on top switches the workspace the grid shows.
//
// Keys: arrows / Tab / Shift+Tab move, Enter focuses, Page Up / Page Down
// change workspace, Escape closes (Overview.qml). Click focuses, middle-click
// closes a window.
Item {
    id: root
    required property var screen

    readonly property var monitor: Hyprland.monitorFor(root.screen)
    readonly property int workspaceId: root.monitor?.activeWorkspace?.id ?? 1

    implicitWidth: root.screen?.width ?? 1920
    implicitHeight: root.screen?.height ?? 1080
    focus: true

    // ── which windows ────────────────────────────────────────────────────
    // A window is a toplevel Hyprland places on this workspace. Its live
    // preview needs the toplevel; its title, class and size come from
    // HyprlandData.
    readonly property var entries: {
        const out = [];
        const tops = ToplevelManager.toplevels.values;
        for (let i = 0; i < tops.length; i++) {
            const t = tops[i];
            const address = `0x${t.HyprlandToplevel?.address}`;
            const w = HyprlandData.windowByAddress[address];
            if (!w || !w.workspace || w.workspace.id !== root.workspaceId)
                continue;
            const width = Math.max(1, w.size?.[0] ?? 1);
            const height = Math.max(1, w.size?.[1] ?? 1);
            out.push({ toplevel: t, data: w, address: address, width: width, height: height });
        }
        // a stable order: left to right, then top to bottom, as on screen
        out.sort((a, b) => (a.data.at[1] - b.data.at[1]) || (a.data.at[0] - b.data.at[0]));
        return out;
    }

    // ── the grid ─────────────────────────────────────────────────────────
    readonly property real outerMargin: 48
    readonly property real gap: 24
    readonly property real titleSpace: 28   // the label under each window
    readonly property real chipsSpace: 64   // the workspace row on top
    readonly property real areaWidth: Math.max(100, root.width - root.outerMargin * 2)
    readonly property real areaHeight: Math.max(100, root.height - root.outerMargin * 2 - root.chipsSpace)

    // Splits the windows into rows and picks the row count that gives the
    // largest common row height, every row fitting the width and all rows the
    // height. Returns { rows: [[index...]...], height }.
    function plan(items) {
        const n = items.length;
        if (n === 0)
            return { rows: [], height: 0 };
        let best = { rows: [], height: -1 };
        // a window never grows past its own size
        let maxNatural = 0;
        for (let i = 0; i < n; i++)
            maxNatural = Math.max(maxNatural, items[i].height);
        for (let r = 1; r <= n; r++) {
            const perRow = Math.ceil(n / r);
            const rows = [];
            for (let s = 0; s < n; s += perRow) {
                const row = [];
                for (let j = s; j < Math.min(n, s + perRow); j++)
                    row.push(j);
                rows.push(row);
            }
            const rowCount = rows.length;
            let h = (root.areaHeight - root.gap * (rowCount - 1)) / rowCount - root.titleSpace;
            for (let k = 0; k < rowCount; k++) {
                let aspectSum = 0;
                for (const j of rows[k])
                    aspectSum += items[j].width / items[j].height;
                const fit = (root.areaWidth - root.gap * (rows[k].length - 1)) / aspectSum;
                h = Math.min(h, fit);
            }
            h = Math.min(h, maxNatural);
            if (h > best.height)
                best = { rows: rows, height: h };
        }
        return best;
    }

    // Each window's rectangle on screen, from the plan.
    readonly property var cells: {
        const p = root.plan(root.entries);
        const out = new Array(root.entries.length);
        if (p.rows.length === 0)
            return [];
        const rowBlock = p.height + root.titleSpace;
        const totalHeight = p.rows.length * rowBlock + (p.rows.length - 1) * root.gap;
        let y = root.outerMargin + root.chipsSpace + (root.areaHeight - totalHeight) / 2;
        for (const row of p.rows) {
            let rowWidth = root.gap * (row.length - 1);
            for (const j of row)
                rowWidth += root.entries[j].width / root.entries[j].height * p.height;
            let x = root.outerMargin + (root.areaWidth - rowWidth) / 2;
            for (const j of row) {
                const w = root.entries[j].width / root.entries[j].height * p.height;
                out[j] = { x: x, y: y, width: w, height: p.height };
                x += w + root.gap;
            }
            y += rowBlock + root.gap;
        }
        return out;
    }

    // ── selection and actions ───────────────────────────────────────────
    property int selected: 0
    onEntriesChanged: {
        if (root.selected >= root.entries.length)
            root.selected = Math.max(0, root.entries.length - 1);
    }
    onWorkspaceIdChanged: root.selected = 0

    function focusWindow(i) {
        const e = root.entries[i];
        if (!e)
            return;
        HyprDispatch.run(`focuswindow address:${e.address}`);
        GlobalStates.overviewOpen = false;
    }
    function closeWindow(i) {
        const e = root.entries[i];
        if (e)
            HyprDispatch.run(`closewindow address:${e.address}`);
    }
    function moveSelection(step) {
        const n = root.entries.length;
        if (n > 0)
            root.selected = (root.selected + step + n) % n;
    }
    // Up/Down move to the window nearest in the row above or below.
    function moveVertical(direction) {
        const cur = root.cells[root.selected];
        if (!cur)
            return;
        const cx = cur.x + cur.width / 2, cy = cur.y + cur.height / 2;
        let best = -1, bestScore = Infinity;
        for (let i = 0; i < root.cells.length; i++) {
            const c = root.cells[i];
            const dy = (c.y + c.height / 2) - cy;
            if (direction > 0 ? dy <= 1 : dy >= -1)
                continue;
            const score = Math.abs(dy) * 4 + Math.abs((c.x + c.width / 2) - cx);
            if (score < bestScore) {
                bestScore = score;
                best = i;
            }
        }
        if (best >= 0)
            root.selected = best;
    }

    Keys.onPressed: event => {
        switch (event.key) {
        case Qt.Key_Right:
        case Qt.Key_Tab:
            root.moveSelection(1);
            break;
        case Qt.Key_Left:
        case Qt.Key_Backtab:
            root.moveSelection(-1);
            break;
        case Qt.Key_Down:
            root.moveVertical(1);
            break;
        case Qt.Key_Up:
            root.moveVertical(-1);
            break;
        case Qt.Key_Return:
        case Qt.Key_Enter:
        case Qt.Key_Space:
            root.focusWindow(root.selected);
            break;
        case Qt.Key_PageDown:
            HyprDispatch.run("workspace r+1");
            break;
        case Qt.Key_PageUp:
            HyprDispatch.run("workspace r-1");
            break;
        default:
            return;
        }
        event.accepted = true;
    }

    // Clicking the empty space closes the overview.
    MouseArea {
        anchors.fill: parent
        onClicked: GlobalStates.overviewOpen = false
    }

    // ── workspace chips ─────────────────────────────────────────────────
    // The workspaces that have windows, plus the current one, in order.
    readonly property var workspaceIds: {
        const ids = {};
        ids[root.workspaceId] = true;
        const wins = HyprlandData.windowList;
        for (let i = 0; i < wins.length; i++) {
            const id = wins[i]?.workspace?.id ?? 0;
            if (id > 0 && wins[i].monitor === root.monitor?.id)
                ids[id] = true;
        }
        return Object.keys(ids).map(Number).filter(n => n > 0).sort((a, b) => a - b);
    }

    Row {
        id: chips
        anchors.horizontalCenter: parent.horizontalCenter
        y: root.outerMargin
        spacing: 6

        Repeater {
            model: root.workspaceIds
            delegate: Rectangle {
                id: chip
                required property int modelData
                readonly property bool current: modelData === root.workspaceId
                width: Math.max(36, chipLabel.implicitWidth + 24)
                height: 32
                radius: 8
                color: current ? Appearance.colors.colOnLayer2
                    : (chipMouse.containsMouse ? Appearance.colors.colLayer2Hover : Appearance.colors.colLayer2)
                border.width: current ? 0 : 1
                border.color: Appearance.colors.colOutlineVariant

                StyledText {
                    id: chipLabel
                    anchors.centerIn: parent
                    text: String(chip.modelData)
                    font.pixelSize: Appearance.font.pixelSize.small
                    font.weight: chip.current ? Font.DemiBold : Font.Normal
                    color: chip.current ? Appearance.m3colors.m3surface : Appearance.colors.colOnLayer2
                }
                MouseArea {
                    id: chipMouse
                    anchors.fill: parent
                    hoverEnabled: true
                    cursorShape: Qt.PointingHandCursor
                    onClicked: HyprDispatch.run(`workspace ${chip.modelData}`)
                }
            }
        }
    }

    // ── an empty workspace ──────────────────────────────────────────────
    ColumnLayout {
        anchors.centerIn: parent
        visible: root.entries.length === 0
        spacing: 6
        MaterialSymbol {
            Layout.alignment: Qt.AlignHCenter
            text: "select_window"
            iconSize: 36
            color: Appearance.colors.colSubtext
        }
        StyledText {
            Layout.alignment: Qt.AlignHCenter
            text: Translation.tr("No windows on workspace %1").arg(root.workspaceId)
            font.pixelSize: Appearance.font.pixelSize.normal
            color: Appearance.colors.colSubtext
        }
        StyledText {
            Layout.alignment: Qt.AlignHCenter
            text: Translation.tr("Page Up / Page Down to change workspace, Esc to close")
            font.pixelSize: Appearance.font.pixelSize.smaller
            color: Appearance.colors.colSubtext
        }
    }

    // ── the windows ─────────────────────────────────────────────────────
    Repeater {
        model: root.entries.length

        delegate: Item {
            id: cell
            required property int index
            readonly property var entry: root.entries[index]
            readonly property var rect: root.cells[index] ?? ({ x: 0, y: 0, width: 0, height: 0 })
            readonly property bool isSelected: root.selected === index

            x: rect.x
            y: rect.y
            width: rect.width
            height: rect.height + root.titleSpace

            Behavior on x { NumberAnimation { duration: 180; easing.type: Easing.OutCubic } }
            Behavior on y { NumberAnimation { duration: 180; easing.type: Easing.OutCubic } }
            Behavior on width { NumberAnimation { duration: 180; easing.type: Easing.OutCubic } }

            // the live window, rounded
            Rectangle {
                id: frame
                width: cell.width
                height: cell.rect.height
                radius: 10
                clip: true
                color: Appearance.colors.colLayer2

                ScreencopyView {
                    anchors.fill: parent
                    captureSource: GlobalStates.overviewOpen ? cell.entry?.toplevel ?? null : null
                    live: true
                }
            }
            // the selection: an ink ring, no colour
            Rectangle {
                anchors.fill: frame
                anchors.margins: -4
                radius: 14
                color: "transparent"
                border.width: cell.isSelected ? 2 : (cellMouse.containsMouse ? 1 : 0)
                border.color: Appearance.colors.colOnLayer0
            }

            // icon and title under it
            Row {
                anchors.horizontalCenter: parent.horizontalCenter
                y: cell.rect.height + 8
                spacing: 6
                width: Math.min(implicitWidth, cell.width)
                IconImage {
                    width: 16
                    height: 16
                    anchors.verticalCenter: parent.verticalCenter
                    source: Quickshell.iconPath(AppSearch.guessIcon(cell.entry?.data?.class ?? ""), "image-missing")
                }
                StyledText {
                    anchors.verticalCenter: parent.verticalCenter
                    width: Math.min(implicitWidth, cell.width - 22)
                    elide: Text.ElideRight
                    text: cell.entry?.data?.title || cell.entry?.data?.class || ""
                    font.pixelSize: Appearance.font.pixelSize.smaller
                    font.weight: cell.isSelected ? Font.DemiBold : Font.Normal
                    color: cell.isSelected ? Appearance.colors.colOnLayer0 : Appearance.colors.colSubtext
                }
            }

            MouseArea {
                id: cellMouse
                width: cell.width
                height: cell.rect.height
                hoverEnabled: true
                acceptedButtons: Qt.LeftButton | Qt.MiddleButton
                cursorShape: Qt.PointingHandCursor
                onEntered: root.selected = cell.index
                onClicked: event => {
                    if (event.button === Qt.MiddleButton)
                        root.closeWindow(cell.index);
                    else
                        root.focusWindow(cell.index);
                }
            }
        }
    }
}
