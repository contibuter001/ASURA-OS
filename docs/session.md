# The session path

Toren from power-on to a desktop, and back down again. This document fixes the order of
everything on that path and names the owner of each step. A desktop with two owners for one
job is a desktop that breaks in ways nobody can reproduce, so every stage below has exactly
one owner and the reason for every ordering is written next to it.

Three rules run through the whole document:

- **One owner per stage.** Where a base-layer component owns a step, Toren does not
  duplicate it. Where no base-layer component owns it, Toren does.
- **Order is a dependency, not a preference.** Where two things must happen in a particular
  sequence, the failure that the sequence avoids is named.
- **Everything is a file.** Every unit, config file and desktop entry named here is a file
  on the image, with a path and an owner.

The companion documents are [`architecture.md`](architecture.md) for the decisions and
[`adopting-toren.md`](adopting-toren.md) for putting an existing machine on this path.
Where this document repeats a decision, it repeats the reason with it.

---

## Where Toren's files live

Toren's packages write to `/usr/share/toren/` and `/etc/toren/`, and to nothing else that
belongs to another package. A handful of files have to sit outside those two directories
anyway, because the components that read them look nowhere else. Listing them is the point:
a boundary that is not written down gets crossed by accident.

| Path                                                                                                   | What it is                                                                 | Why it cannot live under `/usr/share/toren/`                                                                                                            |
| ------------------------------------------------------------------------------------------------------ | -------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `/usr/share/wayland-sessions/toren.desktop`, `/usr/share/wayland-sessions/toren-safe.desktop` | Session registration, including safe mode                                      | The login manager scans the fixed `wayland-sessions` directory and nowhere else                                                                         |
| `/etc/sv/toren-sysd`, `/etc/sv/toren-boot-guard`, `/etc/sv/toren-maintenance`, `/etc/sv/earlyoom`, `/etc/sv/scx-lavd`, `/etc/sv/ananicy-cpp`, and `~/.config/service/` user services | runit service registration                             | runit supervises services from `/etc/sv/` (system) and `~/.config/service/` (user). turnstile's config is `/etc/turnstile/turnstile.conf`                |
| `/usr/share/glib-2.0/schemas/org.toren.*.gschema.xml`                                                  | GSettings schema                                                           | GLib compiles schemas from the fixed schema directory                                                                                                   |
| `/usr/share/xdg-desktop-portal/asura-portals.conf`                                                     | Portal backend preference                                                  | The dispatcher lower-cases `XDG_CURRENT_DESKTOP` (`ASURA`) and reads `<name>-portals.conf` from this fixed directory. On the sanctioned list in [`architecture.md`](architecture.md#the-sanctioned-list-outside-the-boundary) |
| `/usr/bin/toren`, `/usr/bin/toren-*` and the bare-name helpers                                         | The executables, and the scripts the shell and the compositor call by name | `PATH` resolution looks nowhere else, and the user manager's `PATH` has no `~/.local/bin`. Same list                                                    |
| `/usr/share/applications/toren-*.desktop`, `toren-mimeapps.list`                                       | Desktop entries, and the default applications for Toren sessions           | The desktop-entry and mime-apps lookups scan `XDG_DATA_DIRS/applications` and nowhere else. Same list                                                   |
| `/boot/grub/grub.cfg`                                                                                  | Boot configuration                                                         | The boot loader reads its configuration from the boot volume, which the installer writes via `grub-mkconfig`                                            |

These are registrations — pointers a third-party binary must find — not Toren-owned content.
The content stays at `/usr/share/toren/session/`, `/usr/share/toren/shell/`,
`/usr/share/toren/portal/` and `/usr/share/toren/schemas/`, and `toren doctor` reports
drift between the two the same way it reports drift everywhere else.

**Runtime state is not a registration.** The state daemon's socket is at
`$XDG_RUNTIME_DIR/toren-shell.sock`, and the wallpaper daemon's and the agent's sit beside
it, and none of them is on the list because it is not a file a package installs. Each daemon
creates its socket at run time, in the per-user runtime directory, which no Toren package
writes to, and it is removed when the session ends. A path that exists only while the session
does cannot be a registration, and a registration is by definition a path that exists on
every boot.

And the list of things Toren deliberately does **not** touch:

- `/etc/greetd/config.toml` — the login manager's configuration. No package writes it;
  the installer copies it on a fresh system, and on an existing one the command
  `toren greeter enable` prints does.
- `/etc/pam.d/greetd` and the rest of greetd's own PAM service. The image build appends
  `session optional pam_turnstile.so` and `session optional pam_elogind.so` to
  `/etc/pam.d/system-login` (`installation/build-iso-void.sh`). The keyring is unlocked
  by the base layer's own PAM module.
- `/etc/dracut.conf` — the initramfs configuration. Toren's drop-in is
  `/etc/dracut.conf.d/40-toren-crypt.conf`. The installer records
  `/etc/toren/initramfs-crypt-btrfs` when a crypt and btrfs image was built.
- `/usr/share/xdg-desktop-portal/portals/` — the dispatcher's backend directory.
- `/usr/lib/udev/rules.d/`, `/etc/NetworkManager/`, and every other package's configuration.

---

## Boot chain

The shipped boot chain is **GRUB EFI**. The installer (`installation/toren-installer.sh`)
writes `/boot/grub/grub.cfg` via `grub-mkconfig`, and the ISO boots through GRUB on both
BIOS and UEFI firmware. Secure Boot is not supported yet; disable it in the firmware
settings before booting the ISO (see [`system-services.md`](system-services.md#secure-boot)).

### Stages and owners

| Stage            | Owner                                           | What it owns                                                             | Toren's part                                         |
| ---------------- | ----------------------------------------------- | ------------------------------------------------------------------------ | ---------------------------------------------------- |
| Firmware         | The machine                                     | Secure Boot verification, the EFI variable store, the boot order         | Nothing                                              |
| Secure Boot      | Not implemented                                 | Unsigned GRUB. There is no shim and no MOK enrolment                     | Nothing; disable Secure Boot before booting the ISO |
| GRUB             | Base layer                                      | The boot menu, loading the kernel and the initramfs, the boot parameters | The installer writes `/boot/grub/grub.cfg`           |
| Kernel           | Base layer, pinned by `system/kernel/`          | Drivers, the initramfs unpacker, early microcode                         | The fleet, the initramfs contents                    |
| initramfs        | Base layer's dracut integration, tuned by Toren | Root discovery, the microcode blob, zram                                 | The config directory, the module list                |
| runit            | Base layer                                      | The system manager and the user-level service supervisor                 | The service files (`/etc/sv/`, `~/.config/service/`) |

### The boot volume

The ESP is a FAT32 volume mounted at `/boot`, carrying the kernel, the initramfs and
`grub.cfg`.

### Microcode has to load early

The CPU runs the wrong microcode until something loads the right one, and a machine that
needs an update for stability is unstable during exactly the window that matters. The base
layer's microcode packages include the early microcode blob in the initramfs, so the kernel
applies it before unpacking the real initramfs.

### The initramfs

The base layer's dracut integration builds the initramfs. The installer writes
`/etc/dracut.conf.d/40-toren-crypt.conf` and the marker
`/etc/toren/initramfs-crypt-btrfs`. Toren does not edit `/etc/dracut.conf` itself.

zram is configured by `zramen` in `/etc/sv/zramen/conf`.

---

## The runit service graph

The system side first, then the user side.

### The system instance

runit (system services in `/etc/sv/`) starts the base layer. The image links these into
`/etc/runit/runsvdir/default/` for the seat and the session, among the other host services
in [`system-services.md`](system-services.md):

- `seatd` — DRM and input for `LIBSEAT_BACKEND=seatd` when `/run/seatd.sock` is writable
- `elogind` — session registration, `/run/user/$UID`, and the logind seat fallback
- `turnstiled` — per-user `runsvdir`, from `session/turnstile/turnstile.conf`

Toren's own system service directories, copied from `system/runit/services/` to `/etc/sv/`:

- `toren-sysd` (`system/runit/services/toren-sysd/run`) — root daemon at `/run/toren/sysd.sock`
- `toren-boot-guard` (`system/runit/services/toren-boot-guard/run`) — boot health marker
- `toren-maintenance` (`system/runit/services/toren-maintenance/run`) — fstrim, scrub, first-boot mirror and host-only initramfs
- `earlyoom` (`system/runit/services/earlyoom/run`) — out-of-memory killer
- `scx-lavd` (`system/runit/services/scx-lavd/run`) — sched_ext LAVD scheduler, linked only when `/usr/bin/scx_lavd` exists
- `ananicy-cpp` (`system/runit/services/ananicy-cpp/run`) — process priority rules, linked when the binary exists (the installer names it in its enable loop)

runit services are enabled by creating a symlink in `/etc/runit/runsvdir/default/`.

### The user instance

The session is not a system service. Hyprland's `exec-once` runs
`/usr/share/toren/session/toren-activate`, which runs `toren-user-services`
(`session/runit/toren-user-services`, installed at
`/usr/share/toren/session/toren-user-services` and `/usr/bin/toren-user-services`).
That script copies `system/runit/user-services/` (packaged at
`/usr/share/toren/runit/services/`) into `~/.config/service/`. turnstile already runs
`runsvdir -P ~/.config/service` for the login (`backend = runit`, `manage_rundir = no`
in `session/turnstile/turnstile.conf`). `toren-user-services` starts a second `runsvdir`
only when nothing is supervising that directory yet.

The user services are:

- `dbus` (`system/runit/user-services/dbus/run`) — session bus
- `pipewire` (`system/runit/user-services/pipewire/run`) — audio
- `pipewire-pulse` (`system/runit/user-services/pipewire-pulse/run`) — the PulseAudio server most apps play through; stands by when a `pipewire.conf.d` file already has pipewire start it
- `wireplumber` (`system/runit/user-services/wireplumber/run`) — audio policy
- `portal-hyprland` (`system/runit/user-services/portal-hyprland/run`) — Hyprland portal backend
- `portal` (`system/runit/user-services/portal/run`) — xdg-desktop-portal dispatcher
- `torend` (`system/runit/user-services/torend/run`) — runs `/usr/bin/toren-shell daemon`
- `quickshell` (`system/runit/user-services/quickshell/run`) — the shell
- `toren-userd` (`system/runit/user-services/toren-userd/run`)
- `toren-wallpaper` (`system/runit/user-services/toren-wallpaper/run`) — wallpaper daemon
- `toren-idle` (`system/runit/user-services/toren-idle/run`) — hypridle with the idle timeouts
- `toren-updates` (`system/runit/user-services/toren-updates/run`) — update check

### The services Toren ships

The runit service scripts (`system/runit/user-services/*/run`) are the units. Whichever
daemon each one runs is fixed by its `run` script. The `quickshell` service runs
`quickshell -p /usr/share/toren/shell-desktop` (or `TOREN_SHELL_DIR` when set).

The daemon listens on a Unix socket at `$XDG_RUNTIME_DIR/toren-shell.sock` and speaks
`toren-shell/1` over it — line-framed, one JSON document per line. The socket lives in the
per-user runtime directory rather than under `/usr/share/toren/`, because it is created at
run time by a process, and a path a process creates is not a file a package installs.

The base layer's portal dispatcher and Toren's cannot both run. Two dispatchers on one bus
is one dispatcher that wins the name and one that loses it, and the loser exits — the name
is taken from the bus, not from the service, so the second instance terminates with "dbus
name was lost" and takes the session's portal with it. Only one portal service directory
should be supervised.

---

## The login manager and the session file

The login manager is **greetd**, and Toren supplies the greeter it starts.

### What it does

1. greetd takes over `vt = 7` and starts the `default_session` command as `_greeter`.
2. The command is `session/toren-greeter`: a kiosk Weston holding the DRM card, running
   `quickshell -p /usr/share/toren/greeter/shell.qml` through its `--` command.
3. The surface authenticates by speaking greetd's IPC protocol. greetd asks PAM, in the
   `greetd` service.
4. On success the surface sends `start_session` with the selected desktop's `Exec=` argv,
   and exits. greetd then starts that session as the user.
5. On an encrypted install, `[initial_session]` starts `toren-session` once per boot without
   a second password; greetd records the run in `/run/greetd.run`, so a later logout lands
   on the greeter.

The package manifest excludes an Xorg server and ships `xorg-server-xwayland`. XWayland
remains the compositor serving X11 applications inside the session; it is not a second
session type, and it is not what draws the login screen.

This is settled, and the reasoning is written up in
[`architecture.md`](architecture.md#what-draws-the-login-screen). The surface itself, its
protocol, its power controls and its recovery path are in [`greeter.md`](greeter.md).

### The session file

The login manager reads Wayland sessions from `/usr/share/wayland-sessions/` and runs the
`Exec=` line of the selected file through its own session script, which sources the user's
login profile and then executes it.

```ini
# /usr/share/toren/session/toren.desktop
# materialized to /usr/share/wayland-sessions/toren.desktop
[Desktop Entry]
Type=Application
Name=Toren
Comment=Toren Linux desktop
TryExec=/usr/share/toren/session/toren-session
Exec=/usr/share/toren/session/toren-session
DesktopNames=ASURA
Keywords=Hyprland;Quickshell;Toren;
```

Three lines carry the design:

- **`Exec=/usr/share/toren/session/toren-session`.** The session entry point is Toren's
  own script, and it runs from the packaged base rather than from a copy in the user's home.
- **`DesktopNames=ASURA`**, not `GNOME`. The login manager uses this to group and label
  the session. The portal file name comes from `XDG_CURRENT_DESKTOP`, which
  `toren-session` sets to the same string, `ASURA`, so the dispatcher reads
  `asura-portals.conf`. Setting the desktop name to anything else would make the
  dispatcher look for a file the image does not ship.
- **The file lives in `/usr/share/wayland-sessions/`, not `/usr/share/xsessions/`.** The
  directory is what decides the session type: the login manager sets
  `XDG_SESSION_TYPE=wayland` for a file found there, and `x11` for one found in the other.

Machine and user additions are environment files, not a second desktop entry. The script
sources `/etc/toren/session/toren-session.env` and then
`${XDG_CONFIG_HOME:-$HOME/.config}/toren/session/toren-session.env` when each file is
readable. The login manager has already chosen `Exec=` from `wayland-sessions` before
either file is read.

### What `toren-session` does

`/usr/share/toren/session/toren-session` (`session/toren-session`) is a shell script,
because it runs before anything else exists and it must be readable when the disk is
having a bad day. It logs to `${XDG_STATE_HOME:-$HOME/.local/state}/toren/session.log`.

```sh
#!/bin/sh
# /usr/share/toren/session/toren-session
set -eu

LOG="${XDG_STATE_HOME:-$HOME/.local/state}/toren/session.log"
mkdir -p "$(dirname "$LOG")"
exec >>"$LOG" 2>&1

echo "--- toren-session $(date -Is) ${XDG_SESSION_ID:-no-session-id}"

export XDG_SESSION_DESKTOP=toren
export XDG_CURRENT_DESKTOP=ASURA
export DESKTOP_SESSION=toren
export XDG_SESSION_TYPE=wayland

# Writable /run/seatd.sock, or a _seatd member when the socket exists: seatd.
# Otherwise elogind (/run/elogind, or the elogind process): logind.
# The image also sets LIBSEAT_BACKEND=seatd in /etc/environment.
# $XDG_RUNTIME_DIR is /run/user/$(id -u). elogind creates it. turnstile has
# manage_rundir = no, so it must not mount over that directory. The script
# exits if the directory still does not exist.
# QT_QPA_PLATFORMTHEME is qt6ct when that binary exists, otherwise gtk3.
# qt6ct is in system/packages-void.yaml. WLR_NO_HARDWARE_CURSORS=1 is set
# unconditionally. A toren.console=1 kernel command line runs
# `sudo -n toren install` and does not start Hyprland.

# Native Wayland dialogs everywhere, so scaling and theming are the shell's
# problem and not the app's. Set unconditionally rather than inherited: a
# GDK_BACKEND=x11 left in /etc/environment by a GNOME-era tweak would
# otherwise give every GTK4 app an XWayland dialog at the wrong scale, and a
# GDK_BACKEND left set at all is how the GNOME portal backend decides it is
# not on a real GNOME session and silently drops interfaces.
export GDK_BACKEND=wayland
export MOZ_ENABLE_WAYLAND=1
export QT_QPA_PLATFORM=wayland
# qt6ct when `command -v qt6ct` succeeds, otherwise gtk3
export QT_QPA_PLATFORMTHEME=qt6ct
export QT_WAYLAND_DISABLE_WINDOWDECORATION=1
export WLR_NO_HARDWARE_CURSORS=1

# Cursor sizing and theming for the XWayland apps that do not read GTK.
export XCURSOR_SIZE=24
export XCURSOR_THEME=Adwaita

# Machine-level additions, then the user's overlay. Written as `if`, not as
# `[ -r f ] && . f` — under `set -e` a false test in an AND-list aborts the
# session before the compositor ever starts, which is a confusing way to fail.
if [ -r /etc/toren/session/toren-session.env ]; then
    . /etc/toren/session/toren-session.env
fi
if [ -r "${XDG_CONFIG_HOME:-$HOME/.config}/toren/session/toren-session.env" ]; then
    . "${XDG_CONFIG_HOME:-$HOME/.config}/toren/session/toren-session.env"
fi

# dbus-update-activation-environment --all when the command exists.
# A failure there does not stop the session.

# Binary: start-hyprland if present, else Hyprland, else hyprland.
# Config: hyprland.lua when Hyprland --version is 0.57 or newer and the file
# exists, else hyprland.conf. The first launch is not exec'd. A non-zero exit
# retries once with LIBGL_ALWAYS_SOFTWARE=1, and that retry is exec'd.
# A missing compositor exits 127.
echo "toren-session: env ok, starting Hyprland"
```

The block above is the load-bearing part of `session/toren-session`, not a line-for-line
copy. The file also creates `$HOME/.config/toren/hyprland/toren.conf` when it is missing,
because the packaged configuration sources that path with `~` and Hyprland expands nothing
else. Empty siblings (`monitors-auto.conf`, `monitors-user.conf`, `settings.conf`,
`rebinds.conf`, `user.conf`, `vm-perf.conf`, and the `.lua` twins) are created the same way.

The compositor is started with Toren's own configuration, because the keybinds live there
and nowhere else. It is the only place the keyboard is described: a bind names the shell's
IPC target and the shell decides what the key means, so the compositor never has to know
what a launcher is. A compositor started without that file runs on Hyprland's own
defaults, which is a desktop with no keybindings at all.

The user's `toren.conf` is sourced after the packaged file, so it can override anything
and add anything. Hyprland treats a source that resolves to nothing as a configuration
error and refuses to start, which is why the session creates the file first.

Anything that fails under `set -e` before the compositor is started — a bad
`toren-session.env` is not one of those, because the overlays are guarded with `if` —
returns the user to the login screen. The first compositor launch is not `exec`'d, so a
GPU failure can be retried with software GL. The overlay files are guarded with `if`
rather than with `&&` because under `set -e` a false test in an AND-list aborts the
session.

- **`XDG_CURRENT_DESKTOP=ASURA` and `XDG_SESSION_DESKTOP=toren` are different strings,
  and both are deliberate.** The dispatcher lower-cases the current desktop to derive its
  per-desktop configuration file name, so `ASURA` finds `asura-portals.conf`. The session
  desktop is the lower-case name the login manager records in `loginctl show-session`.
  `DesktopNames=ASURA` in `toren.desktop` is the same current-desktop string.

### How this differs from a stock desktop session

|                  | A stock desktop session                                         | The Toren session                                                         |
| ---------------- | --------------------------------------------------------------- | ------------------------------------------------------------------------- |
| Session file     | `/usr/share/wayland-sessions/<desktop>.desktop`                 | The same mechanism, `toren.desktop`                                       |
| `Exec=`          | A session manager that owns a private list of what a session is | A shell script that sets the environment and hands over to the compositor |
| Services         | Started by the session manager from a private list              | turnstile's `runsvdir` on `~/.config/service/`, seeded by `toren-user-services` |
| The display      | The session manager talks to the compositor                     | The compositor is the session's anchor                                    |
| The display name | The stock desktop's own name                                    | `ASURA` (`XDG_CURRENT_DESKTOP`); `XDG_SESSION_DESKTOP` is `toren`          |

### Safe mode

`session/toren-safe.desktop` is installed at `/usr/share/toren/session/toren-safe.desktop`
and `/usr/share/wayland-sessions/toren-safe.desktop`. Its `Exec=` is
`/usr/share/toren/session/toren-session-safe`, and `DesktopNames=ASURA`. The script sets
the same desktop identity as the normal session, plus `ASURA_SAFE_MODE=1`, and `exec`s
Hyprland on `/usr/share/toren/safe-mode/hyprland.lua` when Hyprland is 0.57 or newer and
that file exists, otherwise `hyprland.conf`. It does not run `toren-activate`, so the
shell and the user services do not start. Super+Return opens Ghostty. Super+M exits.

---

## What starts

`toren-session` starts the compositor. Hyprland's `exec-once` then runs `toren-activate`,
which starts user runit supervision. `runsvdir` starts the services in `~/.config/service/`
together. It does not apply the numbers below. The waits are inside the `run` scripts:
`portal/run` waits for the Hyprland backend's bus name (read from `hyprland.portal`) before
it execs the dispatcher, `quickshell/run` waits for the Wayland socket, and
`wireplumber/run` sleeps briefly so pipewire can bind. `dbus` is one of those services;
the others are listed under [the user instance](#the-user-instance).

| Step | What                         | When it runs                                      | What it is                                                         |
| ---- | ---------------------------- | ------------------------------------------------- | ------------------------------------------------------------------ |
| 0    | `toren-session`              | The display manager                               | Environment, seat backend, then Hyprland                           |
| 1    | `toren-activate`             | Hyprland `exec-once`                              | Starts `toren-user-services` once the display exists               |
| 2    | `dbus`, `pipewire`, the rest | `runsvdir` on `~/.config/service/`                | User services, in parallel, each with its own wait                 |
| 3    | The shell's children         | The shell                                         | Quick settings, notification server — inside the shell, not services |

### Why the compositor comes before the portal dispatcher

The Hyprland portal backend connects to a Wayland compositor at startup and exits if it
cannot:

```cpp
m_sWaylandConnection.display = wl_display_connect(nullptr);
if (!m_sWaylandConnection.display) {
    Debug::log(CRIT, "Couldn't connect to a wayland compositor");
    exit(1);
}
```

The backend runs only once the compositor's `WAYLAND_DISPLAY` is in place. Both facts point
the same way: the portal stack has to come after the compositor, and the compositor's
environment has to be in place before the backend is activated.

Three more dependencies hide in the same backend:

- **Screenshots need `grim` on `PATH`.** Without it the backend does not create its
  Screenshot portal at all, and a screenshot key binding produces nothing.
- **Region screenshots need `slurp`,** and colour picking needs `hyprpicker`.
- **Screen sharing needs pipewire.** The backend opens a pipewire context; without it the
  screencopy portal is never created.

`grim`, `slurp` and `pipewire` are in `system/packages-void.yaml`. `hyprpicker` is part of
the Hyprland stack (`packaging/xbps/build-stack.sh`), which the ISO installs from Toren's
stack repository. The portal stack still has to come after the compositor.

### Why the portal dispatcher comes before the shell

This is the ordering that is easiest to get wrong, because both sides of it work
individually and the failure is quiet.

**The dispatcher resolves its backends once, at startup, and never re-reads them.** It
reads `XDG_CURRENT_DESKTOP` and the `portals.conf` chain, decides which backend implements
which interface, and only then takes its bus name. That decision holds for the life of the
process: a backend that appears later is not noticed, and a configuration file that changes
later is not re-read. Anything that changes the dispatcher's environment after it has
started has no effect on it.

**The dispatcher's default resolution would take notifications away from the shell.** The
base layer's GTK backend implements `org.freedesktop.impl.portal.Notification`, and the
Hyprland backend does not. With no explicit configuration, the dispatcher resolves the
Notification interface to the GTK backend, and a portal notification is rendered by a GTK
window instead of by the shell's own surface. The notification server Toren does not ship
is replaced by one Toren did not ask for, and nothing in the interface says so.

**The shell's first interaction with the portal races the dispatcher's activation.** The
shell draws a launcher with an "open file" action, a screen-share entry point and a print
action. Each is a call to `org.freedesktop.portal.Desktop` on the session bus. If the
dispatcher is not up when the user first clicks, the call goes through a D-Bus activation,
and the activation is a separate event with its own latency. On a cold session the first
such call pays for it, and if the activation cannot run at all the call fails with
`org.freedesktop.DBus.Error.ServiceUnknown`. The user sees an empty dialog and a message
that the file chooser could not be opened. The shell is the first thing the user touches, so
it must not be the thing that triggers an activation.

`portal/run` sets `XDG_CURRENT_DESKTOP` to `ASURA` when the supervisor did not pass it, then
waits for the Hyprland backend before starting the dispatcher. That does not put `portal`
ahead of `quickshell` in `runsvdir`. A cold session can still hit the activation race
above if the user clicks before the dispatcher owns its bus name.

### The portal configuration

The dispatcher reads its backend preference from a per-desktop file whose name is derived
from `XDG_CURRENT_DESKTOP`, lower-cased. For this session that is `asura-portals.conf`.
The file is `session/asura-portals.conf`, packaged at
`/usr/share/toren/session/asura-portals.conf` and materialized to
`/usr/share/xdg-desktop-portal/asura-portals.conf`.

```ini
# /usr/share/toren/session/asura-portals.conf
# materialized to /usr/share/xdg-desktop-portal/asura-portals.conf
[preferred]
default=hyprland;gtk;
org.freedesktop.impl.portal.ScreenCast=hyprland;
org.freedesktop.impl.portal.Screenshot=hyprland;
org.freedesktop.impl.portal.FileChooser=gtk;
org.freedesktop.impl.portal.OpenURI=gtk;
org.freedesktop.impl.portal.Print=gtk;
org.freedesktop.impl.portal.Secret=lxqt;
org.freedesktop.impl.portal.Access=gtk;
```

Reading it:

- **`[preferred]` is the group the dispatcher reads.** The older `[default] use=…` form is
  not what the current dispatcher parses, and a file in that form is ignored rather than
  half-honoured. A file with no `[preferred]` group is silently skipped, and the session
  falls back to whatever the base layer ships.
- **`default=hyprland;gtk` is the fallback list**, searched in order for every interface.
  `hyprland` is the source name of the Hyprland backend's `.portal` file and `gtk` is the
  source name of the GTK backend's; a backend's source name is its file name without the
  `.portal` suffix.
- **The explicit lines override the default** for ScreenCast, Screenshot, FileChooser,
  OpenURI, Print, Secret and Access. GlobalShortcuts and InputCapture are not named.
  The file's own comment leaves GlobalShortcuts out because the shell owns those keys
  directly. An interface with no line still follows `default`, so hyprland is tried first.
- **`Access=gtk` is named on purpose.** Camera is implemented by the dispatcher itself and
  asks an Access backend for consent. Hyprland does not implement Access, so leaving it
  to the default would ask hyprland and the camera portal would not open.
- **The GTK backend is the fallback for everything it implements** that the file does not
  name: AppChooser, Notification, Inhibit, Account, Email, DynamicLauncher, Lockdown and
  Settings. FileChooser, Print and OpenURI are named `gtk` explicitly. `OpenURI` is not
  implemented by the GTK backend directly, but the dispatcher's OpenURI only needs an
  AppChooser backend, which the GTK backend is, so it resolves in practice.
- **`Secret` names `lxqt`**, which is not in the default list: no other backend in the stack
  implements the interface, and `gnome-keyring` does not substitute, because the dispatcher
  never asks the session bus's Secret service. See
  [the portal seam](architecture.md#the-portal-seam) and [the Secret gap](#the-secret-gap).

`toren doctor` must assert that this file is the one being read. A session that does not
declare itself correctly falls back to the base layer's `portals.conf` and silently uses the
wrong backends, which is the failure mode that is hardest to notice and the easiest to
cause.

---

## What the shell owns

Everything a stock desktop shell used to provide is now the shell's job or the compositor's
job. The notification server and the global shortcuts are the shell's outright, because no
other component in the image provides them. The lock screen is the shell's as well: its
`WlSessionLock` surface draws one still wallpaper and authenticates through PAM, while
`hypridle` owns the decision to lock and `hyprlock` remains only the fallback when the
shell is not running. Idle is the exception: it is split several ways, and
confusing the split is how a laptop ends up suspending with the screen unlocked.

### The notification server

There is no notification daemon in the image, so nothing else can own the notification
surface. The shell draws it and hosts the server.

Two bus names reach the shell, and they are not the same name:

- **`org.freedesktop.Notifications`** is the freedesktop notification specification name.
  It is what `libnotify` clients call, which is to say what every ordinary GTK and Qt
  application calls. The shell owns this name, and if the shell is not up, nothing is
  notified and there is no fallback. The probe is one call:

  ```bash
  gdbus call --session --dest org.freedesktop.Notifications \
    --object-path /org/freedesktop/Notifications \
    --method org.freedesktop.Notifications.Notify \
    "portal probe" 0 "" "" [] {} 3000
  #   (uint32 1,)      ← a banner must appear. A returned id with no banner means
  #                     the shell is up but is not the server.
  ```

- **`org.freedesktop.portal.Notification`** is the portal path, and the dispatcher routes
  it to a backend that implements the corresponding implementation interface. The GTK
  backend implements it, so by default a portal client gets a GTK window rather than the
  shell's surface. Routing that path to the shell needs an Toren-owned portal backend, which
  is a decision the portal seam has not made yet.

The shell also owns the _ordering_ of notifications, their grouping, their urgency styling
and their history, because those are surface decisions and the surface is the shell's.

### Global shortcuts

A global shortcut has to be caught by the compositor, in the input path, before anything
else sees the key. The split is:

- **Compositor-level keys** — the workspace switcher, the display layout — are the
  compositor's own bindings, and they belong to it.

  The **window switcher is the exception**, and it is not a preference. Hyprland has no
  window switcher to bind to: there is no `tab` bind in any shipped default config across
  the last three releases, no compositor-internal Tab handling, and no switcher in the
  official plugins repository. Its built-in cycling walks _layout_ order scoped to the
  active workspace, which is neither most-recently-used nor cross-workspace. Correct MRU
  cycling exists in Hyprland's source as `CWindowQuery::cycleHistory` and has zero call
  sites. So this key belongs to the shell, with Hyprland only catching it: it is Alt+Tab,
  while Super+Tab opens the workspace overview.

- **Everything else** — the launcher, the terminal, quick settings, the lock key — is the
  shell's, bound through the compositor's own configuration and verified with
  `hyprctl binds`.

The _portal_ interface is a different thing and is not the shell's. The Hyprland backend
implements `org.freedesktop.impl.portal.GlobalShortcuts`. `asura-portals.conf` does not name
that interface; `default=hyprland;gtk` is what would select a backend for it. The shell's
bindings are faster and more reliable than the portal route,
which is a request over D-Bus answered by a client that may not be running, and whose
binding is not installed until somebody answers.

### The keybinding catalogue

The keybinds are written down twice: once in the compositor's configuration, where Hyprland
reads them, and once in `session/binds.json`, where a person can read them. The second list is
the catalogue, and it is the one the shell draws.

Each entry says what the key is, what it is for, which chord presses it, and what kind of
thing it does — a call into the shell's own IPC surface, a program, or one of the compositor's
own actions:

```json
{
  "id": "launcher",
  "category": "desktop",
  "label": "Open the launcher",
  "chord": "SUPER + Space",
  "kind": "shell",
  "action": "togglePopover",
  "argument": "launcher"
}
```

The chord is spelled one way throughout: the modifiers in the order `SUPER`, `CTRL`, `ALT`,
`SHIFT`, separated from the key by a plus, and the key in the spelling the keyboard itself
uses — `Space`, `Return`, `Escape`, `comma`, `XF86AudioRaiseVolume`. A family of ten keys is
written with a placeholder, `SUPER + {n}`, and the placeholder takes the number of the
position rather than the key, so the 0 key is the tenth workspace and not a workspace called
zero.

The compositor's configuration is not generated from the catalogue. Hyprland reads a plain
configuration file and understands no JSON, so the file has to stay a file, with its own
comma-separated syntax. What the catalogue calls `SUPER + SHIFT + 1` the configuration writes
as `SUPER SHIFT, 1`, and the difference is a separator and nothing else: the compositor's
constraint rather than a style choice. The two are kept in step by a check rather than by a
convention anybody has to remember.

`toren doctor` compares them in both directions. Every chord in the catalogue has to be bound,
every bind has to be in the catalogue, and every `call toren <function>` in the configuration
has to name a function the shell's `IpcHandler` actually defines. A keybind that names a
function the shell has not got runs, succeeds, and does nothing, and that is the quietest
failure in the desktop.

`toren binds` prints the catalogue as JSON. It is what the shell's cheat sheet reads — Super+K
draws every chord, grouped by category, with each key as a cap — and it is the same list the
doctor checks the configuration against.

### The lock screen

**The shell draws the lock screen and speaks PAM.** Its `WlSessionLock` surface authenticates
through `Quickshell.Services.Pam` and draws exactly one still picture: the desktop wallpaper
(its recorded still when the wallpaper is a video), or the custom file at
`lock.wallpaper.path` when `lock.wallpaper.mode` is `custom`, falling back to the shipped
still. Nothing animates behind the password field. Where no desktop shell is running, notably
in Safe Mode, the standalone surface in `session/toren-lock/` (`toren-lock`, also the
`Toren-Linux/toren-lock` repository) draws the same still.

So the division is the one recorded in
[`architecture.md`](architecture.md#the-shell): `hypridle` decides **when** —
`toren-idle` runs it with the timeouts of `org.toren.desktop`'s `idle-*` keys — and
`toren-shell lock` is the one command every trigger runs (the bind, hypridle's lock stage,
`loginctl lock-session`, before sleep). It starts Toren Lock first — the default locker —
then asks the running shell, then falls back to `hyprlock`. [`lock.md`](lock.md) has the details, and [`greeter.md`](greeter.md) the separate,
system-wide login wallpaper (`toren greeter wallpaper`), which follows the desktop by default.

The `org.freedesktop.ScreenSaver` interface on the session bus is no longer the shell's. Its
`Inhibit` and `UnInhibit` methods are what the base layer's portal Inhibit backend calls,
so an application that asks the portal to hold the screensaver while a video plays holds
Toren's lock as well — and the interface belongs to the locker, because the locker is the
thing that can authenticate. What the design fixes is only that the shell is not the thing
answering it.

Before a suspend, hypridle runs `toren-shell lock` again and sets `inhibit_sleep = 3`, which
delays the sleep until the session reports it is locked, so the machine does not suspend with
the desktop showing. If no locker ever reports the lock, logind suspends after its own delay anyway.

### Idle

Idle is the one place where the compositor, hypridle, the shell and logind each own a
different part, and confusing them is how a laptop ends up suspending with the screen
unlocked.

- **Detection is the compositor's, and hypridle is the one idle clock.** The compositor knows
  when the user last did something; no Wayland client can find that out for itself, so
  hypridle asks it through the compositor's idle-notify protocol. The `toren-idle` runit
  service runs hypridle with the three timeouts of `org.toren.desktop` (`idle-dim-seconds`,
  `idle-blank-seconds`, `idle-lock-seconds`; 0 means never). hypridle also honours D-Bus and
  elogind inhibitors, so a video or Keep Awake holds every stage.
- **The shell draws the dim scrim** (`Idle.qml`) when hypridle says so. Screen-off is
  `hyprctl dispatch dpms off`, and there is no suspend stage.
- **The actions go through logind**, so the standard inhibitors apply. Locking is
  `toren-shell lock`, which `loginctl lock-session` reaches too.

Idle is also the thing that makes the suspend path safe: `toren-shell`, the daemon, holds
delay inhibitors across the sleep request, so a machine that suspends while unlocked is a
machine that was asked to suspend with the screen already locked, not one that raced.

---

## Logout, suspend and shutdown

### Logout

1. The user asks to log out. The compositor exits, the session leader exits with it, and
   the display manager returns to the greeter.

### Suspend and resume

1. Something asks for the suspend: the user closes the lid or presses the power key. There
   is no idle suspend stage: `org.toren.desktop` has no key for one.
2. The request goes to logind, which takes a delay inhibitor and emits
   `PrepareForSleep(true)`.
3. `toren-shell` answers the `true` half of the signal by running the lock while it holds
   its own delay inhibitors, so the machine does not sleep with an unlocked screen. The
   locker does the locking; the daemon decides that it should happen.
4. logind releases the inhibitor and the machine sleeps.
5. On resume, `PrepareForSleep(false)` arrives and the locker releases the session.

### Shutdown and reboot

The greeter's power buttons call the display manager's own halt and reboot commands, which
go through logind, which runs the shutdown inhibitors, and then the system stops.

Nothing in the display manager's configuration has to change for this, which is the reason
it is worth checking: a change there would mean writing outside the two directories Toren
owns.

---

## Failure modes and recovery

### The compositor starts but the shell does not

**What the user sees.** A black desktop with a working cursor and a working keyboard. No
bar, no dock, no launcher, no popouts. The window switcher does nothing. Notifications are
not answered, so they are lost rather than shown. The dim scrim never appears, because the
shell draws it; hypridle still locks and blanks the screen on schedule.

**Why.** The `quickshell` runit service failed, or was never reached. In order of
likelihood: the shell's QML failed to load and the process exited; or a GSettings schema
did not compile, so the shell aborted while reading it.

**What to run.**

```bash
sv status ~/.config/service/quickshell
cat ~/.local/state/toren/quickshell.log
hyprctl clients
```

To see it in the foreground:

```bash
quickshell -p /usr/share/toren/shell-desktop
```

**Recovery.** `sv restart ~/.config/service/quickshell` restarts it in place. If a
setting the desktop cannot handle is what broke it, move its settings aside and restart;
the desktop starts from its defaults:

```bash
mv ~/.config/toren/desktop/config.json ~/.config/toren/desktop/config.json.bak
sv restart ~/.config/service/quickshell
```

`toren doctor` reports drift between the base and the overlay.

### The shell is up but the daemon is not

**What the user sees.** The desktop is there — bar, dock, launcher, popouts — and the
things that read live state are wrong. The status area shows the last volume it heard about.
The sidebar's sections do not update, or they show the last thing they saw and never change.
The volume slider moves the sink and the number does not follow.

**Why.** The `torend` runit service failed, or was never reached. The shell starts
regardless: it can draw a surface with nothing to subscribe to, and it does, because a
shell that refuses to start because a state daemon is down is a session with no desktop in
it at all. The daemon is the thing that fails quietly.

**What to run.**

```bash
sv status ~/.config/service/torend
cat ~/.local/state/toren/torend.log
ls -l "$XDG_RUNTIME_DIR/toren-shell.sock"
```

The socket is the daemon's address, and it is in the per-user runtime directory rather than
under `/usr/share/toren/` — it is created at run time and it is not a file a package
installs. A missing socket with a healthy unit is a daemon that has not bound it yet; a
missing socket with a failed unit is the failure itself.

**Recovery.** `sv restart ~/.config/service/torend`. If the daemon was down when the
shell started, restart the shell as well, `sv restart ~/.config/service/quickshell`: in
this Quickshell build a first `Socket` connect that fails fires no signal, so the services
that connected once never retry. If the shell is showing nothing at all rather than something
stale, the daemon is not the fault and the
[shell failure mode](#the-compositor-starts-but-the-shell-does-not) is.

### Portals are missing, so file choosers fail

**What the user sees.** An application that opens a file chooser shows nothing, or an empty
window, or "Could not open the file chooser". A "share screen" button does nothing at all.
A print action produces no dialog.

**Why.** Either the dispatcher is not running, or it is running and has resolved an
interface to a backend that does not implement it. The second case is the more common one
and the more confusing, because the dispatcher is healthy and every request returns a
well-formed "no implementation" error.

**What to run.**

```bash
sv status ~/.config/service/portal
busctl --user list | grep -i portal
```

To see who implements what on the image, and to check that Toren's own preference file is
the one in play:

```bash
grep -H '^Interfaces=' /usr/share/xdg-desktop-portal/portals/*.portal
ls -l /usr/share/xdg-desktop-portal/asura-portals.conf
```

To check the file chooser itself:

```bash
zenity --file-selection --title "portal probe"
```

**Recovery.** `sv restart ~/.config/service/portal` is enough for a dispatcher
that is running with the wrong configuration, because the configuration is re-read at
startup. A backend that is missing entirely is a packaging problem:
`xdg-desktop-portal-gtk` for FileChooser and Print, `xdg-desktop-portal-hyprland` for
ScreenCast and Screenshot.

### The secret gap

The gap is closed: `xdg-desktop-portal-lxqt` implements `org.freedesktop.portal.Secret` and
`asura-portals.conf` names it. This section is the failure mode for when it reopens.

**What the user sees.** An application that asks for a password to store gets no error and
no store. A Flatpak that uses the Secret interface — Firefox, Thunderbird, Evolution, VS
Code — has nowhere to keep a password. The request appears to succeed and the password is
gone.

**Why.** The dispatcher looks for a portal backend that declares the interface. With
`xdg-desktop-portal-lxqt` not installed, or `asura-portals.conf` not the file being read, it
finds none and returns success without exporting the portal at all. `gnome-keyring` does not
substitute: it exposes `org.freedesktop.Secret.Service` on the session bus, and the
dispatcher never asks it.

**What to run.**

```bash
busctl --user introspect org.freedesktop.portal.Desktop /org/freedesktop/portal/desktop
gdbus call --session --dest org.freedesktop.portal.Desktop \
  --object-path /org/freedesktop/portal/desktop \
  --method org.freedesktop.DBus.Properties.Get \
  org.freedesktop.portal.Desktop version
```

The absence of `org.freedesktop.portal.Secret` in the dispatcher's object tree is the
finding.

**Recovery.** Install `xdg-desktop-portal-lxqt` (`sudo xbps-install -S xdg-desktop-portal-lxqt`)
and make sure `asura-portals.conf` is the file in use (`toren doctor` reads each named
backend's `.portal` file and reports an interface pointed at a backend that cannot serve
it), then `sv restart ~/.config/service/portal`. The image's own `gnome-keyring` PAM
module, which unlocks the keyring at login so a prompt does not ask for a second password,
is the other half of the problem and is already solved.

### The session hangs at login

**What the user sees.** The password is accepted and then nothing happens. The screen sits
on the greeter's background, or goes black. Sometimes the greeter comes back after a
minute, which is the session leader exiting and the display manager falling back to the
greeter.

**Why, in order of likelihood.**

1. The compositor never started. The script exits 127 when no Hyprland binary is found,
   and a failed launch is retried once with software GL. If that also fails, the display
   manager returns the user to the login screen.
2. `$XDG_RUNTIME_DIR` never appeared. The script waits, tries to create it, and exits if
   it is still missing. elogind creates `/run/user/$UID`. turnstile is configured with
   `manage_rundir = no`, so it does not.
3. The session file is missing or its `Exec=` line points at a file that is not there.
4. The shell failed to start after a successful compositor start. The desktop is empty, but
   the session is alive.

**What to run.** From a virtual terminal — Ctrl+Alt+F3 reaches a TTY that depends on none
of this — or from another session:

```bash
sudo sv status greetd elogind seatd turnstiled
cat ~/.local/state/toren/session.log
```

The last one is Toren's own session log, written by `toren-session` before it execs
anything. It is the first thing to read, because it records the session's environment
hand-off and the moment the compositor was started.

To see the session services from outside the session, as the user, with the right runtime
directory:

```bash
sudo -u <user> env XDG_RUNTIME_DIR=/run/user/1000 sv status ~/.config/service/quickshell
sudo -u <user> env XDG_RUNTIME_DIR=/run/user/1000 sv status ~/.config/service/portal
```

To check the session registration itself:

```bash
ls -l /usr/share/wayland-sessions/toren.desktop
grep -E '^(Exec|TryExec|DesktopNames)=' /usr/share/wayland-sessions/toren.desktop
```

**Recovery.** Most hangs at login are a stale session rather than a broken image. Killing
the session's leader and starting a new one from the greeter is enough:

**The black screen.** A hang that reaches the compositor but not the shell leaves the user
at a black screen with no way to find out why. The runit supervisor restarts the shell,
so a crash in the shell's QML is a short gap rather than a session's end; and the shell's
own log is the only place the error is, which is why the failure mode has to name the
command.

---

## Open questions

| Question                              | Why it matters                                                                                                                                                                                                                                                                                                             |
| ------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| ~~The login screen's display server~~ | **Settled** — greetd owns the VT, and a kiosk Weston hosts Toren's Quickshell surface. The package manifest ships `xorg-server-xwayland` and does not install an Xorg server. See [architecture.md](architecture.md#what-draws-the-login-screen).                                                                                            |
| ~~The Secret portal~~                 | **Settled** — `xdg-desktop-portal-lxqt`, named for Secret in `asura-portals.conf`; see [the portal seam](architecture.md#the-portal-seam). [The secret gap](#the-secret-gap) is the failure mode if it reopens.                                                                                                            |
| The shell as a portal backend         | The shell owns `org.freedesktop.Notifications`, so every ordinary application is served. The portal's own Notification interface still resolves to the GTK backend, because the shell is not a registered portal backend. Whether it becomes one decides whether a portal client sees the shell's surface or a GTK window. |
| The `toren-session` script's scope    | It is the session entry point today. Whether it also owns the pre-flight checks — the portal preference file, the PAM stack, the keyring — is not decided. The failure modes above are all "something was wrong and nobody was told", and that is the argument for it.                                                     |
| ~~Idle reporting to logind~~          | **Settled** — hypridle drives the timers from the `org.toren.desktop` idle keys (see [lock.md](lock.md)), so nothing relies on logind's own `IdleAction`.                                                                                                                                                                  |
