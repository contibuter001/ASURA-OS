// User Settings page helpers shared between Hub.qml and Node tests.
// Keeps user pages under ~/.local/share/toren/hub/pages/<id>/ isolated from
// /usr/share/toren/, grouped under "Yours", searchable, non-shadowing, and
// restricted to qs.Ui controls + explicit error-card states.

var BUILTIN_SECTIONS = {
    "desktop-shell": true, "desktop": true,
    "global": true, "updates": true,
    "displays": true, "connections": true, "input": true, "cursor": true, "gpu": true,
    "lockscreen": true, "toren": true,
    "windowmanager": true, "windows": true, "windowrules": true, "appoverrides": true, "keybinds": true,
    "performance": true, "session": true, "autostart": true, "environment": true, "fastfetch": true,
    "addons": true, "agent": true, "ai": true, "about": true,
    "bar": true, "frame": true, "bar-studio": true, "widgets": true,
    "launcher": true, "profile": true, "recording": true
};

var UI_CONTROL_KEYS = [
    "Tokens",
    "SettingCard", "SettingRow",
    "Btn", "Seg", "Toggle", "Sw", "Step", "Slid", "Field",
    "Chips", "Multi", "PickBar", "Picker", "Gallery",
    "Section", "Tabs", "Empty", "Reg"
];

function titleFromId(id) {
    return String(id || "").split("-").filter(function (p) { return p.length > 0; })
        .map(function (p) { return p.charAt(0).toUpperCase() + p.slice(1); }).join(" ");
}

function builtinKeySet(builtinGroups) {
    var set = {};
    for (var k in BUILTIN_SECTIONS)
        set[k] = true;
    var groups = Array.isArray(builtinGroups) ? builtinGroups : [];
    for (var gi = 0; gi < groups.length; gi++) {
        var items = (groups[gi] && Array.isArray(groups[gi].items)) ? groups[gi].items : [];
        for (var ii = 0; ii < items.length; ii++) {
            if (items[ii] && items[ii].key)
                set[String(items[ii].key)] = true;
        }
    }
    return set;
}

function isValidPageId(id) {
    return /^[a-z0-9][a-z0-9-]*$/.test(String(id || ""));
}

function filterAndNormalize(rawEntries, builtinGroups) {
    var entries = Array.isArray(rawEntries) ? rawEntries : [];
    var reserved = builtinKeySet(builtinGroups);
    var seen = {};
    var out = [];

    for (var i = 0; i < entries.length; i++) {
        var e = entries[i];
        if (!e || typeof e !== "object")
            continue;
        var id = String(e.id || "").trim();
        if (!isValidPageId(id) || reserved[id] || seen[id])
            continue;
        seen[id] = true;
        var pageUrl = String(e.pageUrl || "");
        if (!pageUrl && e.dir)
            pageUrl = "file://" + String(e.dir).replace(/\/+$/, "") + "/Page.qml";
        out.push({
            id: id,
            title: String(e.title || titleFromId(id)),
            icon: String(e.icon || (e.forPlugin ? "extension" : "tune")),
            group: "Yours",
            keywords: Array.isArray(e.keywords) ? e.keywords.map(String) : [],
            forPlugin: e.forPlugin ? String(e.forPlugin) : "",
            dir: e.dir ? String(e.dir) : "",
            pageUrl: pageUrl,
            rows: Array.isArray(e.rows) ? e.rows : [],
            auditOk: e.auditOk !== false,
            auditError: e.auditError ? String(e.auditError) : ""
        });
    }
    return out;
}

function mergeGroups(builtinGroups, userPages) {
    var base = Array.isArray(builtinGroups) ? builtinGroups.slice() : [];
    var pages = Array.isArray(userPages) ? userPages : [];
    if (pages.length === 0)
        return base;

    var yoursItems = [];
    for (var i = 0; i < pages.length; i++) {
        var p = pages[i];
        yoursItems.push({
            key: p.id,
            name: p.title,
            icon: p.icon || "tune",
            userPage: true
        });
    }
    var yoursGroup = { name: "YOURS", alwaysFold: true, items: yoursItems };

    // Keep the trailing unnamed divider group (About) at the very bottom.
    if (base.length > 0 && base[base.length - 1] && base[base.length - 1].name === "") {
        var head = base.slice(0, base.length - 1);
        head.push(yoursGroup);
        head.push(base[base.length - 1]);
        return head;
    }
    base.push(yoursGroup);
    return base;
}

function appendSearchEntries(baseEntries, userPages) {
    var out = Array.isArray(baseEntries) ? baseEntries.slice() : [];
    var pages = Array.isArray(userPages) ? userPages : [];

    for (var i = 0; i < pages.length; i++) {
        var p = pages[i];
        var kw = Array.isArray(p.keywords) ? p.keywords.join(" ") : "";
        out.push({
            section: p.id,
            sectionName: p.title,
            group: "Yours",
            tab: "",
            label: p.title,
            desc: "",
            kw: kw,
            key: "",
            isPage: true
        });
        var rows = Array.isArray(p.rows) ? p.rows : [];
        for (var ri = 0; ri < rows.length; ri++) {
            var r = rows[ri];
            if (!r || !r.label)
                continue;
            var optkw = Array.isArray(r.opts)
                ? r.opts.filter(function (o) { return typeof o === "string" && /^[a-z0-9][a-z0-9 ._/-]*$/.test(o); }).join(" ")
                : "";
            out.push({
                section: p.id,
                sectionName: p.title,
                group: r.group || "Yours",
                tab: r.tab || "",
                label: String(r.label),
                desc: String(r.desc || ""),
                kw: (optkw + " " + kw).trim(),
                key: String(r.key || ""),
                isPage: false
            });
        }
    }
    return out;
}

function extractSchemaRows(sourceText) {
    var text = String(sourceText || "");
    var m = text.match(/var\s+rows\s*=\s*(\[[\s\S]*?\])\s*;?/);
    if (!m)
        return [];
    try {
        var parsed = JSON.parse(m[1]);
        return Array.isArray(parsed) ? parsed : [];
    } catch (e) {
        return [];
    }
}

function resolveLoadError(pageMeta, loaderIsError, runtimeErrorText) {
    if (pageMeta && pageMeta.auditOk === false) {
        return {
            failed: true,
            title: "Could not load page",
            detail: (pageMeta.title || pageMeta.id) + ": " + (pageMeta.auditError || "failed audit checks")
        };
    }
    if (loaderIsError || runtimeErrorText) {
        var name = pageMeta ? (pageMeta.title || pageMeta.id) : "Page";
        var msg = runtimeErrorText ? String(runtimeErrorText) : "Page.qml failed to compile or instantiate";
        return {
            failed: true,
            title: "Could not load page",
            detail: name + ": " + msg
        };
    }
    return { failed: false, title: "", detail: "" };
}

function buildUiKit(rawMap) {
    var kit = {};
    if (!rawMap || typeof rawMap !== "object")
        return kit;
    for (var i = 0; i < UI_CONTROL_KEYS.length; i++) {
        var k = UI_CONTROL_KEYS[i];
        if (rawMap[k] !== undefined)
            kit[k] = rawMap[k];
    }
    return kit;
}

if (typeof module !== "undefined" && module.exports) {
    module.exports = {
        BUILTIN_SECTIONS: BUILTIN_SECTIONS,
        UI_CONTROL_KEYS: UI_CONTROL_KEYS,
        builtinKeySet: builtinKeySet,
        isValidPageId: isValidPageId,
        filterAndNormalize: filterAndNormalize,
        mergeGroups: mergeGroups,
        appendSearchEntries: appendSearchEntries,
        extractSchemaRows: extractSchemaRows,
        resolveLoadError: resolveLoadError,
        buildUiKit: buildUiKit
    };
}
