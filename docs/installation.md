# Installation, Dual-Boot & Adoption Guide

This document covers clean install, alongside install, unattended install, and converting
an existing Void Linux system with `toren adopt`.

## System requirements

|            |                                                                                                                                                          |
| ---------- | -------------------------------------------------------------------------------------------------------------------------------------------------------- |
| CPU        | x86_64. `installation/build-iso-void.sh` builds that architecture (`TOREN_ARCH`, default `x86_64`).                                                      |
| Memory     | 2 GB is the practical minimum. The live image and an installed system are boot-tested at 2048 MiB (`installation/ci/qemu-boot-test.sh`, `installation/ci/installer-e2e.sh`). 4 GB is recommended. |
| Disk       | 12 GB is the tested floor for a clean install (`truncate -s 12G` in `installation/ci/installer-e2e.sh`). 32 GB or more is recommended.                  |
| Alongside  | 20 GiB of contiguous free space (20480 MiB in `installation/toren-installer.sh`).                                                                        |

---

## 1. Installation Paths Overview

Toren Linux supports these ways to get the desktop running:

| Path                              | Command                       | Use Case                                       | Disk Changes                                                       |
| --------------------------------- | ----------------------------- | ---------------------------------------------- | ------------------------------------------------------------------ |
| **Clean Install**                 | `toren install`               | Dedicated drive or new machine                 | Erases the disk. UEFI: GPT and a 512 MiB ESP. BIOS: MBR. Default root is Btrfs (`@`, `@home`, `@snapshots`); ext4 is optional. LUKS2 is the default and adds a 1 GiB unencrypted `/boot` |
| **Install Alongside (Dual-Boot)** | `toren install --alongside`   | Coexist with Windows or another Linux          | Preserves partition table, uses free space or shrinks a partition, reuses ESP |
| **Unattended Install**            | `toren install --config FILE` | Automated lab, VM, or CI deployment            | Guided by answer file, passwords never logged in plaintext         |
| **Adopt Existing Void**           | `toren adopt`                 | Convert existing Void Linux glibc installation | In-place, reversible with `toren adopt --undo`, atomic backup      |

---

## 2. Guided Installer (`toren-installer.sh`)

The guided system installer is located at `installation/toren-installer.sh` and launched via
`toren install`. The live session's graphical installer (**Install Toren Linux**,
`shell/installer/`) asks the same questions and runs the same script with an answer file.

### Flag Reference

```sh
toren-installer [options] [TARGET_DISK]

Options:
  --alongside, --dual-boot   Install into contiguous free space alongside existing OS
  --wipe, --clean            Clean install: erase entire target drive (default)
  --dry-run                  Simulate partitioning, formatting and deployment without touching disk
  --config FILE              Unattended installation using documented answer file
  --encrypt                  Enable LUKS2 (argon2id) root filesystem encryption
  --no-encrypt               Disable encryption
  --probe DISK               Describe DISK as JSON and change nothing: boot mode, partition
                             table, largest free gap, other systems (os-prober), and how far
                             each NTFS/ext4 partition could be shrunk
  -h, --help                 Show help information
```

`--clean` is accepted as an alias of `--wipe`. It is not listed in the script's help text.
`--encrypt` is the interactive default (the prompt is `[Y/n]`). `--no-encrypt` turns it off.

### Partition layout

| Boot  | Encryption                         | Layout                                                                                                      |
| ----- | ---------------------------------- | ----------------------------------------------------------------------------------------------------------- |
| UEFI  | On (default)                       | GPT: 512 MiB ESP (`TOREN_ESP`, 1–513 MiB), 1 GiB ext4 `/boot` (`TOREN_BOOT`, 513–1537 MiB), LUKS2 `TorenRoot` |
| UEFI  | Off (`--no-encrypt`)               | GPT: 512 MiB ESP, then `TorenRoot`                                                                          |
| BIOS  | On                                 | MBR: 1 GiB ext4 `/boot` (1–1025 MiB, boot flag), LUKS2 root. No ESP.                                        |
| BIOS  | Off                                | MBR: one root partition from 1 MiB, boot flag set. No ESP.                                                  |

Alongside is UEFI-only and never creates or formats an ESP. An encrypted alongside install adds
`TOREN_BOOT` (1024 MiB) and `TorenRoot` in the free gap. An unencrypted one adds only `TorenRoot`.
New partitions are identified by comparing the partition list before and after `parted`.

The root filesystem is Btrfs by default (`mkfs.btrfs -L TOREN_ROOT`, subvolumes `@` mounted at
`/`, `@home` at `/home`, `@snapshots` at `/.snapshots`, `compress=zstd:1`). `filesystem: ext4`
in an answer file formats ext4 (`-L TOREN_ROOT`, `noatime`) instead.

LUKS2 is `cryptsetup luksFormat --type luks2 --pbkdf argon2id --label TOREN_CRYPT`. The
installer opens that container as `/dev/mapper/toren_root`. The installed `/etc/crypttab` names
the mapping `luks-<UUID>`, and GRUB's command line gets `rd.luks.uuid=<UUID>` and
`rd.luks.allow-discards`.

### Login after install

Unencrypted installs enable greetd when `usr/share/toren/session/greetd/config.toml`,
`greetd`, Quickshell, Weston, and the runit service `greetd` are present. The configuration
is copied to `/etc/greetd/config.toml`, the greeter's sudoers drop-in is installed, and the
service is linked into `/etc/runit/runsvdir/default/greetd`. tty1 does not auto-login, and
Plymouth is quit before the greeter draws.

Encrypted installs use the same greeter and append `[initial_session]` to the configuration.
After the LUKS passphrase, greetd starts `/usr/share/toren/session/toren-session` as the new
user once per boot without a second password; greetd's `/run/greetd.run` makes a logout land
on the greeter rather than looping back into the desktop.

---

## 3. Dual-Boot Next to Windows / Other OS (`--alongside`)

Installing alongside another operating system safely coexists on the same drive without
erasing existing data or breaking Windows Boot Manager.

```sh
# Run installer in alongside mode
sudo toren install --alongside /dev/nvme0n1
```

### Safety Rules & Guardrails

1. **UEFI Mode Required**: Alongside needs a live session booted in UEFI mode. Under Legacy
   BIOS the script stops right after detecting the boot mode, before asking anything, and the
   graphical installer greys the option out. To fix it, restart and pick the USB entry marked
   UEFI (with CSM/Legacy off), or enable UEFI (OVMF) firmware in a virtual machine.
2. **GPT Table Required**: Target disk must use GPT. MBR partition tables are refused.
3. **BitLocker Detection**: Partitions are scanned using `blkid`. If Windows BitLocker encryption
   is active, the installer halts with instructions to suspend or disable BitLocker in Windows.
4. **Windows Fast Startup / Dirty NTFS Guard**: When `ntfsfix` is installed, every NTFS partition
   is checked with `ntfsfix -n`. If that reports hibernation, a dirty volume, or Fast Startup,
   the installer stops and tells the user to shut Windows down cleanly.
5. **ESP Preservation**: The existing EFI System Partition is found by its GPT type
   (`c12a7328-…`, the first FAT partition only when no type says so) and preserved. It is
   **never** formatted with `mkfs.vfat`.
6. **Room for Toren**: Toren needs 20 GiB. It uses the largest free gap of at least that, or
   makes one by shrinking a partition (below). New partitions, `TorenRoot` (and `TOREN_BOOT`
   if encrypted), are told apart by comparing the partition list before and after.
7. **Other systems in the boot menu**: The systems on the disk are found with `os-prober` from
   the live session before anything changes, listed in the review, and
   `GRUB_DISABLE_OS_PROBER=false` is set. If `grub-mkconfig`, running inside the new system,
   misses an EFI system the live session's `os-prober` found (including Windows), the installer
   adds its chainload entry to `/boot/grub/custom.cfg`, which GRUB reads at boot. Alongside
   shows that menu for 3 seconds (`GRUB_TIMEOUT=3`, `GRUB_TIMEOUT_STYLE=menu`). A clean install
   hides the menu and waits 1 second. On unencrypted Btrfs, GRUB cannot write `grubenv`, so
   `GRUB_DEFAULT=0` and `GRUB_SAVEDEFAULT=false`.
8. **Preserve Fallback Bootloader**: In dual-boot mode, `/boot/efi/EFI/BOOT/BOOTX64.EFI` is
   never overwritten, preserving vendor and Windows fallback boot options.

### Making room by shrinking a partition

When there is no 20 GiB gap, one NTFS (Windows) or ext4 partition can be shrunk to make it.
The graphical installer lists the partitions that can be shrunk, says why the others cannot,
and offers a slider for how much space Toren gets. In an answer file:

```yaml
shrink_partition: /dev/nvme0n1p3 # an NTFS or ext4 partition on the target disk
shrink_to_mb: 120000 # its new size in MiB; the freed space holds Toren
```

The script checks the plan itself before anything is confirmed, whatever the answer file
says: the partition must keep its data plus 10% headroom (at least 2 GiB), the shrink must
free at least 20 GiB, and the partition must not be mounted. Then:

- **NTFS** is shrunk with `ntfsresize` to the exact new partition size (as GParted does).
  `ntfsresize` marks the volume for a check, so Windows runs `chkdsk` once at its next start;
  that is expected.
- **ext4** is checked with `e2fsck -f`, shrunk with `resize2fs` a little below the target, and
  grown to fill the partition.
- The partition is then resized, and its new size checked. If the partition table did not
  change, the filesystem is grown back so the disk is left as it was.

Back up anything important before shrinking a partition.

---

## 4. Unattended Installation (`--config FILE`)

Deploy Toren Linux non-interactively using an answer file. Passwords can be supplied as pre-hashed
shadow strings (`$6$...`) or plain strings. Passwords and passphrases are **never logged in cleartext**.

### Sample Answer File (`toren-answer.yaml` / properties)

```yaml
disk: /dev/sda
mode: alongside # "alongside" (dual-boot) or "wipe" (clean)
filesystem: btrfs # "btrfs" or "ext4"
encryption: yes # "yes" or "no"
luks_password: SuperSecureLuksPass123!
hostname: toren-station
user: toren
password_hash: $6$rounds=4096$saltsalt$fakehashvalueforunattended123
timezone: UTC
locale: en_US.UTF-8
keyboard: us # an XKB layout name (us, gb, de, fr, in, jp, ...)
```

`keyboard` is the layout the desktop uses (XKB). The installer writes it to the user's desktop
settings and translates the few the text console names differently (`gb` → `uk`,
`jp` → `jp106`) for `/etc/rc.conf`. `locale` is enabled in `/etc/default/libc-locales` and
generated.

### Executing Unattended Install

```sh
# Dry run to preview the execution plan
toren install --dry-run --config /path/to/toren-answer.yaml

# Execute unattended installation
sudo toren install --config /path/to/toren-answer.yaml
```

---

## 5. What the Installer Sets Up for You

- **Network**: The graphical installer's first page (`shell/installer/Installer.qml`) lists
  Wi-Fi networks and connects with NetworkManager (`nmcli`). The install proceeds with no
  connection.
- **Time zone**: With a connection, that page detects a zone from `ipwho.is` (the same lookup
  the desktop's weather uses for "auto"). The answer file's `timezone` is written to
  `/etc/localtime` and `TIMEZONE` in `/etc/rc.conf` when the zoneinfo file exists.
- **Package mirror**: The installer does not time mirrors, so the copy does not stall. On the
  installed system, the runit service `toren-maintenance` (`system/runit/services/toren-maintenance/run`)
  runs `toren mirror fastest` once a default route exists, retrying every 30 seconds for up to
  60 tries (30 minutes). If `/etc/xbps.d/00-toren-mirror.conf` is already present (`toren mirror set`),
  it is left alone.
- **Initramfs**: Built host-only (`/etc/dracut.conf.d/20-toren-hostonly.conf`): just the
  drivers this machine uses, so it builds and boots faster; kernel updates keep the setting.
  The root disk's driver modules are named explicitly. If no host-only image builds, the
  generic one is made instead.
- **Copying the system**: The live system is copied in parallel, with the largest folders
  (firmware, kernel modules, fonts, icons, translations) shared out across the workers.
- **Timings**: Each step prints how long it took, and the end prints the total, so a slow
  install shows where the time went.

---

## 6. Converting an Existing Void Linux Install (`toren adopt`)

`toren adopt` (`desktop/cmd/toren/adopt.go`) turns an existing Void Linux glibc x86_64 system
into a Toren session in place. It does not repartition and it does not replace the kernel.
It writes `/usr/share/wayland-sessions/toren.desktop` (`Name=Toren`, `DesktopNames=ASURA:Hyprland`)
and `/usr/share/xdg-desktop-portal/asura-portals.conf`, then runs `apply-repo.sh` when that
script is at `/usr/share/toren/installation/apply-repo.sh` or at `installation/apply-repo.sh`
in the current directory.

### Commands

```sh
# 1. Preflight (Void, glibc, x86_64, >= 5120 MiB free, xbps-install). Changes nothing.
toren adopt --check          # --plan is the same check; --json prints the report

# 2. Adopt (backup under /etc/toren/adopt/backup/<timestamp>/)
sudo toren adopt

# 3. Verify the files recorded in state.json are still present
toren adopt --verify         # --json prints the same result

# 4. Report leftover display-manager directories. Removes nothing.
toren adopt --prune

# 5. Roll back from the backup (alias: --rollback)
sudo toren adopt --undo
```

### Adoption Guardrails

- **Distribution Check**: Void Linux only. `/etc/os-release` must contain `ID=void`, `ID="void"`,
  `ID_LIKE=void`, or `ID_LIKE="void"`.
- **Architecture Check**: `x86_64` (`runtime.GOARCH == amd64`).
- **C Library Check**: Musl (`ld-musl*` under `/lib` or `/usr/lib`) is refused. Anything else is
  treated as glibc.
- **Disk space**: At least 5120 MiB free on `/`.
- **Package manager**: `xbps-install` must be on `PATH`.
- **Reversibility**: Copies existing files into `/etc/toren/adopt/backup/<timestamp>/` and writes
  `restore.sh` there before it creates the session files. `/etc/toren/adopt/state.json` is written
  when adoption finishes. `sudo toren adopt --undo` removes the files it created
  (`/usr/share/wayland-sessions/toren.desktop` and
  `/usr/share/xdg-desktop-portal/asura-portals.conf`), copies the backed-up files back, and
  deletes `state.json`. `restore.sh` in that backup directory does the same rollback without
  the `toren` binary. `--prune` only prints whichever of `/etc/gdm`, `/etc/lightdm`, and
  `/usr/share/xsessions` exist.

---

## Fast Offline Install Pipeline

`installation/build-iso-void.sh` prepares a few artifacts. `installation/toren-installer.sh` copies the live system with parallel workers and does not download packages during the copy.

- **Pre-built Btrfs image (ISO build only)**: When the ISO build runs as root with a loop device, `btrfs`, `zstd`, and `rsync`, it stages `/usr/share/toren/rootfs.btrfs.zst` (subvolumes `@`, `@home`, `@snapshots`) and `SHA256SUM`. The installer does not format the target by streaming that image. It always copies the live root with `deploy_rootfs_fast()` (parallel `cp`, then `rsync` if that copy fails).
- **Initramfs reuse**: `initramfs_has_crypt_btrfs()` skips a synchronous `dracut --force --hostonly` when `/etc/toren/initramfs-crypt-btrfs` is present or the image already contains cryptsetup and btrfs. It leaves `/var/lib/toren/maintenance/hostonly-initramfs-pending` so `toren-maintenance` builds a host-only image after the first boot. If no image can be reused or built host-only, the installer drops the host-only dracut drop-in and builds a generic initramfs.
- **Bootloader**: `grub-install` runs to completion, then `grub-mkconfig`. They are not overlapped. UEFI uses `--target=x86_64-efi --bootloader-id=Toren`. BIOS uses `--target=i386-pc` on the target disk.
- **Console Quick-Install (`toren.console=1`)**: The ISO GRUB entry `Toren Linux (Console Quick-Install)` appends `toren.console=1`. On tty1 the live `/etc/profile.d/toren-autologin.sh` runs `exec sudo -n toren install` and does not start Hyprland or Quickshell.
