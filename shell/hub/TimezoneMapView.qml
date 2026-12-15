pragma ComponentBehavior: Bound

import QtQuick
import Quickshell.Io
import qs.Ui
import qs.Ui.Singletons
import "world-land.js" as World
import "tzmap.js" as Tz

// Reusable equirectangular world-map timezone picker view: day/night terminator,
// clickable zone dots, bounce pin, live local clock, and optional inline search
// and selection readout. Used both inline in the installer and inside the modal
// TimezoneMap overlay in Settings.
Item {
    id: tzv

    property bool active: false
    property string currentZone: ""
    property var zones: []              // [{tz,lat,lon,cc,note}]
    property var selected: null
    property var hovered: null
    property string query: ""
    property string localTime: ""
    property bool autoApply: false
    property bool showSearch: false
    property bool showFooter: false

    signal applied(string zone)

    readonly property var results: Tz.search(tzv.zones, tzv.query)
    readonly property bool changed: tzv.selected !== null && tzv.selected.tz !== tzv.currentZone

    function load() {
        tzv.query = "";
        if (tzv.showSearch)
            search.clear();
        zoneLoad.running = true;
    }

    function clearQuery() {
        tzv.query = "";
        if (tzv.showSearch)
            search.clear();
    }

    function selectByName(name) {
        if (!name || !tzv.zones || tzv.zones.length === 0)
            return;
        for (var i = 0; i < tzv.zones.length; i++) {
            if (tzv.zones[i].tz === name) {
                tzv.selected = tzv.zones[i];
                break;
            }
        }
        tzv.refreshClock();
    }

    function pick(z) {
        if (!z)
            return;
        tzv.selected = z;
        tzv.refreshClock();
        pin.bounce();
        if (tzv.autoApply)
            tzv.applied(z.tz);
    }

    function refreshClock() {
        if (!tzv.selected) {
            tzv.localTime = "";
            return;
        }
        clockProc.command = ["env", "TZ=" + tzv.selected.tz, "date", "+%H:%M  %Z  UTC%z"];
        clockProc.running = false;
        clockProc.running = true;
    }

    // canvas palette, read as plain props so a theme change triggers a repaint
    readonly property color ocean: Tokens.paper
    readonly property color landCol: Qt.rgba(Tokens.ink.r, Tokens.ink.g, Tokens.ink.b, 0.16)
    readonly property color landEdge: Tokens.line
    readonly property color gridCol: Tokens.lineSoft
    readonly property color nightCol: Qt.rgba(0.03, 0.05, 0.13, 0.42)
    readonly property color termCol: Qt.rgba(Tokens.sun.r, Tokens.sun.g, Tokens.sun.b, 0.55)
    onOceanChanged: { land.requestPaint(); sky.requestPaint(); }

    onZonesChanged: selectByName(tzv.currentZone)
    onCurrentZoneChanged: selectByName(tzv.currentZone)
    onActiveChanged: {
        if (tzv.active && tzv.zones.length === 0)
            tzv.load();
    }

    Component.onCompleted: {
        if (tzv.active && tzv.zones.length === 0)
            tzv.load();
    }

    Process {
        id: zoneLoad
        command: ["sh", "-c", "cat /usr/share/zoneinfo/zone1970.tab 2>/dev/null || cat /usr/share/zoneinfo/zone.tab 2>/dev/null"]
        stdout: StdioCollector {
            onStreamFinished: {
                tzv.zones = Tz.parseZoneTab(text);
                tzv.selectByName(tzv.currentZone);
            }
        }
    }

    Process {
        id: clockProc
        stdout: StdioCollector { onStreamFinished: tzv.localTime = ("" + text).trim() }
    }

    Timer {
        interval: 20000
        running: tzv.active && tzv.selected !== null
        repeat: true
        onTriggered: tzv.refreshClock()
    }
    Timer {
        interval: 60000
        running: tzv.active
        repeat: true
        onTriggered: sky.requestPaint()
    }

    Item {
        id: searchBar
        visible: tzv.showSearch
        anchors { left: parent.left; right: parent.right; top: parent.top }
        height: visible ? search.implicitHeight : 0

        Field {
            id: search
            anchors { left: parent.left; right: parent.right; top: parent.top }
            placeholder: I18n.tr("Search a city or zone (e.g. Kolkata, London, America/New_York)")
            onEdited: (v) => tzv.query = v
            onAccepted: {
                if (tzv.results.length > 0) {
                    tzv.pick(tzv.results[0]);
                    tzv.clearQuery();
                }
            }
        }
    }

    // the map: an equirectangular 2:1 canvas stack, centred in the free area
    Item {
        id: mapArea
        anchors {
            left: parent.left
            right: parent.right
            top: tzv.showSearch ? searchBar.bottom : parent.top
            bottom: tzv.showFooter ? inlineFoot.top : parent.bottom
            topMargin: tzv.showSearch ? Tokens.s3 : 0
            bottomMargin: tzv.showFooter ? Tokens.s3 : 0
        }

        Item {
            id: mapWrap
            anchors.centerIn: parent
            width: Math.min(mapArea.width, mapArea.height * 2)
            height: width / 2
            clip: true

            Canvas {
                id: land
                anchors.fill: parent
                onWidthChanged: requestPaint()
                onHeightChanged: requestPaint()
                onPaint: {
                    var ctx = getContext("2d");
                    var w = width, h = height;
                    if (w <= 0 || h <= 0) return;
                    ctx.reset();
                    ctx.fillStyle = tzv.ocean;
                    ctx.fillRect(0, 0, w, h);
                    ctx.strokeStyle = tzv.gridCol;
                    ctx.lineWidth = 1;
                    for (var lon = -150; lon < 180; lon += 30) {
                        var gx = Tz.px(lon, w);
                        ctx.beginPath(); ctx.moveTo(gx, 0); ctx.lineTo(gx, h); ctx.stroke();
                    }
                    for (var lat = -60; lat < 90; lat += 30) {
                        var gy = Tz.py(lat, h);
                        ctx.beginPath(); ctx.moveTo(0, gy); ctx.lineTo(w, gy); ctx.stroke();
                    }
                    ctx.fillStyle = tzv.landCol;
                    ctx.strokeStyle = tzv.landEdge;
                    ctx.lineWidth = 0.6;
                    var rings = World.rings;
                    for (var i = 0; i < rings.length; i++) {
                        var r = rings[i];
                        if (r.length < 3) continue;
                        ctx.beginPath();
                        for (var j = 0; j < r.length; j++) {
                            var X = Tz.px(r[j][0], w), Y = Tz.py(r[j][1], h);
                            if (j === 0) ctx.moveTo(X, Y); else ctx.lineTo(X, Y);
                        }
                        ctx.closePath();
                        ctx.fill();
                        ctx.stroke();
                    }
                }
            }

            Canvas {
                id: sky
                anchors.fill: parent
                onWidthChanged: requestPaint()
                onHeightChanged: requestPaint()
                onPaint: {
                    var ctx = getContext("2d");
                    var w = width, h = height;
                    if (w <= 0 || h <= 0) return;
                    ctx.reset();
                    var sub = Tz.subsolar(new Date());
                    ctx.fillStyle = tzv.nightCol;
                    var step = 3;
                    for (var x = 0; x < w; x += step) {
                        var lon = Tz.lonAt(x + step / 2, w);
                        var tb = Tz.terminatorLat(lon, sub);
                        if (tb === null) {
                            if (!Tz.isDay(0, lon, sub)) ctx.fillRect(x, 0, step, h);
                        } else {
                            var yb = Tz.py(tb, h);
                            if (sub.lat > 0) ctx.fillRect(x, yb, step, h - yb);
                            else ctx.fillRect(x, 0, step, yb);
                        }
                    }
                    ctx.strokeStyle = tzv.termCol;
                    ctx.lineWidth = 1.4;
                    ctx.beginPath();
                    var started = false;
                    for (var x2 = 0; x2 <= w; x2 += step) {
                        var lon2 = Tz.lonAt(x2, w);
                        var tb2 = Tz.terminatorLat(lon2, sub);
                        if (tb2 === null) { started = false; continue; }
                        var yb2 = Tz.py(tb2, h);
                        if (!started) { ctx.moveTo(x2, yb2); started = true; } else ctx.lineTo(x2, yb2);
                    }
                    ctx.stroke();
                    var sx = Tz.px(sub.lon, w), sy = Tz.py(sub.lat, h);
                    var g = ctx.createRadialGradient(sx, sy, 0, sx, sy, 28);
                    g.addColorStop(0, Qt.rgba(Tokens.sun.r, Tokens.sun.g, Tokens.sun.b, 0.55));
                    g.addColorStop(1, Qt.rgba(Tokens.sun.r, Tokens.sun.g, Tokens.sun.b, 0));
                    ctx.fillStyle = g;
                    ctx.beginPath(); ctx.arc(sx, sy, 28, 0, 2 * Math.PI); ctx.fill();
                    ctx.fillStyle = Tokens.sun;
                    ctx.beginPath(); ctx.arc(sx, sy, 4, 0, 2 * Math.PI); ctx.fill();
                }
            }

            Repeater {
                model: tzv.zones
                delegate: Rectangle {
                    id: dot
                    required property var modelData
                    readonly property bool isCur: tzv.currentZone === modelData.tz
                    width: isCur ? 7 : 4
                    height: width
                    radius: width / 2
                    x: Tz.px(modelData.lon, mapWrap.width) - width / 2
                    y: Tz.py(modelData.lat, mapWrap.height) - height / 2
                    color: isCur ? Tokens.sun : Qt.rgba(Tokens.ink.r, Tokens.ink.g, Tokens.ink.b, 0.5)
                    border.width: isCur ? 1 : 0
                    border.color: Tokens.paper
                }
            }

            Rectangle {
                id: hoverRing
                visible: tzv.hovered !== null && mapMouse.containsMouse
                width: 16; height: 16; radius: 8
                color: "transparent"
                border.width: 1.5
                border.color: Tokens.ink
                x: tzv.hovered ? Tz.px(tzv.hovered.lon, mapWrap.width) - 8 : 0
                y: tzv.hovered ? Tz.py(tzv.hovered.lat, mapWrap.height) - 8 : 0
                Behavior on x { NumberAnimation { duration: 90 } }
                Behavior on y { NumberAnimation { duration: 90 } }
            }

            Item {
                id: pin
                visible: tzv.selected !== null
                property real tx: tzv.selected ? Tz.px(tzv.selected.lon, mapWrap.width) : 0
                property real ty: tzv.selected ? Tz.py(tzv.selected.lat, mapWrap.height) : 0
                property real drop: 0
                x: tx
                y: ty
                Behavior on tx { NumberAnimation { duration: 180; easing.type: Easing.OutCubic } }
                Behavior on ty { NumberAnimation { duration: 180; easing.type: Easing.OutCubic } }
                transform: Translate { y: pin.drop }
                function bounce() { dropAnim.restart(); }
                NumberAnimation { id: dropAnim; target: pin; property: "drop"; from: -30; to: 0; duration: 460; easing.type: Easing.OutBounce }
                Rectangle {
                    width: 6; height: 6; x: -3; y: -8; rotation: 45; color: Tokens.sun
                }
                Rectangle {
                    width: 15; height: 15; radius: 8; x: -7.5; y: -22
                    color: Tokens.sun; border.width: 2; border.color: Tokens.paper
                    Rectangle { anchors.centerIn: parent; width: 5; height: 5; radius: 3; color: Tokens.paper }
                }
            }

            MouseArea {
                id: mapMouse
                anchors.fill: parent
                hoverEnabled: true
                cursorShape: Qt.CrossCursor
                onPositionChanged: (m) => {
                    tip.mx = m.x; tip.my = m.y;
                    if (tzv.zones.length === 0) return;
                    var lat = Tz.latAt(m.y, mapWrap.height), lon = Tz.lonAt(m.x, mapWrap.width);
                    tzv.hovered = Tz.nearest(tzv.zones, lat, lon);
                }
                onExited: tzv.hovered = null
                onClicked: (m) => {
                    if (tzv.zones.length === 0) return;
                    var lat = Tz.latAt(m.y, mapWrap.height), lon = Tz.lonAt(m.x, mapWrap.width);
                    tzv.pick(Tz.nearest(tzv.zones, lat, lon));
                }
            }

            Rectangle {
                id: tip
                property real mx: 0
                property real my: 0
                visible: tzv.hovered !== null && mapMouse.containsMouse
                x: Math.max(2, Math.min(mx + 12, mapWrap.width - width - 2))
                y: Math.max(2, my - height - 8)
                width: tipT.implicitWidth + 12
                height: tipT.implicitHeight + 8
                radius: Tokens.radius
                color: Tokens.bone
                Text {
                    id: tipT
                    anchors.centerIn: parent
                    text: tzv.hovered ? Tz.pretty(tzv.hovered.tz) : ""
                    color: Tokens.inkOnBone
                    font.family: Tokens.ui
                    font.pixelSize: Tokens.fTiny
                }
            }
        }
    }

    // Inline search results dropdown (when showSearch is enabled)
    Rectangle {
        visible: tzv.showSearch && tzv.query.length > 0 && tzv.results.length > 0
        anchors { left: searchBar.left; right: searchBar.right; top: searchBar.bottom; topMargin: 3 }
        height: Math.min(tzv.results.length, 8) * 28 + 6
        radius: Tokens.radius
        color: Tokens.paperLift
        border.width: Tokens.border
        border.color: Tokens.lineStrong
        z: 60

        Column {
            anchors { fill: parent; margins: 3 }
            Repeater {
                model: tzv.results.slice(0, 8)
                delegate: Rectangle {
                    id: res
                    required property var modelData
                    width: parent.width
                    height: 28
                    radius: Tokens.radius
                    color: resHov.hovered ? Tokens.tint10 : "transparent"
                    Text {
                        anchors { left: parent.left; right: parent.right; verticalCenter: parent.verticalCenter; leftMargin: Tokens.s2; rightMargin: Tokens.s2 }
                        elide: Text.ElideRight
                        text: res.modelData.tz.replace(/_/g, " ") + (res.modelData.note ? "  \u00b7  " + res.modelData.note : "")
                        color: Tokens.ink
                        font.family: Tokens.ui
                        font.pixelSize: Tokens.fSmall
                    }
                    HoverHandler { id: resHov; cursorShape: Qt.PointingHandCursor }
                    TapHandler {
                        onTapped: {
                            tzv.pick(res.modelData);
                            tzv.clearQuery();
                        }
                    }
                }
            }
        }
    }

    // Inline readout bar (when showFooter is enabled)
    Row {
        id: inlineFoot
        visible: tzv.showFooter
        anchors { left: parent.left; right: parent.right; bottom: parent.bottom }
        spacing: Tokens.s3

        Text {
            text: tzv.selected ? tzv.selected.tz.replace(/_/g, " ") : (tzv.currentZone || I18n.tr("No zone selected"))
            color: Tokens.ink
            font.family: Tokens.mono
            font.pixelSize: Tokens.fSmall
            font.weight: Font.Medium
        }
        Text {
            visible: tzv.localTime !== ""
            text: "\u00b7  " + tzv.localTime
            color: Tokens.inkMuted
            font.family: Tokens.mono
            font.pixelSize: Tokens.fSmall
        }
        Text {
            visible: tzv.selected !== null && !!tzv.selected.note
            text: tzv.selected ? ("(" + tzv.selected.note + ")") : ""
            color: Tokens.inkFaint
            font.family: Tokens.ui
            font.pixelSize: Tokens.fSmall
            elide: Text.ElideRight
        }
    }
}
