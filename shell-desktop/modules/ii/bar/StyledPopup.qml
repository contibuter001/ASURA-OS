import qs.modules.common
import qs.modules.common.widgets
import qs.modules.common.functions
import QtQuick
import QtQuick.Effects
import Quickshell
import Quickshell.Hyprland
import Quickshell.Wayland

LazyLoader {
    id: root

    property Item hoverTarget
    property bool forceOpen: false
    default property Item contentItem
    property real popupBackgroundMargin: 0
    // The pointer is on the pop-up: its box, or the strip between the bar and
    // the box (hoverBridge), so crossing from the bar never leaves the pop-up.
    property bool backgroundHovered: false
    property bool bridgeHovered: false
    readonly property bool popupHovered: backgroundHovered || bridgeHovered
    property bool hoverGrace: false
    // A pop-up held open (forceOpen, e.g. pinned by a click) closes on a click
    // anywhere outside it and its bar: the owner clears forceOpen on this.
    signal dismissed()

    readonly property bool targetHovered: !!(hoverTarget && hoverTarget.containsMouse)
    onTargetHoveredChanged: updateHoverGrace()
    onPopupHoveredChanged: updateHoverGrace()
    // Released (unpinned or dismissed) with the pointer elsewhere: close now.
    // The pointer left while it was held, so no grace timer was started, and
    // the hover grace from before the click would otherwise keep it open.
    onForceOpenChanged: {
        if (!forceOpen && !targetHovered && !popupHovered) {
            hoverGraceTimer.stop();
            hoverGrace = false;
        }
    }

    function updateHoverGrace() {
        if (targetHovered || popupHovered) {
            hoverGraceTimer.stop();
            hoverGrace = true;
        } else if (active && !forceOpen) {
            hoverGraceTimer.restart();
        }
    }

    function dismissHover() {
        hoverGraceTimer.stop();
        hoverGrace = false;
        backgroundHovered = false;
        bridgeHovered = false;
    }

    // A property, not a plain child: LazyLoader's default property is its
    // component, so a bare Timer child is never created in this scope and
    // every hoverGraceTimer reference above threw a ReferenceError.
    property Timer hoverGraceTimer: Timer {
        // room to move from the bar onto the pop-up; 260ms closed it on a
        // slow or diagonal move
        interval: 450
        onTriggered: {
            if (!root.targetHovered && !root.popupHovered)
                root.hoverGrace = false;
        }
    }

    active: !!(hoverTarget && (targetHovered || popupHovered || hoverGrace || forceOpen))
    onActiveChanged: if (!active) { hoverGraceTimer.stop(); hoverGrace = false; backgroundHovered = false; bridgeHovered = false; }

    component: PanelWindow {
        id: popupWindow
        color: "transparent"
        screen: root.hoverTarget?.QsWindow?.window?.screen ?? root.QsWindow?.window?.screen ?? null

        anchors.left: !Config.options.bar.vertical || (Config.options.bar.vertical && !Config.options.bar.bottom)
        anchors.right: Config.options.bar.vertical && Config.options.bar.bottom
        anchors.top: Config.options.bar.vertical || (!Config.options.bar.vertical && !Config.options.bar.bottom)
        anchors.bottom: !Config.options.bar.vertical && Config.options.bar.bottom

        implicitWidth: popupBackground.implicitWidth + Appearance.sizes.elevationMargin * 2 + root.popupBackgroundMargin
        implicitHeight: popupBackground.implicitHeight + Appearance.sizes.elevationMargin * 2 + root.popupBackgroundMargin

        // The box, plus the strip between it and the bar, takes the pointer;
        // the rest of the shadow margin lets clicks through.
        mask: Region {
            item: popupBackground
            Region {
                item: hoverBridge
            }
        }

        exclusionMode: ExclusionMode.Ignore
        exclusiveZone: 0
        margins {
            left: {
                if (!Config.options.bar.vertical) {
                    let win = root.hoverTarget?.QsWindow ?? root.QsWindow;
                    let targetScreen = win?.window?.screen ?? popupWindow.screen;
                    let screenWidth = targetScreen?.width ?? 1920;
                    let targetX = (root.hoverTarget && win) ? win.mapFromItem(
                        root.hoverTarget, 
                        root.hoverTarget.width / 2, 0
                    ).x : 0;
                    let idealLeft = targetX - (popupWindow.implicitWidth / 2);
                    let edgeMargin = 12;
                    let minLeft = edgeMargin;
                    let maxLeft = screenWidth - popupWindow.implicitWidth - edgeMargin;
                    if (maxLeft < minLeft) return minLeft;
                    return Math.max(minLeft, Math.min(idealLeft, maxLeft));
                }
                return Appearance.sizes.verticalBarWidth;
            }
            // Flush against the bar: the pop-up's shadow margin already
            // spaces the box from it, and a gap here is a strip the pointer
            // crosses with the pop-up thinking it has left.
            top: {
                if (!Config.options.bar.vertical) {
                    return Appearance.sizes.barHeight;
                }
                let win = root.hoverTarget?.QsWindow ?? root.QsWindow;
                let targetScreen = win?.window?.screen ?? popupWindow.screen;
                let screenHeight = targetScreen?.height ?? 1080;
                let targetY = (root.hoverTarget && win) ? win.mapFromItem(
                    root.hoverTarget, 
                    0, root.hoverTarget.height / 2
                ).y : 0;
                let idealTop = targetY - (popupWindow.implicitHeight / 2);
                let edgeMargin = 12;
                let minTop = edgeMargin;
                let maxTop = screenHeight - popupWindow.implicitHeight - edgeMargin;
                if (maxTop < minTop) return minTop;
                return Math.max(minTop, Math.min(idealTop, maxTop));
            }
            right: Appearance.sizes.verticalBarWidth
            bottom: Appearance.sizes.barHeight
        }
        WlrLayershell.namespace: "quickshell:popup"
        WlrLayershell.layer: WlrLayer.Overlay

        StyledRectangularShadow {
            target: popupBackground
        }

        // While held open, a click outside the pop-up and the bar dismisses
        // it; without this a pinned pop-up only closed from its own bar item.
        HyprlandFocusGrab {
            active: root.forceOpen && popupWindow.visible
            windows: [popupWindow, root.hoverTarget?.QsWindow?.window].filter(w => !!w)
            onCleared: root.dismissed()
        }

        // The shadow margin between the bar and the box. Invisible; it is part
        // of the pop-up (mask above) so the pointer stays on it on the way in.
        readonly property bool barVertical: Config.options.bar.vertical
        readonly property bool barAtEnd: Config.options.bar.bottom
        Item {
            id: hoverBridge
            anchors.top: popupWindow.barVertical ? popupBackground.top : (popupWindow.barAtEnd ? popupBackground.bottom : parent.top)
            anchors.bottom: popupWindow.barVertical ? popupBackground.bottom : (popupWindow.barAtEnd ? parent.bottom : popupBackground.top)
            anchors.left: popupWindow.barVertical ? (popupWindow.barAtEnd ? popupBackground.right : parent.left) : popupBackground.left
            anchors.right: popupWindow.barVertical ? (popupWindow.barAtEnd ? parent.right : popupBackground.left) : popupBackground.right
            HoverHandler {
                onHoveredChanged: root.bridgeHovered = hovered
            }
        }

        Rectangle {
            id: popupBackground
            readonly property real margin: 12
            anchors {
                fill: parent
                leftMargin: Appearance.sizes.elevationMargin + root.popupBackgroundMargin * (!popupWindow.anchors.left)
                rightMargin: Appearance.sizes.elevationMargin + root.popupBackgroundMargin * (!popupWindow.anchors.right)
                topMargin: Appearance.sizes.elevationMargin + root.popupBackgroundMargin * (!popupWindow.anchors.top)
                bottomMargin: Appearance.sizes.elevationMargin + root.popupBackgroundMargin * (!popupWindow.anchors.bottom)
            }
            implicitWidth: root.contentItem.implicitWidth + margin * 2
            implicitHeight: root.contentItem.implicitHeight + margin * 2
            clip: true
            color: Appearance.colors.colLayer0
            radius: 0
            children: [root.contentItem]

            border.width: 2
            border.color: Appearance.colors.colPrimary

            HoverHandler {
                onHoveredChanged: root.backgroundHovered = hovered
            }
        }
    }
}
