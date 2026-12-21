# Toren Linux Troubleshooting and Recovery Guide

When a machine fails to boot graphically, displays a blank screen, or has broken desktop settings, Toren provides a complete set of safe, reversible recovery mechanisms designed to get you back into a working environment quickly.

---

## 1. Getting a TTY (Recovery of Last Resort)

If the graphical desktop or login greeter fails to start, crash loops, or hangs:

1. Press **`Ctrl + Alt + F3`** (or **`Ctrl + Alt + F4`** through **`F6`**).
2. The display switches immediately to a text virtual console (TTY).
3. Log in with your username and password.
4. From here, you have full terminal access and can run all Toren recovery tools.

To switch back to the graphical session when working, press **`Ctrl + Alt + F7`**
(greetd owns vt7), or switch back to the virtual console you came from.

### If the login screen (greetd) is broken

From a TTY, put the package's text greeter back over Toren's configuration,
then restart the service:

```sh
sudo install -D -m 0644 /usr/share/toren/session/greetd/agreety.toml /etc/greetd/config.toml
sudo sv restart greetd
```

greetd will not start without `/etc/greetd/config.toml`, so removing the file
is not a recovery. If greetd itself does not come up, stop it (`sudo sv stop
greetd`) and log in from the TTY instead; the getty on `Ctrl + Alt + F3` does
not depend on greetd.

### Checking a service with runit

Toren is Void Linux with runit: system services live in `/etc/sv/` and are
enabled by a symlink in `/etc/runit/runsvdir/default/`, while desktop services
run as user services under `~/.config/service/`. From a TTY:

```sh
sudo sv status greetd elogind seatd   # system services by name
sv status ~/.config/service/quickshell
sv restart ~/.config/service/quickshell
```

Use `sudo vsv <service>` to edit a system service's run script under
`/etc/sv/<service>/`, then `sudo sv restart <service>` to apply the change.

If the desktop service exits immediately and its log is empty or missing, the
state directory may belong to root — an earlier `sudo toren update` created it
before your own services ever wrote there. The desktop now starts anyway and
logs to `${XDG_RUNTIME_DIR:-/run/user/$(id -u)}/toren/quickshell.log`, but hand
the directory back so the normal log works again:

```sh
sudo chown -R "$USER:$USER" ~/.config/toren ~/.local/state/toren
```

### Login returns to a black screen (or the TTY) after `sudo toren update`

The same root-owned directories can stop the session before the compositor
starts: `toren-session` writes `~/.config/toren/hyprland/` at login, and an
earlier root update could leave that tree owned by root. Sessions from before
this fix died there and left no `session.log` at all.

1. Hand both trees back (this is the fix, and it is safe to run any time):

   ```sh
   sudo chown -R "$USER:$USER" ~/.config/toren ~/.local/state/toren
   ```

2. Check what the session recorded. If the state directory was unusable it
   logs to the runtime directory instead:

   ```sh
   cat ~/.local/state/toren/session.log
   cat "${XDG_RUNTIME_DIR:-/run/user/$(id -u)}/toren/session.log"
   ```

3. Look at the login manager and the new checks:

   ```sh
   sudo sv status greetd
   toren doctor          # "Login screen" and "Ownership" sections
   ```

   Doctor fails outright when no display manager is enabled (the machine then
   boots only to a text console) or when greetd is enabled but a piece of the
   greeter is missing, and prints the `sudo chown -R …` command when the
   overlay belongs to root.

4. If greetd is not the enabled login screen, switch back from the TTY:

   ```sh
   sudo toren greeter enable   # prints the commands; run them
   sudo sv restart greetd
   ```

### Bluetooth headphones connect but sound stays on the speakers

Most apps play through the PulseAudio protocol, which the `pipewire-pulse` user
service provides. Without it they open the sound card directly, so the default
output (and any headset) is ignored, and `pactl` reports `Connection refused`.

```sh
pactl info | grep -E "Server Name|Default Sink"   # expect "PulseAudio (on PipeWire …)"
sv status ~/.config/service/pipewire-pulse
toren-user-services start                          # seeds a missing service
wpctl status | sed -n '/Sinks:/,/Sources:/p'       # "*" marks the default output
wpctl set-default <id>                             # the headset's number from that list
```

Reopen apps that were already playing. If a headset pairs but every connect
fails with `br-connection-key-missing`, it forgot the pairing: run
`bluetoothctl remove <address>`, put it in pairing mode and pair it again.

---

## 2. Guided Recovery: `toren recovery`

On a TTY or in any terminal, run:

```sh
toren recovery
```

`toren recovery` displays a clear, guided text menu that requires no graphical environment:

```
============================================================
                ASURA System Recovery
============================================================
1) Run Doctor (system diagnostics & configuration drift)
2) Reset Desktop (restore defaults, back up current files)
3) Reinstall ASURA (re-apply files for installed commit)
4) System Snapshots (list & restore Btrfs root snapshots)
5) Safe-Mode Session (start minimal recovery desktop)
6) Show Logs (inspect recent session and shell error logs)
7) Exit
------------------------------------------------------------
```

Each option clearly describes the action it will perform and requests explicit confirmation (`[y/N]`) before executing.

---

## 3. Desktop Reset: `toren reset --desktop`

If your desktop layout, Hyprland binds, or Quickshell widgets are broken:

```sh
# Reset user desktop configuration back to packaged defaults
toren reset --desktop
```

### What it does:

- Creates a dated backup under `~/.local/state/toren/backups/desktop-YYYYMMDD-HHMMSS/`.
- Backs up and resets:
  - `~/.config/toren/desktop/` (desktop shell settings, including `config.json`)
  - `~/.config/toren/hyprland/` (user Hyprland overrides and custom binds)
  - `~/.config/toren/user_edits/` (materialized overlay overrides)
  - `~/.local/state/toren/` (shell state and dynamic caches)
  - `~/.local/state/quickshell/` (quickshell runtime cache)
- Re-materializes pristine base defaults.
- **Never touches user personal documents or files in `~`.**

### Restoring a backup:

If you want your previous settings back byte-for-byte:

```sh
toren reset --restore ~/.local/state/toren/backups/desktop-YYYYMMDD-HHMMSS
```

---

## 4. Reinstall Shipped Files: `toren reinstall`

If core desktop files or scripts were accidentally modified or deleted from `/usr/share/toren/`, `/usr/bin/`, or `/etc/`:

```sh
toren reinstall
```

- Reads the exact commit currently applied (`/usr/share/toren/applied-commit`), whatever channel it came from.
- Re-applies the repository files for that exact commit without pulling anything newer.
- Restores all shipped shell components, desktop entries, and scripts cleanly.

---

## 5. Toren (Safe Mode) Session

If you need a graphical desktop to troubleshoot but your custom Hyprland configuration or shell is crashing:

1. At the login screen, open the Settings gear and pick the desktop under Desktop.
2. Select **`Toren Linux (safe mode)`**.
3. Log in.

On installs that autologin instead of showing the greeter, start the same
session from a TTY with `toren recovery` option 5, which runs
`/usr/share/toren/session/toren-session-safe`.

### What Safe Mode provides:

- A rock-solid, minimal Hyprland compositor session.
- **Terminal hotkey**: Press **`Super + Return`** to launch a terminal.
- **Quit hotkey**: Press **`Super + M`** to exit the session.
- No desktop shell (no Quickshell or heavy daemons).
- No user plugins or custom configs sourced.

---

## 6. System Rollback via Btrfs Snapshots

If a recent system update or package installation broke hardware drivers or the kernel:

```sh
# List available system root snapshots
toren rollback --system

# Restore a specific snapshot (e.g., pre-update-20261122-140000)
sudo toren rollback --system pre-update-20261122-140000
```

Snapshots are named `pre-update-YYYYMMDD-HHMMSS`, `pre-install-YYYYMMDD-HHMMSS`,
or `manual-YYYYMMDD-HHMMSS`. A restore stages the snapshot as the new root
subvolume and takes effect at the next reboot; the current root is kept aside
as `@pre-rollback-<time>`. `/boot` is its own partition and is not rolled
back, so a snapshot with no modules for the installed kernel is refused
unless you pass `--force` (`sudo toren rollback --system --force <name>`).

---

## 7. Inspecting System & Session Logs

Session and shell errors are logged directly to user state:

```sh
# Session startup and compositor logs
cat ~/.local/state/toren/session.log

# Quickshell desktop errors
cat ~/.local/state/toren/quickshell.log

# Safe mode session logs
cat ~/.local/state/toren/session-safe.log
```
