pragma Singleton

import QtQuick
import Quickshell
import Quickshell.Io
import Quickshell.Services.UPower

// Power profile state and cycling backed by `toren power profile` (via toren-sysd),
// avoiding dependency on power-profiles-daemon while exposing PowerProfile enums.
Singleton {
    id: root

    property int profile: PowerProfile.Balanced
    property bool hasPerformanceProfile: true
    property int _pendingProfile: -1

    function refresh() {
        if (!readProc.running)
            readProc.running = true;
    }

    function _nameForProfile(p) {
        switch (p) {
        case PowerProfile.PowerSaver:
            return "battery";
        case PowerProfile.Performance:
            return "performance";
        default:
            return "balanced";
        }
    }

    function _profileFromName(name) {
        const s = String(name || "").trim().toLowerCase();
        if (s === "battery" || s === "powersave" || s === "power-saver" || s === "quiet" || s === "low-power")
            return PowerProfile.PowerSaver;
        if (s === "performance")
            return PowerProfile.Performance;
        return PowerProfile.Balanced;
    }

    function setProfile(nextProfile) {
        root.profile = nextProfile;
        if (setProc.running) {
            root._pendingProfile = nextProfile;
            return;
        }
        root._pendingProfile = -1;
        setProc.targetProfile = nextProfile;
        setProc.command = ["toren", "power", "profile", root._nameForProfile(nextProfile)];
        setProc.running = true;
    }

    function cycle() {
        if (root.hasPerformanceProfile) {
            switch (root.profile) {
            case PowerProfile.PowerSaver:
                root.setProfile(PowerProfile.Balanced);
                return;
            case PowerProfile.Balanced:
                root.setProfile(PowerProfile.Performance);
                return;
            case PowerProfile.Performance:
                root.setProfile(PowerProfile.PowerSaver);
                return;
            }
        }
        root.setProfile(root.profile === PowerProfile.Balanced ? PowerProfile.PowerSaver : PowerProfile.Balanced);
    }

    Component.onCompleted: {
        capsProc.running = true;
        refresh();
    }

    Process {
        id: capsProc
        command: [
            "sh", "-c",
            "cat /sys/firmware/acpi/platform_profile_choices /sys/devices/system/cpu/cpu0/cpufreq/energy_performance_available_preferences 2>/dev/null || true"
        ]
        stdout: StdioCollector {
            onStreamFinished: {
                const text = this.text.trim();
                if (text.length > 0)
                    root.hasPerformanceProfile = text.split(/\s+/).includes("performance");
            }
        }
    }

    Process {
        id: readProc
        command: ["toren", "power", "profile"]
        stdout: StdioCollector {
            onStreamFinished: {
                const s = this.text.trim();
                if (s.length > 0 && !setProc.running && root._pendingProfile < 0)
                    root.profile = root._profileFromName(s);
            }
        }
    }

    Process {
        id: setProc
        property int targetProfile: PowerProfile.Balanced
        onExited: function(exitCode) {
            if (root._pendingProfile >= 0) {
                const next = root._pendingProfile;
                root._pendingProfile = -1;
                root.setProfile(next);
                return;
            }
            if (exitCode !== 0) {
                PowerProfiles.profile = targetProfile;
            }
            root.refresh();
        }
    }

    Timer {
        interval: 15000
        repeat: true
        running: true
        onTriggered: {
            if (!setProc.running)
                root.refresh();
        }
    }
}
