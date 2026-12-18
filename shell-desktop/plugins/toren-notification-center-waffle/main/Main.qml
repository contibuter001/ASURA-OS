import QtQuick
import qs.PluginKit

// Built-in desktop-piece wrapper. The desktop host loads the real piece; this
// manifest entry point is the stable contract for a cloned copy.
Item {
    id: main
    property var pluginApi
    property string piece: "toren-notification-center-waffle"
}
