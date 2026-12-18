pragma Singleton
pragma ComponentBehavior: Bound

import qs.modules.common
import qs.modules.common.functions
import QtQuick
import Quickshell
import Quickshell.Io

Singleton {
    id: root
    // property string cliphistBinary: FileUtils.trimFileProtocol(`${Directories.home}/.cargo/bin/stash`)
    property string cliphistBinary: "cliphist"
    property real pasteDelay: 0.05
    property string pressPasteCommand: "ydotool key -d 1 29:1 47:1 47:0 29:0"
    property bool sloppySearch: Config.options?.search.sloppy ?? false
    property real scoreThreshold: 0.2
    property list<string> entries: []
    readonly property var preparedEntries: entries.map(a => ({
        name: Fuzzy.prepare(`${a.replace(/^\s*\S+\s+/, "")}`),
        entry: a
    }))
    function fuzzyQuery(search: string): var {
        if (search.trim() === "") {
            return entries;
        }
        if (root.sloppySearch) {
            const results = entries.slice(0, 100).map(str => ({
                entry: str,
                score: Levendist.computeTextMatchScore(str.toLowerCase(), search.toLowerCase())
            })).filter(item => item.score > root.scoreThreshold)
                .sort((a, b) => b.score - a.score)
            return results
                .map(item => item.entry)
        }

        return Fuzzy.go(search, preparedEntries, {
            all: true,
            key: "name"
        }).map(r => {
            return r.obj.entry
        });
    }

    function entryIsImage(entry) {
        return !!(/^\d+\t\[\[.*binary data.*\d+x\d+.*\]\]$/.test(entry))
    }

    function refresh() {
        readProc.buffer = []
        readProc.running = true
    }

    function entryId(entry) {
        return `${entry}`.split("\t")[0].trim();
    }

    function copy(entry) {
        const id = root.entryId(entry);
        if (id.match(/^\d+$/)) {
            Quickshell.execDetached(["bash", "-c", `toren clipboard list --json >/dev/null 2>&1 && toren-shell call clipboard.copy '{"entry":${id}}' >/dev/null 2>&1 || (printf '${StringUtils.shellSingleQuoteEscape(entry)}' | ${root.cliphistBinary} decode | wl-copy)`]);
            return;
        }
        if (root.cliphistBinary.includes("cliphist"))
            Quickshell.execDetached(["bash", "-c", `printf '${StringUtils.shellSingleQuoteEscape(entry)}' | ${root.cliphistBinary} decode | wl-copy`]);
        else {
            const entryNumber = entry.split("\t")[0];
            Quickshell.execDetached(["bash", "-c", `${root.cliphistBinary} decode ${entryNumber} | wl-copy`]);
        }
    }

    function paste(entry) {
        // Copy then paste into the focused window.
        const id = root.entryId(entry);
        if (id.match(/^\d+$/)) {
            Quickshell.execDetached(["bash", "-c", `toren-shell call clipboard.copy '{"entry":${id}}' >/dev/null 2>&1 || printf '${StringUtils.shellSingleQuoteEscape(entry)}' | ${root.cliphistBinary} decode | wl-copy; sleep 0.05; hyprctl dispatch sendshortcut SHIFT,Insert,activewindow >/dev/null 2>&1`]);
            return;
        }
        if (root.cliphistBinary.includes("cliphist"))
            Quickshell.execDetached(["bash", "-c", `printf '${StringUtils.shellSingleQuoteEscape(entry)}' | ${root.cliphistBinary} decode | wl-copy && sleep 0.05 && hyprctl dispatch sendshortcut SHIFT,Insert,activewindow >/dev/null 2>&1`]);
        else {
            const entryNumber = entry.split("\t")[0];
            Quickshell.execDetached(["bash", "-c", `${root.cliphistBinary} decode ${entryNumber} | wl-copy; sleep 0.05; hyprctl dispatch sendshortcut SHIFT,Insert,activewindow >/dev/null 2>&1`]);
        }
    }

    function copyAndPaste(entry) {
        root.paste(entry);
    }

    function pinEntry(entry) {
        const id = root.entryId(entry);
        if (!id.match(/^\d+$/)) return;
        Quickshell.execDetached(["bash", "-c", `toren clipboard pin ${id} >/dev/null 2>&1`]);
        root.refresh();
    }

    function superpaste(count, isImage = false) {
        // Find entries
        const targetEntries = entries.filter(entry => {
            if (!isImage) return true;
            return entryIsImage(entry);
        }).slice(0, count)
        const pasteCommands = [...targetEntries].reverse().map(entry => `printf '${StringUtils.shellSingleQuoteEscape(entry)}' | ${root.cliphistBinary} decode | wl-copy && sleep ${root.pasteDelay} && ${root.pressPasteCommand}`)
        // Act
        Quickshell.execDetached(["bash", "-c", pasteCommands.join(` && sleep ${root.pasteDelay} && `)]);
    }

    Process {
        id: deleteProc
        property string entry: ""
        command: ["bash", "-c", `id='${StringUtils.shellSingleQuoteEscape(root.entryId(deleteProc.entry))}'; if echo "$id" | grep -qE '^[0-9]+$'; then toren clipboard delete "$id" >/dev/null 2>&1 || echo '${StringUtils.shellSingleQuoteEscape(deleteProc.entry)}' | ${root.cliphistBinary} delete; else echo '${StringUtils.shellSingleQuoteEscape(deleteProc.entry)}' | ${root.cliphistBinary} delete; fi`]
        function deleteEntry(entry) {
            deleteProc.entry = entry;
            deleteProc.running = true;
            deleteProc.entry = "";
        }
        onExited: (exitCode, exitStatus) => {
            root.refresh();
        }
    }

    function deleteEntry(entry) {
        deleteProc.deleteEntry(entry);
    }

    Process {
        id: wipeProc
        command: ["bash", "-c", "toren clipboard clear >/dev/null 2>&1 || " + root.cliphistBinary + " wipe"]
        onExited: (exitCode, exitStatus) => {
            root.refresh();
        }
    }

    function wipe() {
        wipeProc.running = true;
    }

    Connections {
        target: Quickshell
        function onClipboardTextChanged() {
            delayedUpdateTimer.restart()
        }
    }

    Timer {
        id: delayedUpdateTimer
        interval: Config.options.hacks.arbitraryRaceConditionDelay
        repeat: false
        onTriggered: {
            root.refresh()
        }
    }

    Process {
        id: readProc
        property list<string> buffer: []

        command: ["bash", "-c", `
toren clipboard list --json 2>/dev/null | python3 -c '
import json,sys
try:
    items=json.load(sys.stdin)
except Exception:
    sys.exit(2)
for e in items:
    i=e.get("id","")
    kind=e.get("kind","")
    starred = " *" if e.get("starred") else ""
    if kind=="image":
        mime=e.get("mime","image")
        w=e.get("thumbW",0); h=e.get("thumbH",0)
        print(f"{i}\t[[ binary data {mime} {w}x{h} ]]"+starred)
    else:
        p=(e.get("preview") or "").replace("\n"," ")
        print(f"{i}\t{p}"+starred)
' 2>/dev/null || ${root.cliphistBinary} list
`]

        stdout: SplitParser {
            onRead: (line) => {
                readProc.buffer.push(line)
            }
        }

        onExited: (exitCode, exitStatus) => {
            if (exitCode === 0) {
                root.entries = readProc.buffer
            } else if (exitCode === 1) {
                root.entries = []
            } else {
                console.error("[Cliphist] Failed to refresh with code", exitCode, "and status", exitStatus)
            }
        }
    }

    IpcHandler {
        target: "cliphistService"

        function update(): void {
            root.refresh()
        }
    }
}
