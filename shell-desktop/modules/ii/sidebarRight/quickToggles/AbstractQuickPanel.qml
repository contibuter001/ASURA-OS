import QtQuick
import QtQuick.Effects
import qs.modules.common

Rectangle {
    id: root

    // A raised card: 12px corners and two-stop elevation (a tight contact
    // shadow under a soft ambient one), as the design system asks; one shadow
    // reads as a flat sticker. The hairline keeps the edge on a light wallpaper.
    radius: 12
    color: Appearance.colors.colLayer1
    border.width: 1
    border.color: Appearance.colors.colOutlineVariant

    RectangularShadow { // ambient
        z: -1
        anchors.fill: parent
        radius: root.radius
        blur: 24
        spread: 0
        offset: Qt.vector2d(0, 8)
        color: Qt.rgba(0, 0, 0, 0.18)
        cached: true
    }
    RectangularShadow { // contact
        z: -1
        anchors.fill: parent
        radius: root.radius
        blur: 4
        spread: 0
        offset: Qt.vector2d(0, 1)
        color: Qt.rgba(0, 0, 0, 0.22)
        cached: true
    }

    signal openAudioOutputDialog()
    signal openAudioInputDialog()
    signal openBluetoothDialog()
    signal openNightLightDialog()
    signal openWifiDialog()
}
