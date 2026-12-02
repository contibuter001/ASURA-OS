pragma ComponentBehavior: Bound
import qs
import qs.services
import qs.modules.common
import qs.modules.common.widgets
import qs.modules.common.functions
import qs.toren
import Qt5Compat.GraphicalEffects
import QtQuick
import QtQuick.Layouts
import Quickshell
import Quickshell.Wayland
import Quickshell.Hyprland

Item {
    id: root
    required property var screen
    readonly property HyprlandMonitor monitor: Hyprland.monitorFor(screen)
    readonly property var toplevels: ToplevelManager.toplevels
    // Clamp to avoid lock-screen temp workspace (2147483647 - N) leaking into UI
    readonly property int effectiveActiveWorkspaceId: Math.max(1, Math.min(100, monitor?.activeWorkspace?.id ?? 1))
    readonly property int perDesktop: 5
    readonly property int desktopCount: 2
    property int viewedDesktop: Math.floor((effectiveActiveWorkspaceId - 1) / perDesktop)
    onEffectiveActiveWorkspaceIdChanged: viewedDesktop = Math.floor((effectiveActiveWorkspaceId - 1) / perDesktop)
    readonly property int workspacesShown: perDesktop
    readonly property int workspaceGroup: viewedDesktop
    property bool monitorIsFocused: (Hyprland.focusedMonitor?.name == monitor.name)
    property var windows: HyprlandData.windowList
    property var windowByAddress: HyprlandData.windowByAddress
    property var windowAddresses: HyprlandData.addresses
    property var monitorData: HyprlandData.monitors.find(m => m.id === root.monitor?.id)
    property real scale: Config.options.overview.scale
    property color activeBorderColor: Appearance.colors.colPrimary

    property real workspaceImplicitWidth: (monitorData?.transform % 2 === 1) ? 
        ((monitor.height - monitorData?.reserved[0] - monitorData?.reserved[2]) * root.scale / monitor.scale) :
        ((monitor.width - monitorData?.reserved[0] - monitorData?.reserved[2]) * root.scale / monitor.scale)
    property real workspaceImplicitHeight: (monitorData?.transform % 2 === 1) ? 
        ((monitor.width - monitorData?.reserved[1] - monitorData?.reserved[3]) * root.scale / monitor.scale) :
        ((monitor.height - monitorData?.reserved[1] - monitorData?.reserved[3]) * root.scale / monitor.scale)
    property real slatWidth: 46
    property real largeWorkspaceRadius: Appearance.rounding.large
    property real smallWorkspaceRadius: Appearance.rounding.small

    property real workspaceNumberMargin: 80
    property real workspaceNumberSize: 160 * monitor.scale
    property int workspaceZ: 0
    property int windowZ: 1
    property int windowDraggingZ: 99999
    property real workspaceSpacing: 6

    property int draggingFromWorkspace: -1
    property int draggingTargetWorkspace: -1

    implicitWidth: overviewBackground.implicitWidth + Appearance.sizes.elevationMargin * 2
    implicitHeight: overviewBackground.implicitHeight + Appearance.sizes.elevationMargin * 2

    property Component windowComponent: OverviewWindow {}
    property list<OverviewWindow> windowWidgets: []

    function hasWindowsOnWorkspace(wsId) {
        for (let i = 0; i < (windows ? windows.length : 0); i++) {
            const w = windows[i];
            if (w && w.workspace && w.workspace.id === wsId) return true;
        }
        return false;
    }

    readonly property var visibleWorkspaces: {
        const base = root.workspaceGroup * root.perDesktop + 1;
        let out = [];
        for (let id = base; id < base + root.perDesktop; id++) {
            if (id === root.effectiveActiveWorkspaceId || hasWindowsOnWorkspace(id)) {
                out.push(id);
            }
        }
        return out;
    }

    readonly property int nextFreeWorkspaceId: {
        const base = root.workspaceGroup * root.perDesktop + 1;
        for (let id = base; id < base + root.perDesktop; id++) {
            if (id !== root.effectiveActiveWorkspaceId && !hasWindowsOnWorkspace(id)) {
                return id;
            }
        }
        return (root.workspaceGroup + 1) * root.perDesktop + 1;
    }

    readonly property var slotModel: {
        let out = [];
        for (let i = 0; i < visibleWorkspaces.length; i++) {
            out.push({ wsId: visibleWorkspaces[i], isAdd: false });
        }
        out.push({ wsId: nextFreeWorkspaceId, isAdd: true });
        return out;
    }

    readonly property var visibleDesktops: {
        const activeDesk = Math.floor((root.effectiveActiveWorkspaceId - 1) / root.perDesktop);
        let out = [];
        for (let d = 0; d < root.desktopCount; d++) {
            if (d === activeDesk || d === root.viewedDesktop || desktopHasWindows(d)) {
                out.push(d);
            }
        }
        return out;
    }

    function slotX(wsId) {
        let x = 0;
        for (let i = 0; i < visibleWorkspaces.length; i++) {
            if (visibleWorkspaces[i] === wsId) return x;
            x += root.workspaceImplicitWidth + root.workspaceSpacing;
        }
        return 0;
    }

    function desktopHasWindows(d) {
        const base = d * root.perDesktop + 1;
        for (let id = base; id < base + root.perDesktop; id++) {
            if (hasWindowsOnWorkspace(id)) return true;
        }
        return false;
    }

    StyledRectangularShadow {
        target: overviewBackground
    }
    Rectangle { // Background (two-level filmstrip)
        id: overviewBackground
        property real padding: 12
        anchors.fill: parent
        anchors.margins: Appearance.sizes.elevationMargin

        implicitWidth: Math.max(desktopStrip.implicitWidth, filmstripRow.implicitWidth) + padding * 2
        implicitHeight: desktopStrip.implicitHeight + 10 + filmstripRow.implicitHeight + padding * 2
        radius: root.largeWorkspaceRadius + padding
        color: Appearance.colors.colBackgroundSurfaceContainer
        border.width: 1
        border.color: Appearance.colors.colLayer0Border

        Column {
            id: overviewCol
            anchors.centerIn: parent
            spacing: 10

            // Top level: Desktop strip
            Row {
                id: desktopStrip
                anchors.horizontalCenter: parent.horizontalCenter
                spacing: 6

                Repeater {
                    model: root.visibleDesktops
                    delegate: Rectangle {
                        id: dPill
                        required property int modelData
                        readonly property int deskIdx: modelData
                        readonly property bool viewed: deskIdx === root.viewedDesktop
                        readonly property bool activeHere: Math.floor((root.effectiveActiveWorkspaceId - 1) / root.perDesktop) === deskIdx
                        readonly property bool hasWins: root.desktopHasWindows(deskIdx)

                        implicitWidth: dLabel.implicitWidth + 24
                        implicitHeight: 28
                        radius: 8
                        color: dPill.viewed
                            ? Appearance.colors.colSecondaryContainer
                            : (dArea.containsMouse ? Appearance.colors.colLayer1Hover : Appearance.colors.colSurfaceContainerLow)
                        border.width: 1
                        border.color: dPill.activeHere ? root.activeBorderColor : Appearance.colors.colLayer0Border

                        Row {
                            id: dLabel
                            anchors.centerIn: parent
                            spacing: 6
                            StyledText {
                                text: `DESKTOP 0${dPill.deskIdx + 1}`
                                font.pixelSize: Appearance.font.pixelSize.smaller
                                font.weight: dPill.viewed ? Font.Bold : Font.Medium
                                color: dPill.viewed ? Appearance.colors.colOnSecondaryContainer : Appearance.colors.colSubtext
                            }
                            Rectangle {
                                visible: dPill.hasWins
                                anchors.verticalCenter: parent.verticalCenter
                                width: 5
                                height: 5
                                radius: 2.5
                                color: dPill.viewed ? root.activeBorderColor : Appearance.colors.colSubtext
                            }
                        }

                        MouseArea {
                            id: dArea
                            anchors.fill: parent
                            hoverEnabled: true
                            cursorShape: Qt.PointingHandCursor
                            onClicked: root.viewedDesktop = dPill.deskIdx
                        }
                    }
                }
                Rectangle {
                    id: dAddPill
                    visible: root.visibleDesktops.length < root.desktopCount
                    implicitWidth: 28
                    implicitHeight: 28
                    radius: 8
                    color: dAddArea.containsMouse ? Appearance.colors.colLayer1Hover : Appearance.colors.colSurfaceContainerLow
                    border.width: 1
                    border.color: Appearance.colors.colLayer0Border
                    StyledText {
                        anchors.centerIn: parent
                        text: "+"
                        font.pixelSize: Appearance.font.pixelSize.normal
                        font.weight: Font.Medium
                        color: Appearance.colors.colSubtext
                    }
                    MouseArea {
                        id: dAddArea
                        anchors.fill: parent
                        hoverEnabled: true
                        cursorShape: Qt.PointingHandCursor
                        onClicked: {
                            for (let d = 0; d < root.desktopCount; d++) {
                                if (root.visibleDesktops.indexOf(d) < 0) {
                                    root.viewedDesktop = d;
                                    return;
                                }
                            }
                        }
                    }
                }
            }

            // Bottom level: Filmstrip (occupied/active spaces as full cells + one "+" slat)
            Item {
                id: filmstripContainer
                anchors.horizontalCenter: parent.horizontalCenter
                implicitWidth: filmstripRow.implicitWidth
                implicitHeight: filmstripRow.implicitHeight

                Row {
                    id: filmstripRow
                    z: root.workspaceZ
                    spacing: root.workspaceSpacing

                    Repeater {
                        model: root.slotModel
                        delegate: Rectangle {
                            id: workspace
                            required property var modelData
                            property int workspaceValue: modelData.wsId
                            property bool isAdd: modelData.isAdd
                            property bool fullSlot: !isAdd
                            property color defaultWorkspaceColor: Appearance.colors.colSurfaceContainerLow
                            property color hoveredWorkspaceColor: ColorUtils.mix(defaultWorkspaceColor, Appearance.colors.colLayer1Hover, 0.16)
                            property color hoveredBorderColor: Appearance.colors.colLayer2Hover
                            property bool hoveredWhileDragging: false

                            implicitWidth: fullSlot ? root.workspaceImplicitWidth : root.slatWidth
                            implicitHeight: root.workspaceImplicitHeight
                            color: hoveredWhileDragging ? hoveredWorkspaceColor : defaultWorkspaceColor
                            radius: root.smallWorkspaceRadius
                            border.width: 2
                            border.color: hoveredWhileDragging ? hoveredBorderColor : "transparent"

                            Behavior on implicitWidth {
                                animation: Appearance.animation.elementMoveFast.numberAnimation.createObject(this)
                            }

                            StyledText {
                                anchors.centerIn: parent
                                text: workspace.isAdd ? "+" : workspace.workspaceValue
                                font {
                                    pixelSize: workspace.fullSlot ? (root.workspaceNumberSize * root.scale) : Appearance.font.pixelSize.normal
                                    weight: Font.DemiBold
                                    family: Appearance.font.family.expressive
                                }
                                color: workspace.fullSlot
                                    ? ColorUtils.transparentize(Appearance.colors.colOnLayer1, 0.8)
                                    : Appearance.colors.colSubtext
                                horizontalAlignment: Text.AlignHCenter
                                verticalAlignment: Text.AlignVCenter
                            }

                            MouseArea {
                                id: workspaceArea
                                anchors.fill: parent
                                acceptedButtons: Qt.LeftButton
                                cursorShape: Qt.PointingHandCursor
                                onPressed: {
                                    if (root.draggingTargetWorkspace === -1) {
                                        GlobalStates.overviewOpen = false
                                        HyprDispatch.run(`workspace ${workspace.workspaceValue}`)
                                    }
                                }
                            }

                            DropArea {
                                anchors.fill: parent
                                onEntered: {
                                    root.draggingTargetWorkspace = workspace.workspaceValue
                                    if (root.draggingFromWorkspace == root.draggingTargetWorkspace) return;
                                    hoveredWhileDragging = true
                                }
                                onExited: {
                                    hoveredWhileDragging = false
                                    if (root.draggingTargetWorkspace == workspace.workspaceValue) root.draggingTargetWorkspace = -1
                                }
                            }
                        }
                    }
                }

                Item { // Windows & focused workspace indicator
                    id: windowSpace
                    anchors.fill: filmstripRow

                    Repeater { // Window repeater
                        model: ScriptModel {
                            values: {
                                return ToplevelManager.toplevels.values.filter((toplevel) => {
                                    const address = `0x${toplevel.HyprlandToplevel?.address}`
                                    var win = windowByAddress[address]
                                    const inWorkspaceGroup = (root.workspaceGroup * root.workspacesShown < win?.workspace?.id && win?.workspace?.id <= (root.workspaceGroup + 1) * root.workspacesShown)
                                    return inWorkspaceGroup;
                                })
                            }
                        }
                        delegate: OverviewWindow {
                            id: window
                            required property var modelData
                            property int monitorId: windowData?.monitor
                            property var monitor: HyprlandData.monitors.find(m => m.id == monitorId)
                            property var address: `0x${modelData.HyprlandToplevel.address}`
                            toplevel: modelData
                            monitorData: this.monitor
                            scale: root.scale
                            widgetMonitor: HyprlandData.monitors.find(m => m.id == root.monitor.id)
                            windowData: windowByAddress[address]

                            property bool atInitPosition: (initX == x && initY == y)

                            xOffset: root.slotX(windowData?.workspace.id ?? 1)
                            yOffset: 0
                            property real xWithinWorkspaceWidget: Math.max((windowData?.at[0] - (monitor?.x ?? 0) - monitorData?.reserved[0]) * root.scale, 0)
                            property real yWithinWorkspaceWidget: Math.max((windowData?.at[1] - (monitor?.y ?? 0) - monitorData?.reserved[1]) * root.scale, 0)

                            topLeftRadius: Appearance.rounding.small
                            topRightRadius: Appearance.rounding.small
                            bottomLeftRadius: Appearance.rounding.small
                            bottomRightRadius: Appearance.rounding.small

                    Timer {
                        id: updateWindowPosition
                        interval: Config.options.hacks.arbitraryRaceConditionDelay
                        repeat: false
                        running: false
                        onTriggered: {
                            window.x = Math.round(xWithinWorkspaceWidget + xOffset)
                            window.y = Math.round(yWithinWorkspaceWidget + yOffset)
                        }
                    }

                    z: Drag.active ? root.windowDraggingZ : (root.windowZ + windowData?.floating + windowData?.fullscreen * 2)
                    Drag.hotSpot.x: width / 2
                    Drag.hotSpot.y: height / 2
                    MouseArea {
                        id: dragArea
                        anchors.fill: parent
                        hoverEnabled: true
                        onEntered: hovered = true // For hover color change
                        onExited: hovered = false // For hover color change
                        acceptedButtons: Qt.LeftButton | Qt.MiddleButton
                        drag.target: parent
                        onPressed: (mouse) => {
                            root.draggingFromWorkspace = windowData?.workspace.id
                            window.pressed = true
                            window.Drag.active = true
                            window.Drag.source = window
                            window.Drag.hotSpot.x = mouse.x
                            window.Drag.hotSpot.y = mouse.y
                            // console.log(`[OverviewWindow] Dragging window ${windowData?.address} from position (${window.x}, ${window.y})`)
                        }
                        onReleased: {
                            const targetWorkspace = root.draggingTargetWorkspace
                            window.pressed = false
                            window.Drag.active = false
                            root.draggingFromWorkspace = -1
                            if (targetWorkspace !== -1 && targetWorkspace !== windowData?.workspace.id) {
                                HyprDispatch.run(`movetoworkspacesilent ${targetWorkspace},address:${window.windowData?.address}`)
                                updateWindowPosition.restart()
                            }
                            else {
                                if (!window.windowData.floating) {
                                    updateWindowPosition.restart()
                                    return
                                }
                                const percentageX = (window.x - xOffset) / root.workspaceImplicitWidth
                                const percentageY = (window.y - yOffset) / root.workspaceImplicitHeight
                                HyprDispatch.run(`movewindowpixel exact ${percentageX * root.screen.width} ${percentageY * root.screen.height},address:${window.windowData?.address}`)
                            }
                        }
                        onClicked: (event) => {
                            if (!windowData) return;

                            if (event.button === Qt.LeftButton) {
                                GlobalStates.overviewOpen = false
                                HyprDispatch.run(`focuswindow address:${windowData.address}`)
                                event.accepted = true
                            } else if (event.button === Qt.MiddleButton) {
                                HyprDispatch.run(`closewindow address:${windowData.address}`)
                                event.accepted = true
                            }
                        }

                        StyledToolTip {
                            extraVisibleCondition: false
                            alternativeVisibleCondition: dragArea.containsMouse && !window.Drag.active
                            text: `${windowData?.title}\n[${windowData?.class}] ${windowData?.xwayland ? "[XWayland] " : ""}`
                        }
                    }
                }
            }

            Rectangle { // Focused workspace indicator
                id: focusedWorkspaceIndicator
                readonly property bool inViewedDesktop: Math.floor((root.effectiveActiveWorkspaceId - 1) / root.perDesktop) === root.viewedDesktop
                visible: inViewedDesktop
                x: root.slotX(root.effectiveActiveWorkspaceId)
                y: 0
                z: root.windowZ
                width: root.workspaceImplicitWidth
                height: root.workspaceImplicitHeight
                color: "transparent"
                radius: root.smallWorkspaceRadius
                border.width: 2
                border.color: root.activeBorderColor
                Behavior on x {
                    animation: Appearance.animation.elementMoveFast.numberAnimation.createObject(this)
                }
            }
        }
    }
    }
}
}
