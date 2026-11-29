pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Controls
import Quickshell
import Quickshell.Io
import qs.Ui
import qs.Ui.Singletons

// AI & coding agents. Three cards, all from commands that already exist, with no
// server behind them:
//   Coding tools  `toren-agent status --json` (Toren's skills) and
//                 `toren-prowl status` (project search with secrets masked), one
//                 switch each, wired and unwired one tool at a time;
//   API keys      `toren-agent keys --json`: which key variables are set and the
//                 file and line that set them, never a key's value;
//   Machine map   `toren map`, the Markdown description of this machine that
//                 coding agents read.
Item {
    id: pg

    property var hub

    property var agents: []     // toren-agent status --json
    property var prowl: []      // toren-prowl status
    property var keys: ({ variables: [], logins: [] })
    property string mapWritten: ""
    property string busy: ""    // the tool id being changed, so its switches wait
    readonly property string mapDir: (Quickshell.env("XDG_DATA_HOME") || (Quickshell.env("HOME") + "/.local/share")) + "/toren/machine"

    // one row per coding tool, from both lists: Toren's skills reach four tools,
    // prowl eight, and most overlap. Installed tools first.
    readonly property var tools: {
        var by = {}, order = [];
        function add(id, name) {
            if (!by[id]) { by[id] = { id: id, name: name, installed: false, skills: null, search: null }; order.push(id); }
            return by[id];
        }
        for (var i = 0; i < pg.agents.length; i++) {
            var a = pg.agents[i], t = add(a.id, a.name);
            t.installed = t.installed || a.inPath === true;
            t.skills = a.wired === true;
        }
        for (var j = 0; j < pg.prowl.length; j++) {
            var p = pg.prowl[j], u = add(p.id, p.name);
            u.installed = u.installed || p.installed === true;
            u.search = p.wired === true;
        }
        var out = order.map(function (id) { return by[id]; });
        out.sort(function (x, y) { return (y.installed - x.installed) || x.name.localeCompare(y.name); });
        return out;
    }
    readonly property var keyRows: (pg.keys.variables || []).filter(function (v) { return v.set || (v.sources && v.sources.length > 0); })
    readonly property var loginRows: (pg.keys.logins || []).filter(function (l) { return l.present; })

    function refresh() {
        agentStatus.running = true;
        prowlStatus.running = true;
        keyStatus.running = true;
        mapStamp.running = true;
    }
    Component.onCompleted: refresh()

    function toggle(tool, kind, on) {
        if (pg.busy !== "") return;
        pg.busy = tool.id;
        change.command = kind === "skills"
            ? ["toren-agent", on ? "wire" : "unwire", tool.id]
            : ["toren-prowl", on ? "wire" : "unwire", tool.id];
        change.running = true;
    }

    Process {
        id: agentStatus
        command: ["toren-agent", "status", "--json"]
        stdout: StdioCollector { onStreamFinished: { try { pg.agents = JSON.parse(text) || []; } catch (e) { pg.agents = []; } } }
    }
    Process {
        id: prowlStatus
        command: ["toren-prowl", "status"]
        stdout: StdioCollector { onStreamFinished: { try { pg.prowl = JSON.parse(text) || []; } catch (e) { pg.prowl = []; } } }
    }
    Process {
        id: keyStatus
        command: ["toren-agent", "keys", "--json"]
        stdout: StdioCollector { onStreamFinished: { try { pg.keys = JSON.parse(text); } catch (e) { pg.keys = { variables: [], logins: [] }; } } }
    }
    Process {
        id: mapStamp
        command: ["sh", "-c", "date -r \"$1/README.md\" '+%Y-%m-%d %H:%M' 2>/dev/null", "sh", pg.mapDir]
        stdout: StdioCollector { onStreamFinished: pg.mapWritten = text.trim() }
    }
    Process {
        id: change
        onExited: { pg.busy = ""; agentStatus.running = true; prowlStatus.running = true; }
    }
    Process {
        id: writeMap
        command: ["toren", "map"]
        onExited: mapStamp.running = true
    }

    // ── head ──
    Column {
        id: head
        anchors { left: parent.left; right: parent.right; top: parent.top }
        spacing: Tokens.s3
        Text {
            text: I18n.tr("AI & coding agents"); color: Tokens.ink
            font.family: Tokens.display; font.pixelSize: Tokens.fTitle
        }
        Text {
            width: Math.min(parent.width, 720)
            text: I18n.tr("Connect coding tools to Toren's skills and to project search with secrets masked, see where your API keys come from, and keep a map of this machine for agents to read.")
            color: Tokens.inkMuted; font.family: Tokens.ui
            font.pixelSize: Tokens.fBody; wrapMode: Text.WordWrap
        }
    }

    Flickable {
        id: flick
        anchors { left: parent.left; right: parent.right; top: head.bottom; bottom: parent.bottom; topMargin: Tokens.s5 }
        contentWidth: width
        contentHeight: col.height + Tokens.s5
        clip: true
        boundsBehavior: Flickable.StopAtBounds
        ScrollBar.vertical: ScrollRail { policy: ScrollBar.AsNeeded }
        WheelScroll { }

        Column {
            id: col
            width: Math.min(flick.width - Tokens.s3, Tokens.px(860))
            spacing: Tokens.s5

            // ── coding tools ──
            SettingCard {
                width: col.width
                title: I18n.tr("CODING TOOLS")
                summary: pg.tools.filter(function (t) { return t.installed; }).length + " " + I18n.tr("INSTALLED")

                Repeater {
                    model: pg.tools
                    SettingRow {
                        id: trow
                        required property var modelData
                        required property int index
                        anchors.left: parent.left
                        anchors.right: parent.right
                        divider: index > 0
                        label: trow.modelData.name
                        desc: trow.modelData.installed ? I18n.tr("Installed") : I18n.tr("Not installed: connecting it now takes effect once it is")
                        opacity: trow.modelData.installed ? 1 : 0.6
                        controlWidth: Tokens.px(300)

                        Row {
                            anchors.right: parent.right
                            anchors.verticalCenter: parent.verticalCenter
                            spacing: Tokens.s4
                            Repeater {
                                model: [
                                    { kind: "skills", label: I18n.tr("Toren skills"), on: trow.modelData.skills },
                                    { kind: "search", label: I18n.tr("Code search"), on: trow.modelData.search }
                                ]
                                Row {
                                    id: sw
                                    required property var modelData
                                    spacing: Tokens.s2
                                    Text {
                                        anchors.verticalCenter: parent.verticalCenter
                                        text: sw.modelData.label
                                        color: sw.modelData.on === null ? Tokens.inkFaint : Tokens.inkDim
                                        font.family: Tokens.ui; font.pixelSize: Tokens.fSmall
                                    }
                                    Sw {
                                        visible: sw.modelData.on !== null
                                        anchors.verticalCenter: parent.verticalCenter
                                        on: sw.modelData.on === true
                                        enabled: pg.busy === ""
                                        opacity: pg.busy === trow.modelData.id ? 0.5 : 1
                                        onToggled: (v) => pg.toggle(trow.modelData, sw.modelData.kind, v)
                                    }
                                    Text {
                                        visible: sw.modelData.on === null
                                        anchors.verticalCenter: parent.verticalCenter
                                        width: Tokens.px(44)
                                        horizontalAlignment: Text.AlignHCenter
                                        text: "—"
                                        color: Tokens.inkFaint
                                        font.family: Tokens.ui; font.pixelSize: Tokens.fSmall
                                    }
                                }
                            }
                        }
                    }
                }
                SettingRow {
                    anchors.left: parent.left
                    anchors.right: parent.right
                    visible: pg.tools.length === 0
                    label: I18n.tr("No coding tools found")
                    desc: I18n.tr("toren-agent and toren-prowl did not answer; is Toren up to date?")
                }
            }

            // ── API keys ──
            SettingCard {
                width: col.width
                title: I18n.tr("API KEYS")
                summary: (pg.keyRows.length + pg.loginRows.length) + " " + I18n.tr("FOUND")

                Repeater {
                    model: pg.keyRows
                    SettingRow {
                        id: krow
                        required property var modelData
                        required property int index
                        anchors.left: parent.left
                        anchors.right: parent.right
                        divider: index > 0
                        label: krow.modelData.provider
                        desc: krow.modelData.name + " · " + (krow.modelData.set ? I18n.tr("set in this session") : I18n.tr("not set in this session; log in again to load it"))
                        eg: (krow.modelData.sources || []).map(function (s) { return s.file + ":" + s.line; }).join("   ")
                    }
                }
                Repeater {
                    model: pg.loginRows
                    SettingRow {
                        id: lrow
                        required property var modelData
                        required property int index
                        anchors.left: parent.left
                        anchors.right: parent.right
                        divider: pg.keyRows.length > 0 || index > 0
                        label: lrow.modelData.tool
                        desc: I18n.tr("Signed in with its own login")
                        eg: lrow.modelData.file
                    }
                }
                SettingRow {
                    anchors.left: parent.left
                    anchors.right: parent.right
                    visible: pg.keyRows.length === 0 && pg.loginRows.length === 0
                    label: I18n.tr("No API keys found")
                    desc: I18n.tr("Toren looks in your shell's startup files, ~/.config/environment.d and the session's environment. Key values are never shown.")
                }
            }

            // ── machine map ──
            SettingCard {
                width: col.width
                title: I18n.tr("MACHINE MAP")
                summary: pg.mapWritten !== "" ? pg.mapWritten : I18n.tr("NOT WRITTEN YET")

                SettingRow {
                    anchors.left: parent.left
                    anchors.right: parent.right
                    label: I18n.tr("Map of this machine")
                    desc: pg.mapWritten !== ""
                        ? I18n.tr("Written %1. Hardware, installed software, services and the Toren files you changed, for coding agents to read.").arg(pg.mapWritten)
                        : I18n.tr("Hardware, installed software, services and the Toren files you changed, for coding agents to read. No file contents or secrets are copied.")
                    eg: pg.mapDir.replace(Quickshell.env("HOME"), "~")
                    controlWidth: Tokens.px(230)
                    Row {
                        anchors.right: parent.right
                        anchors.verticalCenter: parent.verticalCenter
                        spacing: Tokens.s2
                        Btn {
                            text: pg.mapWritten !== "" ? I18n.tr("Refresh") : I18n.tr("Write it")
                            primary: pg.mapWritten === ""
                            armed: !writeMap.running
                            onAct: writeMap.running = true
                        }
                        Btn {
                            text: I18n.tr("Open")
                            armed: pg.mapWritten !== ""
                            onAct: Quickshell.execDetached(["xdg-open", pg.mapDir])
                        }
                    }
                }
            }
        }
    }
}
