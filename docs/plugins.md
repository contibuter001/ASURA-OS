# Writing a Toren shell plugin

A plugin is a small widget you write that the **user** drops into the Toren
desktop. You write the _content and the logic_. **Toren owns everything about how
it looks, moves, sizes, and where it lives.** That split is the whole point: a
plugin always looks and behaves like a native part of the shell, because the
shell - not you - draws the surface around it.

If you only read one thing, read **"Who does what"** below.

This is about **shell** plugins, widgets that run in Quickshell. A **Hyprland
compositor** plugin (a `.so` the compositor loads: title bars, cursor motion,
key sounds) is a different thing, managed on Settings > Plugins; see
`docs/hyprland-plugins.md`.

---

## The rules

Eleven rules make a plugin safe to install and native to the shell.
`toren plugin new` writes them into the plugin's `AGENTS.md`, and
`toren plugin audit` enforces the ones that can be checked automatically.

- **R1 Place.** A plugin is one folder named after its id, authored under
  `$(xdg-user-dir DOCUMENTS)/toren-plugins/<id>/` (fallback
  `~/toren-plugins/<id>/`); `toren plugin new <id>` creates it there. Never write
  into `~/.local/share/toren/plugins/` (the install root, which `toren plugin
install` fills) or `/usr/share/toren/` (the shipped shell). _Why:_ those trees
  belong to the installer and the package, so a stray file there is either
  loaded unaudited or replaced on the next update.
- **R2 Shape.** `manifest.json` at the root; `service/Main.qml` (logic, no UI);
  `content/Widget.qml` (the one view); optional `content/Panel.qml` (a bar
  panel); `README.md`; `LICENSE`; `assets/preview-widget.png` (a real capture);
  scripts only under `bin/` with a shebang and the exec bit. Every extra file is
  listed in manifest `files`. _Why:_ the list is what a reader, and any catalogue
  that packages the plugin, takes the plugin to consist of.
- **R3 Id.** Lowercase `[a-z0-9][a-z0-9-]*`, unique, and not a built-in widget
  id. _Why:_ the id is the folder name, the layout key and the settings
  namespace, so a collision shadows a built-in or another plugin.
- **R4 Imports.** Only `QtQuick*`, `Quickshell*`, `qs.PluginKit`,
  `qs.PluginKit.Singletons`, and files inside the plugin folder. Never
  `shell.*`, any other `qs.*` module, or a relative import that climbs out of the
  folder. _Why:_ the kit is the only stable surface, so reaching into shell
  internals breaks on every update and escapes the folder.
- **R5 Settings.** Declared in `metadata.settings` (the types the bar renders:
  `toggle`, `choice`, `multi`, `int`, `text`); read through
  `pluginApi.pluginSettings` behind a default; written only through
  `pluginApi.saveSetting(key, value)`. Never edit `shell.json` or `plugins.json`
  directly. _Why:_ the shell renders and persists settings for you, and
  hand-editing those files corrupts state it owns.
- **R6 Commands.** Every external program is in the plugin's own `bin/` or listed
  in `dependencies.commands`. No `sudo`, `doas`, `su`. A privileged action is
  allowed only through `pkexec`, only on an explicit click, only when listed in
  manifest `capabilities.privileged` (exact command strings) and explained in the
  README. _Why:_ a reader and the validator can then see every binary the plugin
  runs and every escalation it can ask for.
- **R7 Network.** Every host the plugin talks to is listed in
  `capabilities.network`. No `curl … | sh`, no downloading and running code.
  _Why:_ the manifest declares the whole network reach up front, and
  fetch-and-run hides code from review.
- **R8 Files.** Write only under `pluginApi.stateDir`
  (`$XDG_STATE_HOME/toren/plugins/<id>`), `$XDG_CACHE_HOME/toren/plugins/<id>`,
  or a temp dir. Never touch `~/.ssh`, `/etc`, shell rc files, or another
  plugin's folder. _Why:_ a widget has no business outside its own state, and
  those paths are where damage and data theft happen.
- **R9 Shell.** No `sh -c` with a string built from settings or program output;
  pass argv arrays. _Why:_ a value spliced into a shell string is a command
  injection hole.
- **R10 Secrets and binaries.** No tokens, keys or credentials in the tree; no
  compiled binaries (ELF/`.so`) and no symlinks; scripts only. _Why:_ the
  tree is public and readable, so a secret leaks and a binary cannot be reviewed.
- **R11 Honesty.** `official` is never `true` for a community plugin; `author` is
  `Name <mail>`; the README says what runs, what it reads, what it writes, and
  every privileged or network capability. _Why:_ users decide to trust an
  unsandboxed widget from the manifest and README, so both must be truthful.

---

## Desktop pieces, slots and built-ins

The desktop is also a plugin host. Besides the legacy `framePopout`,
`desktopWidget` and `topbarGlyph` hosts, a manifest may declare the
desktop-piece hosts:

- `slot:bar`, `slot:background`, `slot:lock`, `slot:launcher`,
  `slot:notifications`, `slot:osd`, `slot:session`
- `panel`
- `overlay`

A **slot** holds exactly one plugin at a time. `toren plugin enable <id>
--slot <slot>` swaps the current plugin for that slot; `toren plugin disable
<id>` takes a slot back to its built-in default. `panel` and `overlay` can
run alongside other pieces.

Every new host needs an `interfaces` entry in `manifest.json`, for example:

```json
"hosts": ["slot:bar"],
"interfaces": { "slot:bar": "1.0" }
```

The versioned interface is exposed only through `qs.PluginKit`; a plugin
never imports shell internals. The interface files live in the kit (mirrored
under `shell-desktop/PluginKit/` and `shell/PluginKit/`):

| host | interface file | properties | signal |
| --- | --- | --- | --- |
| `slot:bar` | `SlotBar.qml` | `s`, `active`, `widthBudget`, `density`, `pluginApi` | `pluginActivated()` |
| `slot:background` | `SlotBackground.qml` | same | `pluginActivated()` |
| `slot:lock` | `SlotLock.qml` | same | `pluginActivated()` |
| `slot:launcher` | `SlotLauncher.qml` | same | `pluginActivated()` |
| `slot:notifications` | `SlotNotifications.qml` | same | `pluginActivated()` |
| `slot:osd` | `SlotOsd.qml` | same | `pluginActivated()` |
| `slot:session` | `SlotSession.qml` | same | `pluginActivated()` |
| `panel` | `Panel.qml` | same | `pluginActivated()` |
| `overlay` | `Overlay.qml` | same | `pluginActivated()` |

Each interface version is `1.0` (declared in the manifest's `interfaces` map,
e.g. `"interfaces": { "slot:bar": "1.0" }`). A plugin that declares a
desktop-piece host must also declare the matching interface version.

Built-in desktop pieces ship as plugins under `shell-desktop/plugins/<id>/`
(for example `toren-bar-ii`, `toren-bar-waffle`, `toren-lock-ii`,
`toren-background`). The shell loads the enabled plugin for each slot from
`~/.config/toren/plugins.json`, or falls back to the built-in default when
the state is empty, invalid or the plugin fails to load. The lock slot is
never empty: if its plugin fails, the built-in lock is used and unlocking
still goes through PAM.

The CLI covers the new commands:

```sh
toren plugin catalog [--json] [--slot slot:bar]
toren plugin clone <id|git-url> [--to DIR] [--id NEW]
toren plugin enable <id> --slot slot:bar
toren plugin update [<id>] | --all
```

`catalog` lists the built-in plugins and the third-party catalogue (the
store's plugin index is reused). `clone` copies a built-in or git plugin to
the user's `toren-plugins/` folder under a new id. `update` git-pulls
installed plugins, re-audits them and rolls back on a failed audit.

## Write your own bar (slot:bar)

A bar is a **slot**: exactly one plugin at a time. To replace the built-in bar
with your own:

1. Scaffold a plugin, then edit `manifest.json` so it declares the slot:

```sh
toren plugin new my-bar
```

2. Edit `manifest.json`: set `"hosts": ["slot:bar"]` and add
`"interfaces": { "slot:bar": "1.0" }`. Your `content/Widget.qml` imports only
`qs.PluginKit` (for example `import qs.PluginKit`) and may use the
`SlotBar` interface contract: the host gives the plugin `s`, `active`,
`widthBudget` and `density`; the plugin may emit `pluginActivated()`.
3. Audit and enable it on the slot:

```sh
toren plugin audit .
toren plugin enable my-bar --slot slot:bar
```

`enable ... --slot slot:bar` swaps the slot's current plugin (the built-in
bar goes away). `toren plugin disable my-bar` goes the slot back to the
built-in default. To install your own copy instead of the built-in:

```sh
toren plugin clone my-bar --id my-bar
toren plugin enable my-bar --slot slot:bar
```

The same recipe works for `slot:background`, `slot:lock`, `slot:launcher`,
`slot:notifications`, `slot:osd`, `slot:session`, `panel` and `overlay`.

## The workflow

Start to finish, a plugin is one command to scaffold, an edit loop, one command
to check, and one to install:

1. **Scaffold.** `toren plugin new <id> [--bar|--desktop|--popout] [--with-page]` writes R1's
   folder from a working template (default `--bar`, which also adds
   `entryPoints.panel` and `content/Panel.qml`; `--with-page` adds `hub/Page.qml`,
   `hub/schema.js`, and `hub/manifest.json`): the manifest, `service/Main.qml`,
   `content/Widget.qml`, `README.md`, `LICENSE`, an `AGENTS.md` carrying these
   rules, and a first git commit as the author.
2. **Edit.** Fill in the service, the view, the panel, the manifest and the
   README, and capture `assets/preview-widget.png`.
3. **Audit.** `toren plugin audit <dir>` runs the manifest checks and the
   static audit. Clear every blocking finding (see [Security](#security)); the
   template audits clean, so keep it that way.
4. **Install.** `toren plugin install <dir> --bar --yes` audits again, copies
   the folder into the install root, and enables it on the bar; the shell picks
   it up on the `plugins.json` change, no restart.
5. **Verify.** Confirm it on the bar and on the bar's Community page.

---

## Who does what

| You (the contributor) write...                                                       | Toren (the shell) handles for you...                                                               |
| ------------------------------------------------------------------------------------ | -------------------------------------------------------------------------------------------------- |
| The **logic**: fetch data, hold state, run commands (`service/Main.qml`).            | **Where the widget lives** (frame popout, desktop widget) and letting the user choose and move it. |
| **One view** of your widget (`content/Widget.qml`) - the labels, buttons, grid, etc. | The **card / popout surface** behind your view: background, rounded corners, shadow, hairline.     |
| A small **manifest** describing your plugin and its defaults.                        | **Dragging, resizing, the right-click menu, hover-to-open** - all the interaction.                 |
| A **settings schema** in your manifest (`metadata.settings`).                        | **Sizing**: the popout grows to fit your content; the desktop tile scales as the user resizes it.  |
| Optionally, **shipped scripts** (`bin/`).                                            | **Theming, motion, the brand look** (the "deck dialect"), so you match the shell automatically.    |

**The golden rule:** never set your own position, never draw your own window
chrome, never assume your size. You declare _how big your content naturally
wants to be_; Toren does the rest. Break this rule and your plugin will look
bolted-on instead of native.

---

## Files you ship

```
<your-plugin-id>/
  manifest.json        what your plugin is + its suggested defaults   (required)
  service/Main.qml     persistent logic and state, no UI               (required)
  content/Widget.qml   ONE view of your widget                          (required)
  content/Panel.qml    the bar panel view (bar plugins)                (optional)
  bin/                 scripts your plugin runs                        (optional)
  assets/preview-widget.png  a real capture of the widget             (required)
  README.md            what it is                                       (required)
  LICENSE              the plugin's licence                             (required)
```

- **Installed** to `~/.local/share/toren/plugins/<id>/`.
- **Shipped examples** live in the repo at `plugins/media-hud/` and
  `plugins/sysmon-glance/` (both `topbarGlyph` + `desktopWidget`, `official: false`,
  panel width 320) — read their `manifest.json` and `content/` for working shapes.
- **For local dev**, point `ASURA_PLUGINS_DIR` at a folder of plugins (colon-
  separated for several): they shadow installed ones of the same id, and the
  shell discovers them live.

---

## The user-facing hosts a plugin can choose

When a user enables your plugin they pick one of the legacy hosts below in
Toren Settings → Plugins. Your _same_ `content/Widget.qml` is used for all
of them - Toren just renders it differently. Desktop-piece hosts are covered
separately in "Desktop pieces, slots and built-ins".

### 1. Desktop widget - a tile on the wallpaper

It sits on the wallpaper next to the clock and weather, and behaves **exactly
like them**, because Toren gives it the identical host code:

- **Left-drag** to move it anywhere (snaps to a grid).
- **Right-click** it for its menu (Lock to freeze it, Hide to turn it off).
- **Drag the bottom-right corner** to resize (scales 50%–250%, live).
- It's drawn on a **card** (rounded, translucent, soft shadow) matching the
  clock/weather.

**You do nothing to get any of that.** You just write the content; Toren wraps it
in the draggable, resizable, right-clickable card. The only thing you owe it: a
content root that reports its natural size (see "Sizing" below), so the card can
size itself around you.

### 2. Frame popout - grows out of a screen edge, or floats at the centre

It melts out of the frame border on hover (like the volume mixer and power
menu), fused into the same blob. The user picks the **edge** (top / right /
bottom / left) and where along it the popout sits (`start`, `center`, `end`), by
dragging the popout chip around a mock of their screen in Toren Settings.

Dropped in the **middle** of that screen instead, the popout becomes a centred
surface: it floats in the middle of the display, all four corners rounded, with
no hover edge. A centred popout opens only when it is asked for, by
`toren-shell plugin <id>` or a click, which makes it the placement
for a modal view. It shares the middle of the screen with quick settings
(`Super+Escape`) and the stash (`Super+S`), but the shell only ever shows one
surface at a time, so they take turns rather than overlap.

- Toren handles the **hover trigger, the open/close animation, and the fuse into
  the frame**.
- **Dimensions & Sizing**:
  - By default, edge popouts use a compact `360px` width budget and grow vertically
    to fit your content's `implicitHeight`.
  - For rich or modal views (calculators, email, system monitors), you can specify
    a custom width and height:
    - **In manifest defaults**: declare `"width"` and/or `"height"` under `defaults.framePopout`.
    - **In plugin settings**: declare `"width"` and/or `"height"` controls in `metadata.settings`.
      Toren Settings will expose them directly to users, and the popout will resize live.
    - **Implicit fallback**: if no fixed setting is set, Toren respects your root
      `implicitWidth` (falling back to standard 680px for centered popouts).
- **Dismissal & Lifecycle**:
  - **Edge hover popouts** auto-retract after the pointer leaves (`autoDismiss: true`).
  - **Centered modal popouts** stay open until explicitly closed via `Escape`, clicking
    outside, or toggling the shortcut (`autoDismiss: false`).
  - To override this behavior on any popout, set `"autoDismiss": true` or `false`
    in `defaults.framePopout`.

`toren-shell plugin <id>` toggles your frame popout open (bind it to a key).

### 3. Bar glyph - rides the bar

It rides the top bar as its own module, in a section you choose (left, centre or
right) and at the position in that lane you drag it to. Your content is rendered
at `glyph` density on the bar's axis, so it must stay small: report a mark-sized
`implicitWidth`/`implicitHeight` (roughly the bar's inner height) and Toren
centres it and reserves exactly that much room; in solid form it gets its own
island.

- Toren handles the **island pill, spacing, and the bar's width arithmetic**.
- A bar glyph **is a layout entry**, the same kind of entry as a built-in widget:
  it lives in `shell.json` `top.layout`, so a user drags it between lanes in QS
  Bar Settings' Layout route or moves it from a terminal with `toren-shell bar
move <id> --section left|center|right`. It shows once it is enabled with
  `host: topbarGlyph` in `plugins.json`.

Declare `topbarGlyph` in `hosts`, and include `"glyph"` in
`capabilities.densities` - a plugin that only draws a card is a poor bar glyph.

What the bar host sets on your `content` (read them, never assign them):

| Property      | Value on the bar                                           |
| ------------- | ---------------------------------------------------------- |
| `density`     | `"glyph"`                                                  |
| `widthBudget` | `220` (logical px; cap any text you draw to it)            |
| `active`      | `true` while mounted                                       |
| `pluginApi`   | your handle: `mainInstance`, `pluginSettings`, `pluginDir` |

The host reads your `implicitWidth`/`implicitHeight` and centres the view in a
slot about 32 px tall. Draw the mark with the shell's own icon font: `Text {
font.family: "Material Symbols Rounded"; text: "vpn_lock" }` (ligature names are
the symbol names; the kit's `GlyphIcon` draws vector glyphs and needs no font). Hover text is yours to
add; `QtQuick.Controls`' `ToolTip` resolves inside a plugin and matches the
shell when styled from the kit `Theme`. On the bar your settings are rendered
by the bar's settings, which draw these `metadata.settings` types: `toggle`,
`choice` (a segment bar up to four plain options, chips beyond), `multi`, `int`
(a stepper with `min`/`max`) and `text`; `slider` and `image` are desktop-widget
menu types and do not render there, so a bar widget picks from the first set.

Install a bar plugin straight from git, or from a folder on this desktop, with
`toren plugin install <git-url|dir> --bar`: it validates the manifest, audits
the tree, copies it to `~/.local/share/toren/plugins/<id>`, enables it on the
bar, and the shell picks it up on the `plugins.json` change, no restart. It
lists on the bar's Community page (any plugin whose manifest is not
`"official": true`) with the community warning, its author, its switch and
settings. `toren plugin list|enable|disable|remove|audit` manage it from a
terminal.

> For the legacy hosts, declare only `framePopout`, `desktopWidget`, or
> `topbarGlyph`. For desktop-piece hosts, see "Desktop pieces, slots and
> built-ins".

---

## A bar panel

A bar plugin (host `topbarGlyph`) can ship a second view, `content/Panel.qml`,
and declare it as `entryPoints.panel`. When it does, the bar host renders that
file in the shared plugin panel window under the plugin's glyph, in the same
surface the built-in panels use: a `PillShadow`, a connected surface, `Escape`
or an outside click closes it, and only one panel is open at a time. The mark on
the bar stays your `content/Widget.qml`; the panel is what opens beneath it.

`Panel.qml` receives the same host-set properties as `content/Widget.qml`, at
`full` density:

| Property Toren sets | Value on `Panel.qml`                                                            |
| ------------------- | ------------------------------------------------------------------------------- |
| `pluginApi`         | your handle (the reference below)                                               |
| `density`           | `"full"`                                                                        |
| `s`                 | scale multiplier; multiply your sizes and font sizes by it                      |
| `widthBudget`       | the panel width from manifest `panel.width` (default `320`, clamped `240..520`) |
| `active`            | `true` while the panel is open                                                  |

The host fills `Panel.qml` to the card's inside width, `panel.width` minus 24 px
of padding, and reads back its `implicitHeight` to size the card, capping that
height to the screen. `content/Widget.qml`'s click handler is your own; the
sanctioned pattern is a left click that toggles the panel, and no click ever
mutates anything:

```qml
onClicked: pluginApi.togglePanel()
```

### The `pluginApi`

Every entry point (`main`, `content`, `panel`) receives one `pluginApi` object.
Read it; never reassign it.

| Member                                           | Kind              | What it is                                                                                                        |
| ------------------------------------------------ | ----------------- | ----------------------------------------------------------------------------------------------------------------- |
| `mainInstance`                                   | `var`             | your live `service/Main.qml` instance                                                                             |
| `pluginSettings`                                 | `var`             | the resolved settings; read each key behind its default                                                           |
| `pluginDir`                                      | `string`          | the installed plugin folder (build `bin/` paths from it)                                                          |
| `stateDir`                                       | `string`          | `$XDG_STATE_HOME/toren/plugins/<id>`, created by the host on load; the only place you write (R8)                  |
| `saveSetting(key, value)`                        | function          | persists one setting through `toren-plugins-place`; `pluginSettings` re-derives on the `plugins.json` change (R5) |
| `panelOpen`                                      | `bool` (readonly) | whether the bar panel is open (bar host; present but inert elsewhere)                                             |
| `openPanel()` / `closePanel()` / `togglePanel()` | function          | open, close, or toggle the bar panel                                                                              |

Your service and its `pluginApi` survive a settings write: `saveSetting`
persists the value and re-derives `pluginSettings` without tearing anything
down, so the service stays alive and the panel stays open. The host destroys and
recreates the service and the api only when the bar row itself is rebuilt, when a
widget in that lane is moved, added, or removed.

`toren plugin new <id> --bar` writes a worked bar example: a glyph that shows
a live value, a 320-wide panel with a button, and no click on the bar that
changes anything.

---

## Writing `content/Widget.qml`

This is your view. Toren sets a few properties on its root **for you to read** -
**never assign them**:

| Property Toren sets | What it means                              | What you do with it                                            |
| ------------------- | ------------------------------------------ | -------------------------------------------------------------- |
| `pluginApi`         | handle to your service + settings + folder | read `pluginApi.mainInstance` for your live `service/Main.qml` |
| `density`           | `"glyph"`, `"compact"`, or `"full"`        | lay out smaller/larger for the space you're given              |
| `widthBudget`       | the width you have to lay out within       | size your content to this width, not to the screen             |
| `active`            | true while your widget is open/visible     | start/stop work (e.g. don't poll when hidden)                  |
| `screen`            | the monitor this copy is on                | usually ignore it                                              |

### Sizing - the one thing you MUST get right

**Declare your content's natural size; never hardcode geometry.** Toren reads
your root's `implicitWidth` / `implicitHeight` to size the card or grow the
popout. If you don't report a size, your widget collapses to nothing.

```qml
import QtQuick
import qs.PluginKit.Singletons   // the kit's tokens: Theme, Motion

Item {
    id: root

    // Toren sets these; you only read them.
    property var pluginApi
    property string density: "full"
    property real widthBudget: 0
    property bool active: false

    readonly property var service: pluginApi ? pluginApi.mainInstance : null

    // Pick ONE content width from the budget, and lay everything out from it.
    readonly property real contentW: widthBudget > 0 ? widthBudget : 360

    // Report your natural size so the host can size its surface around you.
    implicitWidth: contentW
    implicitHeight: column.implicitHeight

    Column {
        id: column
        width: root.contentW          // bind children to contentW, NOT parent.width
        spacing: 12
        // ... your eyebrow, search, list, grid ...
    }
}
```

Rules that keep it native:

- **Bind children to your own `contentW`**, never to `parent.width` through
  nested layouts (that leaves width-derived heights at zero and your widget
  collapses).
- **Reflow with `Column` / `Row` / `Grid` / `Flow`** so you adapt to the width
  Toren gives you. Don't position with absolute `x`/`y`.
- **Three densities**: `glyph` = an icon (+ optional badge); `compact` = a small
  summary; `full` = the rich panel. Lay out for whichever `density` you're handed.

---

## Styling - use the kit, match the shell

Your runtime content imports the **plugin kit** so it looks like the rest of the
shell automatically:

```qml
import qs.PluginKit            // GlyphIcon, MicroLabel, SearchField, Card,
                               // CornerTicks, WaveMeter
import qs.PluginKit.Singletons // Theme, Motion
```

Use `Theme` colors and `Motion` curves - mono eyebrows, hairline dividers, the
project's morph timing. **Don't hardcode colors**; read them from `Theme`. The
shell is monochrome: the accent is the ink itself, so show emphasis with weight
and position, and reserve colour for an error or warning state.

Your **settings are not QML** - you declare them as a `metadata.settings` schema
in the manifest (below) and Toren renders native controls for them, both in
Toren Settings and in the desktop widget's right-click menu.

---

## `service/Main.qml` - your logic

A non-visual `QtObject`/`Item` that holds state and does the work (HTTP, running
your `bin/` scripts, parsing results). Toren keeps one instance alive and hands
it to your content as `pluginApi.mainInstance`.
Declare user options as a `metadata.settings` schema in your manifest (below).
Toren renders the controls, seeds your defaults when the plugin is enabled, and
persists changes to `plugins.json`; read the live values from
`pluginApi.pluginSettings`. Read every key behind its default anyway: a plugin
enabled before a setting existed, or a settings block a user trimmed, has no
value for it, and `undefined` must not become your poll interval.

---

## `manifest.json`

```json
{
  "id": "your-plugin",
  "name": "Your Plugin",
  "version": "1.0.0",
  "author": "You <you@example.com>",
  "description": "One sentence describing it.",
  "license": "MIT",
  "official": false,
  "entryPoints": {
    "main": "service/Main.qml",
    "content": "content/Widget.qml",
    "panel": "content/Panel.qml"
  },
  "panel": { "width": 320 },
  "files": ["content/Helper.qml", "assets/example.jpg"],
  "capabilities": {
    "densities": ["glyph", "compact", "full"],
    "network": ["login.tailscale.com"],
    "privileged": ["pkexec tailscale set --operator"]
  },
  "hosts": ["topbarGlyph", "desktopWidget"],
  "defaults": {
    "host": "topbarGlyph",
    "bar": { "section": "right" },
    "icon": "vpn_lock",
    "label": "Your Plugin"
  },
  "commands": ["bin/your-tool"],
  "dependencies": { "commands": ["curl", "jq"] },
  "metadata": {
    "settings": [
      {
        "key": "poll",
        "type": "int",
        "label": "Refresh seconds",
        "group": "General",
        "default": 10,
        "min": 3,
        "max": 60
      },
      {
        "key": "barLabel",
        "type": "choice",
        "label": "Beside the mark",
        "group": "General",
        "default": "name",
        "options": [
          { "value": "none", "label": "Nothing" },
          { "value": "name", "label": "Name" },
          { "value": "ip", "label": "IP" }
        ]
      },
      {
        "key": "confirmOff",
        "type": "toggle",
        "label": "Ask before turning off",
        "group": "General",
        "default": true
      }
    ]
  }
}
```

- `hosts` - declare **only the hosts you actually support and have tested**
  (today: `framePopout`, `desktopWidget`, `topbarGlyph`, the seven `slot:*` hosts, `panel` and `overlay`). Don't list hosts that
  don't work.
- `defaults` - _suggestions_. The user's choices in Settings always win. For
  `framePopout`, `align` is `start`, `center` or `end`, and `edge: "center"`
  asks for the centred (modal) surface, which opens only on request. A bar
  widget's defaults are just `{ "host": "topbarGlyph", "icon": "...", "label":
"..." }`, plus an optional `"bar": { "section": "left|center|right" }` for
  the lane it first lands in (the end of the right lane when absent; the
  Layout route moves it from there, and that choice is kept). `icon` is a
  Material Symbols Rounded ligature name (`vpn_lock`, `extension`, ...), the
  mark menus and pickers show for the plugin.
- `official` - leave `false`. Only first-party Toren plugins set `true`; every
  other plugin lists on the bar's Community page under the community warning.
- **A plugin never gets a keybind of its own.** Toren has no plugins-menu leader
  and reads no `key` field from your manifest; do not ship one, and do not tell
  users a chord opens your plugin. A frame popout opens on hover at its edge, or
  through `toren-shell plugin <id>`, which the user can bind to whatever chord
  they like in Settings → Keybinds. The shipped bind table stays Toren's.
- `files` - any extra files the plugin ships beyond its entry points and
  `commands` (helper QML a view imports, images, data). Install fetches the entry
  points, `commands`, `README.md`, and everything listed here; a file you forget
  to list is simply missing on install, so the plugin can fail to render.
- `entryPoints.panel` - a bar plugin's panel view, `content/Panel.qml` (see
  [A bar panel](#a-bar-panel)). Declare it only alongside host `topbarGlyph`.
- `entryPoints.hubPage` - optional Settings page entry point, `hub/Page.qml`,
  paired with `hub/schema.js` and `hub/manifest.json` (`forPlugin: "<id>"`).
  Scaffold with `toren plugin new <id> --with-page` or add one separately with
  `toren page new <id> --for-plugin <plugin-id>`. Settings loads user pages into
  the **Yours** rail group, passes only `qs.Ui` controls plus `pluginApi`
  (`pluginSettings` and `saveSetting(key, value)` backed by `metadata.settings`),
  and audits `hub/` against the Settings-page rules (`qs.Ui`/`QtQuick`/`Quickshell`
  imports only, no privilege escalation, declared commands only). When a plugin
  ships `hub/Page.qml`, `toren plugin install` copies it into
  `~/.local/share/toren/hub/pages/` and `toren plugin remove` removes it.
- `panel.width` - the panel's width budget in logical px, default `320`, clamped
  `240..520`.
- `capabilities.network` / `capabilities.privileged` - every host the plugin
  talks to and every exact `pkexec` command it can run (R6, R7). Both are
  optional; omit them when the plugin does neither. The two lines shown above are
  an example; declare only your own.

---

## Security

`toren plugin audit <dir>` (alias `validate`) runs the manifest checks and a
static audit, and prints each finding as `rule-id  path:line  message`.
**Blocking** rules make `audit` exit non-zero and make `toren plugin install`
refuse to install (unless
you pass `--allow-findings`); `--allow <rule>` downgrades one named blocking rule
to a warning for the run. **Warning** rules are printed but do not block.

| Rule id              | Blocks? | What it catches                                                                                                      |
| -------------------- | ------- | -------------------------------------------------------------------------------------------------------------------- |
| `symlink`            | **yes** | any symlink in the tree (R2, R10)                                                                                    |
| `escalation`         | **yes** | `sudo`, `doas` or `su` anywhere, or `pkexec` not declared in `capabilities.privileged` (R6)                          |
| `pipe-shell`         | **yes** | `curl … \| sh` and other download-and-run (R7)                                                                       |
| `internal-import`    | **yes** | importing `shell.*`, the prior project's module or any `qs.*` module but the kit, or climbing out of the folder (R4) |
| `config-write`       | **yes** | writing to `shell.json`, `plugins.json`, `~/.ssh`, `/etc`, or shell rc files (R5, R8)                                |
| `secret`             | **yes** | a token, key or credential in the tree (R10)                                                                         |
| `binary`             | **yes** | a compiled binary, ELF/`.so` (R10)                                                                                   |
| `undeclared-command` | no      | a `Process` / `execDetached` `argv[0]` not in `bin/`, `dependencies.commands`, or the allowlist (R6)                 |
| `undeclared-host`    | no      | an `https?://host` literal not in `capabilities.network` (R7)                                                        |
| `dynamic-shell`      | no      | `sh` / `bash -c` whose argument is not a single string literal (R9)                                                  |
| `outside-write`      | no      | a write outside `stateDir`, cache, or a temp dir (R8)                                                                |
| `large-tree`         | no      | a tree larger than 20 MB                                                                                             |

The audit is a safety net, not a sandbox: a plugin runs unsandboxed inside the
shell with your permissions, and nothing reviews a community plugin for you.
R1..R11 and the capabilities the manifest declares are what keep it honest, and
`install` shows the warning before it copies anything. A plugin that declares no
`capabilities.network` has no business on the network, and the audit flags every
URL it finds.

---

## Install, enable, place

- **Install**: `toren plugin install <git-url|dir> [--bar]` (audited, then copied
  to `~/.local/share/toren/plugins/<id>`; `add` is an alias). A folder you drop
  there by hand loads too, but nothing audited it.
- **Enable & place**: `toren plugin enable <id> [--bar|--desktop|--popout]` and
  `disable <id>`, or the bar's Community page. Placement saves to
  `~/.config/toren/plugins.json`, written only by `toren-plugins-place`; the
  shell watches that file and retunes live - no restart.
- **Desktop widgets** are then moved/resized/hidden directly on the wallpaper
  (drag, corner-resize, right-click) - not from Settings.

---

## Porting a prior-project plugin

A plugin written for the prior project needs these renames, and `toren plugin audit` reports
each one with the fix:

| Prior project                                                                         | Toren                                         |
| ------------------------------------------------------------------------------------- | --------------------------------------------- |
| `import <prior>.PluginKit`                                                            | `import qs.PluginKit`                         |
| `import <prior>.PluginKit.Singletons`                                                 | `import qs.PluginKit.Singletons`              |
| `<prior>-shell`, `<prior>-plugins-place`, `<prior>`                                   | `toren-shell`, `toren-plugins-place`, `toren` |
| `~/.config/<prior>`, `~/.local/share/<prior>`, `$XDG_STATE_HOME/<prior>/plugins/<id>` | the same paths with `toren`                   |
| `<PRIOR>_*`, `<PRIOR_STORE>_PLUGINS_DIR`                                              | `ASURA_*`, `ASURA_PLUGINS_DIR`                |

The kit keeps every token name it had (`Theme.verm`, `Theme.flameInk` ...) so the
plugin still loads, but the values are greys: the design system has no accent
hue, and a plugin that leaned on one will look plainer, not break.

Publishing a plugin to a catalogue (`export`, `share`) is not part of Toren's
`toren plugin`.

---

## Gotcha: images in grid/list delegates

An `Image` inside an inline QML `component` used as a delegate **loads but never
paints** in Quickshell (a scene-graph quirk). Put image/thumbnail delegates
inline - a plain `Rectangle { Image {} }` - or in their own `.qml` file, **not**
inside an inline `component { ... }`.
