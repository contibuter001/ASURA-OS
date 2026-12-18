# The `toren` Control Tool (`toren`)

`toren` is the primary control CLI and system orchestration binary for Toren Linux.
It lives in `desktop/cmd/toren/` and is installed at `/usr/bin/toren`.

The command surface acts as the single source of truth for querying state, triggering updates,
managing hardware profiles, reconfiguring themes, applying settings, and running diagnostics.
`toren <command> --help` prints that command's own usage.

---

## Command Reference

```text
toren <command> [flags]
```

### Core Operations & Lifecycle

| Command       | Usage                                                          | Description                                                                                                      |
| ------------- | -------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------- |
| `update`      | `toren update [--check\|--wait\|--force\|--system\|--toren-only\|--channel NAME\|--dry-run]` | As a user, updates Toren packages, overlays, and git code. As root, also updates XBPS packages and takes a Btrfs snapshot, then Flatpaks and a desktop refresh. `--check` only reports whether a newer Toren is available. |
| `rollback`    | `toren rollback [--config\|--system\|--list] [snapshot-name]`  | Restores the config overlay (`--config`, the default). `--system` restores a Btrfs root snapshot at the next reboot. `--list` lists revisions and snapshots. |
| `snapshot`    | `toren snapshot [list \| create [--reason update\|install\|manual]]` | Lists or takes read-only Btrfs snapshots of `/` in `/.snapshots`. Restore one with `toren rollback --system`. |
| `materialize` | `toren materialize [--root DIR]`                               | Re-lays the baseline configuration and assets, replacing shipped defaults while preserving user overrides.     |
| `reset`       | `toren reset PATH \| --desktop \| --restore BACKUP`            | Drops user edits for a path, or resets desktop configuration back to defaults with a dated backup (`--desktop`). |
| `reinstall`   | `toren reinstall [--root DIR]`                                 | Re-applies shipped Toren files for the currently installed commit without updating to newer code.               |
| `recovery`    | `toren recovery`                                               | Interactive text menu on a TTY (diagnostics, desktop reset, reinstall, snapshots, safe mode, logs).             |
| `migrate`     | `toren migrate [--system \| --user] [--pending \| --list \| --mark-done]` | Runs the one-time system and user fixes this machine has not had yet. `toren update` runs it after applying a checkout. |
| `status`      | `toren status [--json] [--root DIR]`                          | Reports the current revision, system paths, configuration drift, and whether the shell and the daemon are up.   |
| `doctor`      | `toren doctor [--json] [--fix] [--root DIR]`                  | Health check: config drift, package dependencies, runit user and system services, the desktop shell, and hardware power. `--fix` applies the renames the config section offers. |
| `version`     | `toren version [--commit \| -v]`                               | Prints the edition. `--commit` prints the commit applied to this system; `-v` prints both.                      |
| `manual`      | `toren manual [CHAPTER \| --all]`                              | Reads the user manual installed at `/usr/share/doc/toren/manual`.                                                |

---

### Hardware, Power & Graphics

| Command       | Usage                                                          | Description                                                                                                               |
| ------------- | -------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------- |
| `hardware`    | `toren hardware report\|match\|lint-profiles\|capture\|quirks` | Inspects hardware detection, matches profiles in `system/hardware/profiles` (installed at `/usr/share/toren/hardware/profiles`), captures sysfs fixtures, and applies model-specific quirks. |
| `gpu`         | `toren gpu status [--json] \| switch [hybrid\|integrated\|discrete] \| run CMD...` | Reports detected GPUs and drivers, switches GPU mode, or runs a command offloaded to the discrete GPU.          |
| `power`       | `toren power [status \| profile [balanced\|performance\|battery] \| threshold [pct\|reset] \| sleep [s2idle\|deep] \| ac \| bat]` | Reads or sets the CPU governor and energy-performance preference, the battery charge limit, and the suspend sleep mode. Profiles are `balanced`, `performance`, and `battery` (`powersave` selects battery). |
| `hibernate`   | `toren hibernate status\|setup\|remove`                        | Opt-in Btrfs swapfile (`@swap`) creation, resume offset calculation, and GRUB and dracut configuration for hibernation.  |
| `fingerprint` | `toren fingerprint status\|enroll\|verify\|enable\|disable`    | Opt-in fingerprint authentication via fprintd; inserts `auth sufficient` into sudo, hyprlock, and polkit, and restores those files on disable. |
| `kernel`      | `toren kernel list\|set\|remove`                               | Manage Void Linux kernel series (`linux`, `linux-lts`, `linux-mainline`), update the GRUB default, and refuse a switch when matching NVIDIA headers are missing. |
| `hook`        | `toren hook run EVENT [KEY=VAL ...] \| list [EVENT]`           | Run or list user hooks in `~/.config/toren/hooks/<event>/` (`pre-update`, `post-update`, `post-theme`, `post-login`).     |
| `share`       | `toren share send FILE DEVICE \| receive \| devices`           | Tailscale Taildrop: send a file to a peer, receive into `~/Downloads`, or list devices.                                  |
| `enable`      | `toren enable NAME \| --list`                                  | Enables an optional service (`fingerprint`, `docker`, `bluetooth`, `printing`, `ssh`, `libvirt`, `tailscale`): installs the package if needed and links its runit service. |
| `disable`     | `toren disable NAME`                                           | Stops an optional service and leaves its package installed. `fingerprint` also restores the PAM files it changed.        |
| `brightness`  | `toren brightness get\|set\|up\|down\|list\|name [--device panel\|kbd\|external\|NAME]` | Backlight control for the panel, keyboard, and DDC/CI monitors.                                          |

---

### Desktop, Shell & Compositor

| Command   | Usage                                       | Description                                                                      |
| --------- | ------------------------------------------- | -------------------------------------------------------------------------------- |
| `config`  | `toren config list\|get\|set\|reset\|pages\|export\|values` | Reads and writes Toren settings through GSettings. `get` and `set` take `SCHEMA KEY` (and `VALUE` for `set`). `export` prints the Hub page registry as JSON. |
| `state`   | `toren state`                               | Prints live desktop state as JSON for the sidebar: audio, network, Bluetooth, display, and media. |
| `windows` | `toren windows`                             | Prints switchable windows as JSON, most recently focused first.                  |
| `wm`      | `toren wm status\|caps\|act`                | Compositor seam: status, the capability manifest as JSON, and `act <id> [args]`. |
| `ipc`     | `toren ipc call TARGET FUNCTION [ARGS...]`  | Calls the running Quickshell IPC surface. The shell is found from the running process, not named by path. |
| `refresh` | `toren refresh`                             | Applies installed desktop changes to the running session: re-syncs user runit services, reloads Hyprland, and restarts the desktop shell and user daemons. |
| `reload`  | `toren reload`                              | Restarts the user runit services `quickshell` and `torend`.                      |
| `menu`    | `toren menu`                                | Opens the desktop shell menu (`toren ipc call toren togglePopover menu`).        |
| `layout`  | `toren layout [status \| set tile\|scroll\|master\|monocle\|float\|default \| next\|prev\|toggle-float]` | Sets the current workspace's layout and writes `~/.config/toren/hyprland/layouts.lua`. |
| `apps`    | `toren apps` / `toren apps defaults [--check]` | Lists launchable desktop applications as JSON. `defaults` makes Ghostty the default terminal for this user. |
| `app`     | `toren app new <id> [--name N] [--icon I] [--terminal] [--exec CMD] [--lang sh\|python\|qml] [--force] [--dry-run]` / `remove <id>` | Scaffolds a user app under `~/.local/bin/<id>` and `~/.local/share/applications/<id>.desktop` (with state tracked under `~/.local/state/toren/apps/`), or removes only what `app new` created. |
| `page`    | `toren page new <id> [--title T] [--icon I] [--for-plugin PLUGIN] [--dry-run]` / `list [--json]` / `remove <id>` / `audit <id\|dir>` | Scaffolds, lists, audits, and removes personal Settings pages under `~/.local/share/toren/hub/pages/<id>/` (shown under the **Yours** group in Settings). |
| `icons`   | `toren icons`                               | Prints the icon index as JSON: the active theme, its inheritance chain, and each icon name mapped to a file. |
| `binds`   | `toren binds [--root DIR]`                  | Prints the keybinding catalogue as JSON for the cheat sheet.                     |
| `map`     | `toren map [--out DIR]`                     | Writes a Markdown map of this machine (hardware, software, local changes) to `~/.local/share/toren/machine/`. |

---

### Theming, Plugins & Packages

| Command   | Usage                                              | Description                                                                                      |
| --------- | -------------------------------------------------- | ------------------------------------------------------------------------------------------------ |
| `theme`   | `toren theme set [NAME] \| new NAME --from IMG \| remove NAME \| export NAME FILE \| import FILE \| list [IMAGEDIR] \| generate IMAGE \| render \| current \| check` | Applies, lists (including user looks under `~/.config/toren/themes/` marked `(yours)`), creates, removes, exports, and imports named looks, or writes/renders matugen palettes. |
| `plugin`  | `toren plugin new [--with-page]\|audit\|install\|enable\|disable\|remove\|list\|catalog\|clone\|update` | Manages shell plugins: scaffold (optionally with a Settings page under `hub/`), static audit, install, enable, disable, remove, list, catalog, clone and update. Plugins live in `~/.local/share/toren/plugins/`. |
| `pkg`     | `toren pkg [-flatpak\|-mise] [-repo URL] install\|remove\|search\|update\|upgrade\|hold\|unhold [NAME...]` / `toren pkg catalog` | Routes packages across XBPS, Flatpak, and mise. A reverse-DNS application id goes to Flatpak. `catalog` lists curated aliases. `update` and `upgrade` take no package names. |
| `bundle`  | `toren bundle [list \| show NAME \| install NAME...]` | Installs a curated set of apps (`gaming`, `dev`, `editors`, `apps`, `creative`, `office`). `install` takes a system snapshot first. |
| `hold`    | `toren hold [package...]`                          | Holds packages back from XBPS updates, or lists held packages when given no names.              |
| `unhold`  | `toren unhold PACKAGE...`                          | Releases held packages so updates can upgrade them.                                             |
| `channel` | `toren channel get \| set stable\|unstable`        | Prints or sets the update channel. `stable` follows `main`; `unstable` follows `dev-unstable`.  |
| `mirror`  | `toren mirror [list \| fastest \| set NAME\|URL \| reset]` | Chooses the Void mirror XBPS downloads from. The choice is `/etc/xbps.d/00-toren-mirror.conf`. |
| `greeter` | `toren greeter enable\|disable\|test\|users\|sessions\|wallpaper` | Checks, turns on or off, previews, or sets the wallpaper for the greetd + Quickshell login screen. `enable` prints the commands that install `/etc/greetd/config.toml` and link the service; `wallpaper show\|sync\|set\|default` manages the still picture behind the login form; by default it follows the desktop wallpaper. |
| `install` | `toren install [target-disk]`                      | Launches the guided installer (`toren-installer`, from `installation/toren-installer.sh`) to partition and install onto a disk. The Quickshell installer window is `toren-installer-ui`. |
| `role`    | `toren role gamer\|hacker\|dev\|list\|status`      | Enables a role: `gamer` (Steam, Gamemode, MangoHud, Gamescope), `hacker` (security tools and a container bridge), or `dev` (toolchain and a container bridge). `--enable-gamer`, `--enable-hacker`, and `--enable-dev` are the same roles. |
| `firmware`| `toren firmware [check \| update]`                 | Checks or installs device firmware through fwupd.                                               |
| `clean`   | `toren clean`                                      | Removes orphaned packages and the downloaded package cache. Kernels are left alone.             |
| `notify-updates` | `toren notify-updates`                        | Checks once for an update or a needed reboot and notifies the desktop. The `toren-updates` user service runs it. |
| `adopt`   | `toren adopt [--check\|--plan\|--verify\|--undo\|--prune]` | Adopts the Toren desktop onto an existing Void Linux glibc installation, leaving the kernel and user data in place. |
