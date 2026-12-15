pragma ComponentBehavior: Bound

import QtQuick
import qs.Ui
import qs.Ui.Singletons

// Modal world-map time-zone picker overlay used by Settings (GlobalPage).
// Wraps TimezoneMapView with a scrim, header, search bar, and Cancel/Set footer.
Item {
    id: tzp

    property bool active: false
    property string currentZone: ""     // the system zone, shown as the accent dot
    readonly property alias zones: mapView.zones
    readonly property alias selected: mapView.selected
    readonly property alias localTime: mapView.localTime

    signal applied(string zone)
    signal canceled()

    function open() {
        search.clear();
        tzp.active = true;
        mapView.load();
        card.forceActiveFocus();
    }
    function close() { tzp.active = false; }

    anchors.fill: parent
    visible: tzp.active
    z: 220

    // scrim: mute the page behind, and dismiss on an outside click
    Rectangle { anchors.fill: parent; color: Qt.rgba(Tokens.paper.r, Tokens.paper.g, Tokens.paper.b, 0.72) }
    MouseArea { anchors.fill: parent; onClicked: tzp.canceled() }

    Rectangle {
        id: card
        anchors.centerIn: parent
        width: Math.min(parent.width - Tokens.s7 * 2, 1040)
        height: Math.min(parent.height - Tokens.s6 * 2, 760)
        radius: Tokens.radius
        color: Tokens.paperLift
        border.width: Tokens.border
        border.color: Tokens.lineStrong
        focus: tzp.active
        Keys.onEscapePressed: tzp.canceled()
        MouseArea { anchors.fill: parent; onClicked: {} }

        Text {
            id: cTitle
            anchors { left: parent.left; top: parent.top; leftMargin: Tokens.s5; topMargin: Tokens.s4 }
            text: I18n.tr("TIME ZONE")
            color: Tokens.ink
            font.family: Tokens.ui
            font.pixelSize: Tokens.fMicro
            font.weight: Font.Medium
            font.letterSpacing: Tokens.trackLabel
        }
        Text {
            anchors { left: cTitle.left; top: cTitle.bottom; topMargin: Tokens.s1 }
            text: I18n.tr("Click the map or search to choose your zone")
            color: Tokens.inkFaint
            font.family: Tokens.ui
            font.pixelSize: Tokens.fTiny
        }
        IconBtn {
            id: cClose
            anchors { right: parent.right; top: parent.top; rightMargin: Tokens.s4; topMargin: Tokens.s4 }
            glyph: "\u00d7"
            onAct: tzp.canceled()
        }

        Field {
            id: search
            anchors { right: cClose.left; top: parent.top; rightMargin: Tokens.s3; topMargin: Tokens.s4 }
            width: 320
            placeholder: I18n.tr("Search a city or zone")
            onEdited: (v) => mapView.query = v
            onAccepted: {
                if (mapView.results.length > 0) {
                    mapView.pick(mapView.results[0]);
                    search.clear();
                    mapView.query = "";
                }
            }
        }

        TimezoneMapView {
            id: mapView
            anchors {
                left: parent.left; right: parent.right
                top: search.bottom; bottom: foot.top
                leftMargin: Tokens.s5; rightMargin: Tokens.s5
                topMargin: Tokens.s4; bottomMargin: Tokens.s3
            }
            active: tzp.active
            currentZone: tzp.currentZone
        }

        // search results, floating over the map under the field
        Rectangle {
            visible: mapView.query.length > 0 && mapView.results.length > 0
            anchors { right: search.right; top: search.bottom; topMargin: 3 }
            width: search.width
            height: Math.min(mapView.results.length, 8) * 26 + 6
            radius: Tokens.radius
            color: Tokens.paperLift
            border.width: Tokens.border
            border.color: Tokens.lineStrong
            z: 60
            Column {
                anchors { fill: parent; margins: 3 }
                Repeater {
                    model: mapView.results.slice(0, 8)
                    delegate: Rectangle {
                        id: res
                        required property var modelData
                        width: parent.width
                        height: 26
                        radius: Tokens.radius
                        color: resHov.hovered ? Tokens.tint10 : "transparent"
                        Text {
                            anchors { left: parent.left; right: parent.right; verticalCenter: parent.verticalCenter; leftMargin: Tokens.s2; rightMargin: Tokens.s2 }
                            elide: Text.ElideRight
                            text: res.modelData.tz.replace(/_/g, " ") + (res.modelData.note ? "  \u00b7  " + res.modelData.note : "")
                            color: Tokens.ink
                            font.family: Tokens.ui
                            font.pixelSize: Tokens.fTiny
                        }
                        HoverHandler { id: resHov; cursorShape: Qt.PointingHandCursor }
                        TapHandler {
                            onTapped: {
                                mapView.pick(res.modelData);
                                search.clear();
                                mapView.query = "";
                            }
                        }
                    }
                }
            }
        }

        Item {
            id: foot
            anchors { left: parent.left; right: parent.right; bottom: parent.bottom }
            height: 60
            Rectangle { height: 1; color: Tokens.lineSoft; anchors { left: parent.left; right: parent.right; top: parent.top } }

            Column {
                anchors { left: parent.left; leftMargin: Tokens.s5; verticalCenter: parent.verticalCenter }
                spacing: 2
                Text {
                    text: mapView.selected ? mapView.selected.tz.replace(/_/g, " ") : I18n.tr("No zone selected")
                    color: Tokens.ink
                    font.family: Tokens.display
                    font.pixelSize: Tokens.fValue
                }
                Text {
                    visible: mapView.localTime !== "" || (mapView.selected && mapView.selected.note)
                    text: {
                        var parts = [];
                        if (mapView.localTime !== "") parts.push(mapView.localTime);
                        if (mapView.selected && mapView.selected.note) parts.push(mapView.selected.note);
                        return parts.join("      ");
                    }
                    color: Tokens.inkMuted
                    font.family: Tokens.mono
                    font.pixelSize: Tokens.fSmall
                }
            }

            Row {
                anchors { right: parent.right; rightMargin: Tokens.s5; verticalCenter: parent.verticalCenter }
                spacing: Tokens.s3
                Btn {
                    text: I18n.tr("CANCEL")
                    onAct: tzp.canceled()
                }
                Btn {
                    text: I18n.tr("SET TIME ZONE")
                    primary: true
                    armed: mapView.changed
                    onAct: { if (mapView.changed) tzp.applied(mapView.selected.tz); }
                }
            }
        }
    }
}
