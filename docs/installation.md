# Installation, Dual-Boot & Adoption Guide

This document covers all three installation paths in Toren Linux, unattended deployments,
and converting existing Void Linux systems via `toren adopt`.

---

## 1. Installation Paths Overview

Toren Linux supports three distinct ways to get the desktop running:

| Path                              | Command                       | Use Case                                       | Disk Changes                                                       |
| --------------------------------- | ----------------------------- | ---------------------------------------------- | ------------------------------------------------------------------ |
| **Clean Install**                 | `toren install`               | Dedicated drive or new machine                 | Erases disk, creates GPT/ESP, Btrfs subvolumes                     |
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
4. **Windows Fast Startup / Dirty NTFS Guard**: All NTFS partitions are checked. If Windows Fast
   Startup or hibernation left the volume dirty, the installer refuses to proceed to prevent
   filesystem corruption, guiding the user to perform a clean shutdown in Windows.
5. **ESP Preservation**: The existing EFI System Partition is found by its GPT type
   (`c12a7328-…`, the first FAT partition only when no type says so) and preserved. It is
   **never** formatted with `mkfs.vfat`.
6. **Room for Toren**: Toren needs 20 GiB. It uses the largest free gap of at least that, or
   makes one by shrinking a partition (below). New partitions, `TorenRoot` (and `TOREN_BOOT`
   if encrypted), are told apart by comparing the partition list before and after.
7. **Other systems in the boot menu**: The systems on the disk are found with `os-prober` from
   the live session before anything changes, listed in the review, and
   `GRUB_DISABLE_OS_PROBER=false` is set. If `grub-mkconfig`, running inside the new system,
   misses a Windows install, the installer adds its chainload entry to `/boot/grub/custom.cfg`,
   which GRUB reads at boot. The boot menu waits 5 seconds instead of 3.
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

- **Network**: The graphical installer's first page lists Wi-Fi networks and connects through
  NetworkManager. Toren installs without a connection; with one, the next two happen too.
- **Time zone**: Detected from the network (the same `ipwho.is` lookup the desktop's weather
  uses for "auto"), shown as detected, and changeable on the Hub's time zone map or by name.
- **Package mirror**: The installer times the Void mirrors (`toren mirror fastest`) and keeps
  the quickest. If it was offline, or no mirror answered in time, `toren-maintenance` does it
  once the installed system is online, retrying every 30 seconds for up to 30 minutes. A
  mirror set with `toren mirror set` is never replaced.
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

`toren adopt` installs the Toren desktop shell, portal graph, and services in-place onto an
existing Void Linux glibc x86_64 system without reinstalling, repartitioning, or touching the kernel.

### Commands

```sh
# 1. Preflight check (inspects Void, glibc, x86_64, disk space >= 5GB)
toren adopt --check

# 2. Execute adoption (atomic backup to /etc/toren/adopt/backup/<timestamp>/)
sudo toren adopt

# 3. Verify deployed session registrations and integrity
toren adopt --verify

# 4. Check for obsolete or conflicting display managers
toren adopt --prune

# 5. Full rollback (byte-for-byte undo using self-contained restore.sh)
sudo toren adopt --undo
```

### Adoption Guardrails

- **Distribution Check**: Strictly requires Void Linux (`/etc/os-release` `ID=void`).
- **Architecture Check**: Strictly requires `x86_64`.
- **C Library Check**: Strictly requires `glibc`. Musl installations are refused.
- **Reversibility**: Generates `/etc/toren/adopt/backup/<timestamp>/restore.sh` and `/etc/toren/adopt/state.json`.
  Running `toren adopt --undo` restores all replaced files byte-for-byte and unregisters Toren session components.
