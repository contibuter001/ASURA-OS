import QtQuick

// The lock surface itself. Plain QtQuick, so it can be loaded by qmltestrunner
// and by a desktop that is not the Toren shell. It owns no PAM and no compositor
// state: it draws, asks for an unlock, and reports power actions upward.
Item {
    id: root

    property string wallpaper: ""
    property string userName: ""
    property string message: ""
    property bool failed: false
    property bool busy: false
    property bool canSuspend: true
    property bool canReboot: true
    property bool canPowerOff: true

    signal unlockRequested(string password)
    signal powerRequested(string action)

    readonly property real u: Math.max(1, height / 900)
    readonly property real fieldWidth: Math.min(width - 80 * u, 420 * u)

    onFailedChanged: {
        if (failed) {
            field.text = "";
            field.forceActiveFocus();
        }
    }
    onBusyChanged: {
        if (!busy)
            field.forceActiveFocus();
    }

    Wallpaper {
        anchors.fill: parent
        path: root.wallpaper
    }

    // Keeps the white clock and the password capsule legible on any picture.
    Rectangle {
        anchors.fill: parent
        gradient: Gradient {
            GradientStop { position: 0.0; color: "#40000000" }
            GradientStop { position: 0.45; color: "#1a000000" }
            GradientStop { position: 1.0; color: "#a6000000" }
        }
    }

    MouseArea {
        anchors.fill: parent
        onClicked: field.forceActiveFocus()
    }

    Column {
        anchors {
            top: parent.top
            topMargin: Math.round(parent.height * 0.14)
            horizontalCenter: parent.horizontalCenter
        }
        spacing: Math.round(root.u * 2)

        Text {
            id: clock
            anchors.horizontalCenter: parent.horizontalCenter
            text: Qt.formatTime(new Date(), "hh:mm")
            color: "#f2f2f2"
            font.pixelSize: Math.round(root.u * 112)
            font.weight: Font.Light
        }
        Text {
            id: date
            anchors.horizontalCenter: parent.horizontalCenter
            text: Qt.formatDate(new Date(), "dddd, d MMMM")
            color: "#d9d9d9"
            font.pixelSize: Math.round(root.u * 22)
            font.weight: Font.Light
        }
    }

    Timer {
        interval: 1000
        running: true
        repeat: true
        triggeredOnStart: true
        onTriggered: {
            var now = new Date();
            clock.text = Qt.formatTime(now, "hh:mm");
            date.text = Qt.formatDate(now, "dddd, d MMMM");
        }
    }

    Column {
        anchors {
            bottom: parent.bottom
            bottomMargin: Math.round(root.u * 92)
            horizontalCenter: parent.horizontalCenter
        }
        spacing: Math.round(root.u * 14)

        Text {
            anchors.horizontalCenter: parent.horizontalCenter
            visible: text !== ""
            text: root.userName
            color: "#d9d9d9"
            font.pixelSize: Math.round(root.u * 15)
        }

        Rectangle {
            id: capsule
            anchors.horizontalCenter: parent.horizontalCenter
            width: root.fieldWidth
            height: Math.round(root.u * 52)
            radius: height / 2
            color: "#33000000"
            border.width: 1
            border.color: root.failed ? "#d92c2c" : "#66ffffff"

            TextInput {
                id: field
                objectName: "passwordField"
                anchors.fill: parent
                anchors.leftMargin: Math.round(root.u * 22)
                anchors.rightMargin: Math.round(root.u * 22)
                verticalAlignment: TextInput.AlignVCenter
                color: "#f2f2f2"
                font.pixelSize: Math.round(root.u * 17)
                echoMode: TextInput.Password
                passwordCharacter: "•"
                selectionColor: "#66ffffff"
                selectedTextColor: "#f2f2f2"
                clip: true
                focus: true
                enabled: !root.busy
                onAccepted: if (!root.busy) root.unlockRequested(text)
                Keys.onEscapePressed: {
                    text = "";
                    event.accepted = true;
                }
                Component.onCompleted: forceActiveFocus()
            }

            Text {
                anchors.fill: parent
                anchors.leftMargin: Math.round(root.u * 22)
                verticalAlignment: Text.AlignVCenter
                visible: field.text === ""
                text: root.busy ? "Signing in…" : "Password"
                color: "#8cffffff"
                font.pixelSize: Math.round(root.u * 17)
            }
        }

        Text {
            anchors.horizontalCenter: parent.horizontalCenter
            visible: text !== ""
            text: root.message
            color: root.failed ? "#f04444" : "#d9d9d9"
            font.pixelSize: Math.round(root.u * 13)
        }
    }

    Row {
        anchors {
            right: parent.right
            bottom: parent.bottom
            rightMargin: Math.round(root.u * 30)
            bottomMargin: Math.round(root.u * 26)
        }
        spacing: Math.round(root.u * 8)

        PowerButton {
            objectName: "power-suspend"
            text: "Sleep"
            action: "suspend"
            visible: root.canSuspend
            onAct: root.powerRequested(action)
        }
        PowerButton {
            objectName: "power-reboot"
            text: "Restart"
            action: "reboot"
            visible: root.canReboot
            onAct: root.powerRequested(action)
        }
        PowerButton {
            objectName: "power-poweroff"
            text: "Shut down"
            action: "poweroff"
            visible: root.canPowerOff
            onAct: root.powerRequested(action)
        }
    }

    component PowerButton: Item {
        id: button
        property string text: ""
        property string action: ""
        signal act()
        implicitWidth: label.implicitWidth + Math.round(root.u * 26)
        implicitHeight: Math.round(root.u * 34)

        Rectangle {
            anchors.fill: parent
            radius: height / 2
            color: mouse.containsMouse ? "#33ffffff" : "#1f000000"
            border.width: 1
            border.color: "#40ffffff"
        }
        Text {
            id: label
            anchors.centerIn: parent
            text: button.text
            color: "#e6e6e6"
            font.pixelSize: Math.round(root.u * 13)
        }
        MouseArea {
            id: mouse
            anchors.fill: parent
            hoverEnabled: true
            cursorShape: Qt.PointingHandCursor
            onClicked: button.act()
        }
    }
}
