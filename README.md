<p align="center">
  <img src="public/toren-logo.svg" alt="Toren Linux" width="180">
</p>

# Toren Linux

<p align="center">
  <img src="public/toren-logo-on-dark.svg" alt="" width="96">
</p>

**untouchable · dominating**

_Ten_ is heaven, the highest point of the sky. An toren is that same point. The
mark and the name say one thing, and they say it about the architecture as much as the
project: this is the top of the stack, and it sits above everything it is built on.

Nothing reaches up to touch it. That is the standard the project holds itself to, and it is
why the base layer is treated as substrate and never as identity — see
[the base-layer boundary](docs/architecture.md#the-base-layer-boundary).

Toren is a Linux distribution. Its **primary base layer** is Void Linux x86_64 (glibc). Everything above
that line is Toren's own — its compositor configuration, its shell drawn in Quickshell, its
control tools, its hardware matrix, its updater, and its supervised session daemons.

Toren is not a Void spin. Void supplies the minimalist, lightning-fast substrate and nothing else. Toren is the
distribution; Void Linux is what Toren is built on top of.

> **Status: Beta.** Live bootable ISO images (`toren-linux-<version>-x86_64.iso`, published on the [Releases](https://github.com/mohitjoer/Toren-Linux/releases) page) build cleanly in CI and run a fully functional live environment with automated Wayland desktop login. The guided desktop installer (`toren install` / `toren-installer.desktop`) partitions disks, installs rootfs, and configures GRUB.

---

## Install

Toren is in beta. Install it on a machine you can afford to wipe, and back up anything you
care about first.

### What you need

|           |                                                                                                                                                  |
| --------- | ------------------------------------------------------------------------------------------------------------------------------------------------ |
| CPU       | 64-bit x86 (x86_64), Intel or AMD                                                                                                                |
| Memory    | 2 GB practical, 4 GB or more recommended. 1 GB boots the live installer and an idle desktop, with little room left. Measured figures are under [System Requirements & Idle Compute Usage](#system-requirements--idle-compute-usage). |
| Storage   | A disk for Toren. A 12 GB disk completed an unencrypted Btrfs install (about 4.3 GiB used). Alongside another system needs 20 GiB of contiguous free space on a UEFI disk. 32 GB or more is recommended for updates and snapshots. A clean install erases the disk you pick. |
| Firmware  | UEFI or legacy BIOS. **Secure Boot must be turned off** in the firmware settings; it is [not supported yet](docs/system-services.md#secure-boot) |
| USB stick | 4 GB or larger, for the installer image                                                                                                          |
| Network   | Optional for the install, needed for updates                                                                                                     |

Check your laptop in the [hardware compatibility matrix](docs/hardware.md) first. Machines without a
profile get conservative defaults (support tier 3) and may need manual fixes.

### 1. Download

Get these files from the latest release on the
[Releases page](https://github.com/mohitjoer/Toren-Linux/releases):

- `toren-linux-<version>-x86_64.iso`: the installer image
- `SHA256SUMS`: its checksum
- `SHA256SUMS.sig`: a minisign signature of the checksums, when the release is signed

### 2. Verify the download

In the folder holding both files:

```console
$ sha256sum -c SHA256SUMS
toren-linux-<version>-x86_64.iso: OK
```

Anything other than `OK` means the download is corrupt or has been tampered with. Download it
again, and don't write it to a USB stick.

If the release includes `SHA256SUMS.sig`, also check the signature with
[minisign](https://jedisct1.github.io/minisign/) and the project's public key, as published
on the release page:

```bash
minisign -Vm SHA256SUMS -x SHA256SUMS.sig -P <public key>
```

### 3. Write the image to a USB stick

Any of these work:

- **Linux, `dd`.** Find the stick with `lsblk` and be certain it is the right device: `dd`
  overwrites whatever you point it at.

  ```bash
  sudo dd if=toren-linux-<version>-x86_64.iso of=/dev/sdX bs=4M status=progress oflag=sync
  ```

- **[Ventoy](https://www.ventoy.net/)**: copy the ISO onto a Ventoy stick and pick it from
  Ventoy's menu.
- **[Fedora Media Writer](https://github.com/FedoraQt/MediaWriter)** (Windows and Linux):
  choose "Select .iso file" and pick the Toren ISO.

### 4. Boot the live session

1. Turn off Secure Boot in the firmware settings.
2. Boot from the USB stick (usually F12, F11, F8 or Esc at power-on opens the boot menu).
3. The live session logs in automatically as `toren` and starts the desktop. Nothing is
   written to your disk yet, so check that display, audio, Wi-Fi and the keyboard work.

### 5. Install

Open **Install Toren Linux** from the launcher. That entry is
`session/applications/toren-installer.desktop`, and it runs `toren-installer-ui`, the Quickshell
window in `shell/installer/`. The window asks for Wi-Fi, language, keyboard and time zone (the
time zone is filled in when you are online), then the disk, whether to erase it or install
alongside another system, the filesystem (Btrfs with snapshots, or ext4), full-disk encryption
(LUKS2, on by default), and your user account and hostname. Review the summary and choose
**Install Now**. The window writes an answer file and runs `installation/toren-installer.sh`.

The same installer from a terminal:

```bash
toren install
```

The text installer starts at the target disk, then the filesystem, LUKS2, the user and the
hostname. It shows a summary and waits until you type `YES` before it changes the disk.
`toren install --dry-run` prints the plan and does not touch the disk. Language, keyboard and
time zone on this path come from an answer file (`toren install --config FILE`).

To keep Windows or another system, choose **Install alongside** in the window, or run
`toren install --alongside`. Boot the USB stick in UEFI mode for this. Legacy BIOS can do a
clean install (GRUB `i386-pc`) and refuses alongside. Toren uses free space, or shrinks a
partition you pick with a slider, and adds the other systems to its boot menu. Back up first;
see
[the installation guide](docs/installation.md#3-dual-boot-next-to-windows--other-os---alongside).

When it finishes, reboot and remove the USB stick. If you chose encryption, you'll be asked for
the disk passphrase at boot.

After installing, `toren hardware report --profile` produces a profile of your machine that you
can [contribute](CONTRIBUTING.md), so the next person with the same laptop gets a verified setup.

---

## System Requirements & Idle Compute Usage

Measured in a VirtualBox guest (VMSVGA, 128 MB video memory, 1280×800) from the live ISO and from one unencrypted UEFI Btrfs install. The idle CPU figures are a ceiling for a quiet desktop of this image: a VM spends extra time drawing into a virtual display.

|                         | Minimum tested                                                                                          | Practical minimum                                              | Recommended                                                                                  |
| ----------------------- | ------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------- | -------------------------------------------------------------------------------------------- |
| Architecture            | x86_64                                                                                                  | x86_64                                                         | x86_64                                                                                       |
| CPU                     | 1 vCPU reached the login greeter. Desktop login on 1 vCPU was not tested.                              | 2 cores                                                        | 2 or more cores                                                                              |
| RAM, live ISO           | 1 GB. The graphical installer came up, with heavy swap use.                                            | 2 GB                                                           | 4 GB                                                                                         |
| RAM, installed desktop  | 1 GB reaches an idle Hyprland session. That is an idle floor, with no room to open a browser.          | 2 GB, swap unused                                              | 4 GB or more                                                                                 |
| Storage                 | 12 GB GPT disk, Btrfs, unencrypted. The install used about 4.3 GiB. Nothing smaller was tested.        | 20 GiB contiguous free on a UEFI disk, for an alongside install | 32 GB or more, so updates and Btrfs snapshots fit                                            |
| Graphics                | VMSVGA, 128 MB video memory, 3D acceleration off, still reached Hyprland. Less video memory was not tested. | VMSVGA, or a Mesa Intel or AMD GPU, at 128 MB video memory | 3D acceleration on in a VM. On bare metal, Intel or AMD through Mesa                         |
| Firmware                | Legacy BIOS booted the live ISO. A BIOS-mode install was not run in this test.                         | UEFI for an installed system                                   | UEFI. Alongside installs require UEFI                                                        |

### Idle compute usage

On the 4 GB, 2 vCPU install with 3D acceleration on:

- **Before login** (measured on the earlier SDDM greeter; the greetd screen has not been measured yet): about 470 MB of RAM used, no swap, and about 90–92% of the CPU idle.
- **Logged-in Hyprland and Quickshell**, after the desktop had settled: about 878 MB of RAM used, no swap, and **93–95% of the CPU idle**. With 3D acceleration off, Hyprland's own CPU rose from 0.8% to 6.7%, and the machine stayed about 94–98% idle.

---

## What Toren is

Most Linux desktops are a distribution's defaults plus whatever you can find. Toren is a
single coherent opinion: a curated package set, one design language applied everywhere, a
hardware profile for your specific machine, and an updater that can roll back.

| Layer            | Choice                                                                                                                                                                                    |
| ---------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Base layer       | Void Linux x86_64 (glibc) — the substrate only                                                                                                                                            |
| Init System      | runit (system daemons) + user-level runit supervisor (`toren-user-services`)                                                                                                              |
| Seat Management  | seatd (`LIBSEAT_BACKEND=seatd`) / elogind                                                                                                                                                 |
| Compositor       | Hyprland (Wayland)                                                                                                                                                                        |
| Desktop shell    | Quickshell (QML). The default desktop is `shell-desktop/` (bar, dock, launcher, overview, control centre). `shell/` is the optional Toren shell, plus Hub, Store, the installer window and other Quickshell surfaces. Toren builds the Quickshell engine and ships that binary unmodified (LGPL-3.0-only) |
| Control tools    | Go, under `desktop/cmd/`: `toren`, `toren-sysd` (root daemon at `/run/toren/sysd.sock`), `toren-userd` (session daemon), `toren-shell`, `toren-hubd`, `toren-agent`, `toren-store`, `toren-wallpaper`, and `tpm` (`tpm` forwards to `toren pkg`) |
| Settings store   | GSettings schemas + dconf, one writer per setting                                                                                                                                         |
| GPU & Power      | `toren gpu` (PCI inspection, hybrid/integrated/discrete switch, `toren gpu run` offload) and `prime-run` (`system/helpers/prime-run`); `toren power` (profiles, charge limit, sleep mode, NVIDIA runtime D3cold) |
| Terminal         | Ghostty (shipped default, configured by Toren), with full support for kitty, alacritty, wezterm, foot, konsole, gnome-terminal, and other terminals via `toren-app` |
| User shell       | zsh + starship                                                                                                                                                                            |
| Editor           | Neovim                                                                                                                                                                                    |
| Boot chain       | GRUB: `x86_64-efi` on UEFI, `i386-pc` on legacy BIOS (`installation/toren-installer.sh`)                                                                                                  |
| Installer        | `toren install` / `toren-installer.desktop` guided system installer                                                                                                                       |
| Desktop services | pipewire + wireplumber, tlp, NetworkManager, seatd                                                                                                                                        |
| Portals          | `xdg-desktop-portal-hyprland` + `-gtk`, and `-lxqt` for Secret interface                                                                                                                  |
| Package manager  | XBPS, with first-party repository `toren-xbps-repo`, plus `tpm` package manager frontend                                                                                                  |
| Software Store   | [Toren Store](https://github.com/Toren-Linux/toren-store) — Graphical showroom window & Rust data plane (`toren-store`), multi-provider XBPS/plugin/theme catalogue                         |
| Login & lock     | [Toren Lock](https://github.com/Toren-Linux/toren-lock) — the default lock screen: a static-wallpaper Quickshell surface, vendored at `session/toren-lock/`, also used by the login screen             |
| Resource Monitor | `btop` — Real-time telemetry, process manager & task manager with Toren adaptive color theming                                                                                            |
| Agent layer      | OpenCode with the Toren skills wired in (`toren-agent`)                                                                                                                                   |

### Why Void Linux is the base layer

Void Linux provides a clean, bloat-free foundation:

1. **glibc x86_64**: Complete binary compatibility with NVIDIA proprietary drivers, Steam, Electron, and modern developer toolchains.
2. **runit init system**: Fast, predictable service supervision, paired with Toren's user-level session supervisor (`session/runit/toren-user-services`).
3. **XBPS package manager**: Fast package installation and native binary package generation (`xbps-create`, `xbps-rindex`).
4. **Hardware reach**: Direct support for hybrid graphics offloading (`prime-run`) and fine-grained power management.

### Its own shell

Toren draws its shell on Hyprland and owns the surfaces a stock desktop used to provide:
notifications, global shortcuts, locking, idle handling, and quick settings. The package
manifest (`system/packages-void.yaml`) excludes `gnome-shell`, `gnome-control-center`,
`mutter`, and `xdg-desktop-portal-gnome`. The session package list includes `gnome-keyring`,
which holds secrets for the desktop. Portals are `xdg-desktop-portal-hyprland`,
`xdg-desktop-portal-gtk`, and `xdg-desktop-portal-lxqt`.

See [`docs/architecture.md`](docs/architecture.md) for the portal arrangement, and
[`agents/gnome-shell-notes.md`](agents/gnome-shell-notes.md) for the archived GNOME Shell notes.

---

## Hardware support

Toren publishes support tiers rather than claiming universal support, because no Linux
distribution supports every laptop. Every machine falls into one of these.

| Tier                        | Meaning                                                                                                                        |
| --------------------------- | ------------------------------------------------------------------------------------------------------------------------------ |
| **1 — Verified**            | Installs, boots, suspend/resume, GPU acceleration, audio and peripherals confirmed by a maintainer.                            |
| **2 — Community confirmed** | Working on a contributor's machine, with a profile submitted. Not independently verified.                                      |
| **3 — Best effort**         | No matching profile. Installs conservative defaults: the `generic` kernel, full firmware bundle. May need manual intervention. |

The `generic` in that row is not prose. It is the same value as `default_for_unknown` in
[`system/kernel/fleet.yaml`](system/kernel/fleet.yaml), which is the authority for which kernel
a machine gets, and where the two disagree that file is right.

The matrix grows through [`system/hardware/`](system/hardware/) — a database of verified
machine profiles in this repository. Nobody can test every laptop, but every user can test
one. A machine that boots successfully emits a candidate profile via `toren hardware report`;
contributors attach it to a pull request; merged profiles ship in the next ISO and are
selected automatically at install time.

This is the single most important mechanism in Toren. It turns an unbounded hardware problem
into a union of working setups that grows without anyone owning a hardware lab.

---

## Repository layout

```
apps/                shipped app configuration (btop, ghostty, gtk, mimeapps, starship, wireplumber, zsh)
desktop/             Go control tools under cmd/: toren, toren-sysd, toren-userd, toren-shell,
                     toren-hubd, toren-agent, toren-store, toren-wallpaper, tpm
system/hardware/     detection, matching, redaction, reports, profiles and tiers
system/kernel/       pinned kernel fleet (fleet.yaml)
installation/        text installer (toren-installer.sh) and ISO builder (build-iso-void.sh)
packaging/           XBPS templates and the binary repo generator (packaging/xbps/)
plugins/             Quickshell widgets shipped with the desktop (sysmon-glance, media-hud)
session/             session startup, Hyprland configs, binds, greetd config and login surface, GRUB snapshot script
shell-desktop/       default Quickshell desktop (bar, dock, overview, launcher)
shell/               optional Toren shell, plus Hub, Store, installer, welcome and other windows
system/              runit services, packages-void.yaml, hardware detection, kernel fleet
migrations/          one-shot scripts toren update runs on machines already installed
docs/                guides, the user manual, roadmap, and architecture records
agents/              the agent contract and the design system
tests/               contract tests and CI suites
public/              branding assets, wallpapers, fonts, and logos
```

The desktop source lives under `desktop/`, never in a directory named after one of the
control tools — a `toren/` directory collides with the built binary of the same name and
silently defeats the repository's own ignore rules.

Design documents, and what each one decides:

| Document                                                   | Decides                                                                                                                                                  |
| ---------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------- |
| [`docs/architecture.md`](docs/architecture.md)             | The stack and the reasoning behind it — settled decisions, rejected options, the base-layer boundary, the portal seam                                    |
| [`docs/hardware.md`](docs/hardware.md)                     | Laptop compatibility matrix: Works, Works with Notes, Partial, and Not Supported. Tiers 1–3 live in `system/hardware/tiers.yaml`                          |
| [`docs/hardware-detection.md`](docs/hardware-detection.md) | The subsystem that decides whether Toren works on someone else's laptop — probes, matching, PII stripping, tier assignment                               |
| [`docs/session.md`](docs/session.md)                       | The boot and login chain — GRUB through runit to Hyprland, the session entry point, what starts in what order, and who owns logout, suspend and shutdown |
| [`docs/menu.md`](docs/menu.md)                             | `toren menu` and Super+Alt+Space. On the default desktop that call opens the overview; the old categorized menu is not shipped there                      |
| [`docs/adopting-toren.md`](docs/adopting-toren.md)         | In-place adoption. The command in the tree is `toren adopt` (`desktop/cmd/toren/adopt.go`) for an existing Void Linux glibc install. A new machine uses the live ISO and `toren install` |

[`docs/roadmap.md`](docs/roadmap.md) orders the work.

Detection is code, and it lives beside its data. `system/hardware/` holds both: the tiers and
profiles the probes resolve against, and the Go that reads them —

```
system/hardware/
  probe/               sysfs readers rooted at one tree (match order: dmi, pci, usb, acpi, edid; also device tree and modules)
  match/               pure resolution: candidates, tie-breaks, conflicts
  redact/              the report redaction policy, two layers
  tiers.yaml           the three support tiers, the authority
  profiles/            the machine database, one YAML per machine
```

It lives there rather than under `desktop/` because every byte of hardware-dependent code is
behind a filesystem root, which is what makes the whole subsystem testable without a hardware
lab: `probe` readers take a root, so a captured directory tree is a machine. `TestNoAbsoluteSysfsPath`
walks the AST of package `probe` and fails on any string literal beginning `/sys` or `/proc`, except the `RootDefault` declaration, so the
property cannot decay into a review comment. `system/hardware/` is its own Go module and depends
on nothing outside the standard library; `desktop/` is a second module that depends on it.

The commands that reach it:

```console
$ toren menu                         # IPC togglePopover menu; the default desktop opens the overview
$ toren install                      # launch the guided disk installer
$ toren hardware report              # this machine, redacted, safe to paste
$ toren hardware report --profile    # a candidate profile to review and submit
$ toren hardware match               # which profile claims this machine, and at what tier
$ toren hardware lint-profiles       # check the database
$ toren hardware capture --out DIR   # write this machine as a test fixture
```

And the overlay model, which is what makes an update safe to automate:

```console
$ toren status          # revision, paths, how much drift
$ toren doctor          # drift, plus whether the portal config is really being read
$ toren materialize     # re-lay the base, clobbering shipped content
$ toren reset PATH      # drop one of your edits back to the base
$ toren update          # snapshot, fetch, re-materialize; your edits survive
$ toren rollback        # re-materialize the previous revision
```

`toren hardware report`, `match` and `capture`, and the overlay commands above, take
`--root DIR`, so that surface runs against a temporary tree or a captured machine as happily
as against the live one. `toren hardware lint-profiles` takes `--profiles DIR` and has no
`--root`. Exit code 3 from `match` means no profile matched, or two profiles tie and disagree
— an answer, not a failure (`desktop/cmd/toren/usage.go`).

The one rule the overlay model exists to keep: **a user's override wins at its mirrored path,
and no update can clobber it.**

A new machine is installed from the live ISO with `toren install`. `toren adopt`
(`desktop/cmd/toren/adopt.go`) adopts an existing Void Linux glibc install in place, and
`toren adopt --undo` reverses it. The design note is
[`docs/adopting-toren.md`](docs/adopting-toren.md); the install paths are in
[`docs/installation.md`](docs/installation.md).

## Branches

| Branch         | Holds                                                                                   |
| -------------- | --------------------------------------------------------------------------------------- |
| `main`         | Documentation. Design, decisions, hardware framework, project rules. Always reviewable. |
| `dev-unstable` | Code. The working implementation, merged forward when a milestone completes.            |

Documentation changes land on `main` directly. Implementation lands on `dev-unstable`. A
milestone is done when its code has merged forward, not when it is written.

`dev-unstable` contains the complete working implementation, including the bootable Void-based Live ISO, the guided installer (`toren install`), hardware detection, and the Quickshell desktop shell. See [`docs/roadmap.md`](docs/roadmap.md) for milestone progress.

---

## Design system

Toren's visual language is monochrome by construction: black, grey and white, with accent
colour never carrying meaning. The rules live in [`agents/agents.md`](agents/agents.md) and
are binding, not advisory:

- Strict monochrome. Traffic lights and destructive/warning/error states are the only
  exceptions, because they carry meaning a grey cannot.
- A 6/7/8/10/12/14/18/22px radius scale, a 4px spacing grid, and two-stop elevation. One
  shadow reads as a flat sticker.
- Dark and light variants declare the same properties in the same order and differ only in
  token values.
- Contrast floor: 4.5:1 for body ink, 3:1 for UI shapes and indicators.
- **Typography hierarchy**: [`docs/architecture.md`](docs/architecture.md) names `Space Grotesk` for display headings, `Inter` for primary UI text (`font-inter` in `system/packages-void.yaml`), and `JetBrainsMono Nerd Font` for monospace. The default desktop config (`shell-desktop/modules/common/Config.qml`) still sets main, title and numbers to Google Sans Flex, expressive text to Space Grotesk, and monospace to JetBrains Mono NF. `shell-desktop/modules/waffle/looks/Looks.qml` sets the UI family to Noto Sans. The font files Toren ships itself are under `public/fonts/` (Space Grotesk and JetBrains Mono Nerd Font).
- **Strict white mark**: `public/toren-logo-on-dark.svg` (`#ffffff`) is exclusively used across all dark UI surfaces; colored or red logos are forbidden to preserve the clean monochrome identity.

Aesthetic character comes from material, shape and rhythm — never from hue.

---

## Contributing

Toren is open source and contributions are the point. **Hardware profiles are the most valuable
contribution and the easiest for a new person to make** — you need one machine and no code.

- [`CONTRIBUTING.md`](CONTRIBUTING.md) — how to contribute, including hardware profiles
- [`CODE_OF_CONDUCT.md`](CODE_OF_CONDUCT.md) — the behaviour expected of everyone
- [`SECURITY.md`](SECURITY.md) — reporting a vulnerability privately
- [`agents/agents.md`](agents/agents.md) — the project rules and the design system

Contributions are made under the Developer Certificate of Origin.

---

## Licence

Toren is free software, but not under one licence, and not entirely free of proprietary code on
disk. Both facts matter, so both are documented:

- Toren's own code and Toren's own repository are **GPL-3.0** and entirely free.
- The shell's **engine** is Quickshell, **LGPL-3.0-only**, shipped unmodified. The desktop
  on top is QML, much of it inherited GPL-3.0 code that Toren maintains as its own (and a
  small Apache-2.0 widget kit); the composed desktop is GPL-3.0. `LICENSING.md` has the
  notices.
- Some laptop hardware needs proprietary firmware. Toren references the base layer's
  `linux-firmware-*` packages rather than redistributing firmware itself, and declares per
  machine what is needed.

[`LICENSING.md`](LICENSING.md) has the full split. [`LICENSE`](LICENSE) is the GNU General
Public License v3.0.
