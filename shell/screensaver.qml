import QtQuick
import Quickshell
import Quickshell.Io
import Quickshell.Wayland

// Fullscreen idle curtain. Any key or click ends it.
//
// This used to be a fullscreen Ghostty. Ghostty 1.1.3 segfaults in GTK when
// that surface closes (the child exits, the surface goes, then SIGSEGV), and
// the crash reporter posts that as an application crash. The curtain is drawn
// here so leaving the screensaver is a normal process exit.
ShellRoot {
    id: root

    readonly property string art: [
        "  _____ ___  ____  _____ _   _",
        " |_   _/ _ \\|  _ \\| ____| \\ | |",
        "   | || | | | |_) |  _| |  \\| |",
        "   | || |_| |  _ <| |___| |\\  |",
        "   |_| \\___/|_| \\_\\_____|_| \\_|"
    ].join("\n")

    property string stamp: Qt.formatDateTime(new Date(), "HH:mm · ddd dd MMM")

    function dismiss(): void {
        Qt.quit();
    }

    Timer {
        interval: 1000
        running: true
        repeat: true
        onTriggered: root.stamp = Qt.formatDateTime(new Date(), "HH:mm · ddd dd MMM")
    }

    IpcHandler {
        target: "screensaver"
        function dismiss(): bool {
            root.dismiss();
            return true;
        }
    }

    Variants {
        model: Quickshell.screens

        PanelWindow {
            id: win

            required property var modelData

            screen: modelData
            color: "#000000"
            exclusionMode: ExclusionMode.Ignore
            exclusiveZone: 0
            WlrLayershell.namespace: "toren-screensaver"
            WlrLayershell.layer: WlrLayer.Overlay
            WlrLayershell.keyboardFocus: WlrKeyboardFocus.Exclusive
            anchors {
                top: true
                bottom: true
                left: true
                right: true
            }

            onBackingWindowVisibleChanged: if (backingWindowVisible) keys.forceActiveFocus()

            FocusScope {
                id: keys
                anchors.fill: parent
                focus: true

                Keys.onPressed: (event) => {
                    root.dismiss();
                    event.accepted = true;
                }

                Column {
                    anchors.centerIn: parent
                    spacing: 18

                    Text {
                        anchors.horizontalCenter: parent.horizontalCenter
                        text: root.art
                        color: "#e5e5e5"
                        textFormat: Text.PlainText
                        wrapMode: Text.NoWrap
                        font.family: "monospace"
                        font.pixelSize: 16
                        font.bold: true
                    }

                    Text {
                        anchors.horizontalCenter: parent.horizontalCenter
                        text: root.stamp
                        color: "#e5e5e5"
                        textFormat: Text.PlainText
                        font.family: "monospace"
                        font.pixelSize: 16
                    }

                    Text {
                        anchors.horizontalCenter: parent.horizontalCenter
                        text: "Press any key to exit"
                        color: "#8a8a8a"
                        textFormat: Text.PlainText
                        font.family: "monospace"
                        font.pixelSize: 14
                    }
                }

                // A click leaves too, so a curtain that did not get the keyboard
                // is not stuck on the screen. Moving the pointer does not.
                MouseArea {
                    anchors.fill: parent
                    onPressed: root.dismiss()
                }
            }
        }
    }
}
