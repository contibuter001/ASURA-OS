import QtQuick
import Quickshell
import qs
import qs.services
import qs.modules.common
import qs.modules.common.functions
import qs.modules.common.widgets

QuickToggleModel {
    name: Translation.tr("Screen snip")
    hasStatusText: false
    toggled: false
    icon: "screenshot_region"

    mainAction: () => {
        GlobalStates.sidebarRightOpen = false;
        delayedActionTimer.start();
    }
    Timer {
        id: delayedActionTimer
        interval: 300
        repeat: false
        onTriggered: {
            // Toren's screenshot tool, the same one the Print key opens, run
            // directly: the old `qs -p ... ipc call region screenshot` round
            // trip did nothing on Toren.
            Quickshell.execDetached(["toren-shot"]);
        }
    }

    tooltipText: Translation.tr("Screen snip")
}
