# The Quickshell desktop

`shell-desktop/` is Toren's default desktop, a complete Quickshell configuration: bar,
vertical bar, dock, right sidebar, overview and search, notifications, OSD, media controls,
cheatsheet, lock screen, session menu, region selector, screen corners, overlay widgets and
wallpaper selector. It runs when `org.toren.shell desktop-shell` is `desktop`, the default.
It is Toren's own code to change: edit any file directly.

## Switching

```bash
gsettings set org.toren.shell desktop-shell toren     # Toren's minimal shell
gsettings set org.toren.shell desktop-shell desktop   # this desktop (the default)
```

Then log out and back in. If the desktop exits within 15 seconds three times in a row, it is
restarted after a pause (never replaced by the minimal shell) and
`~/.local/state/toren/quickshell.log` says why.

## Keyboard shortcuts

Toren's keybindings (`session/hyprland/binds.lua`) run `toren ipc call toren <function>`;
`toren/TorenBridge.qml` answers them in this desktop:

| Shortcut                     | Toren call                             | In the desktop                    |
| ---------------------------- | -------------------------------------- | --------------------------------- |
| Super+Space, Super+Alt+Space | `togglePopover launcher` / `menu`      | overview with search              |
| Super+Escape, Super+N        | `togglePopover quick` / `sidebar`      | right sidebar                     |
| Super+Tab, Super+Alt+Tab     | `toggleOverview`, `overviewDesktop 1`  | window grid, workspace step       |
| Alt+Tab, Alt+Shift+Tab       | `advanceSwitcher` / `reverseSwitcher`  | cycle windows                     |
| Ctrl+Alt+Delete              | `session`                              | session menu                      |
| Super+Shift+T                | `ocr`                                  | region selector, text recognition |
| Super+K                      | `toggleCheatsheet`                     | cheatsheet                        |
| Super+V                      | `toggleSurface clipboard`              | overview, clipboard search        |

## Toren's own pieces here

- `toren/TorenBridge.qml`: the keybinding calls above.
- `toren/HyprDispatch.qml`: turns the desktop's compositor commands into Hyprland 0.57's Lua
  dispatchers.
- `toren/hyprland.lua` (and `hyprland.conf` for an older Hyprland): the desktop's look in the
  compositor (blur, animations, layer rules), loaded through
  `~/.config/toren/hyprland/shell.lua` while this is the desktop.
- `toren/themes.json`: the named looks `toren theme set` offers.
- `toren/first-run.sh`: the first login's setup.

There is one settings window, Toren Settings (Super+,), whose Desktop section carries this
desktop's options. Material Symbols Rounded, Space Grotesk and JetBrains Mono NF ship with
Toren.

## Licence

This desktop is a modified version of a GPL-3.0 Quickshell configuration and is distributed
under the GPL-3.0 (`COPYING`); the rounded-polygon widgets in
`../modules/common/widgets/shapes/` are Apache-2.0 (`LICENSE.apache-2.0`). `LICENSING.md` at the
repository root carries the copyright notices.
