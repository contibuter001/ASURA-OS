import QtQuick
import "Singletons"

// A titled group of setting rows, drawn as one bordered sheet whose rows read
// top to bottom parted by hairlines -- the drawer the reference shells use to
// keep related controls together instead of scattering them across a bento
// grid. Collapsible: the header caret folds the group away so a long page
// discloses in sections. The card owns no control; SettingsSheet fills it with
// SettingRows.
Item {
    id: card

    property string title: ""
    property bool preserveTitleCase: false
    property string kana: ""          // optional section seal, Latin + JP side by side
    property bool collapsible: true
    property bool expanded: true
    // What a folded card is hiding, said in the header. A collapsed group with
    // no trace of what is inside reads as an empty card, not a drawer.
    property string summary: ""

    default property alias content: body.data

    readonly property int headerH: Tokens.cards ? Tokens.px(36) : 46
    // the card look writes a group's name in sentence case ("Dock", not "DOCK")
    readonly property string shownTitle: (Tokens.cards && !preserveTitleCase && title.length)
        ? title.charAt(0).toUpperCase() + title.slice(1).toLowerCase() : title
    implicitHeight: headerH + bodyWrap.height
    height: implicitHeight

    // the sheet frame: flat, a hairline, no shadow -- the Hub is print.
    Rectangle {
        anchors.fill: parent
        radius: Tokens.radius
        color: "transparent"
        border.width: Tokens.cards ? 0 : Tokens.border
        border.color: Tokens.line
    }

    // header: the reference sheet's label vocabulary (a // lead, the tracked
    // title, its seal) plus the collapse caret on the right.
    Item {
        id: header
        anchors { left: parent.left; right: parent.right; top: parent.top }
        height: card.headerH

        Row {
            anchors { left: parent.left; leftMargin: Tokens.cards ? Tokens.s1 : Tokens.s4; verticalCenter: parent.verticalCenter }
            spacing: Tokens.s2
            Text {
                text: card.shownTitle
                color: Tokens.cards ? Tokens.inkMuted : Tokens.inkDim
                font.family: Tokens.ui; font.pixelSize: Tokens.cards ? Tokens.fSmall : Tokens.fBody
                font.weight: Tokens.cards ? Font.DemiBold : Font.Medium
                font.letterSpacing: Tokens.cards ? 0 : Tokens.trackLabel
                anchors.verticalCenter: parent.verticalCenter
            }
            Text {
                visible: card.kana !== ""
                text: card.kana
                color: Tokens.inkFaint
                font.family: Tokens.jp; font.pixelSize: 12
                anchors.verticalCenter: parent.verticalCenter
            }
        }

        Text {
            id: folded
            visible: !card.expanded && card.summary !== ""
            anchors { right: caret.left; rightMargin: Tokens.s3; verticalCenter: parent.verticalCenter }
            text: card.summary
            color: Tokens.inkFaint
            font.family: Tokens.mono; font.pixelSize: Tokens.fTiny
            font.letterSpacing: Tokens.trackMark
        }

        Text {
            id: caret
            visible: card.collapsible
            anchors { right: parent.right; rightMargin: Tokens.cards ? Tokens.s2 : Tokens.s4; verticalCenter: parent.verticalCenter }
            text: "\u25b8"
            color: hh.hovered ? (tap.pressed ? Tokens.ink : Tokens.inkDim)
                : (card.expanded ? Tokens.inkFaint : Tokens.inkDim)
            font.family: Tokens.ui; font.pixelSize: 10
            rotation: card.expanded ? 90 : 0
            Behavior on rotation { NumberAnimation { duration: Tokens.snap; easing.type: Tokens.easeSnap } }
            Behavior on color { ColorAnimation { duration: Tokens.snap } }
        }

        // the rule that closes the header, seen only while the group is open.
        Rectangle {
            anchors { left: parent.left; right: parent.right; bottom: parent.bottom }
            anchors.leftMargin: Tokens.s4; anchors.rightMargin: Tokens.s4
            height: 1
            color: Tokens.lineSoft
            visible: !Tokens.cards
            opacity: card.expanded ? 1 : 0
            Behavior on opacity { NumberAnimation { duration: Tokens.snap } }
        }

        HoverHandler { id: hh; enabled: card.collapsible; cursorShape: Qt.PointingHandCursor }
        TapHandler { id: tap; enabled: card.collapsible; onTapped: card.expanded = !card.expanded }
    }

    // body: the rows, clipped so a collapsed group cannot be clicked and a
    // fold animates the height rather than snapping.
    Item {
        id: bodyWrap
        anchors { left: parent.left; right: parent.right; top: header.bottom }
        height: card.expanded ? body.implicitHeight : 0
        clip: true
        enabled: card.expanded
        opacity: card.expanded ? 1 : 0
        Behavior on height { NumberAnimation { duration: Tokens.swap; easing.type: Tokens.ease } }
        Behavior on opacity { NumberAnimation { duration: Tokens.flap; easing.type: Tokens.ease } }

        Column {
            id: body
            anchors { left: parent.left; right: parent.right; top: parent.top }
            spacing: Tokens.cards ? Tokens.px(6) : 0
        }
    }
}
