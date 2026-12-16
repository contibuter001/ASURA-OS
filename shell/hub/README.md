# The Hub

Toren Settings: the Hub (a navigation rail in groups, a global search, one page per
area of the desktop) for the settings the GSettings schemas declare. `session/toren-hub [PAGE]`
runs `quickshell -p /usr/share/toren/shell/hub.qml`; the
window is titled exactly `Toren Settings` (its Wayland class is `org.quickshell`), which is what
the compositor's window rule matches. `PAGE` is a navigation key (`displays`, `keybinds`, `desktop-shell`)
and reaches the window as `ASURA_HUB_PAGE`. A running Hub is steered with
`quickshell ipc -p .../hub.qml call nav open KEY` and closed with `call hub close`.

The idle timeouts (`org.toren.desktop.idle-*`) are edited on the Lockscreen page; the old
`toren` section, which showed only those, now opens it. The settings window is sharp-edged
throughout: `hub.qml` binds `Tokens.radiusOverride`/`radiusCardOverride` to 0 for its own
process (true circles — switch knobs, status dots — stay round).

A Quickshell configuration's root is the directory of the file it is started on, so the entry file,
`../hub.qml`, is at the shell's root, where `qs.*` resolves. Everything else is here.

| What                                            | Where                                                                                              |
| ----------------------------------------------- | -------------------------------------------------------------------------------------------------- |
| The window: rail, search, page host, action bar | `Hub.qml`                                                                                          |
| The pages                                       | `pages/` (one file per rail entry), their rows in `schema/`                                        |
| Page chrome shared by them                      | `SchemaPage.qml`, `SettingsSheet.qml`, `Combos.js`, `fuzzy.js`                                     |
| The daemon, as the Hub sees it                  | `Singletons/` (`Settings.qml` is the `toren-shell` socket)                                         |

Hub pages edit `shell.json` through the daemon and the compositor files through `toren-hubd`.
GSettings is written only through `toren config set`. `toren config export` puts a control only for a setting something reads (today the idle timeouts); the rest are on the `Unread`
list in `desktop/internal/hub`, with the reason, and come off it when something starts reading them.

## How it is drawn

The design system's rules, in the terms this directory uses them.

**Monochrome, and the shape carries the state.** A switch is an outline over a well when the
setting is off and a filled bar when it is on. An enum's choice is a hollow mark when it is not
selected and a filled one when it is. A selected page in the navigation is a filled pill with its
label one weight heavier. There is no colour anywhere in this directory except the two states a
grey cannot carry: the error, which is the tool's refusal, and the warning, which is a path that
names a file that is not there.

**Layers, not boxes.** The window is the canvas, the navigation rail is one layer above it, the page
and its group of settings are one layer above that, and a field inside a row is a well. Each step is
a fill and a radius — the kit's surfaces are flat layers, and the Hub is drawn with the kit rather
than beside it. One group holds every row on a page, with a hairline between rows, inset so it reads
as a separator inside the group rather than as an edge of it. The shape before this was a card per
setting, which turns a page into a page of boxes and makes the eye find the left edge again on every
row.

**The token set, and only the token set.** Every colour, radius and size comes from this shell's
own theme, through the kit's `Appearance`, which is the bridge onto `Theme`. The bridge is the same ink, the same surfaces and the same radius scale
under the names the vendored components already use, so the two are one vocabulary and not two. A
literal in this directory is a colour that survives a theme change without being noticed.

**Every interactive control carries a name and a role.** The switch is a switch, an enum's choice
is a radio button, a field is an editable text, and the buttons are buttons.

## Checking it

```sh
sh shell/shell_test.sh
```

loads both configurations, each named by its entry file: the shell's `shell/shell.qml` and the Hub's
`shell/hub.qml`. `toren doctor` reads the same tree for the things reading can see — that nothing names a
colour of its own, that every import is on the closed list, and that every command the tree runs is a
command the tool has.

To load the Hub itself, from a checkout:

```sh
toren config export >/dev/null          # the schemas have to be installed
quickshell -p shell/hub.qml --no-color
```

The log has to say `Configuration Loaded` and must not carry an `ERROR:` line. The warnings in it
are the machine's: a branding file that is not installed, a compositor without a layer shell.
