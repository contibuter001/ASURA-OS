pragma Singleton
import Quickshell
import Quickshell.Io
import qs.services
import qs.modules.common

Singleton {
    id: root

    property bool canHibernate: false

    Process {
        id: hibernateReadyProc
        running: true
        command: ["sh", "-c", "[ -r /run/toren/hibernate.ready ] && cat /run/toren/hibernate.ready || true"]
        stdout: StdioCollector {
            onStreamFinished: {
                const v = this.text.trim();
                root.canHibernate = (v === "1" || v === "ready");
            }
        }
    }


    function closeAllWindows() {
        (HyprlandData.windowList || []).map(w => w.pid).forEach(pid => {
            if (pid)
                Quickshell.execDetached(["kill", String(pid)]);
        });
    }

    function changePassword() {
        Quickshell.execDetached(["bash", "-c", `${Config.options.apps.changePassword}`]);
    }

    function lock() {
        Quickshell.execDetached(["bash", "-c", "toren-shell lock || loginctl lock-session"]);
    }

    function suspend() {
        Quickshell.execDetached(["bash", "-c", "loginctl suspend || systemctl suspend"]);
    }

    function logout() {
        closeAllWindows();
        Quickshell.execDetached(["bash", "-c", "hyprctl dispatch exit || pkill -i Hyprland"]);
    }

    function launchTaskManager() {
        Quickshell.execDetached(["bash", "-c", `${Config.options.apps.taskManager}`]);
    }

    function hibernate() {
        Quickshell.execDetached(["bash", "-c", `loginctl hibernate || systemctl hibernate`]);
    }

    function poweroff() {
        closeAllWindows();
        Quickshell.execDetached(["bash", "-c", `loginctl poweroff || systemctl poweroff`]);
    }

    function reboot() {
        closeAllWindows();
        Quickshell.execDetached(["bash", "-c", `loginctl reboot || reboot`]);
    }

    function rebootToFirmware() {
        closeAllWindows();
        Quickshell.execDetached(["bash", "-c", `loginctl reboot --firmware-setup || systemctl reboot --firmware-setup`]);
    }
}
