import qs.modules.common
import qs.modules.common.functions
import qs.modules.common.widgets
import qs.services
import QtQuick
import QtQuick.Layouts

DialogListItem {
    id: root
    required property var device
    readonly property bool connecting: BluetoothStatus.isConnecting(root.device)
    readonly property bool disconnecting: BluetoothStatus.isDisconnecting(root.device)
    readonly property bool busy: root.connecting || root.disconnecting
    readonly property string errorText: BluetoothStatus.errorFor(root.device)
    property bool expanded: false
    pointingHandCursor: !expanded

    onClicked: expanded = !expanded
    altAction: () => expanded = !expanded
    
    component ActionButton: DialogButton {
        colBackground: enabled ? Appearance.colors.colPrimary : Appearance.colors.colLayer2
        colBackgroundHover: Appearance.colors.colPrimaryHover
        colRipple: Appearance.colors.colPrimaryActive
        colEnabled: Appearance.colors.colOnPrimary
        colDisabled: Appearance.colors.colSubtext
    }

    contentItem: ColumnLayout {
        anchors {
            fill: parent
            topMargin: root.verticalPadding
            bottomMargin: root.verticalPadding
            leftMargin: root.horizontalPadding
            rightMargin: root.horizontalPadding
        }
        spacing: 0

        RowLayout {
            // Name
            spacing: 10

            MaterialSymbol {
                iconSize: Appearance.font.pixelSize.larger
                text: Icons.getBluetoothDeviceMaterialSymbol(root.device?.icon || "")
                color: Appearance.colors.colOnSurfaceVariant
            }

            ColumnLayout {
                spacing: 2
                Layout.fillWidth: true
                StyledText {
                    Layout.fillWidth: true
                    color: Appearance.colors.colOnSurfaceVariant
                    elide: Text.ElideRight
                    text: BluetoothStatus.displayName(root.device) || Translation.tr("Unknown device")
                    textFormat: Text.PlainText
                }
                StyledText {
                    visible: root.busy || root.errorText.length > 0 || ((root.device?.connected || root.device?.paired) ?? false)
                    Layout.fillWidth: true
                    font.pixelSize: Appearance.font.pixelSize.smaller
                    color: root.errorText.length > 0 ? Appearance.colors.colError : Appearance.colors.colSubtext
                    elide: Text.ElideRight
                    text: {
                        if (root.disconnecting) {
                            return Translation.tr("Disconnecting...");
                        }
                        if (root.connecting) {
                            return Translation.tr("Connecting...");
                        }
                        if (root.errorText.length > 0) {
                            return root.errorText;
                        }
                        if (!root.device?.paired) return "";
                        let statusText = root.device?.connected ? Translation.tr("Connected") : Translation.tr("Paired");
                        if (!root.device?.batteryAvailable) return statusText;
                        statusText += ` • ${Math.round(root.device?.battery * 100)}%`;
                        return statusText;
                    }
                }
            }

            MaterialSymbol {
                text: "keyboard_arrow_down"
                iconSize: Appearance.font.pixelSize.larger
                color: Appearance.colors.colOnLayer3
                rotation: root.expanded ? 180 : 0
                Behavior on rotation {
                    animation: Appearance.animation.elementMoveFast.numberAnimation.createObject(this)
                }
            }
        }

        RowLayout {
            visible: root.expanded
            Layout.topMargin: 8
            spacing: 8
            Item {
                Layout.fillWidth: true
            }
            ActionButton {
                readonly property bool p: root.device?.paired ?? false
                enabled: !root.busy
                opacity: enabled ? 1 : 0.6
                colBackground: !enabled
                    ? Appearance.colors.colLayer2
                    : (p ? Appearance.colors.colError : Appearance.colors.colLayer2)
                colBackgroundHover: p ? Appearance.colors.colErrorHover : Appearance.colors.colLayer2Hover
                colRipple: p ? Appearance.colors.colErrorActive : Appearance.colors.colLayer2Active
                colEnabled: p ? Appearance.colors.colOnError : Appearance.colors.colOnLayer2
                colDisabled: Appearance.colors.colSubtext

                buttonText: p ? Translation.tr("Forget") : Translation.tr("Always connect")
                onClicked: {
                    if (root.device?.paired) {
                        BluetoothStatus.forgetDevice(root.device);
                    } else {
                        BluetoothStatus.pairDevice(root.device);
                    }
                }
            }
            ActionButton {
                enabled: !root.busy
                opacity: enabled ? 1 : 0.5
                buttonText: root.disconnecting
                    ? Translation.tr("Disconnecting...")
                    : root.connecting
                        ? Translation.tr("Connecting...")
                        : (root.device?.connected ? Translation.tr("Disconnect") : Translation.tr("Connect"))

                onClicked: {
                    if (root.device?.connected) {
                        BluetoothStatus.disconnectDevice(root.device);
                    } else {
                        BluetoothStatus.connectDevice(root.device);
                    }
                }
            }
        }
        Item {
            Layout.fillHeight: true
        }
    }
}
