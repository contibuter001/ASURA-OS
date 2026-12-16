import qs.modules.common
import qs.modules.common.widgets
import qs.modules.common.functions
import qs.services
import QtQuick
import QtQuick.Layouts
import Quickshell

StyledPopup {
    id: root

    function kbToGiB(kb) {
        return (kb / (1024 * 1024));
    }

    function fmtGiB(kb, decimals) {
        return kbToGiB(kb).toFixed(decimals ?? 1) + " GiB";
    }

    component StatPair: RowLayout {
        property string label: ""
        property string value: ""
        Layout.fillWidth: true
        spacing: 6
        StyledText {
            text: parent.label
            font.pixelSize: 11
            color: Appearance.colors.colSubtext
        }
        Item { Layout.fillWidth: true }
        StyledText {
            text: parent.value
            font.family: Appearance.font.family.monospace
            font.pixelSize: 11
            color: Appearance.colors.colOnLayer0
        }
    }

    component ArcGauge: Item {
        id: gauge
        property string title: ""
        property real fraction: 0
        property string subtitle: ""
        property color accentColor: Appearance.colors.colPrimary
        implicitWidth: 108
        implicitHeight: 96

        onFractionChanged: arcCanvas.requestPaint()
        onAccentColorChanged: arcCanvas.requestPaint()

        Canvas {
            id: arcCanvas
            anchors.fill: parent
            onPaint: {
                const ctx = getContext("2d");
                ctx.reset();
                const cx = width / 2;
                const cy = height / 2 + 4;
                const r = 40;
                const startA = Math.PI * 0.75;
                const endA = Math.PI * 2.25;
                const clamped = Math.max(0, Math.min(1, gauge.fraction || 0));

                ctx.lineWidth = 6;
                ctx.lineCap = "round";
                ctx.strokeStyle = Qt.rgba(Appearance.colors.colOnLayer0.r, Appearance.colors.colOnLayer0.g, Appearance.colors.colOnLayer0.b, 0.14);
                ctx.beginPath();
                ctx.arc(cx, cy, r, startA, endA);
                ctx.stroke();

                if (clamped > 0.005) {
                    ctx.strokeStyle = gauge.accentColor;
                    ctx.beginPath();
                    ctx.arc(cx, cy, r, startA, startA + (endA - startA) * clamped);
                    ctx.stroke();
                }
            }
        }

        Column {
            anchors.centerIn: parent
            anchors.verticalCenterOffset: 4
            spacing: 2
            StyledText {
                anchors.horizontalCenter: parent.horizontalCenter
                text: gauge.title
                font.pixelSize: 10
                font.weight: Font.Medium
                color: Appearance.colors.colSubtext
            }
            StyledText {
                anchors.horizontalCenter: parent.horizontalCenter
                text: gauge.fraction >= 0 ? (Math.round(gauge.fraction * 100) + "%") : "--"
                font.family: Appearance.font.family.monospace
                font.pixelSize: 14
                font.weight: Font.Bold
                color: gauge.accentColor
            }
            StyledText {
                anchors.horizontalCenter: parent.horizontalCenter
                text: gauge.subtitle
                font.family: Appearance.font.family.monospace
                font.pixelSize: 10
                color: Appearance.colors.colSubtext
            }
        }
    }

    Item {
        anchors.centerIn: parent
        implicitWidth: 400
        implicitHeight: mainCol.implicitHeight

        ColumnLayout {
            id: mainCol
            anchors.fill: parent
            spacing: 10

        // Header
        RowLayout {
            Layout.fillWidth: true
            spacing: 10

            MaterialSymbol {
                text: "developer_board"
                iconSize: 22
                color: Appearance.colors.colPrimary
            }

            ColumnLayout {
                Layout.fillWidth: true
                spacing: 1
                StyledText {
                    text: Translation.tr("Hardware")
                    font.pixelSize: 14
                    font.weight: Font.DemiBold
                    color: Appearance.colors.colOnLayer0
                }
                StyledText {
                    Layout.fillWidth: true
                    elide: Text.ElideRight
                    text: ResourceUsage.cpuModel
                    font.pixelSize: 11
                    color: Appearance.colors.colSubtext
                }
            }

            RippleButton {
                id: btopButton
                // Monochrome, like the rest of the desktop: a quiet outlined
                // button whose text and edge strengthen on hover, no accent.
                readonly property bool lit: btopHover.hovered || btopButton.hovered
                implicitWidth: btopRow.implicitWidth + 20
                implicitHeight: 28
                padding: 0
                buttonRadius: 8
                pointingHandCursor: true
                colBackground: btopButton.lit ? Appearance.colors.colLayer1Hover : "transparent"
                colBackgroundHover: Appearance.colors.colLayer1Hover
                onClicked: {
                    Quickshell.execDetached(["toren-app", "terminal", "--", "btop"]);
                    if (root.hoverTarget) root.hoverTarget.pinnedOpen = false;
                    root.dismissHover();
                }

                HoverHandler {
                    id: btopHover
                }

                Rectangle {
                    anchors.fill: parent
                    color: "transparent"
                    radius: 8
                    border.width: 1
                    border.color: btopButton.lit
                        ? ColorUtils.transparentize(Appearance.colors.colOnLayer0, 0.6)
                        : Appearance.colors.colOutlineVariant
                    Behavior on border.color {
                        animation: Appearance.animation.elementMoveFast.colorAnimation.createObject(this)
                    }
                }

                contentItem: RowLayout {
                    id: btopRow
                    anchors.centerIn: parent
                    spacing: 6

                    MaterialSymbol {
                        text: "terminal"
                        iconSize: 15
                        color: btopButton.lit ? Appearance.colors.colOnLayer0 : Appearance.colors.colSubtext
                    }
                    StyledText {
                        text: "btop"
                        font.family: Appearance.font.family.monospace
                        font.pixelSize: 11
                        font.weight: Font.Medium
                        color: btopButton.lit ? Appearance.colors.colOnLayer0 : Appearance.colors.colSubtext
                    }
                    MaterialSymbol {
                        text: "arrow_outward"
                        iconSize: 13
                        color: btopButton.lit ? Appearance.colors.colOnLayer0 : Appearance.colors.colSubtext
                        opacity: btopButton.lit ? 1 : 0.6
                    }
                }

                StyledToolTip {
                    alternativeVisibleCondition: btopHover.hovered || btopButton.hovered
                    text: Translation.tr("Open btop")
                }
            }
        }

        // 3 Circular Arc Gauges (CPU, RAM, GPU)
        RowLayout {
            Layout.fillWidth: true
            Layout.alignment: Qt.AlignHCenter
            spacing: 16

            ArcGauge {
                Layout.alignment: Qt.AlignHCenter
                title: "CPU"
                fraction: ResourceUsage.cpuUsage
                subtitle: ResourceUsage.cpuTempC > 0 ? (Math.round(ResourceUsage.cpuTempC) + "°C") : "--"
                accentColor: Appearance.colors.colPrimary
            }

            ArcGauge {
                Layout.alignment: Qt.AlignHCenter
                title: "RAM"
                fraction: ResourceUsage.memoryUsedPercentage
                subtitle: Math.round(root.kbToGiB(ResourceUsage.memoryUsed)) + "/" + Math.round(root.kbToGiB(ResourceUsage.memoryTotal)) + "G"
                accentColor: Appearance.colors.colPrimary
            }

            ArcGauge {
                Layout.alignment: Qt.AlignHCenter
                title: "GPU"
                fraction: ResourceUsage.gpuLoad >= 0 ? (ResourceUsage.gpuLoad / 100) : -1
                subtitle: ResourceUsage.gpuTempC > 0 ? (Math.round(ResourceUsage.gpuTempC) + "°C") : "--"
                accentColor: Appearance.colors.colPrimary
            }
        }

        // CPU Load History (60s)
        Rectangle {
            Layout.fillWidth: true
            implicitHeight: 74
            radius: 0
            color: Appearance.colors.colLayer1
            border.width: 1
            border.color: Appearance.colors.colLayer0Border

            ColumnLayout {
                anchors.fill: parent
                anchors.margins: 10
                spacing: 6

                RowLayout {
                    Layout.fillWidth: true
                    StyledText {
                        text: Translation.tr("CPU Load History (60s)")
                        font.pixelSize: 11
                        color: Appearance.colors.colSubtext
                    }
                    Item { Layout.fillWidth: true }
                    StyledText {
                        text: Math.round(ResourceUsage.cpuUsage * 100) + "% current"
                        font.family: Appearance.font.family.monospace
                        font.pixelSize: 11
                        color: Appearance.colors.colOnLayer0
                    }
                }

                Canvas {
                    id: historyCanvas
                    Layout.fillWidth: true
                    Layout.fillHeight: true
                    property var hist: ResourceUsage.cpuUsageHistory
                    onHistChanged: requestPaint()
                    onPaint: {
                        const ctx = getContext("2d");
                        ctx.reset();
                        ctx.strokeStyle = Qt.rgba(Appearance.colors.colOnLayer0.r, Appearance.colors.colOnLayer0.g, Appearance.colors.colOnLayer0.b, 0.08);
                        ctx.lineWidth = 1;
                        for (let g = 0; g <= 2; g++) {
                            const gy = Math.round((height - 2) * (g / 2)) + 1;
                            ctx.beginPath();
                            ctx.moveTo(0, gy);
                            ctx.lineTo(width, gy);
                            ctx.stroke();
                        }
                        const pts = hist || [];
                        if (pts.length < 2) return;
                        ctx.strokeStyle = Appearance.colors.colPrimary;
                        ctx.lineWidth = 1.8;
                        ctx.beginPath();
                        for (let i = 0; i < pts.length; i++) {
                            const px = (i / Math.max(1, pts.length - 1)) * width;
                            const py = height - 2 - Math.max(0, Math.min(1, pts[i])) * (height - 4);
                            if (i === 0) ctx.moveTo(px, py);
                            else ctx.lineTo(px, py);
                        }
                        ctx.stroke();
                    }
                }
            }
        }

        // Processor Card
        Rectangle {
            Layout.fillWidth: true
            implicitHeight: procCol.implicitHeight + 20
            radius: 0
            color: Appearance.colors.colLayer1
            border.width: 1
            border.color: Appearance.colors.colLayer0Border

            ColumnLayout {
                id: procCol
                anchors.fill: parent
                anchors.margins: 10
                spacing: 8

                RowLayout {
                    spacing: 6
                    MaterialSymbol { text: "memory"; iconSize: 15; color: Appearance.colors.colPrimary }
                    StyledText { text: Translation.tr("Processor"); font.pixelSize: 12; font.weight: Font.Medium; color: Appearance.colors.colOnLayer0 }
                }

                GridLayout {
                    Layout.fillWidth: true
                    columns: 2
                    columnSpacing: 16
                    rowSpacing: 4

                    StatPair { label: Translation.tr("Cores"); value: ResourceUsage.cpuCores + "C / " + ResourceUsage.cpuThreads + "T" }
                    StatPair { label: Translation.tr("Temperature"); value: ResourceUsage.cpuTempC > 0 ? (Math.round(ResourceUsage.cpuTempC) + "°C") : "--" }
                    StatPair { label: Translation.tr("Avg Clock"); value: ResourceUsage.cpuAvgGhz > 0 ? (ResourceUsage.cpuAvgGhz.toFixed(1) + " GHz") : "--" }
                    StatPair { label: Translation.tr("Cur Load"); value: Math.round(ResourceUsage.cpuUsage * 100) + "%" }
                }

                StyledText {
                    text: Translation.tr("Load Average (1m · 5m · 15m)")
                    font.pixelSize: 10
                    color: Appearance.colors.colSubtext
                }

                RowLayout {
                    Layout.fillWidth: true
                    spacing: 10

                    Repeater {
                        model: [
                            { label: "1 min", val: ResourceUsage.load1 },
                            { label: "5 min", val: ResourceUsage.load5 },
                            { label: "15 min", val: ResourceUsage.load15 }
                        ]
                        delegate: ColumnLayout {
                            required property var modelData
                            Layout.fillWidth: true
                            spacing: 3
                            RowLayout {
                                Layout.fillWidth: true
                                StyledText { text: modelData.label; font.pixelSize: 10; color: Appearance.colors.colSubtext }
                                Item { Layout.fillWidth: true }
                                StyledText { text: modelData.val.toFixed(2); font.family: Appearance.font.family.monospace; font.pixelSize: 10; color: Appearance.colors.colOnLayer0 }
                            }
                            Rectangle {
                                Layout.fillWidth: true
                                height: 3
                                color: Qt.rgba(Appearance.colors.colOnLayer0.r, Appearance.colors.colOnLayer0.g, Appearance.colors.colOnLayer0.b, 0.14)
                                Rectangle {
                                    height: parent.height
                                    width: parent.width * Math.min(1, modelData.val / Math.max(1, ResourceUsage.cpuThreads))
                                    color: Appearance.colors.colPrimary
                                }
                            }
                        }
                    }
                }
            }
        }

        // Memory & Storage Cache Card
        Rectangle {
            Layout.fillWidth: true
            implicitHeight: memCol.implicitHeight + 20
            radius: 0
            color: Appearance.colors.colLayer1
            border.width: 1
            border.color: Appearance.colors.colLayer0Border

            ColumnLayout {
                id: memCol
                anchors.fill: parent
                anchors.margins: 10
                spacing: 8

                RowLayout {
                    spacing: 6
                    MaterialSymbol { text: "storage"; iconSize: 15; color: Appearance.colors.colPrimary }
                    StyledText { text: Translation.tr("Memory & Storage Cache"); font.pixelSize: 12; font.weight: Font.Medium; color: Appearance.colors.colOnLayer0 }
                }

                RowLayout {
                    Layout.fillWidth: true
                    StyledText { text: Translation.tr("RAM Usage"); font.pixelSize: 11; color: Appearance.colors.colSubtext }
                    Item { Layout.fillWidth: true }
                    StyledText {
                        text: Math.round(root.kbToGiB(ResourceUsage.memoryUsed)) + " / " + Math.round(root.kbToGiB(ResourceUsage.memoryTotal)) + " GiB (" + Math.round(ResourceUsage.memoryUsedPercentage * 100) + "%)"
                        font.family: Appearance.font.family.monospace
                        font.pixelSize: 11
                        color: Appearance.colors.colOnLayer0
                    }
                }

                Rectangle {
                    Layout.fillWidth: true
                    height: 5
                    color: Qt.rgba(Appearance.colors.colOnLayer0.r, Appearance.colors.colOnLayer0.g, Appearance.colors.colOnLayer0.b, 0.14)
                    Rectangle {
                        height: parent.height
                        width: parent.width * Math.max(0, Math.min(1, ResourceUsage.memoryUsedPercentage))
                        color: Appearance.colors.colPrimary
                    }
                }

                GridLayout {
                    Layout.fillWidth: true
                    columns: 2
                    columnSpacing: 16
                    rowSpacing: 4

                    StatPair { label: Translation.tr("Available"); value: root.fmtGiB(ResourceUsage.memoryFree, 1) }
                    StatPair { label: Translation.tr("Swap Used"); value: root.fmtGiB(ResourceUsage.swapUsed, 1) }
                    StatPair { label: Translation.tr("Page Cache"); value: root.fmtGiB(ResourceUsage.memoryCached, 1) }
                    StatPair { label: Translation.tr("Swap Total"); value: Math.round(root.kbToGiB(ResourceUsage.swapTotal)) + " GiB" }
                }
            }
        }

        // GPU Card
        Rectangle {
            visible: ResourceUsage.gpuName !== "" || ResourceUsage.gpuDriver !== ""
            Layout.fillWidth: true
            implicitHeight: gpuCol.implicitHeight + 20
            radius: 0
            color: Appearance.colors.colLayer1
            border.width: 1
            border.color: Appearance.colors.colLayer0Border

            ColumnLayout {
                id: gpuCol
                anchors.fill: parent
                anchors.margins: 10
                spacing: 8

                RowLayout {
                    Layout.fillWidth: true
                    spacing: 6
                    MaterialSymbol { text: "videocam"; iconSize: 15; color: Appearance.colors.colPrimary }
                    StyledText {
                        Layout.fillWidth: true
                        elide: Text.ElideRight
                        text: ResourceUsage.gpuName || "GPU"
                        font.pixelSize: 12
                        font.weight: Font.Medium
                        color: Appearance.colors.colOnLayer0
                    }
                }

                ColumnLayout {
                    visible: ResourceUsage.gpuVramTotalGiB > 0
                    Layout.fillWidth: true
                    spacing: 4
                    readonly property real vramFrac: ResourceUsage.gpuVramTotalGiB > 0 ? (ResourceUsage.gpuVramUsedGiB / ResourceUsage.gpuVramTotalGiB) : 0
                    RowLayout {
                        Layout.fillWidth: true
                        StyledText { text: "VRAM"; font.pixelSize: 11; color: Appearance.colors.colSubtext }
                        Item { Layout.fillWidth: true }
                        StyledText {
                            text: ResourceUsage.gpuVramUsedGiB.toFixed(1) + " / " + ResourceUsage.gpuVramTotalGiB.toFixed(1) + " GiB (" + Math.round(parent.parent.vramFrac * 100) + "%)"
                            font.family: Appearance.font.family.monospace
                            font.pixelSize: 11
                            color: parent.parent.vramFrac >= 0.8 ? Appearance.colors.colError : Appearance.colors.colOnLayer0
                        }
                    }
                    Rectangle {
                        Layout.fillWidth: true
                        height: 5
                        color: Qt.rgba(Appearance.colors.colOnLayer0.r, Appearance.colors.colOnLayer0.g, Appearance.colors.colOnLayer0.b, 0.14)
                        Rectangle {
                            height: parent.height
                            width: parent.width * Math.max(0, Math.min(1, parent.parent.vramFrac))
                            color: parent.parent.vramFrac >= 0.8 ? Appearance.colors.colError : Appearance.colors.colPrimary
                        }
                    }
                }

                GridLayout {
                    Layout.fillWidth: true
                    columns: 2
                    columnSpacing: 16
                    rowSpacing: 4

                    StatPair { label: Translation.tr("Load"); value: ResourceUsage.gpuLoad >= 0 ? (ResourceUsage.gpuLoad + "%") : "--" }
                    StatPair { label: Translation.tr("Clock"); value: ResourceUsage.gpuClockGhz > 0 ? (ResourceUsage.gpuClockGhz.toFixed(1) + " GHz") : "--" }
                    StatPair { label: Translation.tr("Temperature"); value: ResourceUsage.gpuTempC > 0 ? (Math.round(ResourceUsage.gpuTempC) + "°C") : "--" }
                    StatPair { label: Translation.tr("Fan"); value: ResourceUsage.gpuFan || "-" }
                    StatPair { label: Translation.tr("Power"); value: ResourceUsage.gpuPowerW >= 0 ? (Math.round(ResourceUsage.gpuPowerW) + " W") : "--" }
                    StatPair { label: Translation.tr("Driver"); value: ResourceUsage.gpuDriver || "--" }
                }
            }
        }
        }
    }
}
