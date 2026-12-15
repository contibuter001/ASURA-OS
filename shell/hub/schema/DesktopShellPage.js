.pragma library

// The default desktop's settings (~/.config/toren/desktop/config.json),
// as the Hub shows them. `key` is the dotted path in that file, `def` the
// desktop's own default (modules/common/Config.qml), and `map`, where
// present, turns a shown choice into the value the file stores.
// Generated from the desktop's Config.qml; regenerate when it changes.

var rows = [
    {
        "tab": "Bar & dock",
        "group": "POSITION",
        "key": "bar.bottom",
        "ctl": "sw",
        "label": "Bar at the bottom",
        "desc": "Moves the bar from the top edge to the bottom edge",
        "def": false
    },
    {
        "tab": "Bar & dock",
        "group": "POSITION",
        "key": "bar.autoHide.enable",
        "ctl": "sw",
        "label": "Hide the bar",
        "desc": "The bar slides away and comes back when the pointer reaches its edge",
        "def": false
    },
    {
        "tab": "Bar & dock",
        "group": "SHAPE",
        "key": "bar.cornerStyle",
        "ctl": "seg",
        "label": "Bar silhouette & corners",
        "desc": "Hug: the bar meets the screen corners. Float: a raised strip. Rect: a flat rectangle",
        "def": 2,
        "opts": [
            "Hug",
            "Float",
            "Rect"
        ],
        "map": {
            "Hug": 0,
            "Float": 1,
            "Rect": 2
        }
    },
    {
        "tab": "Bar & dock",
        "group": "SHAPE",
        "key": "bar.floatStyleShadow",
        "ctl": "sw",
        "label": "Shadow",
        "desc": "A shadow under the bar when its shape is Float",
        "def": true
    },
    {
        "tab": "Bar & dock",
        "group": "WEATHER",
        "key": "bar.weather.enable",
        "ctl": "sw",
        "label": "Weather in the bar",
        "desc": "Shows the temperature and conditions next to the clock",
        "def": false
    },
    {
        "tab": "Bar & dock",
        "group": "WEATHER",
        "key": "bar.weather.enableGPS",
        "ctl": "sw",
        "label": "Find my location",
        "desc": "Uses the network location; turn off to name a city below",
        "def": true
    },
    {
        "tab": "Bar & dock",
        "group": "WEATHER",
        "key": "bar.weather.city",
        "ctl": "text",
        "label": "City",
        "desc": "Used when finding the location is off",
        "def": "",
        "eg": "Berlin"
    },
    {
        "tab": "Bar & dock",
        "group": "WEATHER",
        "key": "bar.weather.useUSCS",
        "ctl": "sw",
        "label": "Fahrenheit",
        "desc": "US units instead of Celsius",
        "def": false
    },
    {
        "tab": "Bar & dock",
        "group": "DOCK",
        "key": "dock.enable",
        "ctl": "sw",
        "label": "Dock",
        "desc": "The app dock at the bottom of the screen",
        "def": true
    },
    {
        "tab": "Bar & dock",
        "group": "DOCK",
        "key": "dock.pinnedOnStartup",
        "ctl": "sw",
        "label": "Always show",
        "desc": "Keeps the dock on screen instead of hiding it while a window is focused",
        "def": false
    },
    {
        "tab": "Bar & dock",
        "group": "DOCK",
        "key": "dock.monochromeIcons",
        "ctl": "sw",
        "label": "Monochrome icons",
        "desc": "Tints the dock's icons to the colour scheme",
        "def": false
    },
    {
        "tab": "Bar & dock",
        "group": "DOCK",
        "key": "appearance.transparency.enable",
        "ctl": "sw",
        "label": "Transparency",
        "desc": "Lets the wallpaper show through panels and menus",
        "def": false
    },
    {
        "tab": "Bar & dock",
        "group": "SHAPE",
        "key": "bar.borderless",
        "ctl": "sw",
        "label": "Plain items",
        "desc": "Draws the bar's items without the boxes that group them",
        "def": false
    },
    {
        "tab": "Bar & dock",
        "group": "INDICATORS",
        "key": "bar.indicators.notifications.showUnreadCount",
        "ctl": "sw",
        "label": "Unread count",
        "desc": "Shows how many notifications are waiting",
        "def": false
    },
    {
        "tab": "Bar & dock",
        "group": "INDICATORS",
        "key": "bar.tooltips.clickToShow",
        "ctl": "sw",
        "label": "Tooltips on click",
        "desc": "Shows the bar's tooltips on click instead of on hover",
        "def": false
    },
    {
        "tab": "Bar & dock",
        "group": "TRAY",
        "key": "tray.monochromeIcons",
        "ctl": "sw",
        "label": "Monochrome tray icons",
        "desc": "Tints the tray's app icons to the colour scheme",
        "def": true
    },
    {
        "tab": "Bar & dock",
        "group": "WEATHER",
        "key": "bar.weather.fetchInterval",
        "ctl": "step",
        "label": "Weather refresh",
        "desc": "How often the weather is fetched",
        "def": 10,
        "unit": "min",
        "from": 5,
        "to": 120
    },
    {
        "tab": "Bar & dock",
        "group": "POSITION",
        "key": "bar.vertical",
        "ctl": "sw",
        "label": "Vertical bar",
        "desc": "Stands the bar on the left edge, or the right with Bar at the bottom on",
        "def": false
    },
    {
        "tab": "Bar & dock",
        "group": "SHAPE",
        "key": "bar.showBackground",
        "ctl": "sw",
        "label": "Bar background",
        "desc": "Off leaves the bar's items floating on the wallpaper",
        "def": true
    },
    {
        "tab": "Bar & dock",
        "group": "POSITION",
        "key": "bar.autoHide.pushWindows",
        "ctl": "sw",
        "label": "Make room for the hidden bar",
        "desc": "Windows move aside when the hidden bar comes back",
        "def": false
    },
    {
        "tab": "Bar & dock",
        "group": "POSITION",
        "key": "bar.autoHide.showWhenPressingSuper.enable",
        "ctl": "sw",
        "label": "Show while holding Super",
        "desc": "The hidden bar comes back while the Super key is held",
        "def": true
    },
    {
        "tab": "Bar & dock",
        "group": "WORKSPACES",
        "key": "bar.workspaces.shown",
        "ctl": "step",
        "label": "Workspaces shown",
        "desc": "How many workspaces the bar lists",
        "def": 10,
        "from": 1,
        "to": 20
    },
    {
        "tab": "Bar & dock",
        "group": "BAR BUTTONS",
        "key": "bar.utilButtons.showScreenSnip",
        "ctl": "sw",
        "label": "Screenshot",
        "desc": "A button that takes a screenshot",
        "def": true
    },
    {
        "tab": "Bar & dock",
        "group": "BAR BUTTONS",
        "key": "bar.utilButtons.showScreenRecord",
        "ctl": "sw",
        "label": "Screen recording",
        "desc": "A button that starts and stops a recording",
        "def": false
    },
    {
        "tab": "Bar & dock",
        "group": "BAR BUTTONS",
        "key": "bar.utilButtons.showColorPicker",
        "ctl": "sw",
        "label": "Colour picker",
        "desc": "A button that picks a colour from the screen",
        "def": false
    },
    {
        "tab": "Bar & dock",
        "group": "BAR BUTTONS",
        "key": "bar.utilButtons.showMicToggle",
        "ctl": "sw",
        "label": "Microphone",
        "desc": "A button that mutes the microphone",
        "def": false
    },
    {
        "tab": "Bar & dock",
        "group": "BAR BUTTONS",
        "key": "bar.utilButtons.showKeyboardToggle",
        "ctl": "sw",
        "label": "On-screen keyboard",
        "desc": "A button that opens the on-screen keyboard",
        "def": true
    },
    {
        "tab": "Bar & dock",
        "group": "BAR BUTTONS",
        "key": "bar.utilButtons.showDarkModeToggle",
        "ctl": "sw",
        "label": "Dark mode",
        "desc": "A button that switches light and dark mode",
        "def": true
    },
    {
        "tab": "Bar & dock",
        "group": "BAR BUTTONS",
        "key": "bar.utilButtons.showPerformanceProfileToggle",
        "ctl": "sw",
        "label": "Power profile",
        "desc": "A button that cycles the power profile",
        "def": false
    },
    {
        "tab": "Bar & dock",
        "group": "DOCK",
        "key": "dock.height",
        "ctl": "step",
        "label": "Dock size",
        "desc": "The dock's height",
        "def": 60,
        "unit": "px",
        "from": 40,
        "to": 100
    },
    {
        "tab": "Bar & dock",
        "group": "TRAY",
        "key": "tray.filterPassive",
        "ctl": "sw",
        "label": "Hide idle tray icons",
        "desc": "Hides tray icons of apps that say they have nothing to show",
        "def": true
    },
    {
        "tab": "Bar & dock",
        "group": "POSITION",
        "key": "bar.autoHide.hoverRegionWidth",
        "ctl": "step",
        "label": "Reveal strip width",
        "desc": "How close the pointer must be to the edge to reveal the hidden bar",
        "def": 2,
        "unit": "px",
        "from": 1,
        "to": 10
    },
    {
        "tab": "Bar & dock",
        "group": "POSITION",
        "key": "bar.autoHide.showWhenPressingSuper.delay",
        "ctl": "step",
        "label": "Super hold delay",
        "desc": "How long Super is held before the hidden bar appears",
        "def": 140,
        "unit": "ms",
        "from": 0,
        "to": 1000
    },
    {
        "tab": "Bar & dock",
        "group": "RESOURCES",
        "key": "bar.resources.cpuWarningThreshold",
        "ctl": "step",
        "label": "CPU warning",
        "desc": "Warns in the resources popup above this load",
        "def": 90,
        "unit": "%",
        "from": 50,
        "to": 100
    },
    {
        "tab": "Bar & dock",
        "group": "RESOURCES",
        "key": "bar.resources.memoryWarningThreshold",
        "ctl": "step",
        "label": "Memory warning",
        "desc": "Warns in the resources popup above this use",
        "def": 95,
        "unit": "%",
        "from": 50,
        "to": 100
    },
    {
        "tab": "Bar & dock",
        "group": "RESOURCES",
        "key": "bar.resources.swapWarningThreshold",
        "ctl": "step",
        "label": "Swap warning",
        "desc": "Warns in the resources popup above this use",
        "def": 85,
        "unit": "%",
        "from": 50,
        "to": 100
    },
    {
        "tab": "Bar & dock",
        "group": "INDICATORS",
        "key": "bar.workspaces.monochromeIcons",
        "ctl": "sw",
        "label": "Monochrome workspace icons",
        "desc": "Draws workspace icons in one colour",
        "def": true
    },
    {
        "tab": "Bar & dock",
        "group": "TRAY",
        "key": "tray.showItemId",
        "ctl": "sw",
        "label": "Show tray item ids",
        "desc": "Adds each tray item's id to its tooltip",
        "def": false
    },
    {
        "tab": "Bar & dock",
        "group": "TRAY",
        "key": "tray.invertPinnedItems",
        "ctl": "sw",
        "label": "Invert pinned tray items",
        "desc": "Makes the pinned list a blocklist instead of a whitelist",
        "def": true
    },
    {
        "tab": "Bar & dock",
        "group": "DOCK",
        "key": "dock.pinnedApps",
        "ctl": "multi",
        "label": "Pinned apps",
        "desc": "Apps pinned in the dock, by desktop id",
        "def": [
            "com.mitchellh.ghostty",
            "thunar",
            "chromium",
            "toren-store"
        ]
    },
    {
        "tab": "Bar & dock",
        "group": "DOCK",
        "key": "dock.ignoredAppRegexes",
        "ctl": "multi",
        "label": "Ignored apps",
        "desc": "Regular expressions for apps the dock never shows",
        "def": []
    },
    {
        "tab": "Look",
        "group": "COLOURS",
        "key": "appearance.palette.type",
        "ctl": "seg",
        "label": "Colour scheme",
        "desc": "How colours are taken from the wallpaper",
        "def": "auto",
        "opts": [
            "Auto",
            "Tonal",
            "Neutral",
            "Vibrant",
            "Expressive",
            "Monochrome"
        ],
        "map": {
            "Auto": "auto",
            "Tonal": "scheme-tonal-spot",
            "Neutral": "scheme-neutral",
            "Vibrant": "scheme-rainbow",
            "Expressive": "scheme-expressive",
            "Monochrome": "scheme-monochrome"
        }
    },
    {
        "tab": "Look",
        "group": "SCREEN",
        "key": "appearance.fakeScreenRounding",
        "ctl": "seg",
        "label": "Rounded screen corners",
        "desc": "Draws rounded corners over the screen's edges",
        "def": 0,
        "opts": [
            "Off",
            "Always",
            "Not fullscreen"
        ],
        "map": {
            "Off": 0,
            "Always": 1,
            "Not fullscreen": 2
        }
    },
    {
        "tab": "Look",
        "group": "APPS",
        "key": "toren.gtkRoundedCorners",
        "ctl": "sw",
        "label": "Rounded app corners",
        "desc": "GTK and libadwaita apps (Files, settings dialogs) draw rounded window corners. Off keeps them square. Applies to apps opened after the change",
        "store": "gtk-corners",
        "def": false
    },
    {
        "tab": "Look",
        "group": "NIGHT LIGHT",
        "key": "light.night.automatic",
        "ctl": "sw",
        "label": "On a schedule",
        "desc": "Warms the screen colours between the times below",
        "def": true
    },
    {
        "tab": "Look",
        "group": "NIGHT LIGHT",
        "key": "light.night.from",
        "ctl": "text",
        "label": "From",
        "desc": "24-hour time",
        "def": "19:00",
        "eg": "19:00"
    },
    {
        "tab": "Look",
        "group": "NIGHT LIGHT",
        "key": "light.night.to",
        "ctl": "text",
        "label": "To",
        "desc": "24-hour time",
        "def": "06:30",
        "eg": "06:30"
    },
    {
        "tab": "Look",
        "group": "NIGHT LIGHT",
        "key": "light.night.colorTemperature",
        "ctl": "step",
        "label": "Warmth",
        "desc": "Lower is warmer",
        "def": 5000,
        "unit": "K",
        "from": 2500,
        "to": 6500
    },
    {
        "tab": "Look",
        "group": "FONTS",
        "key": "appearance.fonts.main",
        "ctl": "text",
        "label": "Interface font",
        "desc": "The font of the bar, menus and panels",
        "def": "Google Sans Flex",
        "eg": "Google Sans Flex"
    },
    {
        "tab": "Look",
        "group": "FONTS",
        "key": "appearance.fonts.title",
        "ctl": "text",
        "label": "Title font",
        "desc": "Headings in panels and popups",
        "def": "Google Sans Flex",
        "eg": "Google Sans Flex"
    },
    {
        "tab": "Look",
        "group": "FONTS",
        "key": "appearance.fonts.monospace",
        "ctl": "text",
        "label": "Monospace font",
        "desc": "Code, numbers and the terminal-style parts",
        "def": "JetBrains Mono NF",
        "eg": "JetBrains Mono NF"
    },
    {
        "tab": "Look",
        "group": "WALLPAPER",
        "key": "toren.wallpaperPicker",
        "ctl": "action",
        "label": "Wallpaper",
        "desc": "Pick the wallpaper; the colours follow it",
        "store": "action",
        "actionLabel": "Choose",
        "run": [
            "toren-wallpaper",
            "wallpaper",
            "ui"
        ]
    },
    {
        "tab": "Look",
        "group": "WALLPAPER COLOURS",
        "key": "appearance.wallpaperTheming.enableAppsAndShell",
        "ctl": "sw",
        "label": "Desktop and GTK apps",
        "desc": "Take their colours from the wallpaper",
        "def": true
    },
    {
        "tab": "Look",
        "group": "WALLPAPER COLOURS",
        "key": "appearance.wallpaperTheming.enableQtApps",
        "ctl": "sw",
        "label": "Qt apps",
        "desc": "Take their colours from the wallpaper",
        "def": true
    },
    {
        "tab": "Look",
        "group": "WALLPAPER COLOURS",
        "key": "appearance.wallpaperTheming.enableTerminal",
        "ctl": "sw",
        "label": "Terminal",
        "desc": "Takes its colours from the wallpaper",
        "def": true
    },
    {
        "tab": "Look",
        "group": "BACKGROUND",
        "key": "background.parallax.enableWorkspace",
        "ctl": "sw",
        "label": "Parallax on workspaces",
        "desc": "The wallpaper slides a little as you change workspace",
        "def": false
    },
    {
        "tab": "Look",
        "group": "BACKGROUND",
        "key": "background.parallax.workspaceZoom",
        "ctl": "slid",
        "label": "Parallax zoom",
        "desc": "How much the wallpaper is enlarged to slide",
        "def": 1.07,
        "lo": 1.0,
        "hi": 1.5
    },
    {
        "tab": "Look",
        "group": "BACKGROUND",
        "key": "background.widgets.weather.enable",
        "ctl": "sw",
        "label": "Weather on the desktop",
        "desc": "A weather widget drawn on the wallpaper",
        "def": false
    },
    {
        "tab": "Look",
        "group": "OVERVIEW",
        "key": "overview.scale",
        "ctl": "slid",
        "label": "Overview size",
        "desc": "Each workspace's size in the overview, against the screen",
        "def": 0.18,
        "lo": 0.1,
        "hi": 0.4
    },
    {
        "tab": "Look",
        "group": "OVERVIEW",
        "key": "overview.centerIcons",
        "ctl": "sw",
        "label": "Centred app icons",
        "desc": "Draws each window's app icon in its middle",
        "def": true
    },
    {
        "tab": "Look",
        "group": "DESKTOP CLOCK",
        "key": "widgets.clockEnabled",
        "ctl": "sw",
        "label": "Clock on the desktop",
        "desc": "The clock drawn on the wallpaper",
        "store": "widgets",
        "def": true
    },
    {
        "tab": "Look",
        "group": "DESKTOP CLOCK",
        "key": "widgets.clock24h",
        "ctl": "sw",
        "label": "24-hour",
        "desc": "Shows 14:30 rather than 2:30",
        "store": "widgets",
        "def": true
    },
    {
        "tab": "Look",
        "group": "DESKTOP CLOCK",
        "key": "widgets.clockSeconds",
        "ctl": "sw",
        "label": "Seconds",
        "desc": "Adds seconds to the desktop clock",
        "store": "widgets",
        "def": false
    },
    {
        "tab": "Look",
        "group": "DESKTOP CLOCK",
        "key": "widgets.dateShow",
        "ctl": "sw",
        "label": "Date",
        "desc": "Shows today's date under the time",
        "store": "widgets",
        "def": true
    },
    {
        "tab": "Look",
        "group": "DESKTOP CLOCK",
        "key": "widgets.clockAccent",
        "ctl": "seg",
        "label": "Colour",
        "desc": "Wallpaper follows the colour scheme; Mono stays grey",
        "store": "widgets",
        "opts": [
            "Wallpaper",
            "Toren",
            "Mono"
        ],
        "map": {
            "Wallpaper": "palette",
            "Toren": "brand",
            "Mono": "mono"
        },
        "def": "palette"
    },
    {
        "tab": "Look",
        "group": "DESKTOP CLOCK",
        "key": "widgets.clockScale",
        "ctl": "slid",
        "label": "Size",
        "desc": "Scales the desktop clock",
        "store": "widgets",
        "lo": 0.5,
        "hi": 2.0,
        "def": 1.0
    },
    {
        "tab": "Look",
        "group": "DESKTOP CLOCK",
        "key": "widgets.clockAnchor",
        "ctl": "chips",
        "label": "Position",
        "desc": "Where the desktop clock sits",
        "store": "widgets",
        "opts": [
            "Top left",
            "Top",
            "Top right",
            "Left",
            "Centre",
            "Right",
            "Bottom left",
            "Bottom",
            "Bottom right"
        ],
        "map": {
            "Top left": "top-left",
            "Top": "top",
            "Top right": "top-right",
            "Left": "left",
            "Centre": "center",
            "Right": "right",
            "Bottom left": "bottom-left",
            "Bottom": "bottom",
            "Bottom right": "bottom-right"
        },
        "def": "top-left"
    },
    {
        "tab": "Look",
        "group": "STYLED CLOCK",
        "key": "background.widgets.clock.enable",
        "ctl": "sw",
        "label": "Styled clock",
        "desc": "A second, decorative clock drawn on the wallpaper",
        "def": false
    },
    {
        "tab": "Look",
        "group": "STYLED CLOCK",
        "key": "background.widgets.clock.style",
        "ctl": "seg",
        "label": "Clock style",
        "desc": "An analogue dial or large digits",
        "def": "cookie",
        "opts": [
            "Dial",
            "Digital"
        ],
        "map": {
            "Dial": "cookie",
            "Digital": "digital"
        }
    },
    {
        "tab": "Look",
        "group": "STYLED CLOCK",
        "key": "background.widgets.clock.showOnlyWhenLocked",
        "ctl": "sw",
        "label": "Only on the lock screen",
        "desc": "Hides the styled clock until the screen is locked",
        "def": false
    },
    {
        "tab": "Look",
        "group": "STYLED CLOCK",
        "key": "background.widgets.clock.quote.enable",
        "ctl": "sw",
        "label": "Quote",
        "desc": "Shows a line of text under the clock",
        "def": false
    },
    {
        "tab": "Look",
        "group": "STYLED CLOCK",
        "key": "background.widgets.clock.quote.text",
        "ctl": "text",
        "label": "Quote text",
        "desc": "The line shown under the clock",
        "def": "",
        "eg": "Stay curious"
    },
    {
        "tab": "Look",
        "group": "DOCK",
        "key": "appearance.transparency.automatic",
        "ctl": "sw",
        "label": "Automatic transparency",
        "desc": "Picks how see-through panels are from the wallpaper's brightness",
        "def": true
    },
    {
        "tab": "Look",
        "group": "LANGUAGE",
        "key": "language.ui",
        "ctl": "seg",
        "label": "Desktop language",
        "desc": "The language of the bar, panels and menus. Auto follows the system",
        "def": "auto",
        "opts": [
            "Auto",
            "Deutsch",
            "English (US)",
            "Español (MX)",
            "Français",
            "עברית",
            "Bahasa Indonesia",
            "Italiano",
            "日本語",
            "Português (BR)",
            "Русский",
            "Türkçe",
            "Українська",
            "Tiếng Việt",
            "简体中文"
        ],
        "map": {
            "Auto": "auto",
            "Deutsch": "de_DE",
            "English (US)": "en_US",
            "Español (MX)": "es_MX",
            "Français": "fr_FR",
            "עברית": "he_HE",
            "Bahasa Indonesia": "id_ID",
            "Italiano": "it_IT",
            "日本語": "ja_JP",
            "Português (BR)": "pt_BR",
            "Русский": "ru_RU",
            "Türkçe": "tr_TR",
            "Українська": "uk_UA",
            "Tiếng Việt": "vi_VN",
            "简体中文": "zh_CN"
        }
    },
    {
        "tab": "Look",
        "group": "FONTS",
        "key": "appearance.fonts.expressive",
        "ctl": "text",
        "label": "Display font",
        "desc": "Large display text in panels and popups",
        "def": "Space Grotesk",
        "eg": "Space Grotesk"
    },
    {
        "tab": "Look",
        "group": "FONTS",
        "key": "appearance.fonts.numbers",
        "ctl": "text",
        "label": "Number font",
        "desc": "Clocks, counters and readouts",
        "def": "Google Sans Flex",
        "eg": "Google Sans Flex"
    },
    {
        "tab": "Look",
        "group": "FONTS",
        "key": "appearance.fonts.reading",
        "ctl": "text",
        "label": "Reading font",
        "desc": "Body text meant to be read at length",
        "def": "Readex Pro",
        "eg": "Readex Pro"
    },
    {
        "tab": "Look",
        "group": "FONTS",
        "key": "appearance.fonts.iconNerd",
        "ctl": "text",
        "label": "Symbol font",
        "desc": "Nerd Font glyphs in the bar and menus",
        "def": "JetBrains Mono NF",
        "eg": "JetBrains Mono NF"
    },
    {
        "tab": "Look",
        "group": "BACKGROUND",
        "key": "appearance.extraBackgroundTint",
        "ctl": "sw",
        "label": "Tinted layers",
        "desc": "Tints the desktop's background layers toward the accent colour",
        "def": true
    },
    {
        "tab": "Look",
        "group": "BACKGROUND",
        "key": "background.hideWhenFullscreen",
        "ctl": "sw",
        "label": "Hide widgets over fullscreen apps",
        "desc": "Hides the wallpaper widgets while a fullscreen app is up",
        "def": true
    },
    {
        "tab": "Look",
        "group": "TRANSPARENCY",
        "key": "appearance.transparency.backgroundTransparency",
        "ctl": "slid",
        "label": "Wallpaper transparency",
        "desc": "How see-through the wallpaper layer is",
        "def": 0.11,
        "lo": 0,
        "hi": 1
    },
    {
        "tab": "Look",
        "group": "TRANSPARENCY",
        "key": "appearance.transparency.contentTransparency",
        "ctl": "slid",
        "label": "Panel transparency",
        "desc": "How see-through panels and menus are",
        "def": 0.57,
        "lo": 0,
        "hi": 1
    },
    {
        "tab": "Look",
        "group": "WALLPAPER",
        "key": "wallpaperSelector.useSystemFileDialog",
        "ctl": "sw",
        "label": "System file picker",
        "desc": "Uses the system dialog to choose a wallpaper",
        "def": false
    },
    {
        "tab": "Clock",
        "group": "TIME",
        "key": "time.format",
        "ctl": "seg",
        "label": "Time format",
        "desc": "How the bar and lock screen show the time",
        "def": "hh:mm",
        "opts": [
            "24-hour",
            "12-hour"
        ],
        "map": {
            "24-hour": "hh:mm",
            "12-hour": "h:mm ap"
        }
    },
    {
        "tab": "Clock",
        "group": "TIME",
        "key": "time.secondPrecision",
        "ctl": "sw",
        "label": "Seconds",
        "desc": "Shows seconds in the clock",
        "def": false
    },
    {
        "tab": "Clock",
        "group": "DATE",
        "key": "time.dateFormat",
        "ctl": "text",
        "label": "Date format",
        "desc": "How the bar shows the date (Qt date format)",
        "def": "ddd, dd/MM",
        "eg": "ddd, dd/MM"
    },
    {
        "tab": "Clock",
        "group": "TIME",
        "key": "time.shortDateFormat",
        "ctl": "text",
        "label": "Short date format",
        "desc": "How the bar shows the short date (Qt date format)",
        "def": "dd/MM",
        "eg": "dd/MM"
    },
    {
        "tab": "Clock",
        "group": "TIME",
        "key": "time.dateWithYearFormat",
        "ctl": "text",
        "label": "Long date format",
        "desc": "How the bar shows the date with its year (Qt date format)",
        "def": "dd/MM/yyyy",
        "eg": "dd/MM/yyyy"
    },
    {
        "tab": "Clock",
        "group": "DATE",
        "key": "calendar.locale",
        "ctl": "text",
        "label": "Calendar language",
        "desc": "The calendar's language and first weekday, as a locale",
        "def": "en-GB",
        "eg": "en-GB"
    },
    {
        "tab": "Lock screen",
        "group": "LOCK SCREEN",
        "key": "lock.centerClock",
        "ctl": "sw",
        "label": "Clock in the centre",
        "desc": "Puts the lock screen clock in the middle of the screen",
        "def": true
    },
    {
        "tab": "Lock screen",
        "group": "WALLPAPER",
        "key": "lock.wallpaper.mode",
        "ctl": "seg",
        "label": "Lock screen wallpaper",
        "desc": "Match the desktop wallpaper, or pin a picture used only while locked. A video desktop uses its still frame, never the video",
        "def": "desktop",
        "opts": ["Desktop", "Custom"],
        "map": {
            "Desktop": "desktop",
            "Custom": "custom"
        }
    },
    {
        "tab": "Lock screen",
        "group": "WALLPAPER",
        "key": "lock.wallpaper.path",
        "ctl": "text",
        "label": "Custom lock wallpaper",
        "desc": "Absolute path to a PNG, JPEG, WebP, GIF or BMP; used when the lock screen wallpaper is Custom",
        "def": "",
        "eg": "/usr/share/toren/backgrounds/eva-berserk.jpg"
    },
    {
        "tab": "Lock screen",
        "group": "LOCK SCREEN",
        "key": "lock.blur.enable",
        "ctl": "sw",
        "label": "Blur the wallpaper",
        "desc": "Blurs the wallpaper behind the lock screen",
        "def": true
    },
    {
        "tab": "Lock screen",
        "group": "LOCK SCREEN",
        "key": "lock.showLockedText",
        "ctl": "sw",
        "label": "\"Locked\" label",
        "desc": "Shows a Locked label above the password field",
        "def": true
    },
    {
        "tab": "Lock screen",
        "group": "SECURITY",
        "key": "lock.security.requirePasswordToPower",
        "ctl": "sw",
        "label": "Password to shut down",
        "desc": "Asks for the password before shutting down or restarting from the lock screen",
        "def": false
    },
    {
        "tab": "Lock screen",
        "group": "LOCK SCREEN",
        "key": "lock.launchOnStartup",
        "ctl": "sw",
        "label": "Lock at login",
        "desc": "Starts the session locked",
        "def": false
    },
    {
        "tab": "Lock screen",
        "group": "SECURITY",
        "key": "lock.security.unlockKeyring",
        "ctl": "sw",
        "label": "Unlock the keyring",
        "desc": "Unlocking the screen also unlocks saved passwords",
        "def": true
    },
    {
        "tab": "Lock screen",
        "group": "LOCK SCREEN",
        "key": "lock.blur.radius",
        "ctl": "step",
        "label": "Blur strength",
        "desc": "How blurred the wallpaper is behind the lock screen",
        "def": 100,
        "unit": "px",
        "from": 0,
        "to": 200
    },
    {
        "tab": "Lock screen",
        "group": "LOCK SCREEN",
        "key": "lock.blur.extraZoom",
        "ctl": "slid",
        "label": "Zoom while locked",
        "desc": "How far the blurred wallpaper is enlarged",
        "def": 1.1,
        "lo": 1,
        "hi": 1.5
    },
    {
        "tab": "Lock screen",
        "group": "LOCK SCREEN",
        "key": "lock.materialShapeChars",
        "ctl": "sw",
        "label": "Material password shapes",
        "desc": "Draws the password characters as material shapes",
        "def": true
    },
    {
        "tab": "Lock screen",
        "group": "SECURITY",
        "key": "lock.useHyprlock",
        "ctl": "sw",
        "label": "Use hyprlock",
        "desc": "Locks through hyprlock instead of the desktop's own lock",
        "def": false
    },
    {
        "tab": "Tools",
        "group": "SCREENSHOTS",
        "key": "screenSnip.savePath",
        "ctl": "text",
        "label": "Screenshot folder",
        "desc": "Where screenshots are saved; empty copies them to the clipboard only",
        "def": "",
        "eg": "~/Pictures/Screenshots"
    },
    {
        "tab": "Tools",
        "group": "SCREENSHOTS",
        "key": "screenRecord.savePath",
        "ctl": "text",
        "label": "Recording folder",
        "desc": "Where screen recordings are saved; empty uses Videos",
        "def": "",
        "eg": "~/Videos"
    },
    {
        "tab": "Tools",
        "group": "SCREENSHOTS",
        "key": "regionSelector.targetRegions.windows",
        "ctl": "sw",
        "label": "Snap to windows",
        "desc": "The region selector offers whole windows",
        "def": true
    },
    {
        "tab": "Tools",
        "group": "SCREENSHOTS",
        "key": "regionSelector.targetRegions.layers",
        "ctl": "sw",
        "label": "Snap to panels",
        "desc": "The region selector offers the bar and other panels",
        "def": false
    },
    {
        "tab": "Tools",
        "group": "SCREENSHOTS",
        "key": "regionSelector.targetRegions.content",
        "ctl": "sw",
        "label": "Snap to content",
        "desc": "The region selector offers areas inside windows",
        "def": true
    },
    {
        "tab": "Tools",
        "group": "SCREENSHOTS",
        "key": "regionSelector.rect.showAimLines",
        "ctl": "sw",
        "label": "Aim lines",
        "desc": "Guide lines across the screen while selecting",
        "def": true
    },
    {
        "tab": "Tools",
        "group": "SEARCH",
        "key": "search.engineBaseUrl",
        "ctl": "text",
        "label": "Web search",
        "desc": "The address a web search opens; the query is added at the end",
        "def": "https://www.google.com/search?q=",
        "eg": "https://duckduckgo.com/?q="
    },
    {
        "tab": "Tools",
        "group": "SEARCH",
        "key": "search.sloppy",
        "ctl": "sw",
        "label": "Forgiving search",
        "desc": "Finds apps even with typos (slower on many apps)",
        "def": false
    },
    {
        "tab": "Tools",
        "group": "SEARCH PREFIXES",
        "key": "search.prefix.app",
        "ctl": "text",
        "label": "Apps",
        "desc": "Type this first to search only apps",
        "def": ">",
        "eg": ">"
    },
    {
        "tab": "Tools",
        "group": "SEARCH PREFIXES",
        "key": "search.prefix.clipboard",
        "ctl": "text",
        "label": "Clipboard",
        "desc": "Type this first to search the clipboard",
        "def": ";",
        "eg": ";"
    },
    {
        "tab": "Tools",
        "group": "SEARCH PREFIXES",
        "key": "search.prefix.emojis",
        "ctl": "text",
        "label": "Emoji",
        "desc": "Type this first to search emoji",
        "def": ":",
        "eg": ":"
    },
    {
        "tab": "Tools",
        "group": "SEARCH PREFIXES",
        "key": "search.prefix.math",
        "ctl": "text",
        "label": "Calculator",
        "desc": "Type this first to calculate",
        "def": "=",
        "eg": "="
    },
    {
        "tab": "Tools",
        "group": "SEARCH PREFIXES",
        "key": "search.prefix.shellCommand",
        "ctl": "text",
        "label": "Command",
        "desc": "Type this first to run a shell command",
        "def": "$",
        "eg": "$"
    },
    {
        "tab": "Tools",
        "group": "SEARCH PREFIXES",
        "key": "search.prefix.webSearch",
        "ctl": "text",
        "label": "Web",
        "desc": "Type this first to search the web",
        "def": "?",
        "eg": "?"
    },
    {
        "tab": "Tools",
        "group": "SIDEBARS",
        "key": "sidebar.cornerOpen.enable",
        "ctl": "sw",
        "label": "Open from screen corners",
        "desc": "Clicking a top corner opens that side's sidebar. Needs Rounded screen corners on",
        "def": true
    },
    {
        "tab": "Tools",
        "group": "SIDEBARS",
        "key": "sidebar.cornerOpen.clickless",
        "ctl": "sw",
        "label": "Open on hover",
        "desc": "Opens the sidebar when the pointer reaches the corner, without a click",
        "def": false
    },
    {
        "tab": "Tools",
        "group": "SIDEBARS",
        "key": "sidebar.quickToggles.style",
        "ctl": "seg",
        "label": "Quick settings layout",
        "desc": "Tiles of different sizes, or a row of round buttons",
        "def": "android",
        "opts": [
            "Tiles",
            "Classic"
        ],
        "map": {
            "Tiles": "android",
            "Classic": "classic"
        }
    },
    {
        "tab": "Tools",
        "group": "SIDEBARS",
        "key": "sidebar.quickSliders.enable",
        "ctl": "sw",
        "label": "Quick sliders",
        "desc": "Volume and brightness sliders in the right sidebar",
        "def": false
    },
    {
        "tab": "Tools",
        "group": "SIDEBARS",
        "key": "sidebar.translator.enable",
        "ctl": "sw",
        "label": "Translator",
        "desc": "A translator tab in the left sidebar",
        "def": false
    },
    {
        "tab": "Tools",
        "group": "SEARCH",
        "key": "search.prefix.action",
        "ctl": "text",
        "label": "Actions",
        "desc": "Type this first to search desktop actions",
        "def": "/",
        "eg": "/"
    },
    {
        "tab": "Tools",
        "group": "SEARCH",
        "key": "search.prefix.showDefaultActionsWithoutPrefix",
        "ctl": "sw",
        "label": "Actions without a prefix",
        "desc": "Lists desktop actions in plain search too",
        "def": true
    },
    {
        "tab": "Tools",
        "group": "SEARCH",
        "key": "search.nonAppResultDelay",
        "ctl": "step",
        "label": "Result delay",
        "desc": "How long search waits before showing non-app results",
        "def": 30,
        "unit": "ms",
        "from": 0,
        "to": 500
    },
    {
        "tab": "Tools",
        "group": "SEARCH",
        "key": "search.excludedSites",
        "ctl": "multi",
        "label": "Excluded sites",
        "desc": "Sites web search never opens",
        "def": [
            "quora.com",
            "facebook.com"
        ]
    },
    {
        "tab": "Tools",
        "group": "SEARCH",
        "key": "launcher.pinnedApps",
        "ctl": "multi",
        "label": "Pinned search results",
        "desc": "Apps and actions pinned at the top of search",
        "def": [
            "org.kde.dolphin",
            "kitty",
            "cmake-gui"
        ]
    },
    {
        "tab": "Tools",
        "group": "SCREENSHOTS",
        "key": "regionSelector.targetRegions.showLabel",
        "ctl": "sw",
        "label": "Label regions",
        "desc": "Names the region being selected",
        "def": false
    },
    {
        "tab": "Tools",
        "group": "SCREENSHOTS",
        "key": "regionSelector.targetRegions.opacity",
        "ctl": "slid",
        "label": "Region shade",
        "desc": "How dark the area outside the selection is",
        "def": 0.3,
        "lo": 0,
        "hi": 1
    },
    {
        "tab": "Tools",
        "group": "SCREENSHOTS",
        "key": "regionSelector.targetRegions.contentRegionOpacity",
        "ctl": "slid",
        "label": "Content shade",
        "desc": "How dark content regions are drawn",
        "def": 0.8,
        "lo": 0,
        "hi": 1
    },
    {
        "tab": "Tools",
        "group": "SCREENSHOTS",
        "key": "regionSelector.targetRegions.selectionPadding",
        "ctl": "step",
        "label": "Selection padding",
        "desc": "Gap kept around a whole-window selection",
        "def": 5,
        "unit": "px",
        "from": 0,
        "to": 20
    },
    {
        "tab": "Tools",
        "group": "SCREENSHOTS",
        "key": "regionSelector.circle.padding",
        "ctl": "step",
        "label": "Circle padding",
        "desc": "Gap around a circular selection",
        "def": 10,
        "unit": "px",
        "from": 0,
        "to": 40
    },
    {
        "tab": "Tools",
        "group": "SCREENSHOTS",
        "key": "regionSelector.circle.strokeWidth",
        "ctl": "step",
        "label": "Circle outline",
        "desc": "Thickness of a circular selection's outline",
        "def": 6,
        "unit": "px",
        "from": 1,
        "to": 20
    },
    {
        "tab": "Tools",
        "group": "SCREENSHOTS",
        "key": "regionSelector.annotation.useSatty",
        "ctl": "sw",
        "label": "Annotate with Satty",
        "desc": "Offers Satty to mark up screenshots",
        "def": false
    },
    {
        "tab": "Tools",
        "group": "SIDEBARS",
        "key": "sidebar.cornerOpen.bottom",
        "ctl": "sw",
        "label": "Bottom corners open sidebars too",
        "desc": "The bottom corners open the sidebars like the top ones",
        "def": false
    },
    {
        "tab": "Tools",
        "group": "SIDEBARS",
        "key": "sidebar.cornerOpen.cornerRegionWidth",
        "ctl": "step",
        "label": "Corner width",
        "desc": "How wide a screen corner's clickable area is",
        "def": 250,
        "unit": "px",
        "from": 50,
        "to": 500
    },
    {
        "tab": "Tools",
        "group": "SIDEBARS",
        "key": "sidebar.cornerOpen.cornerRegionHeight",
        "ctl": "step",
        "label": "Corner height",
        "desc": "How tall a screen corner's clickable area is",
        "def": 5,
        "unit": "px",
        "from": 1,
        "to": 20
    },
    {
        "tab": "Tools",
        "group": "SIDEBARS",
        "key": "sidebar.cornerOpen.visualize",
        "ctl": "sw",
        "label": "Show corner hints",
        "desc": "Marks the corners that open sidebars",
        "def": false
    },
    {
        "tab": "Tools",
        "group": "SIDEBARS",
        "key": "sidebar.cornerOpen.clicklessCornerEnd",
        "ctl": "sw",
        "label": "Clickless corners at the very edge",
        "desc": "Hover-opening works right up to the screen edge",
        "def": true
    },
    {
        "tab": "Tools",
        "group": "SIDEBARS",
        "key": "sidebar.cornerOpen.valueScroll",
        "ctl": "sw",
        "label": "Scroll on corners",
        "desc": "Scrolling over a corner adjusts values",
        "def": true
    },
    {
        "tab": "Tools",
        "group": "SIDEBARS",
        "key": "sidebar.quickSliders.showMic",
        "ctl": "sw",
        "label": "Microphone slider",
        "desc": "Shows the microphone slider in quick settings",
        "def": false
    },
    {
        "tab": "Tools",
        "group": "SIDEBARS",
        "key": "sidebar.quickSliders.showVolume",
        "ctl": "sw",
        "label": "Volume slider",
        "desc": "Shows the volume slider in quick settings",
        "def": true
    },
    {
        "tab": "Tools",
        "group": "SIDEBARS",
        "key": "sidebar.quickSliders.showBrightness",
        "ctl": "sw",
        "label": "Brightness slider",
        "desc": "Shows the brightness slider in quick settings",
        "def": true
    },
    {
        "tab": "System",
        "group": "NOTIFICATIONS",
        "key": "notifications.timeout",
        "ctl": "step",
        "label": "Notification time",
        "desc": "How long a notification stays on screen",
        "def": 7000,
        "unit": "ms",
        "from": 1000,
        "to": 30000
    },
    {
        "tab": "System",
        "group": "NOTIFICATIONS",
        "key": "osd.timeout",
        "ctl": "step",
        "label": "Volume and brightness popup",
        "desc": "How long the volume or brightness popup stays",
        "def": 1000,
        "unit": "ms",
        "from": 500,
        "to": 5000
    },
    {
        "tab": "System",
        "group": "WARNINGS",
        "key": "battery.low",
        "ctl": "step",
        "label": "Low battery warning",
        "desc": "Warns when the battery falls to this level",
        "def": 20,
        "unit": "%",
        "from": 5,
        "to": 50
    },
    {
        "tab": "System",
        "group": "WARNINGS",
        "key": "battery.critical",
        "ctl": "step",
        "label": "Critical battery warning",
        "desc": "Warns again at this level",
        "def": 5,
        "unit": "%",
        "from": 1,
        "to": 20
    },
    {
        "tab": "System",
        "group": "WARNINGS",
        "key": "sounds.battery",
        "ctl": "sw",
        "label": "Warning sound",
        "desc": "Plays a sound with the battery warnings",
        "def": false
    },
    {
        "tab": "System",
        "group": "SUSPEND",
        "key": "battery.automaticSuspend",
        "ctl": "sw",
        "label": "Suspend when empty",
        "desc": "Suspends the computer when the battery is nearly empty",
        "def": true
    },
    {
        "tab": "System",
        "group": "VOLUME",
        "key": "audio.protection.enable",
        "ctl": "sw",
        "label": "Limit volume jumps",
        "desc": "Stops the volume from jumping up suddenly",
        "def": false
    },
    {
        "tab": "System",
        "group": "NOTIFICATIONS",
        "key": "notifications.forceMonitor.enable",
        "ctl": "sw",
        "label": "One screen only",
        "desc": "Shows notifications on the screen named below",
        "def": false
    },
    {
        "tab": "System",
        "group": "NOTIFICATIONS",
        "key": "notifications.forceMonitor.name",
        "ctl": "text",
        "label": "Screen",
        "desc": "The screen's name, as Displays lists it",
        "def": "",
        "eg": "eDP-1"
    },
    {
        "tab": "System",
        "group": "CHARGING",
        "key": "toren.chargeLimit",
        "ctl": "step",
        "label": "Charge limit",
        "desc": "Stops charging at this level to keep the battery healthy; kept across reboots. Asks for your password",
        "store": "charge-limit",
        "unit": "%",
        "from": 50,
        "to": 100,
        "def": 80
    },
    {
        "tab": "System",
        "group": "WARNINGS",
        "key": "battery.full",
        "ctl": "step",
        "label": "Full battery notice",
        "desc": "Tells you when the battery reaches this level (101 = never)",
        "def": 101,
        "unit": "%",
        "from": 50,
        "to": 101
    },
    {
        "tab": "System",
        "group": "SUSPEND",
        "key": "battery.suspend",
        "ctl": "step",
        "label": "Suspend at",
        "desc": "The level at which the computer suspends",
        "def": 3,
        "unit": "%",
        "from": 1,
        "to": 15
    },
    {
        "tab": "System",
        "group": "VOLUME",
        "key": "audio.protection.maxAllowedIncrease",
        "ctl": "step",
        "label": "Largest jump",
        "desc": "The most the volume can rise in one step",
        "def": 10,
        "unit": "%",
        "from": 1,
        "to": 50
    },
    {
        "tab": "System",
        "group": "VOLUME",
        "key": "audio.protection.maxAllowed",
        "ctl": "step",
        "label": "Highest volume",
        "desc": "The volume never goes above this",
        "def": 99,
        "unit": "%",
        "from": 10,
        "to": 150
    },
    {
        "tab": "System",
        "group": "PERFORMANCE",
        "key": "resources.updateInterval",
        "ctl": "step",
        "label": "Resource refresh",
        "desc": "How often CPU and memory are read for the bar",
        "def": 3000,
        "unit": "ms",
        "from": 1000,
        "to": 10000
    },
    {
        "tab": "System",
        "group": "SCREEN",
        "key": "light.antiFlashbang.enable",
        "ctl": "sw",
        "label": "Dim bright screens",
        "desc": "Darkens very bright windows a little so a white page does not dazzle at night",
        "def": false
    },
    {
        "tab": "System",
        "group": "INPUT",
        "key": "interactions.scrolling.fasterTouchpadScroll",
        "ctl": "sw",
        "label": "Faster touchpad scrolling",
        "desc": "Scrolls further per swipe in the desktop's panels",
        "def": false
    },
    {
        "tab": "System",
        "group": "UPDATES",
        "key": "updates.enableCheck",
        "ctl": "sw",
        "label": "Check for updates",
        "desc": "Looks for new packages in the background",
        "def": true
    },
    {
        "tab": "System",
        "group": "UPDATES",
        "key": "updates.checkInterval",
        "ctl": "step",
        "label": "Check interval",
        "desc": "How often updates are checked for",
        "def": 120,
        "unit": "min",
        "from": 5,
        "to": 1440
    },
    {
        "tab": "System",
        "group": "UPDATES",
        "key": "updates.adviseUpdateThreshold",
        "ctl": "step",
        "label": "Advise update at",
        "desc": "Suggests an update above this many waiting packages",
        "def": 75,
        "unit": "",
        "from": 1,
        "to": 500
    },
    {
        "tab": "System",
        "group": "UPDATES",
        "key": "updates.stronglyAdviseUpdateThreshold",
        "ctl": "step",
        "label": "Strongly advise update at",
        "desc": "Pushes an update above this many waiting packages",
        "def": 200,
        "unit": "",
        "from": 1,
        "to": 1000
    },
    {
        "tab": "System",
        "group": "SOUND",
        "key": "sounds.theme",
        "ctl": "text",
        "label": "Sound theme",
        "desc": "The freedesktop sound theme the desktop plays",
        "def": "freedesktop",
        "eg": "freedesktop"
    },
    {
        "tab": "System",
        "group": "APPS",
        "key": "apps.terminal",
        "ctl": "text",
        "label": "Terminal",
        "desc": "The terminal shortcuts and shell actions open",
        "def": "kitty -1",
        "eg": "kitty -1"
    },
    {
        "tab": "System",
        "group": "INPUT",
        "key": "osk.layout",
        "ctl": "text",
        "label": "On-screen keyboard layout",
        "desc": "The keyboard layout the on-screen keyboard starts with",
        "def": "qwerty_full",
        "eg": "qwerty_full"
    },
    {
        "tab": "System",
        "group": "INPUT",
        "key": "osk.pinnedOnStartup",
        "ctl": "sw",
        "label": "Pin the on-screen keyboard",
        "desc": "Shows the on-screen keyboard at login",
        "def": false
    },
    {
        "tab": "System",
        "group": "INPUT",
        "key": "interactions.scrolling.mouseScrollDeltaThreshold",
        "ctl": "step",
        "label": "Mouse scroll threshold",
        "desc": "The smallest wheel step treated as a mouse scroll",
        "def": 120,
        "from": 1,
        "to": 500
    },
    {
        "tab": "System",
        "group": "INPUT",
        "key": "interactions.scrolling.mouseScrollFactor",
        "ctl": "step",
        "label": "Mouse scroll speed",
        "desc": "How far a mouse wheel step scrolls in the desktop's panels",
        "def": 120,
        "from": 1,
        "to": 500
    },
    {
        "tab": "System",
        "group": "INPUT",
        "key": "interactions.scrolling.touchpadScrollFactor",
        "ctl": "step",
        "label": "Touchpad scroll speed",
        "desc": "How far a touchpad scroll moves in the desktop's panels",
        "def": 450,
        "from": 1,
        "to": 1000
    },
    {
        "tab": "System",
        "group": "INPUT",
        "key": "interactions.deadPixelWorkaround.enable",
        "ctl": "sw",
        "label": "Dead-pixel workaround",
        "desc": "Keeps a margin off the very edge of the screen for the corner gestures",
        "def": false
    },
    {
        "tab": "System",
        "group": "PERFORMANCE",
        "key": "resources.historyLength",
        "ctl": "step",
        "label": "Graph history",
        "desc": "How many samples the resource graphs keep",
        "def": 60,
        "from": 10,
        "to": 600
    }
];
