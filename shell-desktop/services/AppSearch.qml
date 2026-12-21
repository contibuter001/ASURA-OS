pragma Singleton

import qs.modules.common
import qs.modules.common.functions
import QtQuick
import Quickshell
import Quickshell.Io

/**
 * - Eases fuzzy searching for applications by name
 * - Guesses icon name for window class name
 */
Singleton {
    id: root
    property bool sloppySearch: Config.options?.search.sloppy ?? false
    property real scoreThreshold: 0.2
    property var substitutions: ({
        "code-url-handler": "visual-studio-code",
        "Code": "visual-studio-code",
        "gnome-tweaks": "org.gnome.tweaks",
        "pavucontrol-qt": "pavucontrol",
        "wps": "wps-office2019-kprometheus",
        "wpsoffice": "wps-office2019-kprometheus",
        "footclient": "foot",
        "toren-hub": "preferences-system",
        "toren-settings": "preferences-system",
        "nm-connection-editor": "preferences-system-network",
        "utilities-terminal": "com.mitchellh.ghostty",
        "utilities-system-monitor": "system-run",
        "opencode": "com.mitchellh.ghostty",
        "btop": "system-run",
    })
    property var regexSubstitutions: [
        {
            "regex": /^steam_app_(\d+)$/,
            "replace": "steam_icon_$1"
        },
        {
            "regex": /Minecraft.*/,
            "replace": "minecraft"
        },
        {
            "regex": /.*polkit.*/,
            "replace": "system-lock-screen"
        },
        {
            "regex": /gcr.prompter/,
            "replace": "system-lock-screen"
        }
    ]

    // DesktopEntries.applications is a constant property, so a binding that
    // only reads it keeps the list from startup. A new app's .desktop file
    // still updates Quickshell; this generation is what makes the launcher
    // rebuild. Bump it when that scan finishes.
    property int desktopGeneration: 0

    Connections {
        target: DesktopEntries
        function onApplicationsChanged() {
            root.desktopGeneration++;
        }
    }

    Timer {
        id: syncBumpTimer
        interval: 250
        repeat: false
        onTriggered: root.desktopGeneration++
    }

    // Quickshell watches an applications directory only if it already exists
    // at startup, and it never adds one created later (the first Flatpak, or
    // ~/.local/share/applications). Touching a real .desktop file in
    // ~/.local/share/applications wakes Quickshell's DesktopEntries rescan.
    function nudgeDesktopEntries() {
        Quickshell.execDetached(["bash", "-c", `
data="\${XDG_DATA_HOME:-$HOME/.local/share}"
mkdir -p "$data/applications"
f="$data/applications/.toren-launcher-sync.desktop"
printf '[Desktop Entry]\\nType=Application\\nName=toren-sync\\nNoDisplay=true\\n' > "$f"
sleep 0.15
rm -f "$f"
`]);
        syncBumpTimer.restart();
    }

    Process {
        id: desktopEntryWatch
        running: true
        command: ["bash", "-c", `
set -eu
data_home="\${XDG_DATA_HOME:-$HOME/.local/share}"
paths="$data_home/applications
$data_home/flatpak/exports/share/applications"
if [ -n "\${XDG_DATA_DIRS:-}" ]; then
    oldifs=$IFS
    IFS=:
    for d in $XDG_DATA_DIRS; do
        paths="$paths
$d/applications"
    done
    IFS=$oldifs
else
    paths="$paths
/usr/local/share/applications
/usr/share/applications"
fi
signature() {
    printf '%s\\n' "$paths" | while IFS= read -r dir; do
        [ -n "$dir" ] && [ -d "$dir" ] || continue
        find "$dir" -name '*.desktop' -printf '%p %s %T@\\n' 2>/dev/null
    done | sort
}
prev=$(signature)
while kill -0 "$PPID" 2>/dev/null; do
    sleep 1
    cur=$(signature)
    if [ "$cur" != "$prev" ]; then
        prev=$cur
        printf 'changed\\n'
    fi
done
`]
        stdout: SplitParser {
            onRead: () => root.nudgeDesktopEntries()
        }
    }

    // Deduped list to fix double icons and filter out removed packages (such as zed)
    readonly property list<DesktopEntry> list: {
        const generation = root.desktopGeneration;
        void generation;
        return Array.from(DesktopEntries.applications.values)
            .filter((app, index, self) =>
                app && app.id && app.name &&
                !app.id.toLowerCase().includes("zed") &&
                !app.name.toLowerCase().includes("zed") &&
                index === self.findIndex((t) => (
                    t.id === app.id
                ))
            );
    }
    
    readonly property var preppedNames: list.map(a => ({
        name: Fuzzy.prepare(`${a.name} `),
        entry: a
    }))

    readonly property var preppedIcons: list.map(a => ({
        name: Fuzzy.prepare(`${a.icon} `),
        entry: a
    }))

    function fuzzyQuery(search: string): var { // Idk why list<DesktopEntry> doesn't work
        if (root.sloppySearch) {
            const results = list.map(obj => ({
                entry: obj,
                score: Levendist.computeScore(obj.name.toLowerCase(), search.toLowerCase())
            })).filter(item => item.score > root.scoreThreshold)
                .sort((a, b) => b.score - a.score)
            return results
                .map(item => item.entry)
        }

        return Fuzzy.go(search, preppedNames, {
            all: true,
            key: "name"
        }).map(r => {
            return r.obj.entry
        });
    }

    function iconExists(iconName) {
        if (!iconName || iconName.length == 0) return false;
        let p = Quickshell.iconPath(iconName, true);
        return (p && p.length > 0) 
            && !p.includes("image-missing")
            && !iconName.includes("image-missing");
    }

    function getReverseDomainNameAppName(str) {
        return str.split('.').slice(-1)[0]
    }

    function getKebabNormalizedAppName(str) {
        return str.toLowerCase().replace(/\s+/g, "-");
    }

    function getUndescoreToKebabAppName(str) {
        return str.toLowerCase().replace(/_/g, "-");
    }

    function guessIcon(str) {
        if (!str || str.length == 0) return "image-missing";

        // Quickshell's desktop entry lookup
        const entry = DesktopEntries.byId(str);
        if (entry) return entry.icon;

        // Normal substitutions
        if (substitutions[str]) return substitutions[str];
        if (substitutions[str.toLowerCase()]) return substitutions[str.toLowerCase()];

        // Regex substitutions
        for (let i = 0; i < regexSubstitutions.length; i++) {
            const substitution = regexSubstitutions[i];
            const replacedName = str.replace(
                substitution.regex,
                substitution.replace,
            );
            if (replacedName != str) return replacedName;
        }

        // Icon exists -> return as is
        if (iconExists(str)) return str;


        // Simple guesses
        const lowercased = str.toLowerCase();
        if (iconExists(lowercased)) return lowercased;

        const reverseDomainNameAppName = getReverseDomainNameAppName(str);
        if (iconExists(reverseDomainNameAppName)) return reverseDomainNameAppName;

        const lowercasedDomainNameAppName = reverseDomainNameAppName.toLowerCase();
        if (iconExists(lowercasedDomainNameAppName)) return lowercasedDomainNameAppName;

        const kebabNormalizedGuess = getKebabNormalizedAppName(str);
        if (iconExists(kebabNormalizedGuess)) return kebabNormalizedGuess;

        const undescoreToKebabGuess = getUndescoreToKebabAppName(str);
        if (iconExists(undescoreToKebabGuess)) return undescoreToKebabGuess;

        // Search in desktop entries
        const iconSearchResults = Fuzzy.go(str, preppedIcons, {
            all: true,
            key: "name"
        }).map(r => {
            return r.obj.entry
        });
        if (iconSearchResults.length > 0) {
            const guess = iconSearchResults[0].icon
            if (iconExists(guess)) return guess;
        }

        const nameSearchResults = root.fuzzyQuery(str);
        if (nameSearchResults.length > 0) {
            const guess = nameSearchResults[0].icon
            if (iconExists(guess)) return guess;
        }

        // Quickshell's desktop entry lookup
        const heuristicEntry = DesktopEntries.heuristicLookup(str);
        if (heuristicEntry) return heuristicEntry.icon;

        // Give up
        return "application-x-executable";
    }
}
