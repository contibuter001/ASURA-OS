# The lock screen

**Toren Lock is the default lock screen.** `toren-shell lock` starts it first: one
still wallpaper, a clock and a password field, authenticating through PAM. When it
is not installed or does not take the lock, the desktop shell's own `WlSessionLock`
surface (which shares Toren Lock's `Wallpaper.qml`) is asked next, and `hyprlock`
is the last resort. `hypridle` only decides when a lock is asked for.

| Piece | Where | Job |
| --- | --- | --- |
| Desktop lock | `shell-desktop/modules/common/panels/lock/LockScreen.qml` | owns the `WlSessionLock`, the shared PAM context and the `lock activate` / `lock locked` IPC |
| Lock surfaces | `shell-desktop/modules/ii/lock/LockSurface.qml`, `shell-desktop/modules/waffle/lock/WaffleLock.qml` | draw the clock, date and password field over the still picture |
| Wallpaper resolver | `shell-desktop/modules/common/panels/lock/LockWallpaper.qml` | turns the lock wallpaper setting into one still path |
| Still image | `shell-desktop/modules/common/panels/lock/Wallpaper.qml` | draws the picture; on error, the shipped still |
| Toren Lock (default) | `session/toren-lock/` (`/usr/bin/toren-lock`) | the default locker `toren-shell lock` starts; also Safe Mode and any Wayland session; mirrored in `Toren-Linux/toren-lock` |
| hypridle | `session/hyprland/hypridle.conf` | dim, screensaver, lock, screen-off; `toren-shell lock` is its lock command |
| Idle timeouts | `toren-idle`, `org.toren.desktop` | reads `idle-*-seconds` and exports them to hypridle |
| Settings | `shell/hub/pages/LockscreenPage.qml`, `shell/hub/schema/DesktopShellPage.js` | idle timeouts, lock wallpaper, login wallpaper |
| Legacy fallback | `session/hyprland/hyprlock.conf` | the look hyprlock draws when neither Toren Lock nor the shell locked |

## The lock command

`toren-shell lock` is the one command every trigger runs: Super+L, hypridle's lock
stage and `before_sleep_cmd`, and the Hub's "Lock now" button. It tries the lockers
in order, each with its own 3-second budget, and a failed attempt falls through:

1. **Toren Lock** (`toren-lock`, the default): started detached; success is its
   process still holding the surface past a short settle.
2. The desktop shell: `quickshell ipc -p /usr/share/toren/shell-desktop call lock
   activate`, then it polls `lock locked`. A live Toren Lock or hyprlock also
   counts here, because the shell's `activate` spawns hyprlock itself when
   `lock.useHyprlock` is set.
3. `hyprlock -c CONF`, started detached, with `CONF` the first of
   `~/.config/toren/hyprland/hyprlock.conf` and
   `/usr/share/toren/hyprland/hyprlock.conf` — only on a machine with neither
   Toren Lock nor a running shell.

`toren-shell lock status` prints `locked` when either the shell or hyprlock holds
the session lock. Two requests are serialized in the daemon, so a keybind and a
logind lock signal cannot start two lockers.

`Config.options.lock.useHyprlock` (default `false`) still sends the *shell's*
fallback surface to hyprlock instead of drawing its own; the setting remains for
anyone who prefers that look there. In Safe Mode there is no shell and no daemon,
so Super+L runs `toren-lock` directly (`session/safe-mode/hyprland.conf` and
`.lua`) — the same default locker, started by hand.

## The wallpaper

The lock background is always exactly one still frame. It never plays a video or
an animated image behind the password field.

| Setting | Effect |
| --- | --- |
| `lock.wallpaper.mode` = `desktop` (default) | `background.wallpaperPath`; if that is a video (`.mp4`, `.webm`, `.mkv`, `.avi`, `.mov`, `.m4v`), its recorded `background.thumbnailPath` |
| `lock.wallpaper.mode` = `custom` | the file at `lock.wallpaper.path` |
| missing, unset or unreadable | `/usr/share/toren/backgrounds/eva-berserk.jpg`, the still Toren ships |

So the lock can match the desktop, or differ from it, per user: the keys live in
user config (`~/.config/toren/desktop/config.json`, via the Hub). The `ii` surface
adds a scrim and a large clock; the `waffle` surface can blur the still
(`lock.blur.enable`, `lock.blur.radius`). `Wallpaper.qml` falls back on
`Image.Error`, so a removed picture still leaves a background rather than a bare
colour.

The login screen is separate and system-wide. It runs as `_greeter` before anyone
authenticates, so its picture is copied to a world-readable path; see
[`greeter.md`](greeter.md) and `toren greeter wallpaper sync|set|default`. By
default it follows the desktop wallpaper of the last account used; `sync` keeps
following that desktop, while `set` or `default` pins the login screen to a
still.

The portable lock (`session/toren-lock/`) resolves its picture in shell: the file
named by `TOREN_LOCK_WALLPAPER`, a custom `lock.wallpaper` choice, then
`background.wallpaperPath` from the desktop config (the recorded `thumbnailPath`
for a clip), then the target of `~/.config/toren/current/background`, then the
shipped still.

## Timeouts

`org.toren.desktop` holds `idle-dim-seconds`, `idle-blank-seconds` and
`idle-lock-seconds`; 0 means never. hypridle cannot read GSettings, so `toren-idle`
reads them and exports `ASURA_IDLE_DIM`, `ASURA_IDLE_BLANK` and `ASURA_IDLE_LOCK`,
leaving a variable unset for a 0. `hypridle.conf` wraps the dim, lock and
screen-off listeners in `# hyprlang if VAR`, so an unset variable drops that stage.
A fourth listener is not gated: at 300 seconds it runs `toren-cmd-screensaver`.
The dim stage writes `dim` to `$XDG_RUNTIME_DIR/toren-idle`, which the shell's
idle scrim reads.

hypridle is the only idle clock. It respects D-Bus and elogind inhibitors (a
browser playing a video, Keep Awake) as well as Wayland ones. Before sleep it runs
`toren-shell lock` again with `inhibit_sleep = 3`, which delays the sleep until
the session reports it is locked; if no locker reports, logind suspends after its
own delay anyway.

## Choices and limits

- The lock wallpaper is per-user; the login wallpaper is system-wide. Both follow
  the desktop wallpaper by default (a video uses its still frame); `toren greeter
  wallpaper set` or `default` pins the login screen to a different picture.
- A video desktop contributes its recorded still frame, never the video. If no
  still was recorded, the shipped picture is used.
- Fingerprint enrolment (`toren enable fingerprint`) still adds
  `pam_fprintd.so` to `/etc/pam.d/hyprlock` for the hyprlock fallback path. The
  shell lock's own fingerprint reader is a separate `PamContext` configured in
  `shell-desktop/modules/common/panels/lock/pam/`; do not enable both readers for
  the same prompt.
- Security keys (`toren passkey add`, or Settings > Lockscreen > Security key)
  record a FIDO2 key in `~/.config/Yubico/u2f_keys` and add
  `auth sufficient pam_u2f.so cue nouserok` above the password line in
  `/etc/pam.d/sudo` and `/etc/pam.d/polkit-1` (and `/etc/pam.d/greetd` with
  `--login`), backed up and restored byte for byte by `toren passkey disable`.
  Both lock screens use their own `pam/u2f.conf` and wait for a touch while
  passkey sign-in is on; the password field keeps working alongside it. A key
  that asks for a PIN is not supported on the lock screen.
- The hyprlock fallback draws the `~/.config/toren/current/background` link,
  which `switchwall.sh` keeps pointing at the current wallpaper, including a
  video. hyprlock cannot draw a video, so in that case it falls back to the solid
  colour in `hyprlock.conf`.
- **Ctrl+Alt+Delete** opens the session screen (`SessionScreen.qml`): Lock, Sleep,
  Logout, Shutdown, Reboot, Firmware. Sleep runs `loginctl suspend`, then
  `systemctl suspend` if that fails.
