import QtQuick
import QtQuick.Effects
import Quickshell
import qs.Ui.Singletons
import "lib/store.js" as StoreLogic

Item {
    id: cover

    required property var item
    property string mode: "cover"       // cover | hero | plate
    property bool selected: false
    property bool active: true
    property string artOverride: ""     // a caller showing the other look in place of ours

    readonly property bool tile: mode === "cover"
    // The catalogue shows a product as its author made it: `art` is the dithered
    // bake and `artRaw` the colour original, so browse leads with the colour and
    // the dither is what a detail view (or the install) opts into.
    readonly property string coverArt: {
        const raw = String(item && item.artRaw || "");
        return raw.length > 0 ? raw : String(item && item.art || "");
    }
    readonly property bool hasArtwork: cover.coverArt !== ""
    // An app with no catalogue art shows its own icon: from item.icon, its
    // desktop entry, direct icon-theme lookup, or a category theme icon.
    // Empty only when no icon theme is available, in which case the initials
    // badge stands in.
    readonly property string appIcon: {
        if (cover.hasArtwork || !item || !item.id)
            return "";
        const tryIcon = function(name) {
            if (!name) return "";
            const s = String(name).trim();
            if (s === "") return "";
            if (s.startsWith("file://") || s.startsWith("http://") || s.startsWith("https://") || s.startsWith("/"))
                return s;
            return Quickshell.iconPath(s, true) || "";
        };

        let found = tryIcon(item.icon);
        if (found !== "") return found;

        const rawId = String(item.id);
        const cleanId = rawId
            .replace(/^(app|plugin|barstyle|theme|rice|flatpak)-/, "")
            .replace(/-(flatpak|bin|git)$/, "");
        const rawName = String(item.name || "");
        const cleanName = rawName.replace(/\s*\([^)]*\)\s*/g, "").trim();

        const candidates = [rawId, cleanId, cleanName.toLowerCase(), rawName];
        for (let i = 0; i < candidates.length; i++) {
            const c = candidates[i];
            if (!c) continue;
            const entry = DesktopEntries.heuristicLookup(c);
            if (entry && entry.icon) {
                found = tryIcon(entry.icon);
                if (found !== "") return found;
            }
            found = tryIcon(c);
            if (found !== "") return found;
        }

        const aliases = {
            "ghostty": "com.mitchellh.ghostty",
            "obsidian": "md.obsidian.Obsidian",
            "btop": "utilities-system-monitor",
            "htop": "utilities-system-monitor",
            "sysmon-glance": "utilities-system-monitor",
            "fastfetch": "utilities-terminal",
            "ripgrep": "utilities-terminal",
            "neovim": "nvim",
            "vscode": "code"
        };
        if (aliases[cleanId]) {
            found = tryIcon(aliases[cleanId]);
            if (found !== "") return found;
        }

        const cat = String(item.category || item.kind || "").toLowerCase();
        const catFallback = cat.indexOf("plugin") >= 0 ? ["preferences-plugin", "application-x-addon"]
            : cat.indexOf("bar") >= 0 ? ["preferences-desktop-display", "view-grid-symbolic"]
            : (cat.indexOf("theme") >= 0 || cat.indexOf("rice") >= 0) ? ["preferences-desktop-theme", "preferences-color"]
            : ["utilities-terminal", "applications-other"];
        for (let i = 0; i < catFallback.length; i++) {
            found = tryIcon(catFallback[i]);
            if (found !== "") return found;
        }
        return "";
    }
    readonly property real glyphSize: Math.min(cover.width, cover.height) * (cover.tile ? 0.34 : 0.4)
    // On a tile the title sits along the bottom, so the glyph rides a little high.
    readonly property real glyphLift: cover.tile ? cover.height * 0.08 : 0
    readonly property bool hasIdentity: Boolean(item && (item.id || item.name))
    readonly property string coverTitle: String(item && (item.name || item.id) || I18n.tr("Untitled"))
    readonly property color coverSurface: item && item.surface ? item.surface : Qt.lighter(Tokens.paperLift, 1.15)
    readonly property color coverAccent: item && item.accent ? item.accent : Tokens.sun
    readonly property var status: StoreLogic.statusLabels(item)
    readonly property string statusTag: (status.length > 0 && status[0] !== "AVAILABLE") ? status[0] : ""
    readonly property bool flagged: statusTag === "UPDATE" || statusTag === "ACTIVE" || statusTag === "ENABLED"
    // A product written for another window manager is drawn, not offered: the
    // tile stays in the grid so the catalogue reads whole, and desaturates with
    // its tag carrying the reason, the way an unavailable option should.
    readonly property bool foreign: StoreLogic.isUnavailable(item)

    clip: true
    Accessible.role: Accessible.Graphic
    Accessible.ignored: !cover.hasIdentity
    Accessible.name: [
        coverTitle,
        String(item && (item.categoryName || item.category) || ""),
        cover.status.map(s => I18n.tr(s)).join(", ")
    ].filter(Boolean).join(", ")

    Rectangle {
        anchors.fill: parent
        color: cover.coverSurface
        border.width: cover.tile && !cover.selected ? Tokens.border : 0
        border.color: Tokens.lineSoft
        gradient: Gradient {
            GradientStop {
                position: 0
                color: Qt.rgba(cover.coverAccent.r, cover.coverAccent.g,
                               cover.coverAccent.b, cover.tile ? 0.22 : 0.28)
            }
            GradientStop { position: 0.55; color: cover.coverSurface }
            GradientStop {
                position: 1
                color: Qt.darker(cover.coverSurface, 1.1)
            }
        }
    }

    // Blurred icon color wash in the card background
    Image {
        id: iconAmbient
        anchors.fill: parent
        visible: false
        source: cover.tile && !cover.hasArtwork ? cover.appIcon : ""
        sourceSize: Qt.size(64, 64)
        fillMode: Image.PreserveAspectCrop
        asynchronous: true
        cache: true
        smooth: true
    }

    MultiEffect {
        anchors.fill: parent
        source: iconAmbient
        visible: cover.tile && !cover.hasArtwork && iconAmbient.status === Image.Ready
        scale: 1.5
        blurEnabled: true
        blur: 1.0
        blurMax: 64
        saturation: 0.45
        brightness: -0.15
        opacity: 0.42
    }

    // Subtle icon pedestal behind app icons on grid tiles
    Rectangle {
        visible: cover.tile && !cover.hasArtwork && cover.appIcon !== ""
        width: cover.glyphSize + Tokens.s5
        height: cover.glyphSize + Tokens.s5
        anchors.centerIn: parent
        anchors.verticalCenterOffset: -cover.glyphLift
        radius: Tokens.radius
        color: Qt.rgba(1, 1, 1, 0.05)
        border.width: Tokens.border
        border.color: Qt.rgba(1, 1, 1, 0.12)
    }

    // The app's own icon.
    Image {
        objectName: "toren-store-cover-icon"
        visible: cover.appIcon !== ""
        source: cover.appIcon
        width: cover.glyphSize
        height: cover.glyphSize
        sourceSize.width: width * 2
        sourceSize.height: height * 2
        fillMode: Image.PreserveAspectFit
        asynchronous: true
        smooth: true
        anchors.centerIn: parent
        anchors.verticalCenterOffset: -cover.glyphLift
    }

    // No art and no icon: a quiet initials badge in the product's accent.
    Rectangle {
        visible: !cover.hasArtwork && cover.appIcon === "" && cover.hasIdentity
        width: cover.glyphSize
        height: cover.glyphSize
        anchors.centerIn: parent
        anchors.verticalCenterOffset: -cover.glyphLift
        radius: width * 0.24
        color: Qt.rgba(cover.coverAccent.r, cover.coverAccent.g, cover.coverAccent.b, 0.18)
        border.width: Tokens.border
        border.color: Qt.rgba(cover.coverAccent.r, cover.coverAccent.g, cover.coverAccent.b, 0.35)

        Text {
            anchors.centerIn: parent
            text: String(cover.item && cover.item.initials || cover.coverTitle.slice(0, 2)).toUpperCase()
            color: Qt.lighter(cover.coverAccent, 1.6)
            font.family: Tokens.display
            font.pixelSize: parent.width * 0.38
            font.weight: Font.DemiBold
        }
    }

    ProductMedia {
        anchors.fill: parent
        source: cover.artOverride !== "" ? cover.artOverride : cover.coverArt
        mode: cover.mode
        surface: cover.coverSurface
        active: cover.active
    }

    // ── tile chrome (grid tiles only) ──────────────────────────────────────
    Rectangle {
        anchors { left: parent.left; right: parent.right; bottom: parent.bottom }
        height: Math.min(parent.height * 0.46, 86)
        visible: cover.tile && cover.hasIdentity
        color: cover.hasArtwork ? "transparent" : Qt.rgba(cover.coverSurface.r, cover.coverSurface.g, cover.coverSurface.b, 0.72)
        gradient: cover.hasArtwork ? artworkScrim : null
        Gradient {
            id: artworkScrim
            GradientStop { position: 0; color: "transparent" }
            GradientStop { position: 0.55; color: "#a8000000" }
            GradientStop { position: 1; color: "#e6000000" }
        }
        Rectangle {
            visible: !cover.hasArtwork
            anchors { left: parent.left; right: parent.right; top: parent.top }
            height: Tokens.border
            color: Tokens.lineSoft
        }
    }

    // A product written for another window manager reads as a greyed-out option:
    // the art is veiled, the tag and the metadata stay crisp so the tile still
    // says what it is and why it cannot run here. Drawn after the art and before
    // the tag for exactly that reason.
    Rectangle {
        anchors.fill: parent
        visible: cover.foreign
        color: Qt.rgba(0.06, 0.06, 0.06, 0.62)
    }

    // status tag, accent-tinted for a live product, so a glance finds the
    // active rice or an available update in the strip
    Row {
        visible: cover.tile && cover.statusTag !== ""
        anchors { top: parent.top; left: parent.left; margins: Tokens.s3 }
        spacing: Tokens.s1

        Rectangle {
            width: tagText.implicitWidth + Tokens.s2 * 2
            height: tagText.implicitHeight + Tokens.s1 * 2
            radius: Tokens.radius
            color: cover.flagged
                    ? Qt.rgba(cover.coverAccent.r, cover.coverAccent.g, cover.coverAccent.b, 0.92)
                    : Qt.rgba(cover.coverAccent.r, cover.coverAccent.g, cover.coverAccent.b, 0.16)
            border.width: Tokens.border
            border.color: cover.flagged
                    ? "transparent"
                    : Qt.rgba(cover.coverAccent.r, cover.coverAccent.g, cover.coverAccent.b, 0.45)

            Text {
                id: tagText
                anchors.centerIn: parent
                text: I18n.tr(cover.statusTag)
                color: cover.flagged ? Qt.rgba(0, 0, 0, 0.88) : Tokens.ink
                font.family: Tokens.mono
                font.pixelSize: Tokens.fTiny
                font.weight: Font.DemiBold
                font.letterSpacing: Tokens.trackLabel
            }
        }
    }

    Column {
        objectName: "toren-store-cover-metadata"
        visible: cover.tile && cover.hasIdentity
        x: Tokens.s3
        width: parent.width - Tokens.s3 * 2
        anchors.bottom: parent.bottom
        anchors.bottomMargin: Tokens.s3
        spacing: Tokens.s1

        Text {
            width: parent.width
            text: cover.coverTitle
            color: "#f5f3ef"
            font.family: Tokens.display
            font.pixelSize: Tokens.fRow
            font.weight: Font.DemiBold
            elide: Text.ElideRight
        }

        Text {
            width: parent.width
            text: String(cover.item && (cover.item.categoryName || cover.item.category) || "").toUpperCase()
            color: "#b8ffffff"
            font.family: Tokens.mono
            font.pixelSize: Tokens.fMicro
            font.letterSpacing: Tokens.trackLabel
            elide: Text.ElideRight
        }
    }

    // selection: an accent seam along the bottom plus a frame, so the focused
    // tile carries the product's own colour
    Rectangle {
        anchors { left: parent.left; right: parent.right; bottom: parent.bottom }
        height: Tokens.border * 3
        visible: cover.tile && cover.selected
        color: cover.coverAccent
    }

    Rectangle {
        anchors.fill: parent
        visible: cover.tile
        color: "transparent"
        border.width: cover.selected ? Tokens.border * 2 : Tokens.border
        border.color: cover.selected
                ? Qt.rgba(cover.coverAccent.r, cover.coverAccent.g, cover.coverAccent.b, 0.9)
                : "#22ffffff"
    }
}
