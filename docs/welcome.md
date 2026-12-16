# Welcome, pin and reload cover

Three small Quickshell windows that run beside the shell. Each entry file is at the
root of `shell/` (`shell/welcome.qml`, `shell/pin.qml`, `shell/reload-cover.qml`,
code in the directory of the same name), installed as `/usr/share/toren/shell/`,
and started by a wrapper in `session/`, the same shape as `shell/hub.qml` +
`toren-hub`: a configuration's root is the directory of its entry file, and the `qs.*`
imports resolve only from that root. `shell-desktop/welcome.qml` is a different window.

| Window       | Started by                               | Compositor sees                                                                                          |
| ------------ | ---------------------------------------- | -------------------------------------------------------------------------------------------------------- |
| Welcome tour | `toren-welcome [--if-first-run]`         | window titled `Welcome to Toren` (float + centre in `session/hyprland/window-rules.lua`)                 |
| Pinned shots | `toren-pin` (from `shell/shot.qml`)      | layer surface, namespace `toren-pin`, top layer                                                          |
| Reload cover | `toren-reload-cover begin\|finish\|fail` | layer surface, namespace `toren-reload-cover`, overlay layer                                             |

**Welcome.** `session/hyprland/autostart.lua` runs `/usr/bin/toren-welcome --if-first-run`
at login. On a live system (`/etc/toren-live`, or `boot=live` / `live` on the kernel
command line) that autostart starts `toren-installer-ui` and does not run the wrapper.
The wrapper's `--if-first-run` also exits before drawing on those same conditions.
Otherwise `--if-first-run` exits at once when `~/.local/state/toren/welcome-done`
exists, and the wrapper writes that file when the tour closes cleanly. Delete the file to see the
tour again, or run `toren-welcome`. `session/hyprland/hyprland.lua` loads
`window-rules.lua`, which floats and centres the literal title `Welcome to Toren`.
The same title rule is copied in `window-rules.conf` and `fragments/W14.conf`; the Lua
config does not load those files.

The default desktop has a second greeting. `shell-desktop/shell.qml` calls
`FirstRunExperience.load()`, which runs `qs -p` on `shell-desktop/welcome.qml` when
`${Directories.state}/user/first_run.txt` is missing. That window's title is translated
(`Toren Linux Welcome`) and it does not use `welcome-done`.

On the `shell/welcome.qml` tour (`shell/welcome/StepCustomize.qml`), the bar control
writes the bar's edge into `~/.config/toren/desktop/config.json` and the clock toggle
writes `~/.config/toren/widgets.json`, the file the Hub's Desktop page
(`shell/hub/pages/DesktopShellPage.qml`) writes the clock into too.
The key list in step 2 is hardcoded in `shell/welcome/StepBasics.qml`. It is not read
from `session/hyprland/binds.lua`. Super+S is described there as a feature sidebar;
the bind is `toggleSurface stash`, which the default desktop ignores. Super+Escape is
described as power and quick settings; the bind opens the right sidebar.

**Pin.** `toren-shot` copies a PNG to `$XDG_RUNTIME_DIR/toren/pins/pin-*.png`, touches
`.poke` there and runs `toren-pin`, which holds the single-instance lock. Drag to move,
scroll to resize, middle-click or Esc to close; the host exits with the last pin.

**Reload cover.** `toren-reload-cover begin` raises the curtain and returns once every
output is covered, writing the token to `$XDG_RUNTIME_DIR/toren-reload-cover.json`.
The script's contract (`shell/scripts/toren-reload-cover`) is that the new shell then
runs `finish TOKEN` after it has drawn. Nothing in the current trees does that:
`shell/shell.qml` (`reloadHold`) was removed, and `shell-desktop/shell.qml` never
calls `finish`. With no `finish` the cover shows `RELOAD FAILED` after 16.5 s and
opens. `shell/reload-cover/reload_cover_test.sh` runs the handshake against a
stand-in for Quickshell.
