pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls
import Quickshell
import Quickshell.Io
import qs.Ui
import qs.Ui.Singletons
import "../hub" as HubUi

Rectangle {
    id: root

    color: Tokens.paper
    focus: true

    // ── wizard state ────────────────────────────────────────────────────────
    readonly property var steps: [
        { "key": "region",   "title": I18n.tr("Welcome & Region"),  "desc": I18n.tr("Connect to a network and choose your language and keyboard layout.") },
        { "key": "timezone", "title": I18n.tr("Timezone & Format"), "desc": I18n.tr("Select your timezone on the map and set your time and date formats.") },
        { "key": "storage",  "title": I18n.tr("Disk & Storage"),    "desc": I18n.tr("Select the target drive, filesystem, and optional encryption.") },
        { "key": "account",  "title": I18n.tr("Your Account"),      "desc": I18n.tr("Create your user account and name this computer.") },
        { "key": "review",   "title": I18n.tr("Review & Install"),  "desc": I18n.tr("Confirm your choices before writing to disk.") },
        { "key": "install",  "title": I18n.tr("Installing"),        "desc": I18n.tr("Installing Toren Linux onto your drive.") }
    ]
    readonly property int reviewStep: 4
    readonly property int installStep: 5
    property int step: 0

    // Region
    readonly property var locales: [
        { "code": "en_US.UTF-8", "label": "English (US)" },
        { "code": "en_GB.UTF-8", "label": "English (UK)" },
        { "code": "de_DE.UTF-8", "label": "Deutsch" },
        { "code": "fr_FR.UTF-8", "label": "Fran\u00e7ais" },
        { "code": "en_IN.UTF-8", "label": "English (India)" },
        { "code": "es_ES.UTF-8", "label": "Espa\u00f1ol" },
        { "code": "es_MX.UTF-8", "label": "Espa\u00f1ol (M\u00e9xico)" },
        { "code": "it_IT.UTF-8", "label": "Italiano" },
        { "code": "pt_BR.UTF-8", "label": "Portugu\u00eas (Brasil)" },
        { "code": "pt_PT.UTF-8", "label": "Portugu\u00eas" },
        { "code": "nl_NL.UTF-8", "label": "Nederlands" },
        { "code": "pl_PL.UTF-8", "label": "Polski" },
        { "code": "sv_SE.UTF-8", "label": "Svenska" },
        { "code": "tr_TR.UTF-8", "label": "T\u00fcrk\u00e7e" },
        { "code": "ru_RU.UTF-8", "label": "\u0420\u0443\u0441\u0441\u043a\u0438\u0439" },
        { "code": "uk_UA.UTF-8", "label": "\u0423\u043a\u0440\u0430\u0457\u043d\u0441\u044c\u043a\u0430" },
        { "code": "ja_JP.UTF-8", "label": "\u65e5\u672c\u8a9e" },
        { "code": "ko_KR.UTF-8", "label": "\ud55c\uad6d\uc5b4" },
        { "code": "zh_CN.UTF-8", "label": "\u7b80\u4f53\u4e2d\u6587" }
    ]
    // XKB layout names (what the desktop uses); the installer translates the few
    // the text console names differently.
    readonly property var keymaps: [
        { "code": "us", "label": "English (US)" }, { "code": "gb", "label": "English (UK)" },
        { "code": "in", "label": "India" }, { "code": "de", "label": "German" },
        { "code": "fr", "label": "French" }, { "code": "es", "label": "Spanish" },
        { "code": "latam", "label": "Latin American" }, { "code": "it", "label": "Italian" },
        { "code": "pt", "label": "Portuguese" }, { "code": "br", "label": "Brazilian" },
        { "code": "nl", "label": "Dutch" }, { "code": "be", "label": "Belgian" },
        { "code": "ch", "label": "Swiss" }, { "code": "se", "label": "Swedish" },
        { "code": "no", "label": "Norwegian" }, { "code": "dk", "label": "Danish" },
        { "code": "fi", "label": "Finnish" }, { "code": "pl", "label": "Polish" },
        { "code": "cz", "label": "Czech" }, { "code": "hu", "label": "Hungarian" },
        { "code": "tr", "label": "Turkish" }, { "code": "ru", "label": "Russian" },
        { "code": "ua", "label": "Ukrainian" }, { "code": "gr", "label": "Greek" },
        { "code": "jp", "label": "Japanese" }, { "code": "kr", "label": "Korean" },
        { "code": "ca", "label": "Canadian French" }
    ]
    property string locale: "en_US.UTF-8"
    property string keymap: "us"
    property string timezone: "UTC"
    // Detected from the network (ipwho.is, the service the desktop's weather
    // already uses for "auto"), and only used while the user has not picked one.
    property string detectedTimezone: ""
    property bool timezoneTouched: false
    function setTimezone(z) { root.timezone = z; root.timezoneTouched = true; }
    function detectTimezone() { tzDetectProc.running = false; tzDetectProc.running = true; }

    // Time & date format (written to ~/.config/toren/desktop/config.json on install)
    readonly property var timeFormats: [
        { "code": "24h", "label": I18n.tr("24-hour (14:30)"),   "qt": "hh:mm" },
        { "code": "12h", "label": I18n.tr("12-hour (2:30 PM)"), "qt": "h:mm ap" }
    ]
    readonly property var dateFormats: [
        { "code": "dmy", "label": "DD/MM/YYYY", "qt": "ddd, dd/MM/yyyy" },
        { "code": "mdy", "label": "MM/DD/YYYY", "qt": "ddd, MM/dd/yyyy" },
        { "code": "ymd", "label": "YYYY-MM-DD", "qt": "ddd, yyyy-MM-dd" }
    ]
    property string timeFormat: "24h"
    property string dateFormat: "dmy"
    function formatLabel(list, code) {
        for (var i = 0; i < list.length; i++)
            if (list[i].code === code) return list[i].label;
        return code;
    }
    function formatPreview() {
        var now = new Date();
        var tFmt = timeFormat === "12h" ? "h:mm ap" : "hh:mm";
        var dFmt = dateFormat === "mdy" ? "ddd, MM/dd/yyyy"
                 : (dateFormat === "ymd" ? "ddd, yyyy-MM-dd" : "ddd, dd/MM/yyyy");
        return Qt.formatDate(now, dFmt) + "  \u00b7  " + Qt.formatTime(now, tFmt);
    }

    // Network: an install works offline, but updates, the mirror choice and the
    // time zone guess need a connection, so the first page offers Wi-Fi.
    property bool online: false
    property var wifiList: []
    property string wifiSsid: ""
    property string wifiPass: ""
    property string wifiStatus: ""
    function refreshNetwork() { netStateProc.running = false; netStateProc.running = true; }
    function scanWifi() { wifiScanProc.running = false; wifiScanProc.running = true; }
    function connectWifi() {
        if (!root.wifiSsid) return;
        root.wifiStatus = I18n.tr("Connecting to %1...").arg(root.wifiSsid);
        wifiConnectProc.command = root.wifiPass.length > 0
            ? ["nmcli", "device", "wifi", "connect", root.wifiSsid, "password", root.wifiPass]
            : ["nmcli", "device", "wifi", "connect", root.wifiSsid];
        wifiConnectProc.running = true;
    }

    // Storage
    property var disks: []
    property string liveDisk: ""               // the USB stick the live system booted from
    property bool disksLoading: true
    property string diskError: ""
    property string selectedDisk: ""
    property string installMode: "wipe"        // "wipe" | "alongside"
    // Alongside needs UEFI (the installer refuses it under Legacy BIOS), so the
    // choice is offered only when this live session booted in UEFI mode.
    property bool isUefi: true

    // What is on the selected disk (toren-installer --probe): other systems,
    // the largest free gap, and the partitions that could make room.
    property var probe: null
    property bool probing: false
    property string shrinkPart: ""        // the partition to shrink, or "" for free space
    property real shrinkTorenMiB: 0       // how much of it goes to Toren
    readonly property var shrinkInfo: {
        if (!probe || !probe.partitions) return null;
        for (var i = 0; i < probe.partitions.length; i++)
            if (probe.partitions[i].device === shrinkPart) return probe.partitions[i];
        return null;
    }
    readonly property var shrinkable: (probe && probe.partitions) ? probe.partitions.filter(function (p) { return p.shrinkable; }) : []
    function gib(mib) { return (mib / 1024).toFixed(mib >= 102400 ? 0 : 1) + " GB"; }
    function runProbe() {
        probeProc.running = false;
        root.probing = false;
        root.probe = null;
        root.shrinkPart = "";
        if (root.selectedDisk === "" || root.installMode !== "alongside") return;
        root.probing = true;
        probeProc.command = ["sh", "-c", [
            'BIN=/usr/bin/toren-installer',
            '[ -x "$BIN" ] || BIN=/usr/share/toren/installation/toren-installer.sh',
            'if [ "$(id -u)" = 0 ]; then exec "$BIN" --probe "$1"',
            'elif sudo -n true 2>/dev/null; then exec sudo "$BIN" --probe "$1"',
            'else exec pkexec "$BIN" --probe "$1"; fi'
        ].join("\n"), "toren-installer-ui", root.selectedDisk];
        probeProc.running = true;
    }
    onSelectedDiskChanged: runProbe()
    onInstallModeChanged: runProbe()
    onIsUefiChanged: if (!isUefi && installMode === "alongside") installMode = "wipe"
    property string filesystem: "btrfs"        // "btrfs" | "ext4"
    property bool encrypt: true
    property string luksPass: ""
    property string luksConfirm: ""

    // Account
    property string username: "toren"
    property string hostname: "toren"
    property string password: ""
    property string passwordConfirm: ""

    // Install execution
    property bool installing: false
    property bool installDone: false
    property bool installOk: false
    property int installProgress: 0
    property string installStatus: I18n.tr("Preparing installation...")
    property string installLog: ""
    property string tempConfigPath: ""
    property int installElapsedSec: 0
    property double installStartMs: 0

    function formatDuration(sec) {
        const s = Math.max(0, Math.floor(sec || 0));
        const mins = Math.floor(s / 60);
        const rem = s % 60;
        const hrs = Math.floor(mins / 60);
        const m = mins % 60;
        const pad = n => (n < 10 ? "0" + n : "" + n);
        return hrs > 0 ? (hrs + ":" + pad(m) + ":" + pad(rem)) : (pad(m) + ":" + pad(rem));
    }

    readonly property bool storageValid: {
        if (selectedDisk === "") return false;
        // 8, as the installer itself asks for when it runs in a terminal
        if (encrypt && (luksPass.length < 8 || luksPass !== luksConfirm)) return false;
        if (installMode === "alongside" && !alongsideReady) return false;
        return true;
    }
    // Alongside: room for Toren is either free space already there, or space
    // freed by shrinking one partition (the probe says which can be shrunk).
    readonly property bool alongsideHasEsp: {
        if (!probe || !probe.partitions) return false;
        for (var i = 0; i < probe.partitions.length; i++) {
            var fs = (probe.partitions[i].fs || "").toLowerCase();
            if (fs === "vfat" || fs === "fat32") return true;
        }
        return false;
    }
    readonly property bool alongsideReady: {
        if (!probe || probe.error) return false;
        if (probe.ptable === "msdos" || !alongsideHasEsp) return false;
        if (shrinkPart !== "") return shrinkInfo !== null && shrinkTorenMiB >= 20480;
        return (probe.largestFreeMiB || 0) >= 20480;
    }
    readonly property bool accountValid: {
        if (!/^[a-z_][a-z0-9_-]{0,31}$/.test(username)) return false;
        if (!/^[a-zA-Z0-9][a-zA-Z0-9-]{0,62}$/.test(hostname)) return false;
        if (password.length < 1 || password !== passwordConfirm) return false;
        return true;
    }
    readonly property bool canAdvance: {
        if (step === 0) return true;
        if (step === 1) return timezone.trim().length > 0;
        if (step === 2) return storageValid;
        if (step === 3) return accountValid;
        if (step === 4) return storageValid && accountValid;
        return false;
    }

    function formatBytes(b) {
        if (!b || b <= 0) return "0 GB";
        const gb = b / 1000000000;
        if (gb >= 1000) return (gb / 1000).toFixed(2) + " TB";
        return gb.toFixed(1) + " GB";
    }

    function refreshDisks() {
        disksLoading = true;
        diskError = "";
        diskProc.running = true;
    }

    function parseDisks(raw) {
        try {
            // First line: the disk the live system runs from (may be empty).
            const nl = raw.indexOf("\n");
            liveDisk = nl >= 0 ? raw.slice(0, nl).trim() : "";
            const parsed = JSON.parse(nl >= 0 ? raw.slice(nl + 1) : raw);
            const list = [];
            const devs = (parsed && parsed.blockdevices) ? parsed.blockdevices : [];
            for (let i = 0; i < devs.length; i++) {
                const d = devs[i];
                const name = String(d.name || "");
                const type = String(d.type || "");
                if (!name || type === "rom" || name.indexOf("loop") === 0 || name.indexOf("zram") === 0 || name.indexOf("sr") === 0)
                    continue;
                const path = String(d.path || ("/dev/" + name));
                // Never offer the USB stick Toren is running from: erasing it
                // would pull the system out from under the installer.
                if (liveDisk !== "" && path === liveDisk)
                    continue;
                const size = Number(d.size || 0);
                if (size < 4000000000) continue;
                list.push({
                    "name": name,
                    "path": path,
                    "size": size,
                    "sizeText": formatBytes(size),
                    "model": String(d.model || "Disk").trim(),
                    "tran": String(d.tran || "").toUpperCase(),
                    "removable": d.rm === true || d.rm === "1" || d.rm === 1
                });
            }
            disks = list;
            if (list.length > 0) {
                let found = false;
                for (let i = 0; i < list.length; i++) {
                    if (list[i].path === selectedDisk) { found = true; break; }
                }
                if (!found) {
                    // Prefer the laptop's internal drive over a USB disk.
                    selectedDisk = list[0].path;
                    for (let i = 0; i < list.length; i++) {
                        if (!list[i].removable && list[i].tran !== "USB") { selectedDisk = list[i].path; break; }
                    }
                }
            } else {
                selectedDisk = "";
            }
        } catch (e) {
            disks = [];
            diskError = I18n.tr("Could not enumerate disks.");
        }
        disksLoading = false;
    }

    function appendLog(line) {
        const clean = line.replace(/\x1b\[[0-9;]*m/g, "");
        if (!clean) return;
        installLog += clean + "\n";
        if (!installing) return;
        const lower = clean.toLowerCase();
        if (lower.indexOf("[1/5]") >= 0 || lower.indexOf("partitioning") >= 0) {
            installProgress = Math.max(installProgress, 20);
            installStatus = I18n.tr("Partitioning and formatting drive...");
        } else if (lower.indexOf("[2/5]") >= 0 || lower.indexOf("[3/5]") >= 0 || lower.indexOf("deploying toren") >= 0) {
            installProgress = Math.max(installProgress, 45);
            installStatus = I18n.tr("Installing Toren Linux system files...");
        } else if (lower.indexOf("[4/5]") >= 0 || lower.indexOf("configuring system services") >= 0) {
            installProgress = Math.max(installProgress, 70);
            installStatus = I18n.tr("Configuring user account and locale...");
        } else if (lower.indexOf("[5/5]") >= 0 || lower.indexOf("installing bootloader") >= 0) {
            installProgress = Math.max(installProgress, 88);
            installStatus = I18n.tr("Installing bootloader and initramfs...");
        } else if (lower.indexOf("verification") >= 0 || lower.indexOf("installation complete") >= 0) {
            installProgress = Math.max(installProgress, 96);
            installStatus = I18n.tr("Verifying installation...");
        }
    }

    function startInstall() {
        step = root.installStep;
        installing = true;
        installDone = false;
        installOk = false;
        installProgress = 5;
        installStatus = I18n.tr("Starting installer...");
        installLog = "";
        installElapsedSec = 0;
        installStartMs = Date.now();

        const cfg = [
            "disk: " + selectedDisk,
            "mode: " + installMode,
            "filesystem: " + filesystem,
            "encryption: " + (encrypt ? "yes" : "no"),
            encrypt ? ("luks_password: " + luksPass) : "",
            "hostname: " + hostname.trim(),
            "user: " + username.trim(),
            "password: " + password,
            "timezone: " + timezone.trim(),
            "locale: " + locale,
            "keyboard: " + keymap,
            "time_format: " + timeFormat,
            "date_format: " + dateFormat,
            (installMode === "alongside" && shrinkPart !== "" && shrinkInfo)
                ? ("shrink_partition: " + shrinkPart) : "",
            (installMode === "alongside" && shrinkPart !== "" && shrinkInfo)
                ? ("shrink_to_mb: " + Math.floor(shrinkInfo.sizeMiB - shrinkTorenMiB)) : ""
        ].filter(Boolean).join("\n") + "\n";

        // The answers hold the passwords. They travel in the environment (only
        // this user and root can read a process's environment; any account can
        // read its arguments), land in a 0600 file, and that file is removed
        // when the installer ends, whether it succeeded or not.
        const b64 = Qt.btoa(cfg);
        const runner = [
            'set -eu',
            'umask 077',
            'CFG=$(mktemp "${TMPDIR:-/tmp}/toren-installer-XXXXXX.conf")',
            'trap \'rm -f "$CFG"\' EXIT INT TERM',
            'printf %s "$TOREN_INSTALL_ANSWERS" | base64 -d > "$CFG"',
            'unset TOREN_INSTALL_ANSWERS',
            'BIN=/usr/bin/toren-installer',
            '[ -x "$BIN" ] || BIN=/usr/share/toren/installation/toren-installer.sh',
            'rc=0',
            'if [ "$(id -u)" = 0 ]; then',
            '  "$BIN" --config "$CFG" || rc=$?',
            'elif sudo -n true 2>/dev/null; then',
            '  sudo "$BIN" --config "$CFG" || rc=$?',
            'else',
            '  pkexec "$BIN" --config "$CFG" || rc=$?',
            'fi',
            'exit "$rc"'
        ].join("\n");

        installProc.environment = { "TOREN_INSTALL_ANSWERS": b64 };
        installProc.command = ["sh", "-c", runner, "toren-installer-ui"];
        installProc.running = true;
    }

    Component.onCompleted: { refreshDisks(); refreshNetwork(); }

    Process {
        id: netStateProc
        command: ["sh", "-c", "nmcli -t -f STATE general 2>/dev/null || (ip route show default | grep -q . && echo connected)"]
        stdout: StdioCollector {
            onStreamFinished: {
                var wasOnline = root.online;
                var st = this.text.trim();
                // "connected (local only)" and "(site only)" reach no internet
                root.online = st === "connected";
                if (root.online && !wasOnline) root.detectTimezone();
                if (!root.online && root.wifiList.length === 0) root.scanWifi();
            }
        }
    }
    // Rechecked while the first page is open, so a cable plugged in, or a
    // network joined from the panel, is noticed.
    Timer {
        interval: 5000
        repeat: true
        running: root.step <= 1 && !root.installing
        onTriggered: root.refreshNetwork()
    }
    Process {
        id: wifiScanProc
        command: ["nmcli", "-t", "-f", "SSID,SIGNAL,SECURITY", "device", "wifi", "list", "--rescan", "yes"]
        stdout: StdioCollector {
            onStreamFinished: {
                var seen = {}, out = [];
                var lines = this.text.split("\n");
                for (var i = 0; i < lines.length; i++) {
                    // nmcli -t escapes ':' inside a field as '\:'
                    var parts = lines[i].replace(/\\:/g, "\u0001").split(":");
                    if (parts.length < 3) continue;
                    var ssid = parts[0].replace(/\u0001/g, ":");
                    if (ssid === "" || seen[ssid]) continue;
                    seen[ssid] = true;
                    out.push({ "ssid": ssid, "signal": parseInt(parts[1]) || 0, "secure": parts[2] !== "" && parts[2] !== "--" });
                }
                out.sort(function (a, b) { return b.signal - a.signal; });
                root.wifiList = out.slice(0, 8);
            }
        }
    }
    Process {
        id: wifiConnectProc
        stdout: StdioCollector {}
        stderr: StdioCollector { id: wifiErr }
        onExited: (code) => {
            if (code === 0) { root.wifiStatus = ""; root.wifiPass = ""; root.refreshNetwork(); }
            else root.wifiStatus = I18n.tr("Could not connect: %1").arg(wifiErr.text.trim() || I18n.tr("check the password"));
        }
    }
    Process {
        id: tzDetectProc
        command: ["curl", "-fsS", "--max-time", "6", "https://ipwho.is/?fields=timezone"]
        stdout: StdioCollector {
            onStreamFinished: {
                var z = "";
                try { var d = JSON.parse(this.text); z = (d && d.timezone && d.timezone.id) ? d.timezone.id : ""; } catch (e) { z = ""; }
                if (!/^[A-Za-z_]+(\/[A-Za-z0-9_+-]+)+$/.test(z) && z !== "UTC") return;
                root.detectedTimezone = z;
                if (!root.timezoneTouched) root.timezone = z;
            }
        }
    }

    Process {
        id: diskProc
        // Prints the live boot disk on the first line, then the drives as JSON.
        command: ["sh", "-c", [
            'src=$(findmnt -no SOURCE /run/initramfs/live 2>/dev/null | head -n1 || true)',
            '[ -n "$src" ] || src=$(blkid -L TOREN_LIVE 2>/dev/null | head -n1 || true)',
            'live=""',
            'if [ -n "$src" ] && [ -b "$src" ]; then',
            '  live=$(lsblk -rsno NAME,TYPE "$src" 2>/dev/null | awk \'$2 == "disk" { print "/dev/" $1; exit }\')',
            'fi',
            'printf "%s\\n" "$live"',
            'exec lsblk -J -d -b -o NAME,PATH,SIZE,MODEL,TRAN,RM,TYPE'
        ].join("\n")]
        stdout: StdioCollector {
            onStreamFinished: root.parseDisks(this.text)
        }
        onExited: (code) => {
            if (code !== 0 && root.disksLoading) {
                root.disksLoading = false;
                root.diskError = I18n.tr("lsblk failed to list drives.");
            }
        }
    }

    Process {
        id: probeProc
        stdout: StdioCollector { id: probeOut }
        onExited: (code) => {
            root.probing = false;
            if (root.installMode !== "alongside") return;
            try { root.probe = JSON.parse(probeOut.text); }
            catch (e) { root.probe = { "error": I18n.tr("Could not read the disk (%1)").arg(code) }; }
        }
    }

    Process {
        id: bootModeProc
        command: ["sh", "-c", "[ -d /sys/firmware/efi ] && echo uefi || echo bios"]
        running: true
        stdout: StdioCollector { onStreamFinished: root.isUefi = (this.text.trim() !== "bios") }
    }

    Process {
        id: installProc
        stdout: SplitParser { onRead: line => root.appendLog(line) }
        stderr: SplitParser { onRead: line => root.appendLog(line) }
        onExited: (code) => {
            if (root.installStartMs > 0)
                root.installElapsedSec = Math.max(0, Math.floor((Date.now() - root.installStartMs) / 1000));
            root.installing = false;
            root.installDone = true;
            root.installOk = (code === 0);
            if (code === 0) {
                root.installProgress = 100;
                root.installStatus = I18n.tr("Installation complete!");
            } else {
                root.installStatus = I18n.tr("Installation failed (exit code %1).").arg(code);
            }
        }
    }

    Timer {
        id: installElapsedTimer
        interval: 1000
        repeat: true
        running: root.installing
        onTriggered: {
            if (root.installStartMs > 0)
                root.installElapsedSec = Math.max(0, Math.floor((Date.now() - root.installStartMs) / 1000));
        }
    }

    Process {
        id: rebootProc
        command: ["sh", "-c", "loginctl reboot || sudo -n reboot || sudo -n /sbin/reboot"]
    }

    // ── layout: left step rail + main step body ─────────────────────────────
    Row {
        anchors.fill: parent

        // Left rail
        Rectangle {
            width: 248
            height: parent.height
            color: Tokens.tint5

            Rectangle {
                anchors.right: parent.right
                width: Tokens.border
                height: parent.height
                color: Tokens.line
            }

            Column {
                anchors.fill: parent
                anchors.margins: Tokens.s6
                spacing: Tokens.s6

                // Brand lockup
                Row {
                    spacing: Tokens.s3
                    Image {
                        width: 24; height: 24
                        anchors.verticalCenter: parent.verticalCenter
                        source: Qt.resolvedUrl("../assets/toren-logo-on-dark.svg")
                        sourceSize.width: 48; sourceSize.height: 48
                        fillMode: Image.PreserveAspectFit
                        smooth: true
                    }
                    Column {
                        spacing: 2
                        Text {
                            text: "Toren Linux"
                            color: Tokens.ink
                            font.family: Tokens.display
                            font.pixelSize: 16
                            font.weight: Font.DemiBold
                        }
                        Text {
                            text: I18n.tr("System Installer")
                            color: Tokens.inkMuted
                            font.family: Tokens.ui
                            font.pixelSize: Tokens.fMicro
                        }
                    }
                }

                Rectangle { width: parent.width; height: Tokens.border; color: Tokens.line }

                // Step list
                Column {
                    width: parent.width
                    spacing: Tokens.s2

                    Repeater {
                        model: root.steps
                        delegate: Rectangle {
                            required property var modelData
                            required property int index
                            readonly property bool active: root.step === index
                            readonly property bool done: root.step > index || (index === root.installStep && root.installOk)
                            width: parent.width
                            height: 42
                            radius: Tokens.radius
                            color: active ? Tokens.tint10 : "transparent"
                            border.width: active ? Tokens.border : 0
                            border.color: Tokens.line

                            Row {
                                anchors.fill: parent
                                anchors.leftMargin: Tokens.s3
                                anchors.rightMargin: Tokens.s3
                                spacing: Tokens.s3

                                Rectangle {
                                    width: 22; height: 22
                                    radius: 11
                                    anchors.verticalCenter: parent.verticalCenter
                                    color: done ? Tokens.ink : (active ? Tokens.ink : "transparent")
                                    border.width: Tokens.border
                                    border.color: (done || active) ? Tokens.ink : Tokens.line

                                    Text {
                                        anchors.centerIn: parent
                                        text: done ? "\u2713" : String(index + 1)
                                        color: (done || active) ? Tokens.paper : Tokens.inkMuted
                                        font.family: Tokens.mono
                                        font.pixelSize: 11
                                        font.weight: Font.Bold
                                    }
                                }

                                Text {
                                    anchors.verticalCenter: parent.verticalCenter
                                    text: modelData.title
                                    color: active ? Tokens.ink : (done ? Tokens.inkMuted : Tokens.inkFaint)
                                    font.family: Tokens.ui
                                    font.pixelSize: Tokens.fSmall
                                    font.weight: active ? Font.Medium : Font.Normal
                                }
                            }
                        }
                    }
                }
            }

            Text {
                anchors.left: parent.left; anchors.right: parent.right; anchors.bottom: parent.bottom
                anchors.margins: Tokens.s6
                text: I18n.tr("Nothing is written to your drive until you click Install Now.")
                color: Tokens.inkFaint
                font.family: Tokens.ui
                font.pixelSize: Tokens.fMicro
                wrapMode: Text.WordWrap
            }
        }

        // Right main pane
        Item {
            width: parent.width - 248
            height: parent.height

            // Header
            Column {
                id: pageHead
                anchors.left: parent.left; anchors.right: parent.right; anchors.top: parent.top
                anchors.margins: Tokens.s6
                spacing: Tokens.s1

                Text {
                    text: root.steps[root.step].title
                    color: Tokens.ink
                    font.family: Tokens.display
                    font.pixelSize: Tokens.fTitle
                }
                Text {
                    width: parent.width
                    text: root.steps[root.step].desc
                    color: Tokens.inkMuted
                    font.family: Tokens.ui
                    font.pixelSize: Tokens.fBody
                    wrapMode: Text.WordWrap
                }
            }

            // Content body
            Flickable {
                id: bodyFlick
                anchors.left: parent.left; anchors.right: parent.right
                anchors.top: pageHead.bottom; anchors.bottom: footerBar.top
                anchors.margins: Tokens.s6
                contentWidth: width
                contentHeight: stepContent.implicitHeight + Tokens.s4
                clip: true
                boundsBehavior: Flickable.StopAtBounds

                Column {
                    id: stepContent
                    width: bodyFlick.width
                    spacing: Tokens.s5

                    // ── STEP 0: REGION ─────────────────────────────────────
                    Column {
                        width: parent.width
                        spacing: Tokens.s4
                        visible: root.step === 0

                        Column {
                            width: parent.width
                            spacing: Tokens.s2
                            Text { text: I18n.tr("NETWORK"); color: Tokens.inkMuted; font.family: Tokens.ui; font.pixelSize: Tokens.fMicro; font.letterSpacing: Tokens.trackLabel }
                            Text {
                                width: parent.width
                                wrapMode: Text.WordWrap
                                text: root.online
                                    ? I18n.tr("Connected to the internet.")
                                    : I18n.tr("Not connected. Toren installs without a connection, but connect now to get the time zone and the fastest package mirror set up for you.")
                                color: root.online ? Tokens.ink : Tokens.inkMuted; font.family: Tokens.ui; font.pixelSize: Tokens.fSmall
                            }
                            Flow {
                                width: parent.width
                                spacing: Tokens.s2
                                visible: !root.online && root.wifiList.length > 0
                                Repeater {
                                    model: root.wifiList
                                    delegate: ChoiceChip {
                                        required property var modelData
                                        text: modelData.ssid + "  " + modelData.signal + "%" + (modelData.secure ? "  " + I18n.tr("secured") : "")
                                        selected: root.wifiSsid === modelData.ssid
                                        onClicked: { root.wifiSsid = modelData.ssid; root.wifiPass = ""; }
                                    }
                                }
                            }
                            Row {
                                spacing: Tokens.s2
                                visible: !root.online
                                FieldBox {
                                    width: 260
                                    visible: root.wifiSsid !== ""
                                    echoMode: TextInput.Password
                                    placeholderText: I18n.tr("Wi-Fi password")
                                    text: root.wifiPass
                                    onTextEdited: root.wifiPass = text
                                    onAccepted: root.connectWifi()
                                }
                                ActionBtn {
                                    visible: root.wifiSsid !== ""
                                    primary: true
                                    text: I18n.tr("Connect")
                                    onClicked: root.connectWifi()
                                }
                                ActionBtn {
                                    text: I18n.tr("Scan for Wi-Fi")
                                    onClicked: root.scanWifi()
                                }
                            }
                            Text {
                                visible: root.wifiStatus !== "" && !root.online
                                text: root.wifiStatus
                                color: Tokens.inkMuted; font.family: Tokens.ui; font.pixelSize: Tokens.fSmall
                            }
                        }

                        Column {
                            width: parent.width
                            spacing: Tokens.s2
                            Text { text: I18n.tr("LANGUAGE & LOCALE"); color: Tokens.inkMuted; font.family: Tokens.ui; font.pixelSize: Tokens.fMicro; font.letterSpacing: Tokens.trackLabel }
                            Flow {
                                width: parent.width
                                spacing: Tokens.s2
                                Repeater {
                                    model: root.locales
                                    delegate: ChoiceChip {
                                        required property var modelData
                                        text: modelData.label + " (" + modelData.code + ")"
                                        selected: root.locale === modelData.code
                                        onClicked: root.locale = modelData.code
                                    }
                                }
                            }
                        }

                        Column {
                            width: parent.width
                            spacing: Tokens.s2
                            Text { text: I18n.tr("KEYBOARD LAYOUT"); color: Tokens.inkMuted; font.family: Tokens.ui; font.pixelSize: Tokens.fMicro; font.letterSpacing: Tokens.trackLabel }
                            Flow {
                                width: parent.width
                                spacing: Tokens.s2
                                Repeater {
                                    model: root.keymaps
                                    delegate: ChoiceChip {
                                        required property var modelData
                                        text: modelData.label
                                        selected: root.keymap === modelData.code
                                        onClicked: root.keymap = modelData.code
                                    }
                                }
                            }
                        }
                    }

                    // ── STEP 1: TIMEZONE & FORMAT ──────────────────────────
                    Column {
                        width: parent.width
                        spacing: Tokens.s4
                        visible: root.step === 1

                        Column {
                            width: parent.width
                            spacing: Tokens.s2
                            Text { text: I18n.tr("WORLD MAP"); color: Tokens.inkMuted; font.family: Tokens.ui; font.pixelSize: Tokens.fMicro; font.letterSpacing: Tokens.trackLabel }
                            Rectangle {
                                width: parent.width
                                height: Math.min(360, Math.max(270, Math.round((parent.width - Tokens.s4 * 2) / 2) + 86))
                                radius: Tokens.radius
                                color: Tokens.tint5
                                border.width: Tokens.border
                                border.color: Tokens.line

                                HubUi.TimezoneMapView {
                                    id: tzMapInline
                                    anchors.fill: parent
                                    anchors.margins: Tokens.s4
                                    active: root.step === 1
                                    currentZone: root.timezone
                                    autoApply: true
                                    showSearch: true
                                    showFooter: true
                                    onApplied: (z) => root.setTimezone(z)
                                }
                            }
                        }

                        Column {
                            width: parent.width
                            spacing: Tokens.s2
                            Text { text: I18n.tr("TIMEZONE"); color: Tokens.inkMuted; font.family: Tokens.ui; font.pixelSize: Tokens.fMicro; font.letterSpacing: Tokens.trackLabel }
                            Row {
                                spacing: Tokens.s3
                                Text {
                                    anchors.verticalCenter: parent.verticalCenter
                                    text: root.timezone
                                    color: Tokens.ink; font.family: Tokens.mono; font.pixelSize: Tokens.fBody
                                }
                                ActionBtn {
                                    visible: root.online
                                    text: I18n.tr("Detect again")
                                    onClicked: { root.timezoneTouched = false; root.detectTimezone(); }
                                }
                            }
                            Text {
                                width: parent.width
                                wrapMode: Text.WordWrap
                                text: (root.detectedTimezone !== "" && root.timezone === root.detectedTimezone)
                                    ? I18n.tr("Detected from your internet connection. Click the map or edit below to change it.")
                                    : (root.online ? "" : I18n.tr("Click a location on the map, search a city above, or enter an IANA timezone below."))
                                visible: text !== ""
                                color: Tokens.inkMuted; font.family: Tokens.ui; font.pixelSize: Tokens.fSmall
                            }
                            FieldBox {
                                width: parent.width
                                placeholderText: I18n.tr("Or enter IANA timezone (e.g. Europe/Paris)")
                                text: root.timezone
                                onTextEdited: root.setTimezone(text)
                            }
                        }

                        Column {
                            width: parent.width
                            spacing: Tokens.s2
                            Text { text: I18n.tr("TIME FORMAT"); color: Tokens.inkMuted; font.family: Tokens.ui; font.pixelSize: Tokens.fMicro; font.letterSpacing: Tokens.trackLabel }
                            Flow {
                                width: parent.width
                                spacing: Tokens.s2
                                Repeater {
                                    model: root.timeFormats
                                    delegate: ChoiceChip {
                                        required property var modelData
                                        text: modelData.label
                                        selected: root.timeFormat === modelData.code
                                        onClicked: root.timeFormat = modelData.code
                                    }
                                }
                            }
                        }

                        Column {
                            width: parent.width
                            spacing: Tokens.s2
                            Text { text: I18n.tr("DATE FORMAT"); color: Tokens.inkMuted; font.family: Tokens.ui; font.pixelSize: Tokens.fMicro; font.letterSpacing: Tokens.trackLabel }
                            Flow {
                                width: parent.width
                                spacing: Tokens.s2
                                Repeater {
                                    model: root.dateFormats
                                    delegate: ChoiceChip {
                                        required property var modelData
                                        text: modelData.label
                                        selected: root.dateFormat === modelData.code
                                        onClicked: root.dateFormat = modelData.code
                                    }
                                }
                            }
                            Text {
                                text: I18n.tr("Sample format: %1").arg(root.formatPreview())
                                color: Tokens.inkMuted; font.family: Tokens.mono; font.pixelSize: Tokens.fSmall
                            }
                        }
                    }

                    // ── STEP 2: DISK & STORAGE ─────────────────────────────
                    Column {
                        width: parent.width
                        spacing: Tokens.s4
                        visible: root.step === 2

                        Row {
                            width: parent.width
                            Text {
                                width: parent.width - refreshBtn.width
                                anchors.verticalCenter: parent.verticalCenter
                                text: I18n.tr("TARGET DRIVE")
                                color: Tokens.inkMuted; font.family: Tokens.ui; font.pixelSize: Tokens.fMicro; font.letterSpacing: Tokens.trackLabel
                            }
                            ActionBtn {
                                id: refreshBtn
                                text: I18n.tr("Refresh")
                                onClicked: root.refreshDisks()
                            }
                        }

                        Text {
                            visible: root.disksLoading
                            text: I18n.tr("Scanning drives...")
                            color: Tokens.inkMuted; font.family: Tokens.ui; font.pixelSize: Tokens.fSmall
                        }

                        Text {
                            visible: !root.disksLoading && (root.disks.length === 0 || root.diskError !== "")
                            text: root.diskError !== "" ? root.diskError : I18n.tr("No physical drives (>= 4 GB) detected.")
                            color: Tokens.inkMuted; font.family: Tokens.ui; font.pixelSize: Tokens.fSmall
                        }

                        Column {
                            width: parent.width
                            spacing: Tokens.s2
                            Repeater {
                                model: root.disks
                                delegate: Rectangle {
                                    required property var modelData
                                    readonly property bool sel: root.selectedDisk === modelData.path
                                    width: parent.width
                                    height: 54
                                    radius: Tokens.radius
                                    color: sel ? Tokens.tint10 : Tokens.tint5
                                    border.width: sel ? 2 : Tokens.border
                                    border.color: sel ? Tokens.ink : Tokens.line

                                    Row {
                                        anchors.fill: parent
                                        anchors.leftMargin: Tokens.s4
                                        anchors.rightMargin: Tokens.s4
                                        spacing: Tokens.s3

                                        Column {
                                            width: parent.width - sizeLbl.width - Tokens.s3
                                            anchors.verticalCenter: parent.verticalCenter
                                            spacing: 2
                                            Text {
                                                text: modelData.path + (modelData.model ? ("  \u00b7  " + modelData.model) : "")
                                                color: Tokens.ink; font.family: Tokens.mono; font.pixelSize: Tokens.fSmall; font.weight: Font.Medium
                                            }
                                            Text {
                                                text: modelData.tran ? modelData.tran : I18n.tr("Local disk")
                                                color: Tokens.inkMuted; font.family: Tokens.ui; font.pixelSize: Tokens.fMicro
                                            }
                                        }

                                        Text {
                                            id: sizeLbl
                                            anchors.verticalCenter: parent.verticalCenter
                                            text: modelData.sizeText
                                            color: Tokens.ink; font.family: Tokens.mono; font.pixelSize: Tokens.fSmall
                                        }
                                    }

                                    MouseArea {
                                        anchors.fill: parent
                                        cursorShape: Qt.PointingHandCursor
                                        onClicked: root.selectedDisk = modelData.path
                                    }
                                }
                            }
                        }

                        Column {
                            width: parent.width
                            spacing: Tokens.s2
                            Text { text: I18n.tr("INSTALLATION TYPE"); color: Tokens.inkMuted; font.family: Tokens.ui; font.pixelSize: Tokens.fMicro; font.letterSpacing: Tokens.trackLabel }
                            Row {
                                width: parent.width
                                spacing: Tokens.s2
                                ChoiceChip {
                                    text: I18n.tr("Erase disk and install Toren")
                                    selected: root.installMode === "wipe"
                                    onClicked: root.installMode = "wipe"
                                }
                                ChoiceChip {
                                    text: I18n.tr("Install alongside existing OS")
                                    selected: root.installMode === "alongside"
                                    enabled: root.isUefi
                                    opacity: enabled ? 1 : 0.4
                                    onClicked: root.installMode = "alongside"
                                }
                            }
                            Text {
                                visible: !root.isUefi
                                width: parent.width
                                wrapMode: Text.WordWrap
                                text: I18n.tr("Installing alongside another system needs UEFI, and this live session started in Legacy BIOS mode. Restart, pick the USB entry marked UEFI in the boot menu (with CSM/Legacy off), or in a virtual machine turn on UEFI firmware.")
                                color: Tokens.inkMuted; font.family: Tokens.ui; font.pixelSize: Tokens.fSmall
                            }
                        }

                        // ── Alongside: what is on the disk, and where Toren goes ──
                        Column {
                            width: parent.width
                            spacing: Tokens.s2
                            visible: root.installMode === "alongside" && root.selectedDisk !== ""

                            Text { text: I18n.tr("FOUND ON THIS DISK"); color: Tokens.inkMuted; font.family: Tokens.ui; font.pixelSize: Tokens.fMicro; font.letterSpacing: Tokens.trackLabel }
                            Text {
                                width: parent.width
                                wrapMode: Text.WordWrap
                                color: Tokens.inkMuted; font.family: Tokens.ui; font.pixelSize: Tokens.fSmall
                                text: root.probing ? I18n.tr("Looking at the disk...")
                                    : (root.probe && root.probe.error) ? root.probe.error
                                    : (root.probe && root.probe.systems && root.probe.systems.length > 0)
                                        ? I18n.tr("These stay as they are and are added to Toren's boot menu:")
                                        : I18n.tr("No other system was found on this disk.")
                            }
                            Repeater {
                                model: (root.probe && root.probe.systems) ? root.probe.systems : []
                                delegate: Text {
                                    required property var modelData
                                    text: "\u2022  " + modelData.name + "   (" + modelData.device + ")"
                                    color: Tokens.ink; font.family: Tokens.ui; font.pixelSize: Tokens.fBody
                                }
                            }
                            Text {
                                visible: root.probe !== null && !root.probe.error && root.probe.partitions && root.probe.partitions.length > 0
                                text: I18n.tr("PARTITIONS ON THIS DISK")
                                color: Tokens.inkMuted; font.family: Tokens.ui; font.pixelSize: Tokens.fMicro; font.letterSpacing: Tokens.trackLabel
                            }
                            Repeater {
                                model: (root.probe && root.probe.partitions) ? root.probe.partitions : []
                                delegate: Text {
                                    required property var modelData
                                    width: parent ? parent.width : 0
                                    wrapMode: Text.WordWrap
                                    text: "\u2022  " + modelData.device
                                        + (modelData.label ? " — " + modelData.label : "")
                                        + " (" + (modelData.fs ? modelData.fs.toUpperCase() : I18n.tr("unformatted")) + ", " + root.gib(modelData.sizeMiB) + ")"
                                    color: Tokens.ink; font.family: Tokens.ui; font.pixelSize: Tokens.fSmall
                                }
                            }

                            Text { visible: root.probe !== null && !root.probe.error; text: I18n.tr("ROOM FOR TOREN"); color: Tokens.inkMuted; font.family: Tokens.ui; font.pixelSize: Tokens.fMicro; font.letterSpacing: Tokens.trackLabel }
                            Flow {
                                width: parent.width
                                spacing: Tokens.s2
                                visible: root.probe !== null && !root.probe.error
                                ChoiceChip {
                                    visible: root.probe !== null && (root.probe.largestFreeMiB || 0) >= 20480
                                    text: I18n.tr("Use free space (%1)").arg(root.probe ? root.gib(root.probe.largestFreeMiB || 0) : "")
                                    selected: root.shrinkPart === ""
                                    onClicked: root.shrinkPart = ""
                                }
                                Repeater {
                                    model: root.shrinkable
                                    delegate: ChoiceChip {
                                        required property var modelData
                                        text: I18n.tr("Shrink %1").arg((modelData.label || modelData.device) + " (" + modelData.fs.toUpperCase() + ", " + root.gib(modelData.sizeMiB) + ")")
                                        selected: root.shrinkPart === modelData.device
                                        onClicked: {
                                            root.shrinkPart = modelData.device;
                                            // start in the middle of what is possible
                                            var most = modelData.sizeMiB - modelData.keepMiB;
                                            root.shrinkTorenMiB = Math.max(20480, Math.min(most, Math.round((20480 + most) / 2)));
                                        }
                                    }
                                }
                            }
                            Text {
                                width: parent.width
                                wrapMode: Text.WordWrap
                                visible: root.probe !== null && !root.probe.error && (root.probe.largestFreeMiB || 0) < 20480 && root.shrinkable.length === 0
                                text: I18n.tr("There is not 20 GB of free space, and no partition can be shrunk to make it. Free some space in the other system first, or erase the disk instead.")
                                color: Tokens.ink; font.family: Tokens.ui; font.pixelSize: Tokens.fSmall
                            }
                            Repeater {
                                model: (root.probe && root.probe.partitions) ? root.probe.partitions.filter(function (p) { return !p.shrinkable && p.sizeMiB >= 2048; }) : []
                                delegate: Text {
                                    required property var modelData
                                    width: parent ? parent.width : 0
                                    wrapMode: Text.WordWrap
                                    text: I18n.tr("%1 cannot be shrunk: %2").arg(modelData.label || modelData.device).arg(modelData.reason)
                                    color: Tokens.inkMuted; font.family: Tokens.ui; font.pixelSize: Tokens.fSmall
                                }
                            }

                            Column {
                                width: parent.width
                                spacing: Tokens.s1
                                visible: root.shrinkInfo !== null
                                Slider {
                                    id: shrinkSlider
                                    width: parent.width
                                    implicitHeight: 24
                                    from: 20480
                                    to: root.shrinkInfo ? Math.max(20480, root.shrinkInfo.sizeMiB - root.shrinkInfo.keepMiB) : 20480
                                    stepSize: 1024
                                    value: root.shrinkTorenMiB
                                    onMoved: root.shrinkTorenMiB = value

                                    background: Rectangle {
                                        x: shrinkSlider.leftPadding
                                        y: shrinkSlider.topPadding + shrinkSlider.availableHeight / 2 - height / 2
                                        implicitWidth: 200
                                        implicitHeight: 6
                                        width: shrinkSlider.availableWidth
                                        height: implicitHeight
                                        radius: 3
                                        color: Tokens.tint10
                                        border.width: 1
                                        border.color: Tokens.line

                                        Rectangle {
                                            width: shrinkSlider.visualPosition * parent.width
                                            height: parent.height
                                            radius: 3
                                            color: Tokens.ink
                                        }
                                    }

                                    handle: Rectangle {
                                        x: shrinkSlider.leftPadding + shrinkSlider.visualPosition * (shrinkSlider.availableWidth - width)
                                        y: shrinkSlider.topPadding + shrinkSlider.availableHeight / 2 - height / 2
                                        implicitWidth: 16
                                        implicitHeight: 16
                                        radius: 8
                                        color: Tokens.ink
                                        border.width: 2
                                        border.color: Tokens.paper
                                    }
                                }
                                Item {
                                    width: parent.width
                                    height: minLbl.implicitHeight
                                    Text {
                                        id: minLbl
                                        anchors.left: parent.left
                                        text: root.gib(shrinkSlider.from)
                                        color: Tokens.inkMuted; font.family: Tokens.mono; font.pixelSize: Tokens.fMicro
                                    }
                                    Text {
                                        anchors.right: parent.right
                                        text: root.gib(shrinkSlider.to)
                                        color: Tokens.inkMuted; font.family: Tokens.mono; font.pixelSize: Tokens.fMicro
                                    }
                                }
                                Text {
                                    width: parent.width
                                    wrapMode: Text.WordWrap
                                    text: root.shrinkInfo
                                        ? I18n.tr("Toren gets %1. %2 keeps %3.").arg(root.gib(root.shrinkTorenMiB)).arg(root.shrinkInfo.label || root.shrinkInfo.device).arg(root.gib(root.shrinkInfo.sizeMiB - root.shrinkTorenMiB))
                                        : ""
                                    color: Tokens.ink; font.family: Tokens.ui; font.pixelSize: Tokens.fBody
                                }
                                Text {
                                    width: parent.width
                                    wrapMode: Text.WordWrap
                                    text: (root.probe && root.probe.systems && root.probe.systems.some(s => /windows/i.test(String(s.name || ""))))
                                        ? I18n.tr("Back up anything important first. Windows checks its disk once the next time it starts; that is expected.")
                                        : I18n.tr("Back up anything important first.")
                                    color: Tokens.inkMuted; font.family: Tokens.ui; font.pixelSize: Tokens.fSmall
                                }
                            }
                        }

                        Column {
                            width: parent.width
                            spacing: Tokens.s2
                            Text { text: I18n.tr("FILESYSTEM & ENCRYPTION"); color: Tokens.inkMuted; font.family: Tokens.ui; font.pixelSize: Tokens.fMicro; font.letterSpacing: Tokens.trackLabel }
                            Row {
                                spacing: Tokens.s2
                                ChoiceChip { text: "Btrfs (Recommended)"; selected: root.filesystem === "btrfs"; onClicked: root.filesystem = "btrfs" }
                                ChoiceChip { text: "ext4"; selected: root.filesystem === "ext4"; onClicked: root.filesystem = "ext4" }
                                ChoiceChip {
                                    text: root.encrypt ? I18n.tr("LUKS2 Encryption: On") : I18n.tr("LUKS2 Encryption: Off")
                                    selected: root.encrypt
                                    onClicked: root.encrypt = !root.encrypt
                                }
                            }
                        }

                        Column {
                            width: parent.width
                            spacing: Tokens.s2
                            visible: root.encrypt
                            FieldBox {
                                width: parent.width
                                echoMode: TextInput.Password
                                placeholderText: I18n.tr("Encryption passphrase (min 8 characters)")
                                text: root.luksPass
                                onTextEdited: root.luksPass = text
                            }
                            FieldBox {
                                width: parent.width
                                echoMode: TextInput.Password
                                placeholderText: I18n.tr("Confirm encryption passphrase")
                                text: root.luksConfirm
                                onTextEdited: root.luksConfirm = text
                            }
                            Text {
                                visible: root.luksPass.length > 0 && root.luksPass.length < 8
                                text: I18n.tr("Passphrase must be at least 8 characters.")
                                color: Tokens.alert; font.family: Tokens.ui; font.pixelSize: Tokens.fMicro
                            }
                            Text {
                                visible: root.luksPass.length >= 8 && root.luksPass !== root.luksConfirm
                                text: I18n.tr("Passphrases do not match.")
                                color: Tokens.alert; font.family: Tokens.ui; font.pixelSize: Tokens.fMicro
                            }
                        }
                    }

                    // ── STEP 3: ACCOUNT ────────────────────────────────────
                    Column {
                        width: parent.width
                        spacing: Tokens.s4
                        visible: root.step === 3

                        Column {
                            width: parent.width
                            spacing: Tokens.s2
                            Text { text: I18n.tr("USERNAME"); color: Tokens.inkMuted; font.family: Tokens.ui; font.pixelSize: Tokens.fMicro; font.letterSpacing: Tokens.trackLabel }
                            FieldBox {
                                width: parent.width
                                placeholderText: "toren"
                                text: root.username
                                onTextEdited: root.username = text
                            }
                        }

                        Column {
                            width: parent.width
                            spacing: Tokens.s2
                            Text { text: I18n.tr("COMPUTER NAME (HOSTNAME)"); color: Tokens.inkMuted; font.family: Tokens.ui; font.pixelSize: Tokens.fMicro; font.letterSpacing: Tokens.trackLabel }
                            FieldBox {
                                width: parent.width
                                placeholderText: "toren"
                                text: root.hostname
                                onTextEdited: root.hostname = text
                            }
                        }

                        Column {
                            width: parent.width
                            spacing: Tokens.s2
                            Text { text: I18n.tr("PASSWORD"); color: Tokens.inkMuted; font.family: Tokens.ui; font.pixelSize: Tokens.fMicro; font.letterSpacing: Tokens.trackLabel }
                            FieldBox {
                                width: parent.width
                                echoMode: TextInput.Password
                                placeholderText: I18n.tr("Enter password")
                                text: root.password
                                onTextEdited: root.password = text
                            }
                            FieldBox {
                                width: parent.width
                                echoMode: TextInput.Password
                                placeholderText: I18n.tr("Confirm password")
                                text: root.passwordConfirm
                                onTextEdited: root.passwordConfirm = text
                            }
                            Text {
                                visible: root.password.length > 0 && root.password !== root.passwordConfirm
                                text: I18n.tr("Passwords do not match.")
                                color: Tokens.alert; font.family: Tokens.ui; font.pixelSize: Tokens.fMicro
                            }
                        }
                    }

                    // ── STEP 4: REVIEW ─────────────────────────────────────
                    Column {
                        width: parent.width
                        spacing: Tokens.s4
                        visible: root.step === 4

                        Rectangle {
                            width: parent.width
                            height: summaryCol.implicitHeight + Tokens.s5 * 2
                            radius: Tokens.radius
                            color: Tokens.tint5
                            border.width: Tokens.border
                            border.color: Tokens.line

                            Column {
                                id: summaryCol
                                anchors.fill: parent
                                anchors.margins: Tokens.s5
                                spacing: Tokens.s3

                                SummaryRow { label: I18n.tr("Locale / Keyboard"); value: root.locale + "  \u00b7  " + root.keymap }
                                SummaryRow { label: I18n.tr("Timezone"); value: root.timezone }
                                SummaryRow { label: I18n.tr("Time & Date Format"); value: root.formatLabel(root.timeFormats, root.timeFormat) + "  \u00b7  " + root.formatLabel(root.dateFormats, root.dateFormat) }
                                SummaryRow { label: I18n.tr("Target Drive"); value: root.selectedDisk }
                                SummaryRow { label: I18n.tr("Mode"); value: root.installMode === "wipe" ? I18n.tr("Erase disk & clean install") : I18n.tr("Install alongside existing OS") }
                                SummaryRow {
                                    visible: root.installMode === "alongside" && root.shrinkInfo !== null
                                    label: I18n.tr("Make room")
                                    value: root.shrinkInfo ? I18n.tr("Shrink %1 to %2; Toren gets %3").arg(root.shrinkInfo.label || root.shrinkInfo.device).arg(root.gib(root.shrinkInfo.sizeMiB - root.shrinkTorenMiB)).arg(root.gib(root.shrinkTorenMiB)) : ""
                                }
                                SummaryRow {
                                    visible: root.installMode === "alongside" && root.probe !== null && !!root.probe.systems && root.probe.systems.length > 0
                                    label: I18n.tr("Boot menu")
                                    value: (root.probe && root.probe.systems) ? ["Toren Linux"].concat(root.probe.systems.map(function (x) { return x.name; })).join(", ") : ""
                                }
                                SummaryRow { label: I18n.tr("Filesystem"); value: root.filesystem + (root.encrypt ? " + LUKS2" : "") }
                                SummaryRow { label: I18n.tr("User & Hostname"); value: root.username + "@" + root.hostname }
                            }
                        }

                        Rectangle {
                            visible: root.installMode === "wipe"
                            width: parent.width
                            height: warnText.implicitHeight + Tokens.s4 * 2
                            radius: Tokens.radius
                            color: Qt.rgba(Tokens.alert.r, Tokens.alert.g, Tokens.alert.b, 0.12)
                            border.width: Tokens.border
                            border.color: Qt.rgba(Tokens.alert.r, Tokens.alert.g, Tokens.alert.b, 0.45)

                            Text {
                                id: warnText
                                anchors.fill: parent
                                anchors.margins: Tokens.s4
                                text: I18n.tr("Warning: All existing partitions and data on %1 will be permanently erased.").arg(root.selectedDisk)
                                color: Tokens.ink
                                font.family: Tokens.ui
                                font.pixelSize: Tokens.fSmall
                                wrapMode: Text.WordWrap
                            }
                        }
                    }

                    // ── STEP 5: INSTALLING ─────────────────────────────────
                    Column {
                        width: parent.width
                        spacing: Tokens.s4
                        visible: root.step === 5

                        Item {
                            width: parent.width
                            height: statusText.implicitHeight

                            Text {
                                id: statusText
                                anchors.left: parent.left
                                anchors.right: timerText.left
                                anchors.rightMargin: Tokens.s3
                                text: root.installStatus
                                color: Tokens.ink
                                font.family: Tokens.ui
                                font.pixelSize: Tokens.fBody
                                font.weight: Font.Medium
                                elide: Text.ElideRight
                            }

                            Text {
                                id: timerText
                                anchors.right: parent.right
                                anchors.verticalCenter: statusText.verticalCenter
                                text: root.formatDuration(root.installElapsedSec)
                                color: Tokens.ink
                                font.family: Tokens.mono
                                font.pixelSize: Tokens.fBody
                                font.weight: Font.Medium
                            }
                        }

                        Rectangle {
                            width: parent.width
                            height: 8
                            radius: 4
                            color: Tokens.tint10

                            Rectangle {
                                width: parent.width * (root.installProgress / 100)
                                height: parent.height
                                radius: 4
                                color: root.installDone && !root.installOk ? Tokens.alert : Tokens.ink
                                Behavior on width { NumberAnimation { duration: 240; easing.type: Easing.OutCubic } }
                            }
                        }

                        Rectangle {
                            width: parent.width
                            height: 290
                            radius: Tokens.radius
                            color: Tokens.tint5
                            border.width: Tokens.border
                            border.color: Tokens.line

                            ScrollView {
                                anchors.fill: parent
                                anchors.margins: Tokens.s3
                                clip: true
                                TextArea {
                                    readOnly: true
                                    text: root.installLog
                                    color: Tokens.inkMuted
                                    font.family: Tokens.mono
                                    font.pixelSize: 11
                                    wrapMode: TextArea.WrapAnywhere
                                    background: null
                                }
                            }
                        }
                    }
                }
            }

            // Bottom action bar
            Rectangle {
                id: footerBar
                anchors.left: parent.left; anchors.right: parent.right; anchors.bottom: parent.bottom
                height: 68
                color: Tokens.paper

                Rectangle {
                    anchors.top: parent.top
                    width: parent.width
                    height: Tokens.border
                    color: Tokens.line
                }

                ActionBtn {
                    anchors.left: parent.left
                    anchors.verticalCenter: parent.verticalCenter
                    anchors.leftMargin: Tokens.s6
                    visible: root.step < root.installStep
                    text: I18n.tr("Try Toren Linux")
                    onClicked: Qt.quit()
                }

                Row {
                    anchors.right: parent.right
                    anchors.verticalCenter: parent.verticalCenter
                    anchors.rightMargin: Tokens.s6
                    spacing: Tokens.s3

                    ActionBtn {
                        visible: root.step > 0 && root.step < root.installStep
                        text: I18n.tr("Back")
                        onClicked: root.step -= 1
                    }
                    ActionBtn {
                        visible: root.step < root.reviewStep
                        primary: true
                        enabled: root.canAdvance
                        text: I18n.tr("Continue")
                        onClicked: root.step += 1
                    }
                    ActionBtn {
                        visible: root.step === root.reviewStep
                        primary: true
                        enabled: root.canAdvance
                        text: I18n.tr("Install Now")
                        onClicked: root.startInstall()
                    }
                    ActionBtn {
                        visible: root.step === root.installStep && root.installDone && !root.installOk
                        text: I18n.tr("Back to Review")
                        onClicked: root.step = root.reviewStep
                    }
                    ActionBtn {
                        visible: root.step === root.installStep && root.installDone && root.installOk
                        text: I18n.tr("Continue Testing")
                        onClicked: Qt.quit()
                    }
                    ActionBtn {
                        visible: root.step === root.installStep && root.installDone && root.installOk
                        primary: true
                        text: I18n.tr("Reboot Now")
                        onClicked: {
                            rebootProc.running = false;
                            rebootProc.running = true;
                        }
                    }
                }
            }
        }
    }

    // ── local reusable controls ─────────────────────────────────────────────
    component ChoiceChip: Rectangle {
        id: chip
        property string text: ""
        property bool selected: false
        signal clicked()

        implicitWidth: chipLbl.implicitWidth + 24
        implicitHeight: 34
        radius: Tokens.radius
        color: selected ? Tokens.ink : (chipMa.containsMouse ? Tokens.tint10 : Tokens.tint5)
        border.width: Tokens.border
        border.color: selected ? Tokens.ink : Tokens.line

        Text {
            id: chipLbl
            anchors.centerIn: parent
            text: chip.text
            color: chip.selected ? Tokens.paper : Tokens.ink
            font.family: Tokens.ui
            font.pixelSize: Tokens.fSmall
            font.weight: chip.selected ? Font.Medium : Font.Normal
        }

        MouseArea {
            id: chipMa
            anchors.fill: parent
            hoverEnabled: true
            cursorShape: Qt.PointingHandCursor
            onClicked: chip.clicked()
        }
    }

    component ActionBtn: Rectangle {
        id: abtn
        property string text: ""
        property bool primary: false
        signal clicked()

        implicitWidth: abtnLbl.implicitWidth + 28
        implicitHeight: 36
        radius: Tokens.radius
        opacity: enabled ? 1.0 : 0.45
        color: primary ? Tokens.ink : (abtnMa.containsMouse ? Tokens.tint10 : Tokens.tint5)
        border.width: Tokens.border
        border.color: primary ? Tokens.ink : Tokens.line

        Text {
            id: abtnLbl
            anchors.centerIn: parent
            text: abtn.text
            color: abtn.primary ? Tokens.paper : Tokens.ink
            font.family: Tokens.ui
            font.pixelSize: Tokens.fSmall
            font.weight: Font.Medium
        }

        MouseArea {
            id: abtnMa
            anchors.fill: parent
            enabled: abtn.enabled
            hoverEnabled: true
            cursorShape: abtn.enabled ? Qt.PointingHandCursor : Qt.ArrowCursor
            onClicked: abtn.clicked()
        }
    }

    component FieldBox: TextField {
        color: Tokens.ink
        placeholderTextColor: Tokens.inkFaint
        font.family: Tokens.ui
        font.pixelSize: Tokens.fSmall
        leftPadding: 12
        rightPadding: 12
        implicitHeight: 38
        background: Rectangle {
            radius: Tokens.radius
            color: Tokens.tint5
            border.width: activeFocus ? 2 : Tokens.border
            border.color: activeFocus ? Tokens.ink : Tokens.line
        }
    }

    component SummaryRow: Row {
        property string label: ""
        property string value: ""
        width: parent.width
        Text {
            width: 170
            text: parent.label
            color: Tokens.inkMuted
            font.family: Tokens.ui
            font.pixelSize: Tokens.fSmall
        }
        Text {
            width: parent.width - 170
            text: parent.value
            color: Tokens.ink
            font.family: Tokens.mono
            font.pixelSize: Tokens.fSmall
            elide: Text.ElideRight
        }
    }
}
