import qs.modules.common
import qs.modules.common.widgets
import qs.services
import qs.modules.common.functions
import Qt5Compat.GraphicalEffects
import QtQuick
import Quickshell.Io
import Quickshell.Widgets

IconImage {
    id: root
    property string url
    property string displayText

    property real size: 32
    property string downloadUserAgent: Config.options?.networking.userAgent ?? ""
    property string faviconDownloadPath: Directories.favicons
    // The domain comes from links in search results and AI-chat sources: keep
    // only what a host name can hold, so it is safe as a file name and a query.
    property string domainName: String((url.includes("vertexaisearch") ? displayText : StringUtils.getDomain(url)) ?? "")
        .toLowerCase().replace(/:.*$/, "").replace(/[^a-z0-9.-]/g, "").replace(/^\.+/, "")
    property string faviconUrl: `https://www.google.com/s2/favicons?domain=${encodeURIComponent(domainName)}&sz=32`
    property string fileName: `${domainName}.ico`
    property string faviconFilePath: `${faviconDownloadPath}/${fileName}`
    property string urlToLoad

    Process {
        id: faviconDownloadProcess
        running: false
        // Path, URL and user agent are arguments, never part of the script.
        command: ["bash", "-c",
            '[ -f "$1" ] || curl -s -L --proto =https --proto-redir =https -o "$1" -H "User-Agent: $3" -- "$2"',
            "bash", root.faviconFilePath, root.faviconUrl, root.downloadUserAgent]
        onExited: (exitCode, exitStatus) => {
            root.urlToLoad = root.faviconFilePath
        }
    }

    Component.onCompleted: {
        if (root.domainName.length > 0)
            faviconDownloadProcess.running = true
    }

    source: Qt.resolvedUrl(root.urlToLoad)
    implicitSize: root.size

    layer.enabled: true
    layer.effect: OpacityMask {
        maskSource: Rectangle {
            width: root.implicitSize
            height: root.implicitSize
            radius: Appearance.rounding.full
        }
    }
}