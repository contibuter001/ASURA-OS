pragma ComponentBehavior: Bound

import QtQuick
import Quickshell
import Quickshell.Io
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
                dwell.restart();
                switcher.token = "";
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
        onTriggered: switcher.visible = false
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
        if (switcher.visible) dwell.restart();
    }

    function dismiss(): void {
        dwell.stop();
        switcher.visible = false;
    }

    Rectangle {
        id: card
        anchors.centerIn: parent
        readonly property int tileW: 108
        readonly property int tileH: 112
        readonly property int gap: 8
        readonly property int pad: 16
        readonly property int maxCols: Math.max(1, Math.floor((switcher.width - 80 - pad * 2 + gap) / (tileW + gap)))
        readonly property int cols: Math.max(1, Math.min(switcher.windows.length, maxCols))
        readonly property int rows: Math.max(1, Math.ceil(switcher.windows.length / cols))

        width: cols * tileW + Math.max(0, cols - 1) * gap + pad * 2
        height: Math.min(rows * tileH + Math.max(0, rows - 1) * gap + pad * 2, switcher.height - 80)
        radius: 16
        color: Appearance.colors.colLayer0
        border.width: 1
        border.color: Appearance.colors.colLayer0Border

        Flow {
            anchors.centerIn: parent
            width: card.cols * card.tileW + Math.max(0, card.cols - 1) * card.gap
            spacing: card.gap

            Repeater {
                model: switcher.windows

                Rectangle {
                    id: tile
                    required property var modelData
                    required property int index

                    width: card.tileW
                    height: card.tileH
                    radius: 12

                    readonly property string cls: modelData["class"] || ""
                    readonly property string appLabel: cls || modelData.title || ""
                    readonly property string iconSource: switcher.iconFor(cls)
                    readonly property string wsName: (modelData.workspace ?? {}).name ?? ""
                    readonly property bool picked: index === switcher.selected

                    color: picked ? Appearance.colors.colSecondaryContainer : "transparent"
                    border.width: picked ? 2 : 0
                    border.color: Appearance.colors.colPrimary

                    Rectangle {
                        visible: tile.wsName !== ""
                        anchors.top: parent.top
                        anchors.right: parent.right
                        anchors.topMargin: 6
                        anchors.rightMargin: 6
                        width: Math.max(18, wsText.implicitWidth + 8)
                        height: 18
                        radius: 9
                        color: tile.picked ? Appearance.colors.colPrimary : Appearance.colors.colLayer1

                        Text {
                            id: wsText
                            anchors.centerIn: parent
                            text: tile.wsName
                            color: tile.picked ? Appearance.m3colors.m3onPrimary : Appearance.colors.colSubtext
                            font.pixelSize: 10
                            font.weight: Font.DemiBold
                        }
                    }

                    IconImage {
                        id: appIcon
                        anchors.horizontalCenter: parent.horizontalCenter
                        anchors.top: parent.top
                        anchors.topMargin: 18
                        implicitSize: 48
                        source: tile.iconSource
                        visible: source !== "" && status === Image.Ready
                    }

                    Rectangle {
                        anchors.centerIn: appIcon
                        width: 44
                        height: 44
                        radius: 10
                        visible: !appIcon.visible
                        color: Appearance.colors.colLayer1

                        Text {
                            anchors.centerIn: parent
                            text: (tile.appLabel || "?").slice(0, 1).toUpperCase()
                            color: Appearance.colors.colOnLayer0
                            font.pixelSize: 20
                            font.weight: Font.Bold
                        }
                    }

                    Text {
                        anchors.left: parent.left
                        anchors.right: parent.right
                        anchors.bottom: parent.bottom
                        anchors.leftMargin: 8
                        anchors.rightMargin: 8
                        anchors.bottomMargin: 10
                        text: tile.appLabel
                        color: tile.picked ? Appearance.colors.colOnLayer0 : Appearance.colors.colSubtext
                        font.pixelSize: 12
                        font.weight: tile.picked ? Font.DemiBold : Font.Normal
                        horizontalAlignment: Text.AlignHCenter
                        elide: Text.ElideRight
                    }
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
