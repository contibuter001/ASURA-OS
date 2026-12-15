import QtQuick
import QtQuick.Window

// A tappable user, session, or power action. Tests find these by `.text` and
// `clicked`, so both stay on this item no matter which layout is showing.
Rectangle {
    id: chip

    property string text: ""
    property url face: ""
    property bool active: false
    // Empty for a label pill. "sleep", "restart", or "power" draws a glyph.
    property string mark: ""
    // Sits inside a shared capsule: idle state is clear so the capsule reads as one control.
    property bool quiet: false
    signal clicked()

    // The greeter runs at the compositor's scale, which is 1 even on a 4K panel.
    readonly property real u: Math.max(1, Window.height / 900)
    readonly property bool action: mark !== ""
    readonly property bool actionQuiet: action && quiet
    readonly property bool actionLit: area.containsMouse || activeFocus

    implicitWidth: {
        if (actionQuiet)
            return actionRow.width + 18 * u
        if (action)
            return actionRow.width + 22 * u
        return textRow.implicitWidth + 28 * u
    }
    implicitHeight: actionQuiet ? 26 * u : (action ? 36 * u : 40 * u)
    radius: height / 2
    color: actionQuiet ? (actionLit ? "#24ffffff" : "#00000000") : (action ? actionColor : pillColor)
    border.width: actionQuiet ? 0 : (activeFocus ? 2 : 1)
    border.color: activeFocus ? "#ffffff" : (active ? "#f4f4f5" : (action ? "#52ffffff" : (quiet ? "#00ffffff" : "#47ffffff")))
    activeFocusOnTab: true

    readonly property color pillColor: {
        if (active)
            return area.containsMouse ? "#ffffff" : "#f3f3f5"
        if (area.containsMouse)
            return "#3dffffff"
        if (quiet)
            return "#00ffffff"
        return "#1cffffff"
    }

    readonly property color actionColor: area.containsMouse ? "#38ffffff" : "#1cffffff"

    Behavior on color {
        ColorAnimation { duration: 140 }
    }
    Behavior on border.color {
        ColorAnimation { duration: 140 }
    }

    Row {
        id: textRow
        visible: !chip.action
        anchors.centerIn: parent
        spacing: 8 * chip.u

        Image {
            width: 22 * chip.u
            height: width
            visible: status === Image.Ready
            source: chip.face
            fillMode: Image.PreserveAspectCrop
            asynchronous: true
            smooth: true
        }
        Text {
            text: chip.text
            color: chip.active ? "#16161a" : "#f5f5f7"
            font.pixelSize: 15 * chip.u
            font.weight: chip.active ? Font.Medium : Font.Normal
        }
    }

    Item {
        id: actionRow
        visible: chip.action
        anchors.centerIn: parent
        width: glyph.width + 5 * chip.u + powerLabel.implicitWidth
        height: Math.max(glyph.height, powerLabel.implicitHeight)

        Canvas {
            id: glyph
            width: (chip.quiet ? 14 : 15) * chip.u
            height: width
            anchors.verticalCenter: parent.verticalCenter
            antialiasing: true
            renderTarget: Canvas.Image
            canvasSize: Qt.size(Math.max(2, Math.round(width * 2)), Math.max(2, Math.round(height * 2)))
            onWidthChanged: requestPaint()
            onHeightChanged: requestPaint()
            onCanvasSizeChanged: requestPaint()
            onPaint: {
                var ctx = getContext("2d")
                if (!ctx || width < 1)
                    return
                ctx.setTransform(1, 0, 0, 1, 0, 0)
                ctx.clearRect(0, 0, Math.max(width, canvasSize.width), Math.max(height, canvasSize.height))
                ctx.save()
                // Item coordinates already cover the 2x buffer, so only the 16-grid scale applies.
                var unit = width / 16
                ctx.scale(unit, unit)
                ctx.lineWidth = 1.3 / unit
                ctx.lineCap = "round"
                ctx.lineJoin = "round"
                ctx.strokeStyle = "#ececf2"
                ctx.fillStyle = "#ececf2"
                if (chip.mark === "power") {
                    var cx = 8
                    var cy = 8.85
                    var rad = 4.55
                    var gap = Math.PI / 2
                    var top = -Math.PI / 2
                    ctx.beginPath()
                    ctx.arc(cx, cy, rad, top + gap / 2, top + Math.PI * 2 - gap / 2, false)
                    ctx.stroke()
                    ctx.beginPath()
                    ctx.moveTo(cx, cy - rad - 1.55)
                    ctx.lineTo(cx, cy - 0.35)
                    ctx.stroke()
                } else if (chip.mark === "restart") {
                    var rcx = 8
                    var rcy = 8
                    var rrad = 4.9
                    var end = -0.48
                    var start = end - Math.PI * 1.5
                    var arcEnd = end - 0.18
                    ctx.beginPath()
                    ctx.arc(rcx, rcy, rrad, start, arcEnd, false)
                    ctx.stroke()
                    var tx = rcx + rrad * Math.cos(end)
                    var ty = rcy + rrad * Math.sin(end)
                    var dx = -Math.sin(end)
                    var dy = Math.cos(end)
                    var nx = Math.cos(end)
                    var ny = Math.sin(end)
                    var back = 2.7
                    var flare = 1.85
                    ctx.beginPath()
                    ctx.moveTo(tx - dx * back + nx * flare, ty - dy * back + ny * flare)
                    ctx.lineTo(tx, ty)
                    ctx.lineTo(tx - dx * back - nx * flare, ty - dy * back - ny * flare)
                    ctx.stroke()
                } else {
                    // Hollow crescent: outer limb, then the inner curve back.
                    ctx.beginPath()
                    ctx.arc(7.6, 8.05, 5.15, 0.90, -1.08, false)
                    ctx.arc(11.15, 7.55, 4.35, -1.82, 1.62, true)
                    ctx.closePath()
                    ctx.stroke()
                }
                ctx.restore()
            }
            Component.onCompleted: requestPaint()
        }

        Text {
            id: powerLabel
            anchors.left: glyph.right
            anchors.leftMargin: 5 * chip.u
            anchors.verticalCenter: parent.verticalCenter
            text: chip.text
            color: "#ececf2"
            font.pixelSize: (chip.quiet ? 12.5 : 13) * chip.u
            font.weight: Font.Medium
        }
    }

    MouseArea {
        id: area
        anchors.fill: parent
        hoverEnabled: true
        cursorShape: Qt.PointingHandCursor
        onClicked: chip.clicked()
    }

    Keys.onReturnPressed: clicked()
    Keys.onEnterPressed: clicked()
    Keys.onSpacePressed: clicked()
}
