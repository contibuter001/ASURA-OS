import qs
import qs.services
import qs.modules.common
import qs.modules.common.widgets
import qs.modules.common.functions
import QtQuick
import QtQuick.Controls
import QtQuick.Effects
import QtQuick.Layouts
import Quickshell
import Quickshell.Bluetooth
import Quickshell.Hyprland
import Quickshell.Io

import qs.modules.ii.sidebarRight.quickToggles
import qs.modules.ii.sidebarRight.quickToggles.classicStyle

import qs.modules.ii.sidebarRight.bluetoothDevices
import qs.modules.ii.sidebarRight.nightLight
import qs.modules.ii.sidebarRight.volumeMixer
import qs.modules.ii.sidebarRight.wifiNetworks

Item {
    id: root
    property int sidebarWidth: Appearance.sizes.sidebarWidth
    property int sidebarPadding: 10
    property bool showAudioOutputDialog: false
    property bool showAudioInputDialog: false
    property bool showBluetoothDialog: false
    property bool showNightLightDialog: false
    property bool showWifiDialog: false
    property bool editMode: false

    Connections {
        target: GlobalStates
        function onSidebarRightOpenChanged() {
            if (!GlobalStates.sidebarRightOpen) {
                root.showWifiDialog = false;
                root.showBluetoothDialog = false;
                root.showAudioOutputDialog = false;
                root.showAudioInputDialog = false;
            }
        }
    }

    implicitHeight: sidebarRightBackground.implicitHeight
    implicitWidth: sidebarRightBackground.implicitWidth

    StyledRectangularShadow {
        target: sidebarRightBackground
    }
    Rectangle {
        id: sidebarRightBackground

        anchors.fill: parent
        implicitHeight: parent.height - Appearance.sizes.hyprlandGapsOut * 2
        implicitWidth: sidebarWidth - Appearance.sizes.hyprlandGapsOut * 2
        color: Appearance.colors.colLayer0
        // Hyprland style: square corners and an accent border, like a focused window.
        border.width: 2
        border.color: Appearance.colors.colPrimary
        radius: 0

        ColumnLayout {
            anchors.fill: parent
            anchors.margins: sidebarPadding
            spacing: sidebarPadding

            SystemButtonRow {
                Layout.fillHeight: false
                Layout.fillWidth: true
                Layout.topMargin: 2
                Layout.bottomMargin: 0
            }

            Rectangle { // Divider under the header
                Layout.fillWidth: true
                implicitHeight: 1
                color: Appearance.colors.colOutlineVariant
            }

            Loader {
                id: slidersLoader
                Layout.fillWidth: true
                visible: active
                active: {
                    const configQuickSliders = Config.options.sidebar.quickSliders
                    if (!configQuickSliders.enable) return false
                    if (!configQuickSliders.showMic && !configQuickSliders.showVolume && !configQuickSliders.showBrightness) return false;
                    return true;
                }
                sourceComponent: QuickSliders {}
            }

            LoaderedQuickPanelImplementation {
                styleName: "classic"
                sourceComponent: ClassicQuickPanel {}
            }

            LoaderedQuickPanelImplementation {
                styleName: "android"
                sourceComponent: AndroidQuickPanel {
                    editMode: root.editMode
                }
            }

            Rectangle {
                id: layoutCard
                Layout.fillWidth: true
                // The same raised card as the quick settings above it: 12px
                // corners, a hairline edge and two-stop elevation.
                radius: 12
                color: Appearance.colors.colLayer1
                border.width: 1
                border.color: Appearance.colors.colOutlineVariant
                implicitHeight: layoutCol.implicitHeight + 16

                RectangularShadow { // ambient
                    z: -1
                    anchors.fill: parent
                    radius: layoutCard.radius
                    blur: 24
                    offset: Qt.vector2d(0, 8)
                    color: Qt.rgba(0, 0, 0, 0.18)
                    cached: true
                }
                RectangularShadow { // contact
                    z: -1
                    anchors.fill: parent
                    radius: layoutCard.radius
                    blur: 4
                    offset: Qt.vector2d(0, 1)
                    color: Qt.rgba(0, 0, 0, 0.22)
                    cached: true
                }

                readonly property int workspaceId: Hyprland.focusedMonitor?.activeWorkspace?.id ?? 0
                property var layouts: ({})
                readonly property string current: layoutCard.layouts[String(layoutCard.workspaceId)] ?? "default"

                FileView {
                    path: (Quickshell.env("XDG_CONFIG_HOME") || (Quickshell.env("HOME") + "/.config")) + "/toren/layouts.json"
                    watchChanges: true
                    printErrors: false
                    onFileChanged: reload()
                    onLoaded: {
                        try {
                            layoutCard.layouts = JSON.parse(text()).workspaces ?? {};
                        } catch (e) {
                            layoutCard.layouts = {};
                        }
                    }
                    onLoadFailed: layoutCard.layouts = {}
                }

                ColumnLayout {
                    id: layoutCol
                    anchors.fill: parent
                    anchors.leftMargin: 12
                    anchors.rightMargin: 12
                    anchors.topMargin: 8
                    anchors.bottomMargin: 8
                    spacing: 6

                    RowLayout {
                        Layout.fillWidth: true
                        spacing: 6

                        MaterialSymbol {
                            text: {
                                switch (layoutCard.current) {
                                    case "tile": return "dashboard";
                                    case "scroll": return "view_week";
                                    case "master": return "view_quilt";
                                    case "monocle": return "crop_square";
                                    case "float": return "filter_none";
                                    default: return "dashboard";
                                }
                            }
                            iconSize: 18
                            color: Appearance.colors.colOnLayer1
                        }

                        StyledText {
                            Layout.fillWidth: true
                            text: Translation.tr("Window layout")
                            font.pixelSize: Appearance.font.pixelSize.small
                            font.weight: Font.DemiBold
                            color: Appearance.colors.colOnLayer1
                        }

                        StyledText {
                            text: Translation.tr("Workspace %1 ·").arg(layoutCard.workspaceId)
                            font.pixelSize: Appearance.font.pixelSize.smaller
                            color: Appearance.colors.colSubtext
                        }

                        StyledText {
                            text: {
                                switch (layoutCard.current) {
                                    case "tile": return Translation.tr("Tiling");
                                    case "scroll": return Translation.tr("Scrolling");
                                    case "master": return Translation.tr("Master");
                                    case "monocle": return Translation.tr("Monocle");
                                    case "float": return Translation.tr("Floating");
                                    default: return Translation.tr("Default");
                                }
                            }
                            font.pixelSize: Appearance.font.pixelSize.smaller
                            color: Appearance.colors.colSubtext
                        }
                    }

                    RowLayout {
                        Layout.fillWidth: true
                        spacing: 6

                        Repeater {
                            model: [
                                { id: "tile", icon: "dashboard", label: Translation.tr("Tile") },
                                { id: "scroll", icon: "view_week", label: Translation.tr("Scroll") },
                                { id: "master", icon: "view_quilt", label: Translation.tr("Master") },
                                { id: "monocle", icon: "crop_square", label: Translation.tr("Monocle") },
                                { id: "float", icon: "filter_none", label: Translation.tr("Float") }
                            ]
                            // Toren monochrome tiles, as the quick settings: the
                            // chosen layout is solid ink with paper text, the
                            // others quiet tiles with a hairline edge.
                            delegate: Rectangle {
                                id: btn
                                required property var modelData
                                required property int index
                                Layout.fillWidth: true
                                Layout.preferredWidth: 1 // equal widths
                                // one slim line: icon and name side by side
                                implicitHeight: 30
                                radius: 8
                                readonly property bool isSelected: layoutCard.current === modelData.id || (layoutCard.current === "default" && modelData.id === "tile")
                                readonly property color colInk: Appearance.colors.colOnLayer2
                                readonly property color colPaper: Appearance.m3colors.m3surface
                                readonly property color colText: isSelected ? colPaper : colInk

                                color: isSelected
                                    ? (btnMouse.containsMouse ? ColorUtils.mix(colInk, colPaper, 0.9) : colInk)
                                    : (btnMouse.containsMouse ? Appearance.colors.colLayer2Hover : Appearance.colors.colLayer2)
                                border.width: isSelected ? 0 : 1
                                border.color: Appearance.colors.colOutlineVariant

                                Behavior on color {
                                    animation: Appearance.animation.elementMoveFast.colorAnimation.createObject(this)
                                }

                                RowLayout {
                                    anchors.centerIn: parent
                                    width: Math.min(implicitWidth, btn.width - 8)
                                    spacing: 4
                                    MaterialSymbol {
                                        Layout.alignment: Qt.AlignVCenter
                                        text: modelData.icon
                                        iconSize: 15
                                        fill: btn.isSelected ? 1 : 0
                                        color: btn.colText
                                    }
                                    StyledText {
                                        Layout.alignment: Qt.AlignVCenter
                                        Layout.fillWidth: true
                                        // only the icon when the tile is too narrow for both
                                        visible: btn.width >= 64
                                        elide: Text.ElideRight
                                        text: modelData.label
                                        font.pixelSize: Appearance.font.pixelSize.smallest
                                        font.weight: btn.isSelected ? Font.DemiBold : Font.Normal
                                        color: btn.colText
                                    }
                                }

                                MouseArea {
                                    id: btnMouse
                                    anchors.fill: parent
                                    hoverEnabled: true
                                    cursorShape: Qt.PointingHandCursor
                                    onClicked: {
                                        Quickshell.execDetached(["toren", "layout", "set", modelData.id]);
                                    }
                                }

                                StyledToolTip {
                                    extraVisibleCondition: btnMouse.containsMouse
                                    text: modelData.label
                                }
                            }
                        }
                    }
                }
            }

            CenterWidgetGroup {
                Layout.alignment: Qt.AlignHCenter
                Layout.fillHeight: true
                Layout.fillWidth: true
            }
        }
    }

    ToggleDialog {
        shownPropertyString: "showAudioOutputDialog"
        dialog: VolumeDialog {
            isSink: true
        }
    }

    ToggleDialog {
        shownPropertyString: "showAudioInputDialog"
        dialog: VolumeDialog {
            isSink: false
        }
    }

    ToggleDialog {
        shownPropertyString: "showBluetoothDialog"
        dialog: BluetoothDialog {}
        onShownChanged: {
            if (!Bluetooth.defaultAdapter) return;
            if (!shown) {
                Bluetooth.defaultAdapter.discovering = false;
            } else {
                BluetoothStatus.enableAdapter();
                if (Bluetooth.defaultAdapter.enabled) {
                    Bluetooth.defaultAdapter.discovering = true;
                }
            }
        }
    }

    ToggleDialog {
        shownPropertyString: "showNightLightDialog"
        dialog: NightLightDialog {}
    }

    ToggleDialog {
        shownPropertyString: "showWifiDialog"
        dialog: WifiDialog {}
        onShownChanged: {
            if (!shown) return;
            Network.enableWifi();
            Network.rescanWifi();
        }
    }

    component ToggleDialog: Loader {
        id: toggleDialogLoader
        required property string shownPropertyString
        property alias dialog: toggleDialogLoader.sourceComponent
        readonly property bool shown: root[shownPropertyString]
        anchors.fill: parent

        onShownChanged: if (shown) toggleDialogLoader.active = true;
        active: shown
        onActiveChanged: {
            if (active) {
                item.show = true;
                item.forceActiveFocus();
            }
        }
        Connections {
            target: toggleDialogLoader.item
            function onDismiss() {
                toggleDialogLoader.item.show = false
                root[toggleDialogLoader.shownPropertyString] = false;
            }
            function onVisibleChanged() {
                if (!toggleDialogLoader.item.visible && !root[toggleDialogLoader.shownPropertyString]) toggleDialogLoader.active = false;
            }
        }
    }

    component LoaderedQuickPanelImplementation: Loader {
        id: quickPanelImplLoader
        required property string styleName
        Layout.alignment: item?.Layout.alignment ?? Qt.AlignHCenter
        Layout.fillWidth: item?.Layout.fillWidth ?? false
        visible: active
        active: Config.options.sidebar.quickToggles.style === styleName
        Connections {
            target: quickPanelImplLoader.item
            function onOpenAudioOutputDialog() {
                root.showAudioOutputDialog = true;
            }
            function onOpenAudioInputDialog() {
                root.showAudioInputDialog = true;
            }
            function onOpenBluetoothDialog() {
                root.showBluetoothDialog = true;
            }
            function onOpenNightLightDialog() {
                root.showNightLightDialog = true;
            }
            function onOpenWifiDialog() {
                root.showWifiDialog = true;
            }
        }
    }

    component SystemButtonRow: Item {
        implicitHeight: 36

        Column {
            anchors {
                left: parent.left
                leftMargin: 2
                verticalCenter: parent.verticalCenter
            }
            spacing: 0
            StyledText {
                text: Translation.tr("Quick settings")
                font.pixelSize: Appearance.font.pixelSize.normal
                font.weight: Font.DemiBold
                color: Appearance.colors.colOnLayer0
            }
            StyledText {
                text: DateTime.longDate
                font.pixelSize: Appearance.font.pixelSize.smaller
                color: Appearance.colors.colSubtext
            }
        }

        ButtonGroup {
            id: systemButtonsRow
            anchors {
                top: parent.top
                bottom: parent.bottom
                right: parent.right
            }
            color: "transparent"
            padding: 0
            spacing: 2
            implicitHeight: 32

            QuickToggleButton {
                toggled: false
                buttonIcon: "restart_alt"
                onClicked: {
                    Quickshell.execDetached(["hyprctl", "reload"])
                    Quickshell.reload(true);
                }
                StyledToolTip {
                    text: Translation.tr("Reload Hyprland & Quickshell")
                }
            }
            QuickToggleButton {
                toggled: false
                buttonIcon: "settings"
                onClicked: {
                    GlobalStates.sidebarRightOpen = false;
                    // Toren has one settings panel: the Hub, on the desktop's page.
                    Quickshell.execDetached(["toren-shell", "hub", "open", "desktop-shell"]);
                }
                StyledToolTip {
                    text: Translation.tr("Settings")
                }
            }
            QuickToggleButton {
                toggled: false
                buttonIcon: "power_settings_new"
                onClicked: {
                    GlobalStates.sessionOpen = true;
                }
                StyledToolTip {
                    text: Translation.tr("Session")
                }
            }
        }
    }
}
