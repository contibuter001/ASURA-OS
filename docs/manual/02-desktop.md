# The desktop

- **The bar** (top): workspaces on the left, with media next to them while
  something is playing, the clock in the middle, and on the right the CPU
  and memory, then the status icons and battery. Click the status icons
  for the control centre; click the clock for the calendar.
- **The dock** (bottom): pinned and running apps. It hides while a window
  is focused, and comes back on an empty workspace or when you move the
  pointer to the bottom edge.
- **The control centre** (**Super + N**; the panel is titled Quick settings):
  quick toggles (Wi-Fi, Bluetooth, night light...), volume and brightness,
  and notifications. A button on the notification list silences them.
- **The launcher** (**Super + Space**): apps, commands and calculations.
- **The overview** (**Super + Tab**): every workspace and window at once.

## Shortcuts

| Keys | Does |
|---|---|
| Super + Space | launcher |
| Super + Tab | overview |
| Alt + Tab | switch windows |
| Super + N | control centre |
| Super + K | all shortcuts |
| Super + V | clipboard history |
| Super + Enter, Super + T | terminal |
| Super + E | files |
| Super + B | browser |
| Super + Q | close the window |
| Super + F / Super + D | fullscreen / maximise |
| Super + A | float all windows in the workspace, or tile them back |
| Super + arrows | move focus |
| Super + Shift + arrows | swap windows |
| Super + Ctrl + arrows | resize |
| Super + R | resize mode (arrows or hjkl, Esc to leave) |
| Super + 1 … 0 | go to workspace 1 … 10 of the current desktop |
| Super + Alt + 1 … 0 | move the window to a workspace of the current desktop and follow it |
| Super + Shift + 1 … 0 | move the window to a workspace of the current desktop, stay here |
| Super + Alt + arrows | move focus to the monitor in that direction |
| Super + Alt + Shift + arrows | move the window to the monitor in that direction |
| Super + Ctrl + Alt + arrows | move the workspace to the monitor in that direction |
| Super + P | mirror or extend the displays |
| Super + mouse wheel | previous / next workspace |
| Super + drag | move (left button) or resize (right button) a window |
| Print, Super + Shift + S | screenshot editor (a region, or the window under the pointer) |
| Shift + Print | screenshot of the monitor |
| Super + Shift + T | copy text from the screen (OCR) |
| Super + Shift + C | colour picker |
| Super + W / Super + Shift + W | choose / random wallpaper |
| Super + L | lock |
| Ctrl + Alt + Delete | lock, sleep, log out, shut down, restart, or reboot into firmware |
| Ctrl + Shift + Escape | system monitor (btop) |
| Super + Shift + A | restart audio |
| Super + comma | Toren settings (the Hub) |

## Layouts per workspace

Each workspace can arrange its windows its own way, and changing one does not
change the others:

| Layout | What it does |
|---|---|
| Tiling | each new window splits the space (the default) |
| Scrolling | windows sit side by side in a row wider than the screen; scroll through them |
| Master | one large window, the others stacked beside it |
| Monocle | one window fills the screen at a time |
| Floating | windows float freely and overlap |

Pick one in the control centre (**Super + N**, under "Window layout" for the
current workspace), or click the layout mark in the bar (shown when the
workspace has its own layout) to step to the next one. From a terminal:

```sh
toren layout                 # the current workspace's layout
toren layout set scroll      # tile, scroll, master, monocle, float, default
toren layout next            # step to the next one
```

The quick settings layout row passes `--workspace all`, so picking one of
its layouts sets it for every workspace, not just the current one.

A workspace set to Default follows the tiling layout chosen in Settings ->
Window Manager -> Layout. Choices are kept across logins
(`~/.config/toren/layouts.json`).
