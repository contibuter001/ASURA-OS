# The login screen

Toren's login screen is greetd plus a Quickshell surface. greetd owns the virtual
terminal, authenticates through PAM, and starts `session/toren-greeter`, which
runs a kiosk Weston with Quickshell on it. The surface is
`session/greeter/shell.qml`, and the form it draws is
`session/greeter/Main.qml`. Toren speaks greetd's own IPC protocol, so
authentication is PAM's exactly as it is for any greetd greeter, and Toren
touches nothing under `/etc/pam.d`.

The clock (`HH:mm`) and the date sit at the top center. A bar at the top right
shows the battery when `/sys` can be read, Sleep when `/sys/power/state` names a
suspend state, and Restart and Shut down. Those power controls, and each profile and session row,
are the chips in `session/greeter/Chip.qml`. The center is the selected account:
a round avatar (the account image, or the first letter of the name), the name,
and a password pill. The account is the last one that logged in, or the first
account when there is no remembered user. A Settings gear at the bottom right
opens Profiles and Desktop. Profiles lists the machine's accounts; Desktop lists
installed Wayland sessions, with `toren.desktop` first and preselected. The
background is a still picture: by default the desktop wallpaper of the last
account used (its recorded still for a clip), or Toren's shipped picture
(`/usr/share/toren/backgrounds/eva-berserk.jpg`) when none is available or the
administrator pinned it.

## The wallpaper

The greeter runs as `_greeter`, before any account has authenticated, so it
cannot be trusted to read a user's home directory. The chosen picture is
therefore copied into a root-owned, world-readable place and named in `/etc`:

| Path | What |
| ---- | ---- |
| `/etc/toren/greeter-wallpaper` | one absolute path: the copy the surface opens |
| `/etc/toren/greeter-wallpaper.mode` | `sync`, `custom` or `default`, for `show` |
| `/etc/toren/greeter-wallpaper.source` | the original file, for `show` |
| `/var/lib/toren/greeter/wallpaper` | the copy itself, mode `0644` |
| `/usr/share/toren/backgrounds/eva-berserk.jpg` | the shipped picture; the fallback and the explicit `default` choice |

With no state file, the login wallpaper follows the desktop wallpaper of the
last account used, or the first normal account that has one. At every greeter
start `session/toren-greeter` runs the restricted
`sudo -n toren greeter wallpaper follow` command before it reads
`/etc/toren/greeter-wallpaper`; that copies the still picture (a video's
recorded `thumbnailPath`) into `/var/lib/toren/greeter/wallpaper` and names it
in `/etc`. The follow is best-effort: a missing account or wallpaper leaves the
shipped picture behind the form rather than refusing to come up. It only copies
a picture the target account can read itself, so a user cannot point their
config at a root-only file and have it published world-readable.

`session/toren-greeter` reads `/etc/toren/greeter-wallpaper` and exports the
path as `TOREN_GREETER_WALLPAPER`; `shell.qml` turns that into a URL and passes
it to `Main.qml` as its `wallpaper` property. A missing or unreadable choice is
not fatal — the surface falls back to the shipped picture rather than refusing
to come up, because a login screen with the wrong wallpaper still logs people
in.

`toren greeter wallpaper` is the only writer:

```sh
toren greeter wallpaper show          # what is chosen now
sudo toren greeter wallpaper sync     # copy $SUDO_USER's desktop wallpaper and keep following
sudo toren greeter wallpaper set PATH # pin a still of your own
sudo toren greeter wallpaper default  # pin the shipped picture instead of following
sudo toren greeter wallpaper follow   # internal: refresh the automatic follow at login
```

`sync` reads the invoking account's wallpaper (under sudo its `SUDO_USER`,
under the Hub's `pkexec` its `PKEXEC_UID`) from the `~/.config/toren/current/
background` link, then the wallpaper daemon's state, then the desktop's
settings. When that wallpaper is a video, the recorded `thumbnailPath` is the
still that is copied: the login screen never plays a clip. `sync` keeps
following the last account's desktop at every greeter start; a `set` picture
and an explicit `default` are pinned and never overwritten by `follow`. The
commands write `/etc` and `/var/lib`, so they need sudo; the Hub's Lockscreen
page runs the same commands through `pkexec`. `follow` is granted to `_greeter`
in `session/greetd/sudoers` without a password.

The choice is system-wide, not per-user: the login screen appears before there
is a user to ask. The in-session lock screen is separate and is per-user; see
[lock.md](lock.md).

## The chain

| Stage | Who | What |
| ----- | --- | ---- |
| greetd starts | runit | `/etc/sv/greetd/run` runs `greetd`, which reads `/etc/greetd/config.toml`, on `vt = 7` |
| Login surface appears | `toren-greeter` | a kiosk Weston (`shell=kiosk-shell.so`) at the first connected output's first mode; it runs Quickshell through Weston's `--` command, because kiosk-shell has no `command=` option |
| Login form is drawn | Quickshell | `quickshell -p /usr/share/toren/greeter/shell.qml`, as `_greeter` |
| Accounts and sessions | `toren greeter users` / `sessions` | read `/etc/passwd` and `/usr/share/wayland-sessions`; the surface draws the JSON |
| Authentication | greetd | PAM, in the `greetd` service. The image appends `pam_turnstile.so` and `pam_elogind.so` to `/etc/pam.d/system-login` |
| Session starts | `toren-session` | greetd runs the selected desktop's `Exec=` argv after the greeter exits |

greetd's socket is in `GREETD_SOCK`. It speaks newline-free, length-prefixed
JSON: a native-endian `uint32` length followed by the payload. QML cannot frame
that, so `toren greeter ipc` is a transparent bridge between greetd's framing
and one JSON object per line on stdin/stdout. It does not interpret the
messages; `shell.qml` sends `create_session`, `post_auth_message_response`,
`start_session` and `cancel_session` itself. That keeps the protocol in QML,
where the conversation is, and the framing in Go, where a byte reader belongs.

`Main.qml` is plain QtQuick and has no greetd knowledge at all. The shell owns
the conversation, the lists and the battery, and hands the form properties
(`users`, `sessions`, `selectedSession`, `rememberedUser`, `busy`, `message`,
`failed`, `resetToken`, `chargePercent`, `chargeStatus`, `canSuspend`,
`canReboot`, `canPowerOff`) and signals
(`loginRequested`, `sessionSelected`, `powerRequested`, `passwordEdited`). That
split is what lets `qmltestrunner` drive the form without a daemon.

The battery percentage comes from `/sys/class/power_supply` (the first of
`BAT0`, `BAT1`, `BAT2`, `BATT`, `CMB0`, and `battery` that has a capacity),
read once every 15 seconds. A refused read, or no battery, leaves the indicator
hidden. A status of `Charging` draws a bolt beside the percentage.

`session/toren-greeter` is greetd's `default_session` command. It generates
`weston.ini` with `shell=kiosk-shell.so`, then starts Weston with a per-process
`--socket` and `-- /usr/bin/quickshell -p /usr/share/toren/greeter/shell.qml`.
Weston exports `WAYLAND_DISPLAY` to that program and exits when it exits, so
greetd notices a quit or crash and restarts the login screen. The image's
`/etc/environment` sets `LIBSEAT_BACKEND=seatd`, and the installer adds
`_greeter` to `_seatd` so the greeter's Weston can use the same seat daemon as
a user's compositor. On a machine where that group membership is missing, and
elogind is running, or `/run/elogind` or `/run/systemd/seats` exists, the
script sets `LIBSEAT_BACKEND=logind` so Weston can still open the display. If
`LIBGL_ALWAYS_SOFTWARE` is unset and the machine is a VirtualBox, VMware, QEMU,
or KVM guest, the script sets `LIBGL_ALWAYS_SOFTWARE=1`. When
`/etc/default/keyboard` names a layout, the script writes it into the Weston
config it generates. Every failure in mode selection falls back to plain
Weston, so the login screen always comes up.

## Power and the boot splash

The greeter runs as `_greeter`, which has no session of its own to ask logind to
end, and `plymouthd` runs as root. `plymouth --ping` fails for an unprivileged
user even while the splash owns the display, so the wrapper gates on the
world-readable `/run/plymouth/pid` instead. `session/greetd/sudoers` grants
`_greeter` exactly the `loginctl suspend|reboot|poweroff`, `plymouth
deactivate|--quit`, `pkill -9 -x plymouthd` fallback and `toren greeter
wallpaper follow` commands, without a password, and nothing else. It is installed
as `/etc/sudoers.d/zz-toren-greeter` with mode `0440`; the name sorts after
`wheel`, because sudo applies the last matching entry.

## Turning it on

The package ships the greetd configuration as
`/usr/share/toren/session/greetd/config.toml` and leaves `/etc` alone. Installing
the package does not change the login screen.

`installation/toren-installer.sh` copies that file to `/etc/greetd/config.toml`
when the packaged config, `/usr/bin/greetd`, `/usr/bin/quickshell`,
`/usr/bin/weston`, and `/etc/sv/greetd` are all present. It also installs the
sudoers drop-in, removes `/etc/sv/greetd/down`, and links the service to
`/etc/runit/runsvdir/default/greetd`, so greetd comes up at boot. An encrypted
install additionally appends:

```toml
[initial_session]
command = "/usr/share/toren/session/toren-session"
user = "<the account created by the installer>"
```

That is greetd's one-shot autologin: LUKS already authenticated the user, and
greetd records the run in `/run/greetd.run`, so a logout lands on the greeter
instead of looping back into the desktop. An unencrypted install has no
`[initial_session]` and goes straight to the greeter.

On a machine where that copy has not been made:

1. `sudo xbps-install -S greetd quickshell weston`. Keep the current display
   manager until the later steps have worked.
2. `toren greeter test` draws the screen inside your session for a minute, with
   logging in switched off. Esc leaves sooner.
3. `toren greeter enable` checks that everything is installed and prints the
   `sudo install` commands for `/etc/greetd/config.toml` and
   `/etc/sudoers.d/zz-toren-greeter`, the service link, and `sudo sv restart
   greetd`.
4. Reboot, or restart greetd from a text console. On a machine that still runs
   SDDM, remove `/etc/runit/runsvdir/default/sddm` after greetd works; `enable`
   names that link when it is present.

`toren greeter disable` prints the command that installs the package's text
greeter, `/usr/share/toren/session/greetd/agreety.toml`, over
`/etc/greetd/config.toml`. That gets `agreety` back, so the machine still logs
in; deleting the file instead would leave greetd with no configuration at all.
The service link stays in place.

## If the login screen is broken

Switch to a text console with Ctrl+Alt+F3, log in, and run:

```sh
sudo install -D -m 0644 /usr/share/toren/session/greetd/agreety.toml /etc/greetd/config.toml
sudo sv restart greetd
```

That restores the package's text greeter, `agreety`, on the same VT. greetd
exits at startup when `/etc/greetd/config.toml` is missing, so deleting the file
leaves no login screen; installing the fallback is the recovery. If greetd
itself does not start, stop its service (`sudo sv stop greetd`) and log in from
the text console; the getty on Ctrl+Alt+F3 does not depend on greetd.

To find out why: the greeter wrapper and Quickshell log to the console, and
system messages are under `/var/log/socklog/` (`toren journalctl` reads them).
"letting weston choose a mode" is normal. A Quickshell error naming
`GREETD_SOCK` means greetd did not pass its socket; an error naming
`/usr/share/toren/greeter/shell.qml` means the package's surface is missing or
unreadable.

## What has been run

The form has been driven with plain properties under `qmltestrunner` and
rendered offscreen (`session/greeter/theme_test.qml`, from
`session/greeter_test.sh`). The greetd conversation and the IPC bridge are
tested in `desktop/cmd/toren/greeter_test.go`; the bridge is tested against a
fake socket that speaks greetd's framing.

A clean installation from the CI-built ISO was booted on a blank disk in QEMU
and driven over its serial console and QMP. Plymouth left the screen, greetd
started the kiosk Weston and the Quickshell surface on tty7, a password signed
in, `toren-session`, Hyprland and the desktop shell started, logging out
returned to the form, signing in again worked, and a reboot came back to the
form with Plymouth gone.

The current surface was then installed on that same machine (the file the next
ISO ships) and the cold boot repeated. A wrong password shows "Incorrect
password" and the next attempt works: greetd answers the cancel of its
already-dead PAM worker with a socket errno, and the surface now swallows that
answer instead of replacing the reason the login failed. If the IPC bridge
exits without a session starting, the surface restarts it and says
"Reconnecting to the login service…" instead of leaving a form that cannot
submit. The reboot after that change signed in on the first attempt.

Still unchecked: a second monitor. Every screen should show the form, and
keyboard focus should land on whichever Weston activates.

## Left out on purpose

No blur and no keyboard-layout indicator, and no field for an account the
greeter filters out. The password field uses the keymap `toren-greeter` copied
from `/etc/default/keyboard`; a layout indicator would have to be guessed from
key events. A message from PAM (a locked account, an expired password) appears
in the line under the password. The remembered last session is ignored: Toren
stays preselected until a Desktop row in the Settings menu picks another.

The remembered account is also the first one whose desktop wallpaper the
automatic login-wallpaper follow copies.

A second authentication question (an OTP, a hardware token) cannot be answered:
the surface has one password field, so a second `secret`/`visible` prompt
cancels the conversation and says the account needs another step. The last
account is remembered in `/var/lib/_greeter/.toren-greeter-last-user` by a
detached `toren greeter remember` call, because the greeter process exits the
moment the session starts. Avatars come from AccountsService
(`/var/lib/AccountsService/icons/<user>`), which `_greeter` can read; a
per-user `.face` it cannot read falls back to the initial.
