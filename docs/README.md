# Toren Linux Documentation Index

This directory contains the technical documentation for **Toren Linux**: architecture,
subsystems, developer contracts, the user manual, and operational guides. Paths below are
relative to this directory.

---

## Architecture & System Overview

- [`architecture.md`](architecture.md): Master design document. Core technology choices (Void Linux, Hyprland, Quickshell, runit), layer boundaries, and rejected alternatives.
- [`adopting-toren.md`](adopting-toren.md): In-place adoption design. The command in the tree is `toren adopt` (`desktop/cmd/toren/adopt.go`), which converts an existing Void Linux glibc install. A new machine uses the live ISO and `toren install` ([`installation.md`](installation.md)).
- [`roadmap.md`](roadmap.md): Milestone tracker, deliverables, and release status across development phases.
- [`cli.md`](cli.md): Reference manual for the `toren` control CLI (`desktop/cmd/toren/`).
- [`trouble.md`](trouble.md): Troubleshooting, TTY emergency login, desktop reset, reinstall, and recovery.
- [`packaging.md`](packaging.md): Void Linux XBPS packaging templates under `packaging/xbps/`, repository layout, and build automation.
- [`package-repo.md`](package-repo.md): The signed XBPS repositories a Toren machine installs from, and how `toren` is published.
- [`installation.md`](installation.md): Live ISO (`installation/build-iso-void.sh`), the text installer (`toren install` / `installation/toren-installer.sh`), the graphical installer, alongside installs, and full-disk encryption.
- [`migrations.md`](migrations.md): One-shot scripts in `migrations/` that `toren update` runs once on machines already installed.

---

## Session & System Services

- [`session.md`](session.md): The Wayland session chain, Hyprland startup, environment hand-off, user-level runit supervision, and shutdown flows.
- [`system-services.md`](system-services.md): System-level runit services, seat management (`seatd`), elogind, audio (`pipewire`/`wireplumber`), and daemon architecture.
- [`shell-daemon.md`](shell-daemon.md): `toren-shell daemon` (runit user service `torend`): tray, NetworkManager, power profiles, clipboard, night light, PolicyKit, and the keyring prompter.

---

## Hardware & Power Management

- [`hardware.md`](hardware.md): Laptop family matrix and the support levels Works, Works with Notes, Partial, and Not Supported. Tiers 1–3 are defined in `system/hardware/tiers.yaml`.
- [`hardware-detection.md`](hardware-detection.md): Probe pipeline (DMI, PCI, USB, ACPI, EDID, and device tree), profile schema, redaction, and the machine-matching engine.
- [`hardware-keys.md`](hardware-keys.md): `toren brightness` for the panel, the keyboard backlight, and external monitors (DDC/CI), plus the touchpad key and the charge limit.

---

## Shell, Desktop & Customization

- [`greeter.md`](greeter.md): The login screen — greetd plus a Quickshell surface (`session/greeter`), how it authenticates, and how to turn it on or recover it.
- [`lock.md`](lock.md): The static-wallpaper lock screen and login wallpaper; the desktop shell locks, `hypridle` decides when, and `hyprlock` is the fallback.
- [`launcher.md`](launcher.md): **Super+Space** opens overview search on the default desktop (`shell-desktop/`). There is no separate launcher window there.
- [`menu.md`](menu.md): `toren menu` and **Super+Alt+Space**. On the default desktop that call opens the overview. The categorized menu from `shell/` is not shipped there.
- [`welcome.md`](welcome.md): The welcome tour (`toren-welcome`), pinned screenshots (`toren-pin`), and the reload cover.
- [`theming.md`](theming.md): Wallpaper colour pipeline. `toren theme` in `desktop/internal/theme` writes Material-shaped roles; `shell-desktop/scripts/colors/switchwall.sh` still calls `matugen` when that binary is installed (`system/packages-void.yaml`).
- [`wallpaper.md`](wallpaper.md): Wallpaper daemon `toren-wallpaper` (`desktop/cmd/toren-wallpaper`, runit user service `toren-wallpaper`) and the picker window.
- [`screenshots.md`](screenshots.md): `toren-shot` region and screen capture on Wayland.
- [`i18n.md`](i18n.md): Translation catalogs under `shell/i18n/data/` and how `I18n.tr` resolves them.
- [`plugins.md`](plugins.md): Quickshell UI plugins, manifest validation, and auditing (`toren plugin`).
- [`hyprland-plugins.md`](hyprland-plugins.md): Design notes for Hyprland compositor plugins (`.so`). The page records that Void does not package them and Toren does not ship them yet.

---

## Settings & Standalone Applications

- [`hub-backend.md`](hub-backend.md): `toren-hubd` Settings data plane (`desktop/cmd/toren-hubd`) and the compositor settings it renders.
- [`store.md`](store.md): Toren Software Store: Rust data plane (`desktop/cmd/toren-store`), showroom UI (`shell/store/`), XBPS integration, and polkit privilege escalation.
- [`agent.md`](agent.md): Coding-assistant harness `toren-agent` (`desktop/cmd/toren-agent`), skill suites, and the knowledge vault.

---

## User manual

Short pages for someone at the machine. The command is `toren manual`.

- [`manual/01-welcome.md`](manual/01-welcome.md): First five minutes on the desktop.
- [`manual/02-desktop.md`](manual/02-desktop.md): Bar, dock, control centre, launcher, and overview.
- [`manual/03-apps.md`](manual/03-apps.md): Installing applications from the Store.
- [`manual/04-updates.md`](manual/04-updates.md): `toren update` and rolling back.
- [`manual/05-looks.md`](manual/05-looks.md): Themes and wallpapers (`toren theme`).
- [`manual/06-settings.md`](manual/06-settings.md): Toren Settings and where the desktop config lives.
- [`manual/07-services.md`](manual/07-services.md): Optional services, firmware, and downloads.
- [`manual/08-hardware.md`](manual/08-hardware.md): Hardware report, graphics, and the compatibility matrix.
- [`manual/09-assistant.md`](manual/09-assistant.md): The OpenCode assistant and Toren's skills.
- [`manual/10-trouble.md`](manual/10-trouble.md): Doctor, logs, snapshots, and a broken desktop.

---

## Releases & journal

- [`releases/v0.1.0-beta.1.md`](releases/v0.1.0-beta.1.md): Notes for the 0.1.0-beta.1 release.
- [`journal/README.md`](journal/README.md): How dated investigation notes in this directory are written.
- [`journal/2026-10-23.md`](journal/2026-10-23.md): Notes from bringing the desktop up to the shell baseline.
