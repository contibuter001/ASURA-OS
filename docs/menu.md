# The Toren Menu (`toren menu`)

> **Status:** not available under the default desktop. The categorized menu was part of
> Toren's own shell (`shell/`), which was removed in `acca0f6`.

`toren menu` and **Super+Alt+Space** still call `toren ipc call toren togglePopover menu`.
Under the default desktop (`org.toren.shell desktop-shell` = `desktop`) that call reaches
`togglePopover` in `shell-desktop/toren/TorenBridge.qml`, which has no `menu` case and
opens the overview instead, the same as **Super+Space** (see [`launcher.md`](launcher.md)).

What the menu used to offer is reachable another way:

| Was in the menu           | Now                                                                       |
| ------------------------- | ------------------------------------------------------------------------- |
| apps                      | **Super+Space**, then type                                                |
| settings                  | **Super+,** (Toren Settings)                                              |
| updates                   | `toren update`                                                            |
| screenshots and recording | the bar's screenshot and recording buttons, `toren-shot`                  |
| lock, log out, power      | **Super+L** to lock; **Ctrl+Alt+Delete** for the session screen           |
| packages and themes       | the Toren Store (`toren-store`)                                           |

## Bringing it back

The categorized menu needs a home in the desktop: a `menu` case in `togglePopover`
(`TorenBridge.qml`) that opens a menu surface, and that surface itself, which the
default desktop does not have. Until then the keybind opening the overview is the
expected behaviour, not a fault.
