pragma ComponentBehavior: Bound
import qs
import qs.services
import qs.modules.common
import qs.modules.common.widgets
import qs.toren
import QtQuick
import QtQuick.Layouts
import Quickshell
import Quickshell.Hyprland
import Quickshell.Io
import Quickshell.Widgets

// Toren: The bar's workspaces,
// showing only the workspaces that exist, the active one and those with
// windows, in order. The original widget drew a fixed row of slots
// (bar.workspaces.shown, 10) and marks the empty ones with dots; Hyprland
// itself keeps no empty workspace but the active one, so its list is exactly
// what to show. Each workspace shows its main window's icon, or a dot when it
// has none; the active one is underlined. Left click switches, the wheel
// steps through workspaces, right click opens the overview (BarContent).
ButtonMouseArea {
    id: root

    readonly property HyprlandMonitor monitor: Hyprland.monitorFor(root.QsWindow.window?.screen)
    readonly property int activeId: root.monitor?.activeWorkspace?.id ?? 1
    property bool vertical: Config.options.bar.vertical
    readonly property real barThickness: vertical ? Appearance.sizes.verticalBarWidth : Appearance.sizes.barHeight
    // BarContent pads its group with this (read but never defined before).
    property real widgetPadding: 4
    property real workspaceButtonWidth: 26
    property real iconSize: workspaceButtonWidth * 0.69

    // Per-workspace layouts moved to the right side of BarContent.qml.

    // The workspaces on this monitor: every regular one Hyprland has with windows,
    // plus the active one (at most one empty workspace is shown).
    readonly property var shownIds: {
        const monitorId = root.monitor?.id;
        const withWindows = HyprlandData.workspaces
            .filter(ws => ws.id > 0 && (monitorId === undefined || ws.monitorID === monitorId) && ws.windows > 0)
            .map(ws => ws.id);

        let ids = [...withWindows];
        if (root.activeId > 0 && !ids.includes(root.activeId)) {
            ids.push(root.activeId);
        }
        return ids.sort((a, b) => a - b);
    }

    Layout.alignment: vertical ? Qt.AlignHCenter : Qt.AlignVCenter
    Layout.fillWidth: vertical
    Layout.fillHeight: !vertical
    implicitWidth: vertical ? barThickness : row.implicitWidth
    implicitHeight: vertical ? row.implicitHeight : barThickness

    // Clicks belong to each workspace's own MouseArea; this one takes the wheel.
    acceptedButtons: Qt.NoButton
    hoverEnabled: true
    onWheel: event => {
        if (event.angleDelta.y < 0)
            HyprDispatch.run("workspace r+1");
        else if (event.angleDelta.y > 0)
            HyprDispatch.run("workspace r-1");
    }

    GridLayout {
        id: row
        anchors.centerIn: parent
        flow: root.vertical ? GridLayout.TopToBottom : GridLayout.LeftToRight
        rowSpacing: 2
        columnSpacing: 2

        // ASURA Logo Button
        Rectangle {
            id: torenLogoBtn
            readonly property bool hovered: logoMouse.containsMouse
            implicitWidth: root.workspaceButtonWidth + 2
            implicitHeight: root.workspaceButtonWidth
            radius: 4
            color: logoMouse.containsMouse ? Appearance.colors.colLayer1Hover : "transparent"
            Behavior on color {
                animation: Appearance.animation.elementMoveFast.colorAnimation.createObject(this)
            }

            Image {
                anchors.centerIn: parent
                width: 18
                height: 18
                source: Appearance.m3colors.darkmode 
                    ? Quickshell.shellPath("assets/icons/toren-logo.svg") 
                    : Quickshell.shellPath("assets/icons/toren-logo-dark.svg")
                fillMode: Image.PreserveAspectFit
                smooth: true
            }

            MouseArea {
                id: logoMouse
                anchors.fill: parent
                hoverEnabled: true
                cursorShape: Qt.PointingHandCursor
                acceptedButtons: Qt.LeftButton | Qt.RightButton
                onClicked: event => {
                    if (event.button === Qt.RightButton) {
                        Quickshell.execDetached(["toren-shell", "hub", "open"]);
                    } else {
                        GlobalStates.overviewOpen = !GlobalStates.overviewOpen;
                    }
                }
            }

            StyledToolTip {
                extraVisibleCondition: logoMouse.containsMouse
                text: Translation.tr("TOREN Menu (Super)")
            }
        }

        Repeater {
            model: root.shownIds

            delegate: Item {
                id: ws
                required property int modelData
                readonly property bool active: modelData === root.activeId
                readonly property var mainWindow: HyprlandData.biggestWindowForWorkspace(modelData)
                readonly property bool hovered: wsMouse.containsMouse

                implicitWidth: root.vertical ? root.workspaceButtonWidth : (ws.active ? 28 : 14)
                implicitHeight: root.vertical ? (ws.active ? 28 : 14) : root.workspaceButtonWidth

                Behavior on implicitWidth {
                    animation: Appearance.animation.elementMoveFast.numberAnimation.createObject(this)
                }
                Behavior on implicitHeight {
                    animation: Appearance.animation.elementMoveFast.numberAnimation.createObject(this)
                }

                Rectangle {
                    anchors.centerIn: parent
                    width: root.vertical ? 8 : (ws.active ? 24 : 8)
                    height: root.vertical ? (ws.active ? 24 : 8) : 8
                    radius: 4
                    color: ws.active
                        ? Appearance.colors.colPrimary
                        : (ws.hovered ? Appearance.colors.colOnLayer1 : Appearance.colors.colSubtext)
                    opacity: ws.active ? 1.0 : (ws.hovered ? 0.85 : 0.45)

                    Behavior on width {
                        animation: Appearance.animation.elementMoveFast.numberAnimation.createObject(this)
                    }
                    Behavior on height {
                        animation: Appearance.animation.elementMoveFast.numberAnimation.createObject(this)
                    }
                    Behavior on color {
                        animation: Appearance.animation.elementMoveFast.colorAnimation.createObject(this)
                    }
                }

                MouseArea {
                    id: wsMouse
                    anchors.fill: parent
                    hoverEnabled: true
                    acceptedButtons: Qt.LeftButton
                    cursorShape: Qt.PointingHandCursor
                    onClicked: HyprDispatch.run(`workspace ${ws.modelData}`)
                }

                StyledToolTip {
                    extraVisibleCondition: wsMouse.containsMouse
                    text: ws.mainWindow ? `${ws.modelData}: ${ws.mainWindow.title || ws.mainWindow.class}` : Translation.tr("Workspace %1").arg(ws.modelData)
                }
            }
        }
    }
}
