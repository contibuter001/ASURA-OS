import QtQuick

// Versioned interface for the slot:notifications host. Plugins import only this kit; the host
// supplies s, active, density and widthBudget, and pluginApi carries the
// plugin's own API.
Item {
    id: root
    property real s: 1
    property bool active: false
    property real widthBudget: 0
    property string density: ""
    property var pluginApi: null
    property string interfaceId: "slot:notifications@1.0"
    property string interfaceVersion: "1.0"
    signal pluginActivated()
}
