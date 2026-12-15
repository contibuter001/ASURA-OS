pragma ComponentBehavior: Bound

// The greetd-side half of Toren's login screen.
//
// greetd starts `session/toren-greeter`, which puts a kiosk Weston on the
// display and runs Quickshell on this file. greetd puts its socket in
// GREETD_SOCK; the socket speaks length-prefixed JSON, which QML cannot frame,
// so `toren greeter ipc` is a transparent line-JSON bridge in front of it and
// this file speaks the documented greetd messages itself.
//
// The surface is Main.qml. It is plain QtQuick and knows nothing about any of
// this, which is what lets qmltestrunner drive it (theme_test.qml). All the
// state that survives more than one output lives here, not in a surface.

import QtQuick
import Quickshell
import Quickshell.Io

ShellRoot {
    id: root

    readonly property bool testMode: (Quickshell.env("TOREN_GREETER_TEST") || "") === "1"
    readonly property string greetdSock: Quickshell.env("GREETD_SOCK") || ""
    readonly property string torenBin: Quickshell.env("TOREN_BIN") || "/usr/bin/toren"
    // session/toren-greeter exports the administrator's choice as a path; a
    // hand-started surface falls back to the picture the package ships. Image
    // wants a URL, and a path that already is one passes through.
    readonly property string wallpaper: {
        var path = Quickshell.env("TOREN_GREETER_WALLPAPER") || "/usr/share/toren/backgrounds/eva-berserk.jpg"
        return path.indexOf("file://") === 0 ? path : "file://" + path
    }

    property var users: []
    property var sessions: []
    property string lastUser: ""
    property int selectedSession: 0

    property string phase: "idle" // idle, auth, starting
    property string statusText: ""
    property bool failed: false
    property int resetToken: 0

    property string pendingUser: ""
    property string pendingPassword: ""
    property bool passwordSent: false
    property string powerAction: ""
    property int chargePercent: -1
    property string chargeStatus: ""
    // Reboot and poweroff are always available to logind; suspend is only
    // offered when the kernel has a suspend state to enter.
    property bool canSuspend: false
    readonly property bool canReboot: true
    readonly property bool canPowerOff: true

    function fail(text) {
        phase = "idle"
        failed = true
        statusText = text
        resetToken += 1
    }

    function notice(text) {
        failed = false
        statusText = text
    }

    function send(message) {
        if (!ipc.running) {
            fail(qsTr("The login service is not running."))
            return false
        }
        ipc.write(JSON.stringify(message) + "\n")
        return true
    }

    function login(user, password) {
        if (testMode) {
            notice(qsTr("Test mode: nothing was sent"))
            return
        }
        if (greetdSock === "") {
            fail(qsTr("This machine is not running under greetd."))
            return
        }
        pendingUser = user
        pendingPassword = password
        passwordSent = false
        phase = "auth"
        failed = false
        statusText = qsTr("Signing in…")
        // Survives this process: the greeter exits the moment the session
        // starts, so the account is remembered by a detached helper.
        Quickshell.execDetached([root.torenBin, "greeter", "remember", user])
        send({ type: "create_session", username: user })
    }

    function startSession() {
        var s = sessions[selectedSession]
        if (!s || !s.argv || s.argv.length === 0) {
            fail(qsTr("No desktop session is installed"))
            return
        }
        // greetd's StartSession takes argv, not a shell string, and runs it
        // through /bin/sh itself. The entry point sets the desktop names.
        phase = "starting"
        statusText = qsTr("Signing in…")
        send({
            type: "start_session",
            cmd: s.argv,
            env: [
                "XDG_SESSION_TYPE=wayland",
                "XDG_CURRENT_DESKTOP=ASURA",
                "XDG_SESSION_DESKTOP=toren",
                "DESKTOP_SESSION=toren"
            ]
        })
    }

    function handleIpc(line) {
        var message
        try {
            message = JSON.parse(line)
        } catch (e) {
            return
        }
        if (!message || message.type === "ready")
            return

        if (message.type === "auth_message") {
            var kind = message.auth_message_type || "info"
            var text = message.auth_message || ""
            if (kind === "secret" || kind === "visible") {
                if (!passwordSent) {
                    passwordSent = true
                    // A question, always answered with the password typed in.
                    send({ type: "post_auth_message_response", response: pendingPassword })
                } else {
                    // A second question means this login needs more than the
                    // password field offers (an OTP, a token). Start over.
                    send({ type: "cancel_session" })
                    fail(text || qsTr("This account needs another authentication step"))
                }
                return
            }
            // info and error are not questions, but the protocol still wants an
            // answer before it sends the next message. An explicit null is the
            // response agreety sends, and serializes even when there is none.
            if (kind === "error") {
                failed = true
                statusText = text || qsTr("Authentication failed")
            } else {
                notice(text)
            }
            send({ type: "post_auth_message_response", response: null })
            return
        }

        if (message.type === "success") {
            if (phase === "auth")
                startSession()
            return
        }

        if (message.type === "error") {
            // The session configuration is over; drop it so the next attempt
            // starts clean. greetd accepts a cancel with nothing to cancel.
            send({ type: "cancel_session" })
            var failure = message.description || qsTr("Login failed")
            if (String(message.error_type || "") === "auth_error")
                failure = qsTr("Incorrect password")
            fail(failure)
        }
    }

    function power(action) {
        if (testMode) {
            notice(qsTr("Test mode: nothing was sent"))
            return
        }
        root.powerAction = action === "poweroff" ? "poweroff" : action
        powerProc.command = ["sudo", "-n", "loginctl", root.powerAction]
        powerProc.running = true
    }

    // The menu is drawn from these two lists. Both come from the Go tool
    // because the account filter, the desktop-file parser and the avatar
    // lookup are the parts worth testing without a display.
    Process {
        id: usersProc
        command: [root.torenBin, "greeter", "users"]
        running: true
        stdout: StdioCollector {
            onStreamFinished: {
                try {
                    var result = JSON.parse(text)
                    // Before the list: the surface picks the remembered
                    // account when the users arrive.
                    root.lastUser = result.last || ""
                    root.users = result.users || []
                } catch (e) {
                    root.users = []
                    root.fail(qsTr("Could not read the accounts on this machine."))
                }
            }
        }
        stderr: StdioCollector { id: usersErr }
    }

    Process {
        id: sessionsProc
        command: [root.torenBin, "greeter", "sessions"]
        running: true
        stdout: StdioCollector {
            onStreamFinished: {
                try {
                    root.sessions = JSON.parse(text) || []
                    root.selectedSession = 0
                } catch (e) {
                    root.sessions = []
                }
            }
        }
        stderr: StdioCollector { id: sessionsErr }
    }

    Process {
        id: ipc
        // In test mode there is no daemon to talk to, and starting a bridge
        // that immediately reports a missing socket would only add noise.
        command: [root.torenBin, "greeter", "ipc"]
        running: !root.testMode && root.greetdSock !== ""
        stdinEnabled: true
        stdout: SplitParser { onRead: line => root.handleIpc(line) }
        stderr: SplitParser { onRead: line => console.warn("toren-greeter: " + line) }
        onExited: function (code) {
            // A started session ends this greeter on purpose. Anything else is
            // a daemon that went away and left nobody able to log in.
            if (root.phase !== "starting")
                root.fail(qsTr("The login service stopped."))
        }
    }

    Process {
        id: powerProc
        onExited: function (code) {
            if (code !== 0)
                root.fail(qsTr("Could not %1.").arg(root.powerAction))
        }
    }

    // One read for every candidate battery, so the surface never touches
    // sysfs itself and a refused read simply leaves the indicator hidden.
    Process {
        id: batteryProc
        command: ["sh", "-c", "for n in BAT0 BAT1 BAT2 BATT CMB0 battery; do c=/sys/class/power_supply/$n/capacity; if [ -r \"$c\" ]; then cat \"$c\"; cat /sys/class/power_supply/$n/status 2>/dev/null; exit 0; fi; done; exit 1"]
        stdout: StdioCollector {
            onStreamFinished: {
                var lines = (text || "").split("\n")
                var percent = parseInt(lines[0], 10)
                if (isNaN(percent)) {
                    root.chargePercent = -1
                    root.chargeStatus = ""
                } else {
                    root.chargePercent = Math.max(0, Math.min(100, percent))
                    root.chargeStatus = (lines[1] || "").trim()
                }
            }
        }
    }

    Timer {
        interval: 15000
        running: true
        repeat: true
        triggeredOnStart: true
        onTriggered: batteryProc.running = true
    }

    // `/sys/power/state` lists what the kernel can enter ("freeze mem disk" on
    // a laptop). Without one, logind refuses suspend, so the button is hidden
    // rather than left to print an error.
    Process {
        id: suspendProc
        command: ["cat", "/sys/power/state"]
        running: true
        stdout: StdioCollector {
            onStreamFinished: root.canSuspend = /\b(mem|freeze)\b/.test(text || "")
        }
    }

    // `toren greeter test` shows this inside the user's session. A preview that
    // forgot to close would cover the desktop until a reboot, so it closes
    // itself even if nobody presses Escape.
    Timer {
        interval: 60000
        running: root.testMode
        onTriggered: Qt.quit()
    }

    Variants {
        model: Quickshell.screens
        delegate: Component {
            FloatingWindow {
                id: win
                required property var modelData

                screen: modelData
                title: "Toren"
                color: "#07080c"
                implicitWidth: modelData ? modelData.width : 1280
                implicitHeight: modelData ? modelData.height : 800
                onClosed: Qt.quit()

                Main {
                    anchors.fill: parent
                    wallpaper: root.wallpaper
                    users: root.users
                    sessions: root.sessions
                    selectedSession: root.selectedSession
                    rememberedUser: root.lastUser
                    testMode: root.testMode
                    busy: root.phase === "auth" || root.phase === "starting"
                    message: root.statusText
                    failed: root.failed
                    resetToken: root.resetToken
                    chargePercent: root.chargePercent
                    chargeStatus: root.chargeStatus
                    canSuspend: root.canSuspend
                    canReboot: root.canReboot
                    canPowerOff: root.canPowerOff
                    onLoginRequested: function (user, password) { root.login(user, password) }
                    onSessionSelected: function (index) { root.selectedSession = index }
                    onPowerRequested: function (action) { root.power(action) }
                    onPasswordEdited: {
                        if (root.failed) {
                            root.failed = false
                            root.statusText = ""
                        }
                    }
                }
            }
        }
    }
}
