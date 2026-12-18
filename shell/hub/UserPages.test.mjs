import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import assert from "node:assert/strict";
import test from "node:test";
import { createRequire } from "node:module";

const require = createRequire(import.meta.url);
const UserPages = require("./UserPages.js");

const hubSource = fs.readFileSync(new URL("./Hub.qml", import.meta.url), "utf8");

function scanPagesDir(pagesRoot) {
    if (!fs.existsSync(pagesRoot))
        return [];
    const dirs = fs.readdirSync(pagesRoot, { withFileTypes: true })
        .filter((d) => d.isDirectory())
        .map((d) => d.name)
        .sort();
    const out = [];
    for (const dirName of dirs) {
        const dir = path.join(pagesRoot, dirName);
        const manifestPath = path.join(dir, "manifest.json");
        if (!fs.existsSync(manifestPath))
            continue;
        let mf;
        try {
            mf = JSON.parse(fs.readFileSync(manifestPath, "utf8"));
        } catch (err) {
            out.push({ id: dirName, title: dirName, dir, auditOk: false, auditError: "invalid manifest.json", rows: [] });
            continue;
        }
        const schemaPath = path.join(dir, "schema.js");
        const rows = fs.existsSync(schemaPath)
            ? UserPages.extractSchemaRows(fs.readFileSync(schemaPath, "utf8"))
            : [];
        const pageQmlPath = path.join(dir, "Page.qml");
        const pageSource = fs.existsSync(pageQmlPath) ? fs.readFileSync(pageQmlPath, "utf8") : "";
        const broken = !fs.existsSync(pageQmlPath) || /import\s+Broken\.Invalid/.test(pageSource);
        out.push({
            id: mf.id || dirName,
            title: mf.title || dirName,
            icon: mf.icon || "tune",
            group: mf.group || "Yours",
            keywords: mf.keywords || [],
            forPlugin: mf.forPlugin || "",
            dir,
            pageUrl: `file://${pageQmlPath}`,
            rows,
            auditOk: !broken,
            auditError: broken ? "Page.qml missing or invalid" : "",
        });
    }
    return out;
}

test("user pages are discovered in ~/.local/share/toren/hub/pages and grouped under Yours", () => {
    const tmp = fs.mkdtempSync(path.join(os.tmpdir(), "toren-user-pages-"));
    const pagesRoot = path.join(tmp, "toren", "hub", "pages");

    // Create a valid user page and one attempting to shadow "displays".
    const notesDir = path.join(pagesRoot, "notes");
    fs.mkdirSync(notesDir, { recursive: true });
    fs.writeFileSync(path.join(notesDir, "manifest.json"), JSON.stringify({
        id: "notes",
        title: "Scratch Notes",
        icon: "edit",
        group: "Yours",
        keywords: ["markdown", "memo"],
    }));
    fs.writeFileSync(path.join(notesDir, "schema.js"), `.pragma library
var rows = [
  { "tab": "General", "group": "NOTES", "key": "autoSave", "ctl": "sw", "label": "Auto-save drafts", "desc": "Save notes on edit", "def": true }
];
`);
    fs.writeFileSync(path.join(notesDir, "Page.qml"), "import QtQuick\nItem {}\n");

    const shadowDir = path.join(pagesRoot, "displays");
    fs.mkdirSync(shadowDir, { recursive: true });
    fs.writeFileSync(path.join(shadowDir, "manifest.json"), JSON.stringify({
        id: "displays",
        title: "Fake Displays",
        icon: "monitor",
        group: "Yours",
        keywords: ["shadow"],
    }));
    fs.writeFileSync(path.join(shadowDir, "Page.qml"), "import QtQuick\nItem {}\n");

    const builtinGroups = [
        { name: "DEVICES", items: [{ key: "displays", name: "Displays" }] },
        { name: "", items: [{ key: "about", name: "About" }] },
    ];
    const discovered = UserPages.filterAndNormalize(scanPagesDir(pagesRoot), builtinGroups);

    // Built-in section "displays" must not be shadowed.
    assert.deepEqual(discovered.map((p) => p.id), ["notes"]);

    // Merged rail groups contain "YOURS" before trailing unnamed About group.
    const merged = UserPages.mergeGroups(builtinGroups, discovered);
    assert.equal(merged[1].name, "YOURS");
    assert.deepEqual(merged[1].items.map((i) => i.key), ["notes"]);
    assert.equal(merged[2].name, "");

    // Search entries include the user page and its schema rows.
    const search = UserPages.appendSearchEntries([], discovered);
    assert.ok(search.some((e) => e.isPage && e.section === "notes" && e.label === "Scratch Notes" && e.kw.includes("markdown")));
    assert.ok(search.some((e) => !e.isPage && e.section === "notes" && e.label === "Auto-save drafts" && e.key === "autoSave"));
});

test("broken user page resolves to an error card and ui kit excludes Hub internals", () => {
    const tmp = fs.mkdtempSync(path.join(os.tmpdir(), "toren-broken-page-"));
    const pagesRoot = path.join(tmp, "toren", "hub", "pages");
    const badDir = path.join(pagesRoot, "broken-widget");
    fs.mkdirSync(badDir, { recursive: true });
    fs.writeFileSync(path.join(badDir, "manifest.json"), JSON.stringify({
        id: "broken-widget",
        title: "Broken Widget",
        icon: "tune",
        group: "Yours",
        keywords: ["broken"],
    }));
    fs.writeFileSync(path.join(badDir, "Page.qml"), "import QtQuick\nimport Broken.Invalid\nItem {}\n");

    const discovered = UserPages.filterAndNormalize(scanPagesDir(pagesRoot), []);
    assert.equal(discovered.length, 1);

    const errState = UserPages.resolveLoadError(discovered[0], true, "");
    assert.equal(errState.failed, true);
    assert.equal(errState.title, "Could not load page");
    assert.match(errState.detail, /Broken Widget/);

    // Restricted ui kit passes only qs.Ui controls + Tokens and strips Hub internals.
    const kit = UserPages.buildUiKit({
        Tokens: {}, SettingCard: {}, SettingRow: {}, Btn: {}, Seg: {}, Toggle: {},
        hub: { danger: true }, Settings: { secret: true }, wmAct: () => {},
    });
    assert.ok("SettingCard" in kit && "SettingRow" in kit && "Btn" in kit && "Seg" in kit && "Toggle" in kit && "Tokens" in kit);
    assert.equal("hub" in kit, false);
    assert.equal("Settings" in kit, false);
    assert.equal("wmAct" in kit, false);
});

test("Hub.qml integrates UserPages for Yours group, search, qs.Ui kit, and error card", () => {
    assert.ok(hubSource.includes('import "UserPages.js" as UserPages'), "Hub.qml must import UserPages.js");
    assert.ok(hubSource.includes("UserPages.mergeGroups"), "Hub.qml must merge Yours group into rail");
    assert.ok(hubSource.includes("UserPages.appendSearchEntries"), "Hub.qml must include user page rows in search");
    assert.ok(hubSource.includes("UserPages.buildUiKit"), "Hub.qml must pass only qs.Ui controls to user pages");
    assert.ok(hubSource.includes("Loader.Error"), "Hub.qml must handle Loader.Error with an error card");
    assert.ok(hubSource.includes("Could not load page"), "Hub.qml must render error card instead of blank window");
});
