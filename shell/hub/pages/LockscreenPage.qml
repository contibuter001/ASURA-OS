pragma ComponentBehavior: Bound

import QtQuick
import Quickshell
import Quickshell.Io
import QtQuick.Dialogs
import qs.Ui
import qs.Ui.Singletons

// Lockscreen settings page.
// The default desktop draws its own lock surface (or hyprlock, if chosen) and
// authenticates through PAM; hypridle is the inactivity clock. Idle timeouts
// live in org.toren.desktop. The wallpaper choice is a desktop-shell key, so
// this page points at the page that owns it instead of writing it twice.
Item {
    id: pg

    property var hub
    readonly property bool fullBleed: true

    // Missing-components probe: names of absent binaries, or idle-off.
    // The daemon owns which engine locks, so the button only needs the client.
    property var missing: []
    readonly property bool canLock: pg.missing.indexOf("toren-shell") < 0
    readonly property bool idleRunning: pg.missing.indexOf("idle-off") < 0 && pg.missing.indexOf("hypridle") < 0

    // Stored idle seconds
    property int lockSeconds: 300
    property int dimSeconds: 0
    property int blankSeconds: 0
    property int saverSeconds: 300
    property int suspendSeconds: 0

    readonly property var lockOptions: ["Never", "1m", "2m", "5m", "10m", "15m", "30m"]
    readonly property var lockValues: [0, 60, 120, 300, 600, 900, 1800]

    readonly property var dimOptions: ["Never", "1m", "2m", "5m"]
    readonly property var dimValues: [0, 60, 120, 300]

    readonly property var blankOptions: ["Never", "2m", "5m", "10m", "15m"]
    readonly property var blankValues: [0, 120, 300, 600, 900]

    readonly property var saverOptions: ["Never", "2m", "5m", "10m", "15m"]
    readonly property var saverValues: [0, 120, 300, 600, 900]

    readonly property var suspendOptions: ["Never", "15m", "30m", "1h", "2h"]
    readonly property var suspendValues: [0, 900, 1800, 3600, 7200]

    // A stored value that is not one of the choices (set from a terminal, say)
    // is shown as its own choice, never as the first one: "45s" read back as
    // "Never" while the screen locked every 45 seconds.
    function secondsLabel(val) {
        if (val % 3600 === 0) return (val / 3600) + "h";
        if (val % 60 === 0) return (val / 60) + "m";
        return val + "s";
    }
    function valueToOption(val, vals, opts) {
        var idx = vals.indexOf(val);
        if (idx >= 0) return opts[idx];
        return val > 0 ? pg.secondsLabel(val) : opts[0];
    }
    function optionsWith(val, vals, opts) {
        return (vals.indexOf(val) >= 0 || !(val > 0)) ? opts : opts.concat([pg.secondsLabel(val)]);
    }

    function optionToValue(opt, opts, vals) {
        var idx = opts.indexOf(opt);
        return idx >= 0 ? vals[idx] : -1; // -1: the extra "as stored" choice
    }

    // Saves the timeout, then has toren-idle restart hypridle with it. Nothing
    // ran `toren-idle apply` before, so a change waited for the next login.
    function setIdleKey(key, seconds) {
        setProc.command = ["sh", "-c", "gsettings set org.toren.desktop " + key + " " + seconds + " 2>/dev/null || toren config set org.toren.desktop." + key + " " + seconds + " 2>/dev/null || true; "
            + "[ -x /usr/share/toren/session/toren-idle ] && /usr/share/toren/session/toren-idle apply 2>/dev/null || true"];
        setProc.running = true;
    }

    Process {
        id: probeProc
        running: true
        command: ["sh", "-c",
            "command -v toren-shell >/dev/null || echo toren-shell; "
            + "command -v hypridle >/dev/null || echo hypridle; "
            + "pgrep -x hypridle >/dev/null 2>&1 || echo idle-off"]
        stdout: StdioCollector {
            onStreamFinished: pg.missing = text.trim().split("\n").filter(s => s !== "")
        }
    }

    Process {
        id: readSettingsProc
        running: true
        command: ["sh", "-c",
            "printf '%s\\n' "
            + "\"$(gsettings get org.toren.desktop idle-lock-seconds 2>/dev/null || echo 300)\" "
            + "\"$(gsettings get org.toren.desktop idle-dim-seconds 2>/dev/null || echo 0)\" "
            + "\"$(gsettings get org.toren.desktop idle-blank-seconds 2>/dev/null || echo 0)\" "
            + "\"$(gsettings get org.toren.desktop idle-screensaver-seconds 2>/dev/null || echo 300)\" "
            + "\"$(gsettings get org.toren.desktop idle-suspend-seconds 2>/dev/null || echo 0)\""]
        stdout: StdioCollector {
            onStreamFinished: {
                var lines = text.trim().split("\n");
                if (lines.length >= 3) {
                    pg.lockSeconds = parseInt(lines[0]) || 0;
                    pg.dimSeconds = parseInt(lines[1]) || 0;
                    pg.blankSeconds = parseInt(lines[2]) || 0;
                }
                // gsettings prints "int32 300"; parseInt reads past the type
                if (lines.length >= 5) {
                    pg.saverSeconds = parseInt(lines[3].replace(/^\D+/, "")) || 0;
                    pg.suspendSeconds = parseInt(lines[4].replace(/^\D+/, "")) || 0;
                }
            }
        }
    }

    Process {
        id: setProc
    }

    // The login screen runs before any account is authenticated, so its
    // picture is a system-wide copy rather than a per-user setting. These
    // commands write /etc and /var/lib and therefore go through pkexec; the
    // report underneath is the same command reading what is installed.
    property string greeterStatus: I18n.tr("Reading the login wallpaper…")

    Process {
        id: greeterStatusProc
        running: true
        command: ["toren", "greeter", "wallpaper", "show"]
        stdout: StdioCollector {
            onStreamFinished: {
                var lines = text.trim().split("\n").filter(s => s !== "");
                pg.greeterStatus = lines.length > 0 ? lines.join("  ") : I18n.tr("Follows the desktop wallpaper.");
            }
        }
    }

    Process {
        id: greeterActionProc
        property bool failed: false
        stderr: StdioCollector {
            onStreamFinished: {
                if (text.trim() !== "") {
                    greeterActionProc.failed = true;
                    pg.greeterStatus = text.trim().split("\n")[0];
                }
            }
        }
        onExited: {
            if (!failed)
                greeterStatusProc.running = true;
            failed = false;
        }
    }

    function greeterAction(what) {
        if (what === "sync") {
            greeterActionProc.command = ["pkexec", "toren", "greeter", "wallpaper", "sync"];
        } else if (what === "default") {
            greeterActionProc.command = ["pkexec", "toren", "greeter", "wallpaper", "default"];
        } else {
            picker.target = "login";
            picker.open();
            return;
        }
        greeterActionProc.running = true;
    }

    // Security keys (FIDO2): `toren passkey` records keys and edits PAM. Adding
    // a key waits for a touch and editing PAM asks for your password, so the
    // actions run in a terminal; the status is re-read while it is open.
    property var passkey: ({ installed: false, keys: [], sudo: false, polkit: false, login: false, lock: false })
    property bool passkeyRead: false
    property int passkeyWatch: 0
    readonly property int passkeyCount: (pg.passkey.keys || []).length
    readonly property bool passkeyOn: pg.passkey.sudo || pg.passkey.polkit || pg.passkey.login

    function passkeySummary() {
        if (!pg.passkeyRead)
            return I18n.tr("Reading security keys…");
        if (pg.passkeyCount === 0)
            return I18n.tr("Unlock with a YubiKey or any FIDO2 security key instead of typing your password. Plug one in and add it. Your password always keeps working.");
        var where = [];
        if (pg.passkey.lock) where.push(I18n.tr("lock screen"));
        if (pg.passkey.sudo) where.push(I18n.tr("sudo"));
        if (pg.passkey.polkit) where.push(I18n.tr("admin prompts"));
        if (pg.passkey.login) where.push(I18n.tr("login screen"));
        var n = pg.passkeyCount === 1 ? I18n.tr("1 key added") : I18n.tr("%1 keys added").arg(pg.passkeyCount);
        return where.length ? I18n.tr("%1. Works on the %2.").arg(n).arg(where.join(", ")) : I18n.tr("%1. Turned off.").arg(n);
    }

    function passkeyRun(args) {
        Spawn.run(["toren-app", "terminal", "--", "sh", "-c",
            "toren passkey " + args + "; echo; printf 'Press enter to close '; read -r _"]);
        pg.passkeyWatch = 60;
        passkeyPoll.restart();
    }

    Process {
        id: passkeyProc
        running: true
        command: ["toren", "passkey", "status", "--json"]
        stdout: StdioCollector {
            onStreamFinished: {
                try {
                    var d = JSON.parse(text);
                    if (d && typeof d === "object") pg.passkey = d;
                } catch (e) {}
                pg.passkeyRead = true;
            }
        }
    }

    Timer {
        id: passkeyPoll
        interval: 3000
        repeat: true
        onTriggered: {
            if (--pg.passkeyWatch <= 0) stop();
            passkeyProc.running = true;
        }
    }

    // The lock screen's own picture: lock.wallpaper in the desktop's config
    // (the file the Desktop page writes, read by the lock at every lock).
    readonly property string desktopCfgPath: (Quickshell.env("XDG_CONFIG_HOME") || (Quickshell.env("HOME") + "/.config")) + "/toren/desktop/config.json"
    property string lockMode: "desktop"
    property string lockPath: ""
    function readLockWallpaper() {
        try {
            var d = JSON.parse(desktopCfg.text() || "{}") || {};
            var w = (d.lock && d.lock.wallpaper) ? d.lock.wallpaper : {};
            pg.lockMode = w.mode === "custom" ? "custom" : "desktop";
            pg.lockPath = typeof w.path === "string" ? w.path : "";
        } catch (e) {}
    }
    function setLockWallpaper(mode, path) {
        var d = {};
        try { d = JSON.parse(desktopCfg.text() || "{}") || {}; } catch (e) { d = {}; }
        if (typeof d !== "object" || Array.isArray(d)) d = {};
        if (!d.lock || typeof d.lock !== "object") d.lock = {};
        if (!d.lock.wallpaper || typeof d.lock.wallpaper !== "object") d.lock.wallpaper = {};
        d.lock.wallpaper.mode = mode;
        if (path !== undefined) d.lock.wallpaper.path = path;
        Quickshell.execDetached(["mkdir", "-p", pg.desktopCfgPath.replace(/\/[^/]*$/, "")]);
        desktopCfg.setText(JSON.stringify(d, null, 2) + "\n");
        pg.lockMode = mode;
        if (path !== undefined) pg.lockPath = path;
    }
    FileView {
        id: desktopCfg
        path: pg.desktopCfgPath
        blockLoading: true
        watchChanges: true
        printErrors: false
        onFileChanged: reload()
        onLoaded: pg.readLockWallpaper()
    }

    // One picture picker for both Choose buttons; `target` says which one asked.
    FileDialog {
        id: picker
        property string target: "lock"
        title: picker.target === "lock" ? I18n.tr("Lock screen wallpaper") : I18n.tr("Login wallpaper")
        nameFilters: [I18n.tr("Pictures") + " (*.png *.jpg *.jpeg *.webp *.gif *.bmp)"]
        currentFolder: "file://" + (Quickshell.env("HOME") || "/") + "/Pictures"
        onAccepted: {
            var p = decodeURIComponent(String(picker.selectedFile).replace(/^file:\/\//, ""));
            if (p === "") return;
            if (picker.target === "lock") {
                pg.setLockWallpaper("custom", p);
            } else {
                greeterActionProc.command = ["pkexec", "toren", "greeter", "wallpaper", "set", p];
                greeterActionProc.running = true;
            }
        }
    }

    Flickable {
        anchors.fill: parent
        contentWidth: width
        contentHeight: contentCol.implicitHeight + Tokens.s8 * 2
        clip: true

        Column {
            id: contentCol
            x: Tokens.s6
            y: Tokens.s6
            width: Math.min(pg.width - Tokens.s6 * 2, 720)
            spacing: Tokens.s4

            Text {
                text: I18n.tr("Lockscreen")
                color: Tokens.ink
                font.family: Tokens.display
                font.pixelSize: Tokens.fTitle
            }

            Text {
                width: parent.width
                wrapMode: Text.WordWrap
                text: I18n.tr("Toren Lock draws the lock screen and checks your password, or your security key, with PAM. hypridle watches for inactivity and runs the steps below, and a change applies at once. The lock picture follows the desktop wallpaper unless you pin one.")
                color: Tokens.inkMuted
                font.family: Tokens.ui
                font.pixelSize: Tokens.fBody
            }

            SettingCard {
                width: parent.width
                title: I18n.tr("WALLPAPER")

                SettingRow {
                    anchors.left: parent.left
                    anchors.right: parent.right
                    label: I18n.tr("Lock screen wallpaper")
                    desc: pg.lockMode === "custom" && pg.lockPath !== ""
                        ? I18n.tr("Pinned: %1").arg(pg.lockPath.split("/").pop())
                        : I18n.tr("Follows the desktop wallpaper. Videos use their still frame, never the moving picture.")
                    controlWidth: 240

                    Row {
                        anchors.right: parent.right
                        anchors.verticalCenter: parent.verticalCenter
                        spacing: Tokens.s2
                        Btn {
                            text: I18n.tr("MATCH DESKTOP")
                            armed: pg.lockMode === "custom"
                            onAct: pg.setLockWallpaper("desktop")
                        }
                        Btn {
                            text: I18n.tr("CHOOSE")
                            onAct: { picker.target = "lock"; picker.open(); }
                        }
                    }
                }
            }

            SettingCard {
                width: parent.width
                title: I18n.tr("LOGIN SCREEN")

                SettingRow {
                    anchors.left: parent.left
                    anchors.right: parent.right
                    block: true
                    label: I18n.tr("Login wallpaper")
                    desc: pg.greeterStatus
                }

                SettingRow {
                    anchors.left: parent.left
                    anchors.right: parent.right
                    divider: true
                    label: I18n.tr("Match the desktop")
                    desc: I18n.tr("Copies your current wallpaper, with a still frame in place of a video, and keeps following the desktop of the last account used. Applies to every account.")
                    controlWidth: 150

                    Btn {
                        anchors.right: parent.right
                        anchors.verticalCenter: parent.verticalCenter
                        text: I18n.tr("MATCH DESKTOP")
                        onAct: pg.greeterAction("sync")
                    }
                }

                SettingRow {
                    anchors.left: parent.left
                    anchors.right: parent.right
                    divider: true
                    label: I18n.tr("A different picture")
                    desc: I18n.tr("Pin a still of your own. Large pictures are copied once, so the login screen never reads your home directory.")
                    controlWidth: 110

                    Btn {
                        anchors.right: parent.right
                        anchors.verticalCenter: parent.verticalCenter
                        text: I18n.tr("CHOOSE")
                        onAct: pg.greeterAction("choose")
                    }
                }

                SettingRow {
                    anchors.left: parent.left
                    anchors.right: parent.right
                    divider: true
                    label: I18n.tr("The shipped picture")
                    desc: I18n.tr("Pins the wallpaper Toren ships with instead of following the desktop wallpaper.")
                    controlWidth: 110

                    Btn {
                        anchors.right: parent.right
                        anchors.verticalCenter: parent.verticalCenter
                        text: I18n.tr("RESET")
                        onAct: pg.greeterAction("default")
                    }
                }
            }

            SettingCard {
                width: parent.width
                title: I18n.tr("SESSION SECURITY")

                SettingRow {
                    anchors.left: parent.left
                    anchors.right: parent.right
                    label: I18n.tr("Lock screen now")
                    desc: pg.canLock
                        ? I18n.tr("Locks the current session immediately.")
                        : I18n.tr("toren-shell is not installed.")
                    controlWidth: 110

                    Btn {
                        anchors.right: parent.right
                        anchors.verticalCenter: parent.verticalCenter
                        text: I18n.tr("LOCK NOW")
                        armed: pg.canLock
                        onAct: Quickshell.execDetached(["toren-shell", "lock"])
                    }
                }
            }

            SettingCard {
                width: parent.width
                title: I18n.tr("SECURITY KEY")

                SettingRow {
                    anchors.left: parent.left
                    anchors.right: parent.right
                    label: I18n.tr("Security keys")
                    desc: pg.passkeySummary()
                    controlWidth: 230

                    Row {
                        anchors.right: parent.right
                        anchors.verticalCenter: parent.verticalCenter
                        spacing: Tokens.s2
                        Btn {
                            visible: pg.passkeyCount > 0
                            text: pg.passkeyOn ? I18n.tr("TURN OFF") : I18n.tr("TURN ON")
                            onAct: pg.passkeyRun(pg.passkeyOn ? "disable" : "enable")
                        }
                        Btn {
                            primary: pg.passkeyCount === 0
                            text: I18n.tr("ADD KEY")
                            onAct: pg.passkeyRun("add")
                        }
                    }
                }

                SettingRow {
                    anchors.left: parent.left
                    anchors.right: parent.right
                    divider: true
                    label: I18n.tr("Sign in with the key")
                    desc: I18n.tr("Also accept the key on the login screen. Signing in with the key alone leaves the login keyring locked until you type your password once.")
                    controlWidth: 110

                    Btn {
                        anchors.right: parent.right
                        anchors.verticalCenter: parent.verticalCenter
                        armed: pg.passkeyCount > 0 && pg.passkeyOn
                        text: pg.passkey.login ? I18n.tr("STOP") : I18n.tr("ALLOW")
                        onAct: pg.passkeyRun(pg.passkey.login ? "disable --login" : "enable --login")
                    }
                }

                SettingRow {
                    anchors.left: parent.left
                    anchors.right: parent.right
                    divider: true
                    label: I18n.tr("Forget my keys")
                    desc: I18n.tr("Removes every key you added and stops asking for one. Lost a key? Do this, then add the ones you still have.")
                    controlWidth: 110

                    Btn {
                        anchors.right: parent.right
                        anchors.verticalCenter: parent.verticalCenter
                        armed: pg.passkeyCount > 0
                        text: I18n.tr("REMOVE ALL")
                        onAct: pg.passkeyRun("remove all && toren passkey disable")
                    }
                }
            }

            SettingCard {
                width: parent.width
                title: I18n.tr("IDLE TIMEOUTS")

                SettingRow {
                    anchors.left: parent.left
                    anchors.right: parent.right
                    block: true
                    label: I18n.tr("Lock session after")
                    desc: I18n.tr("Inactivity duration before the screen automatically locks.")
                    source: "org.toren.desktop.idle-lock-seconds"

                    Seg {
                        anchors.left: parent.left
                        anchors.right: parent.right
                        anchors.verticalCenter: parent.verticalCenter
                        options: pg.optionsWith(pg.lockSeconds, pg.lockValues, pg.lockOptions)
                        current: pg.valueToOption(pg.lockSeconds, pg.lockValues, pg.lockOptions)
                        onChose: opt => {
                            var sec = pg.optionToValue(opt, pg.lockOptions, pg.lockValues);
                            if (sec < 0) return;
                            pg.lockSeconds = sec;
                            pg.setIdleKey("idle-lock-seconds", sec);
                        }
                    }
                }

                SettingRow {
                    anchors.left: parent.left
                    anchors.right: parent.right
                    block: true
                    divider: true
                    label: I18n.tr("Dim display after")
                    desc: I18n.tr("Lowers display brightness before locking to reduce power consumption.")
                    source: "org.toren.desktop.idle-dim-seconds"

                    Seg {
                        anchors.left: parent.left
                        anchors.right: parent.right
                        anchors.verticalCenter: parent.verticalCenter
                        options: pg.optionsWith(pg.dimSeconds, pg.dimValues, pg.dimOptions)
                        current: pg.valueToOption(pg.dimSeconds, pg.dimValues, pg.dimOptions)
                        onChose: opt => {
                            var sec = pg.optionToValue(opt, pg.dimOptions, pg.dimValues);
                            if (sec < 0) return;
                            pg.dimSeconds = sec;
                            pg.setIdleKey("idle-dim-seconds", sec);
                        }
                    }
                }

                SettingRow {
                    anchors.left: parent.left
                    anchors.right: parent.right
                    block: true
                    divider: true
                    label: I18n.tr("Screensaver after")
                    desc: I18n.tr("Shows the screensaver after this long; any key or move ends it.")
                    source: "org.toren.desktop.idle-screensaver-seconds"

                    Seg {
                        anchors.left: parent.left
                        anchors.right: parent.right
                        anchors.verticalCenter: parent.verticalCenter
                        options: pg.optionsWith(pg.saverSeconds, pg.saverValues, pg.saverOptions)
                        current: pg.valueToOption(pg.saverSeconds, pg.saverValues, pg.saverOptions)
                        onChose: opt => {
                            var sec = pg.optionToValue(opt, pg.saverOptions, pg.saverValues);
                            if (sec < 0) return;
                            pg.saverSeconds = sec;
                            pg.setIdleKey("idle-screensaver-seconds", sec);
                        }
                    }
                }

                SettingRow {
                    anchors.left: parent.left
                    anchors.right: parent.right
                    block: true
                    divider: true
                    label: I18n.tr("Turn display off after")
                    desc: I18n.tr("Powers down displays via DPMS standby after prolonged inactivity.")
                    source: "org.toren.desktop.idle-blank-seconds"

                    Seg {
                        anchors.left: parent.left
                        anchors.right: parent.right
                        anchors.verticalCenter: parent.verticalCenter
                        options: pg.optionsWith(pg.blankSeconds, pg.blankValues, pg.blankOptions)
                        current: pg.valueToOption(pg.blankSeconds, pg.blankValues, pg.blankOptions)
                        onChose: opt => {
                            var sec = pg.optionToValue(opt, pg.blankOptions, pg.blankValues);
                            if (sec < 0) return;
                            pg.blankSeconds = sec;
                            pg.setIdleKey("idle-blank-seconds", sec);
                        }
                    }
                }

                SettingRow {
                    anchors.left: parent.left
                    anchors.right: parent.right
                    block: true
                    divider: true
                    label: I18n.tr("Suspend after")
                    desc: I18n.tr("Puts the computer to sleep after this long; it locks first. Never by default.")
                    source: "org.toren.desktop.idle-suspend-seconds"

                    Seg {
                        anchors.left: parent.left
                        anchors.right: parent.right
                        anchors.verticalCenter: parent.verticalCenter
                        options: pg.optionsWith(pg.suspendSeconds, pg.suspendValues, pg.suspendOptions)
                        current: pg.valueToOption(pg.suspendSeconds, pg.suspendValues, pg.suspendOptions)
                        onChose: opt => {
                            var sec = pg.optionToValue(opt, pg.suspendOptions, pg.suspendValues);
                            if (sec < 0) return;
                            pg.suspendSeconds = sec;
                            pg.setIdleKey("idle-suspend-seconds", sec);
                        }
                    }
                }
            }

            Text {
                width: parent.width
                wrapMode: Text.WordWrap
                visible: !pg.idleRunning
                text: I18n.tr("Note: hypridle is not currently running in the background; inactivity timeouts will not trigger until hypridle is running.")
                color: Tokens.inkMuted
                font.family: Tokens.ui
                font.pixelSize: Tokens.fMicro
            }
        }
    }
}
