import fs from "node:fs";
import vm from "node:vm";
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import test from "node:test";

// The Hub catalogue is three lists that must agree: the rail groups, the
// pageFile map and the search index's sectionRows. They are all hand-written
// in Hub.qml, so they drift — a page with no file rendered the porting plate,
// a schema page missing from sectionRows was invisible to search, and two
// sections answering to "Desktop" made search results and saved sections
// ambiguous. These tests pin the agreement instead of rediscovering it.

const hubDir = new URL("./", import.meta.url);
const hub = fs.readFileSync(new URL("Hub.qml", hubDir), "utf8");

// the rail catalogue: keys and names, in order
const groupsBlock = hub.match(/readonly property var groups: \[([\s\S]*?)\n    \]\n/)[1];
const items = [...groupsBlock.matchAll(/\{\s*key:\s*"([^"]+)",\s*name:\s*"([^"]+)"/g)]
    .map(m => ({ key: m[1], name: m[2] }));

test("rail names are unique and keys are unique", () => {
    assert.ok(items.length >= 15, `expected the full catalogue, parsed ${items.length}`);
    const dup = (list) => list.filter((v, i) => list.indexOf(v) !== i);
    assert.deepEqual(dup(items.map(i => i.name)), [], "duplicate rail names");
    assert.deepEqual(dup(items.map(i => i.key)), [], "duplicate rail keys");
});

test("every rail section has a page file that exists", () => {
    const pageFileBody = hub.match(/function pageFile\(s\) \{([\s\S]*?)\n    \}/)[1];
    for (const { key } of items) {
        const m = pageFileBody.match(new RegExp(`"${key}":\\s*"([A-Za-z]+)"`))
            || pageFileBody.match(new RegExp(`map\\.${key}\\s*=\\s*"([A-Za-z]+)"`));
        assert.ok(m, `${key} has no pageFile entry`);
        const file = new URL(`pages/${m[1]}.qml`, hubDir);
        assert.ok(fs.existsSync(file), `${key} -> ${file.pathname} does not exist`);
    }
});

test("the search index covers the schema-backed pages, Global included", () => {
    const sectionRows = hub.match(/readonly property var sectionRows: \(\{([\s\S]*?)\n    \}\)/)[1];
    for (const key of ["global", "desktop-shell", "windowmanager", "input", "gpu", "displays"]) {
        assert.ok(sectionRows.includes(`"${key}":`), `sectionRows has no ${key} rows for search`);
    }
    assert.ok(hub.includes('import "schema/GlobalPage.js" as GlobalSchema'),
        "GlobalSchema is not imported, so its rows cannot be indexed");
});

test("no dead catalogue machinery remains in Hub.qml", () => {
    // jpName was an all-empty map rendered as a blank seal in every search
    // result; pageMeta was always the empty fallback; isWired/wired marked a
    // ported/unported split that no longer exists (every section has a page).
    for (const dead of ["jpName", "pageMeta", "isWired", "wired: true", "wired === true"]) {
        assert.ok(!hub.includes(dead), `Hub.qml still carries dead "${dead}"`);
    }
});

test("the sheet's steppers and sliders share one range accessor", () => {
    const sheet = fs.readFileSync(new URL("SettingsSheet.qml", hubDir), "utf8");
    assert.ok(sheet.includes("function rowLo"), "rowLo helper missing");
    assert.ok(sheet.includes("function rowHi"), "rowHi helper missing");
    assert.match(sheet, /from:\s*sheet\.rowLo\(srow\.r\)/, "a stepper still reads lo directly");
    assert.match(sheet, /to:\s*sheet\.rowHi\(srow\.r/, "a stepper still reads hi directly");
});

function loadRows(name) {
    const source = fs.readFileSync(new URL(`schema/${name}`, hubDir), "utf8").replace(/^\.pragma library\s*/, "");
    const context = {};
    vm.createContext(context);
    vm.runInContext(source, context);
    return context.rows;
}

test("desktop-shell rows cover the audited Config.qml settings, all ranged", () => {
    const rows = loadRows("DesktopShellPage.js");
    const keys = new Set(rows.map(r => r.key));
    for (const key of [
        "bar.resources.cpuWarningThreshold",
        "appearance.transparency.contentTransparency",
        "apps.terminal",
        "tray.showItemId", "sidebar.quickSliders.showMic", "osk.layout",
    ]) {
        assert.ok(keys.has(key), `DesktopShellPage has no row for ${key}`);
    }
    for (const r of rows) {
        if (r.ctl === "step" || r.ctl === "slid") {
            const ranged = (r.lo !== undefined && r.hi !== undefined)
                || (r.from !== undefined && r.to !== undefined);
            assert.ok(ranged, `${r.key} (${r.ctl}) carries no range`);
        }
        assert.ok(r.label, `row ${r.key} has no label`);
    }
});

test("the settings window is sharp-edged, other surfaces keep their defaults", () => {
    const tokens = fs.readFileSync(new URL("../Ui/Singletons/Tokens.qml", hubDir), "utf8");
    assert.ok(tokens.includes("radiusOverride"), "Tokens has no radius override for a sharp surface");
    assert.ok(tokens.includes("radiusCardOverride"), "Tokens has no radiusCard override for a sharp surface");
    const entry = fs.readFileSync(new URL("../hub.qml", hubDir), "utf8");
    assert.match(entry, /property: "radiusOverride"; value: 0/, "hub.qml does not bind sharp radii");
    assert.match(entry, /property: "radiusCardOverride"; value: 0/, "hub.qml does not bind sharp card radii");
    // Pill corners stay round even when the settings window forces radius 0.
    // Sw is allowed two: the track and the knob. Buttons and segments stay square.
    const pill = /radius: Tokens\.cards \? (height \/ 2|Tokens\.px\(8\))/g;
    for (const [name, allowed] of [["Sw.qml", 2], ["Btn.qml", 0], ["Seg.qml", 0]]) {
        const src = fs.readFileSync(new URL(`../Ui/${name}`, hubDir), "utf8");
        assert.equal((src.match(pill) || []).length, allowed,
            `${name} has an unexpected number of pill corners in the card look`);
    }
});

test("DesktopShellPage.js is what its generator writes", (t) => {
    const gen = spawnSync("python3", [new URL("schema/desktop-shell-rows.py", hubDir).pathname], { encoding: "utf8" });
    if (gen.error) {
        t.skip(`python3 unavailable: ${gen.error.message}`);
        return;
    }
    assert.equal(gen.status, 0, `generator failed: ${gen.stderr}`);
    const committed = fs.readFileSync(new URL("schema/DesktopShellPage.js", hubDir), "utf8");
    assert.equal(gen.stdout, committed,
        "DesktopShellPage.js has drifted from desktop-shell-rows.py; regenerate it");
});

test("the settings window has red-dot close and yellow-dot minimise controls", () => {
    const entry = fs.readFileSync(new URL("../hub.qml", hubDir), "utf8");
    assert.match(entry, /id:\s*exitBtn[\s\S]*anchors\s*\{[^}]*right:\s*parent\.right[^}]*verticalCenter:\s*parent\.verticalCenter[\s\S]*radius:\s*width\s*\/\s*2[\s\S]*Tokens\.alert[\s\S]*onTapped:\s*hubItem\.requestQuit\(\)/,
        "hub.qml has no top-right red-dot close/exit button routed through hubItem.requestQuit()");
    assert.match(entry, /Accessible\.name:\s*I18n\.tr\("Exit"\)/,
        "the titlebar close button has no Exit accessible name");
    assert.doesNotMatch(entry, /text:\s*"close"/,
        "the red-dot close button should not carry a close glyph");
    assert.match(entry, /id:\s*titlebar[\s\S]*color:\s*Tokens\.tint5[\s\S]*bottom:\s*parent\.bottom[\s\S]*color:\s*Tokens\.line[\s\S]*anchors\.horizontalCenter:\s*parent\.horizontalCenter[\s\S]*text:\s*I18n\.tr\("Toren Settings"\)/,
        "the settings title bar should centre the title and draw a bottom border");
    assert.match(entry, /id:\s*minBtn[\s\S]*anchors\s*\{[^}]*right:\s*exitBtn\.left[^}]*verticalCenter:\s*parent\.verticalCenter[\s\S]*radius:\s*width\s*\/\s*2[\s\S]*Tokens\.caution[\s\S]*onTapped:\s*win\.minimized\s*=\s*true/,
        "hub.qml has no yellow-dot minimise button wired to the window's minimized state");
});

test("settings sheet keeps card/row models stable across draft edits and hub window resizable", () => {
    const sheet = fs.readFileSync(new URL("SettingsSheet.qml", hubDir), "utf8");
    assert.ok(sheet.includes("readonly property var structRows:"),
        "SettingsSheet must separate structural rows from draft-gated visibility");
    assert.match(sheet, /model:\s*card\.allGroupRows/,
        "SettingRow Repeater must bind to structural group rows, not draft-filtered rows");
    const entry = fs.readFileSync(new URL("../hub.qml", hubDir), "utf8");
    assert.ok(!entry.includes("maximumSize:"),
        "hub.qml must not lock maximumSize and block compositor/user resizing");
});
