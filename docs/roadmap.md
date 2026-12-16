# Roadmap

Milestones in order. Each one is bootable or testable on its own — a milestone that runs
on a developer machine is finished — and none of them depends on work that has not landed.
The order is deliberate: hardware reach comes early because it decides whether Toren is
usable by anyone but its author.

The product today is the Toren session on the Void Linux Live ISO (M4): the installer is
`toren install`, and `toren update` snapshots `~/.config` to git and creates a Btrfs root
snapshot before updating packages.

---

## M1 — Foundations

_Status: complete in `main`._

Repository scaffold, licensing, the design system, and the architecture record.
Documentation only, no working code. The point of doing this first is that every later
decision has somewhere to be written down.

- [x] Repo layout, `.gitignore`, and the placeholder trees — `docs/journal/`, `installation/`,
      `tests/`
- [x] `LICENSE` (GPL-3.0), `LICENSING.md` covering the three-way split
- [x] `agents/agents.md` — the agent contract and design system
- [x] `CONTRIBUTING.md`, `CODE_OF_CONDUCT.md`, `SECURITY.md`, the `.github/` issue forms and
      pull request template, and the markdown gate
- [x] `docs/architecture.md` — decisions, rationale, rejected options
- [x] `docs/adopting-toren.md`, `docs/hardware-detection.md` and `docs/session.md` — the
      adoption path, the detection subsystem and the session chain, all decided before any of them
      is written as code
- [x] `system/hardware/` — support tiers, the profile schema and an annotated example profile
- [x] `system/kernel/fleet.yaml` and `system/packages-void.yaml` — the pinned kernel fleet and the
      reviewed package manifest, GNOME exclusions included

## M2 — The `toren` control tool

_Status: complete. The exit criterion is met — `toren update` lays down a base and an
overlay, a user edit survives the next update, and `toren rollback` restores the previous
revision._

The first working code. Go, because the tools must be static binaries that start instantly.

- [x] `toren update` / `rollback` / `materialize` / `reset` / `doctor` — the command surface
      `docs/architecture.md` defines
- [x] `toren status` — current revision, resolved profile and overlay state at a glance. New in
      this milestone; the command table in `docs/architecture.md` has no row for it yet
- [x] The overlay model: base in `/usr/share/toren/`, user overlay in `~/.config/toren/user_edits/`
- [x] A git snapshot of `~/.config` before every update
- [x] A Btrfs root snapshot before every update (`desktop/cmd/toren/update.go`:
      `createBtrfsSnapshot()` runs during `toren update`)

The invariant the whole model rests on is that a user's override wins at its mirrored path and
no update can clobber it. That means the user's content is _written_ to
`~/.config/toren/<path>`, not left to be shadowed from `user_edits/` — applications read the
mirrored path and know nothing of the overlay directory, so a model that skipped writing it
would resolve the edit in the one place nothing reads.

Exit criterion: on a stock image of the base layer, `toren update` lays down a base and an
overlay, a user edit survives the next update, and `toren rollback` restores the previous
revision. **The last two hold and are tested; the first has not been run against a real image.**

## M3 — Hardware detection

_Status: the detection, matching, redaction, report and profile-lint libraries are written and
tested, and `toren hardware report|match|lint-profiles|capture` reaches all of them. The
report has run on a real laptop for the first time, and it refused to emit: two DMI
attributes that real machines carry and the captured fixture trees do not were
unclassified, so the sweep could not tell the report's own `board_vendor` from an
unread `chassis_vendor` and refused the report as a leak. That is the class of fault a
fixture tree cannot hold, and it is fixed. The machine's candidate profile now comes out
of the report, with the two things detection cannot decide — the kernel flavour and the
display mux — left for a human._

The subsystem that decides whether Toren works on someone else's laptop.

- [x] Detection: DMI, PCI, USB, ACPI, EDID, device tree, network chips, GPU topology
- [x] Every reader takes a filesystem root, enforced by an AST test, so a captured machine is a
      fixture and the subsystem is testable without a hardware lab
- [x] Profile matching with a defined tie-break when several match, and a reported conflict
      when the tie-break cannot decide
- [x] Report redaction, two layers: the reader allowlist and a sweep that refuses to emit
- [x] `toren hardware report` — text, JSON and the candidate profile shape, swept before it is
      emitted; `--raw` refuses under CI
- [x] `toren hardware report --profile` — render a candidate profile, schema-shaped and
      token-free, with no kernel patch pin and no firmware file
- [x] `toren hardware match` — report tier and the profile that matched, plus the candidates
      that matched and lost. Also new in this milestone; `docs/architecture.md` names only `report`
- [x] `toren hardware lint-profiles` — every rule in "what a profile must not contain",
      plus the database-wide overlap check that catches the profile pair which becomes a
      conflict once a third arrives
- [x] `toren hardware capture` — write a machine's sysfs tree as a fixture, filtered through an
      allowlist of what the readers consume, so a committed fixture cannot carry a serial

The whole milestone is now reachable from one binary, and `probe → report → lint` closes: a
profile generated from a captured machine passes the linter that checks it.

The device tree is in the list because DMI alone caps the whole architecture. An ARM laptop
answers in a device tree and not in SMBIOS, so a probe set without it could never claim one and
every ARM machine would be tier 3 permanently — a ceiling on support rather than a limitation of
it. Its identity is projected onto the same match-key fields rather than a second vocabulary, so
a profile is written once and works whichever architecture answers.

Exit criterion: detection correctly identifies GPU, WiFi, audio codec and storage on a real
x86 laptop _and_ a real ARM laptop, and produces a candidate profile that a human can read and
confirm.

## M4 — Bootable ISO & Guided Installer

_Status: complete in `dev-unstable`. The Void Linux Live ISO builder (`installation/build-iso-void.sh`) compiles and generates bootable hybrid UEFI/BIOS ISOs in CI (`toren-os-void-beta-001.iso`). The live ISO features automated tty1 login directly into the Wayland session with Hyprland and Quickshell, seat management via seatd, user-level runit supervision, and the guided desktop installer (`toren install` / `toren-installer.desktop`)._

- [x] `installation/build-iso-void.sh` — Void Linux live ISO builder via `void-mklive`, package extraction from `system/packages-void.yaml`, user autologin (`agetty-tty1`), and user group membership (`_seatd`, `video`, `audio`, `input`)
- [x] `installation/build-iso-void_test.sh` — validation suite asserting required packages, runit services, and postsetup hooks
- [x] `installation/toren-installer.sh` — guided disk partitioner, rootfs installer, fstab generator, and GRUB EFI bootloader config
- [x] Fast offline install pipeline: optional pre-built `rootfs.btrfs.zst` block-image deploy (`zstd -dc` + `btrfstune -u` + `btrfs filesystem resize max`), background page-cache pre-warming & Argon2id calibration, pre-built `crypt`+`btrfs` initramfs reuse, parallel `grub-install`, and `toren.console=1` quick-install boot mode
- [x] Full-disk encryption (LUKS2 + argon2id) in `installation/toren-installer.sh` with dedicated `/boot` partition, dracut crypt module, Plymouth password prompt integration, and encrypted-boot tty1 autologin into the Wayland session
- [x] `desktop/cmd/toren/install.go` and `session/applications/toren-installer.desktop` — CLI and desktop entry launcher for the installer
- [x] `packaging/xbps/build-repo.sh` and `.github/workflows/xbps-repo.yml` — automated XBPS binary package creation via `xbps-create` and repository indexing via `xbps-rindex`
- [x] CI automation in `.github/workflows/ci.yml` producing verified ISO artifacts and sha256 checksums
- [x] Hybrid GPU management: `toren gpu`, `system/helpers/prime-run`, and `toren power` for NVIDIA RTX 3050 D3cold power management
- [x] Daily-driver services ([`docs/system-services.md`](system-services.md)): clock sync (`chrony`), a default inbound firewall (`nftables`, `system/nftables/nftables.conf`), removable-media mounting (`udisks2`), firmware updates (`fwupd`) and printing (`cups`), installed and enabled on the live ISO and on installed systems
- [x] Installer end to end in CI (`installation/ci/installer-e2e.sh`, the `installer-e2e` job): install the freshly built ISO onto a disk image, verify crypttab, fstab and GRUB for LUKS2, then boot both plain and encrypted installs in QEMU to runit stage 2 with the encrypted passphrase supplied over serial
- [x] ~~Zed updates~~: Zed was removed from the ISO (Neovim is the default editor), so there is nothing to carry. Was: the ISO installs Zed's prebuilt release (`ZED_VERSION` in `build-iso-void.sh`) into `/usr/lib/zed`. Void has no Zed package, `toren update` does not touch it, and Zed's own updater cannot write to `/usr/lib/zed`, so an install keeps the Zed it shipped with. Repackage the release as an XBPS package in Toren's repository, so `toren update` carries new versions
- [x] The Quickshell desktop ships as `shell-desktop/` and is the default shell (`org.toren.shell desktop-shell`): byte-identical to its pin, Lua dispatches rewritten for Hyprland 0.49, and every Toren keybinding answered by `shell-desktop/toren/TorenBridge.qml`. Toren's own shell runs only when chosen; it is never switched to automatically. See `shell-desktop/toren/README.md`
- [x] The desktop's colours follow the wallpaper (matugen, Toren's template config), the dock is on at first login, and Super+W / Super+Shift+W open the wallpaper picker. `toren update` applies a pulled `dev-unstable` through `installation/apply-repo.sh`, which `apply-repo_test.sh` keeps equal to the ISO build
- [x] Hyprland version: the ISO and machines install Hyprland 0.57 from Toren's stack repository (`Toren-Linux/void-packages`, published after it parses Toren's `hyprland.lua`), with the Lua configuration; the third-party 0.49 packages are gone ([`docs/package-repo.md`](package-repo.md#two-repositories))
- [ ] Secure Boot — not supported yet; the ISO and installed systems boot only with Secure Boot disabled (see [`docs/system-services.md`](system-services.md#secure-boot))

Exit criterion: an Toren ISO boots on a clean machine into the live Wayland desktop session with functional display, audio, and network, and the guided installer can partition a drive and lay down a bootable system image.

## M5 — Session and portals

_Status: the session is now wired end to end in source and packaged — entry
point, the runit user services, the greetd configuration (packaged and installed
by the installer, or by the command `toren greeter enable` prints) and all six
registrations, with `toren doctor` asserting that every registration is
installed and that every service points at a binary that exists. Encrypted
installs hand off from the disk unlock prompt to the user's Wayland session
through greetd's `[initial_session]`, where the shell lock surface owns subsequent locking (hyprlock fallback)._

Before any shell work, because it validates the base-layer bet.

- [x] `toren-session` — a `/bin/sh` entry point that sets the session
      environment, imports it into dbus activation, and `exec`s Hyprland
- [x] `toren.desktop` — the session registration, with `DesktopNames=ASURA` so
      the portal dispatcher derives the right configuration file name
- [x] `asura-portals.conf` (`session/asura-portals.conf`, packaged to
      `/usr/share/xdg-desktop-portal/asura-portals.conf`) — the backend preference,
      with `GlobalShortcuts` deliberately absent and `Secret` served by
      `xdg-desktop-portal-lxqt`
- [x] The Secret portal, which was the worst gap in the project: every Flatpak
      that stores a password had nowhere to store one. `toren doctor` reads each
      named backend's `.portal` file, so an interface pointed at a backend that
      cannot serve it is reported rather than sitting there looking handled
- [x] The Camera portal, which looked like a missing backend and was not. No
      backend implements `org.freedesktop.portal.Camera` — but the interface is
      implemented by `xdg-desktop-portal` itself, and it asks an **Access** backend
      for consent before opening a device. Access was un-named, so it fell to
      `[default] use=hyprland`, and Hyprland does not implement it. Naming
      `Access` → `gtk` is the whole fix
- [x] Portal resolution, and the `toren doctor` assertion that the
      configuration is actually being read
- [x] The runit user services (`system/runit/user-services/`) — each is a
      `run` script naming the daemon it starts
- [x] The greetd configuration — shipped (`session/greetd/config.toml`,
      packaged to `/usr/share/toren/session/greetd/config.toml`). It sets
      `vt = 7`, the `default_session` command
      `/usr/share/toren/session/toren-greeter`, the `_greeter` user, and the
      `greetd` PAM service. A package never installs it to
      `/etc/greetd/config.toml` on its own: `toren greeter enable` checks the
      daemon, surface and wrapper are present and prints the `sudo install`
      command that copies it there, and the installer
      (`installation/toren-installer.sh`) installs it, the sudoers drop-in and
      the runit link. The surface itself is an M6 item; see
      [`docs/greeter.md`](greeter.md).
- [x] The Toren login screen verified inside real greetd and kiosk Weston — a
      clean installation from the CI-built ISO boots to the form, signs in,
      starts Hyprland and the desktop shell, logs out back to the form, signs
      in again, and reboots to it; a wrong password reports itself and leaves
      the next attempt usable (see [`docs/greeter.md`](greeter.md))
- [ ] The login screen on a second monitor — every screen shows the form and
      keyboard focus lands on whichever Weston activates
- [x] All six registrations packaged, every one on the sanctioned list in
      [architecture.md](architecture.md), each a pointer to content under
      `/usr/share/toren/`
- [x] `toren doctor` asserts every registration is installed and every service's
      `run` script names an existing binary — the packaging faults that are silent
      in both the package build and the login
- [x] The screenshot toolchain: `grim` and `slurp` in `system/packages-void.yaml`,
      `hyprpicker` from the Hyprland stack (`packaging/xbps/build-stack.sh`).
      The portal backend shells out to them, so without them it does not create the
      Screenshot portal at all and a screenshot keybinding produces nothing
- [x] Verified under a screenshot round trip — both the granted path (the dispatcher returns a real PNG) and the consent path (the GTK access dialog appears; Allow stores the permission, Deny is remembered silently in the permission store under app id "") — raw guest serial output in the Stage 4 verification run
- [ ] Verified under screen sharing, camera access, the GTK file chooser and a secret round-trip — none of which can be done without a display
- [x] Encrypted boot authentication flows directly into the user session without a passwordless sudo rule; the shell lock surface handles session locking, with hyprlock as fallback

M6 owns the shell. The `quickshell` runit service reads
`/usr/share/toren/shell` with `quickshell -p`.

**The portal assertion is the point of this milestone.** `xdg-desktop-portal`
derives its per-desktop configuration file name from `XDG_CURRENT_DESKTOP`,
lower-cased. A session that does not declare itself correctly finds no
`asura-portals.conf`, falls back to the system `portals.conf`, and quietly uses
whatever that names — on a machine adopted from GNOME, a dispatcher activating a
backend that is not installed. Nothing is printed and nothing fails. The symptom
is a file chooser that is wrong, reported as "Toren's file chooser is broken"
rather than as a session identity problem, and `toren doctor` now names it.

Two details in that resolution are pinned by tests because both look like
non-issues and neither is:

- **`XDG_CURRENT_DESKTOP=ASURA` and `XDG_SESSION_DESKTOP=toren` are different
  strings.** The dispatcher lower-cases the first to derive the file name, so the
  capitalisation is load-bearing. A session that swaps them still resolves a
  filename — just the wrong one.
- **Lower-casing means `asura` finds the same file `ASURA` does.** The
  configuration is read either way, and the identity is still wrong. The report
  says so rather than passing on the strength of the file being found. (A value
  of `toren` would derive `toren-portals.conf`, which is not shipped at all.)

The Secret limitation is reported as a **notice, not a problem**, and `toren
doctor` exits 0 on a healthy machine despite it. A gap the user has no lever on
is not a misconfiguration, and a doctor that fails for one teaches users to
ignore its exit code.

## M6 — The shell

_Status: the shell's source exists — the schema, the entry point, the widget
catalogue, the notification server and the settings bridge — and it is packaged.
Quickshell is no longer source-only: it is in `system/packages-void.yaml` and
the Hyprland stack the live ISO installs, and the default desktop is
`shell-desktop/` (see M4). What is still unproven is narrower than it was: per
[`docs/greeter.md`](greeter.md) a clean installation now boots to the real form
under kiosk Weston, signs in to Hyprland and the desktop shell, logs out back to
the form, and reboots to it; a second monitor is the remaining check. The
encrypted QEMU installer E2E verifies the boot path through runit stage 2 before
the shell owns the Wayland session._

- [x] `toren-greeter` (`session/toren-greeter`), which starts a kiosk Weston
  (`shell=kiosk-shell.so` in a generated `weston.ini`) hosting Toren's
  Quickshell login surface. greetd's `default_session` points at it, so the
  login screen cannot be enabled without it. M6 owns it because it is a
  Quickshell surface like everything else on the desktop. See
  [`docs/greeter.md`](greeter.md).
- [x] `org.toren.shell` and `org.toren.desktop`, the schemas the shell reads
      (`shell/org.toren.shell.gschema.xml`, `shell/org.toren.desktop.gschema.xml`).
      The keys adoption imports into — `wallpaper-path`, `wallpaper-path-dark` —
      keep the names and types [adopting-toren.md](adopting-toren.md) already uses;
      the same two schemas also carry `desktop-shell` and the idle keys
- [x] The Toren "do everything" menu (`toren menu`, `SUPER ALT, Space`), built directly into the launcher as a native mode coordinating apps, keybindings cheatsheet, styling, settings deep-links, package management, updates, screenshots, and session controls. Documented in [`docs/menu.md`](menu.md).
- [x] The bar, the dock, the launcher and the popover surfaces, taken from a
      vendored upstream component at a pinned commit and re-themed, rather than
      written from nothing. Since the port the running shell draws ported
      components for these, adapted in place (see [`NOTICE.md`](../NOTICE.md))
- [x] The widget catalogue, Toren's own, driven by `org.toren.shell`
- [x] The ported tree itself. There is no `shell/vendor/vendor.sh` verify
      script in the tree today; provenance for the ports is recorded in
      [`NOTICE.md`](../NOTICE.md), and `shell-desktop/toren/README.md` treats
      `shell-desktop/` as Toren's own code to change directly
- [x] The monochrome re-theme, carried into the vendored components by three
      overlay files at upstream's own paths — the palette bridge, the settings bridge
      and the shell's own state — with no vendored file modified
- [x] `toren config set` as the only writer of those schemas; the shell's look in
      `shell.json` has its own, the `toren-shell` daemon
- [x] `toren doctor` checks the shell's source: the widget catalogue naming a
      file that is not there, a surface reading a property the settings wrapper does
      not declare, a `schemaId` with no schema file, a path outside the boundary, an
      import outside the closed module list
- [x] Popovers — one at a time, tracked by a single `currentPopover` rather than
      three booleans, so opening the third cannot leave two orphaned surfaces with
      no keybinding that closes them
- [x] Quick settings and the status area
- [x] The icon font: `font-awesome` (4.7, no dependencies) for the status set. Every glyph is declared in `Icons.qml` as a `\uXXXX` escape and checked to be inside its font's real range — which caught that the first draft used U+F8FF and U+F8C0, neither of which is a Font Awesome 4.7 glyph
- [ ] The vendored components' own icon names. Upstream names its icons the
      Material Symbols way and asks for a font the base layer does not carry, and
      Font Awesome 4.7 is a codepoint font with no ligatures — so those names resolve
      to nothing until they are mapped onto the codepoints the archive's font has.
      The map is the missing piece, and it belongs in the bridge
- [x] `toren-greeter` — the kiosk Weston wrapper, which is the part that can be
      tested without a display, plus the checks in `session/greeter_test.sh`
      that run it against stubbed weston and modetest
- [x] The login surface itself — `session/greeter/shell.qml` and
      `session/greeter/Main.qml`, packaged to `/usr/share/toren/greeter` and
      logging in by speaking greetd's IPC protocol (`toren greeter ipc` frames
      it, PAM authenticates). It ships in the package but nothing installs the
      configuration that enables it except `toren greeter enable` (manual, by
      design) or the installer
- [x] The login surface verified in the real greeter: a clean install from the
      CI-built ISO signs in through greetd under kiosk Weston, returns to the
      form on logout, signs in again, and comes back after a reboot; a wrong
      password says so and leaves the next attempt usable. A second monitor is
      the remaining check (see [`docs/greeter.md`](greeter.md))
- [x] The notification server. `org.freedesktop.Notifications` is a
      session-scoped bus name and no daemon in the image holds it, so with the
      shell not running it every application that sends a notification gets an error
      back. Actions are advertised because the popup renders them; body markup is
      not, and the body is `Text.PlainText` to match; persistence is not advertised,
      because there is no notification centre yet and a client that believes it need
      not show its own reminder is a client with no reminder and no history
- [x] Idle policy in `org.toren.desktop` — dim, blank and lock timeouts, each
      independent, 0 meaning never — run by hypridle through the `toren-idle` runit
      service; `Idle.qml` draws the dim scrim
- [x] The lock itself, by `hyprlock` rather than by the shell — since superseded: the
      shell's `WlSessionLock` surface is now the lock, with `hyprlock` as the fallback when
      no shell is running. That earlier choice was a decision,
      not a platform limit: Quickshell here links libpam and has `Quickshell.Services.Pam`.
      `hyprlock` is mature, runs as a process of its own, and is in the archive,
      so rule 2 settles it; every competing locker is now excluded, so the image has exactly one
- [x] The idle screen, as a scrim. It answers the question rather than deferring
      it: the gap between idle and lock is exactly the window where someone walks
      past, so the shell dims what is on screen. It does not blank the display and
      does not claim to — power saving is the compositor's job, and a shell drawing
      opaque black would make the screen look off while the panel drew at full power
- [x] The wallpaper. It existed because adoption imports into
      `org.toren.shell/wallpaper-path` and no GNOME shell exists to draw it; a
      setting an import writes and nothing draws is an import that succeeds and does
      nothing
- [x] The launcher, which until now had a `refresh()` that set its model to an
      empty list and showed nothing. Empty `launcher-apps` means every launchable
      application, which is the correct default rather than a fallback

## M7 — Toren Hub

_Status: the settings catalogue and the page registry exist, and the invariant
between them is checked by `toren doctor` rather than asserted. The Hub's window
is a ported Hub (a grouped rail, a global search and a page per area of the
desktop), drawn with the shell's own component kit, and the settings catalogue is its
**Toren** group; `toren-hubd` is its data plane for the compositor and the machine._

- `toren config` — `list`, `get`, `set`, `reset`, `pages`. Values are validated
  against the key's type, range and enum _before_ the write, because a value that
  is well-formed GVariant and outside a declared range is accepted by GSettings,
  committed to dconf, and then read by the shell, which does something nobody
  asked for
- A typed catalogue of all 7 keys in the two shipped schemas
      (`shell/org.toren.shell.gschema.xml`, `shell/org.toren.desktop.gschema.xml`),
      read from the shipped `.gschema.xml`
  rather than from `gschemas.compiled` — the compiled file answers "what is this
  set to", and the tool needs "what is this, and what will it accept"
- The page registry, and the check that **every setting has a page and every page
  has a command**, in both directions. A key with no page is a setting only a
  command line can change; a page with no command is a control the user can see
  and use that either does nothing or writes dconf behind the tool's back
- [x] The Hub window, drawn in Quickshell (QML) — one UI toolkit and one design
      system on the desktop, not two. It draws pages it did not write: `toren config
export` hands it the navigation, the keys, their types, their permitted values,
      their ranges and their current values
- [x] The Hub's chrome built from the shell's component kit — its navigation rail, its content
      page, its grouped rows and its text — with the window's own code at the shell's
      root rather than in a configuration root of its own, because the kit's files reach
      each other through imports that only resolve from there. A change to the kit's look
      reaches the settings window and the desktop shell together, which is what one design
      system means in practice
- [x] Every control writes through `toren config set`, never through GSettings,
      so every write to dconf on this desktop passes the same validation the tool
      does. A control writing dconf itself could put 999999 in a bar height that
      declares a maximum of 96
- [x] A third invariant: every setting type has a control, and every control is
      used by some setting. A type with no control is a page that renders the row and
      leaves it unchangeable — which reads as a broken Hub rather than a missing
      widget

## M8 — Repository and release

_Status: the control package builds and the XBPS repository is indexed and signed
by `packaging/xbps/build-repo.sh` (`xbps-rindex --sign` / `--sign-pkg`, gated on
`XBPS_SIGNING_KEY`, `--signedby "Toren Linux"`). Machines trust the key in
`system/xbps-keys/` (applied to `/var/db/xbps/keys` by `installation/apply-repo.sh`),
and the `xbps-repo` workflow publishes only when the signing key is set — an
unsigned repository is never published. `tests/xbps-repo-e2e.sh` verifies
`toren update` end to end against a local signed repository._

- [x] The `toren` package, built reproducibly: `SOURCE_DATE_EPOCH` pinned, `-trimpath`, mtimes
      and modes normalized. Two builds are byte-identical, which is checked rather than asserted
- [x] XBPS repository indexed and signed with `xbps-rindex`
      (`packaging/xbps/build-repo.sh`)
- [ ] The other packages the stack names — `toren-terminal` and the session and portal
      packages. Everything built so far ships in the one `toren` package, and `toren-shell`
      and `toren-hub` are a binary and a launcher inside it, not packages of their own
- [x] `toren update` verified end to end against a local signed repository
      (`tests/xbps-repo-e2e.sh`); publishing to GitHub Pages awaits the
      `XBPS_SIGNING_KEY` secret and Pages deployment
- [x] Release pipeline: pushing a `v*` tag runs `.github/workflows/release.yml`, which builds the ISO with the same steps as CI (`.github/actions/build-iso`), boot-tests it in QEMU (strict), writes `SHA256SUMS`, signs it with minisign when `MINISIGN_SECRET_KEY` is set, and publishes a GitHub Release (`-alpha`/`-beta`/`-rc` tags as pre-releases)
- [ ] First tagged release (`v0.1.0-beta.1`) published, with the install steps in `README.md` checked end to end on real hardware

The boundary check exists because a package that quietly gains a file another package owns is
a fork of that package, and that cost arrives at the next rebase as a conflict nobody remembers
the origin of.

## M9 — Adoption (Legacy — Ubuntu/APT design)

_Status: the eleven-check preflight below is the legacy Ubuntu/APT design in
[`adopting-toren.md`](adopting-toren.md). The shipped `toren adopt`
(`desktop/cmd/toren/adopt.go`) is a separate Void/glibc implementation: its
preflight checks architecture, Void Linux, glibc (not musl), at least 5 GB free
and `xbps-install`, and it does implement execute, `--verify`, `--undo` and
`--prune` (covered by `TestAdoptLifecycleExecuteVerifyUndo`). It has still not
been run against a real machine that was about to be switched._

**Note:** This milestone documents the Ubuntu/APT-based adoption design. A Void/XBPS-based
adoption would follow the same principles but with different package manager commands and
no GDM dependency (Toren uses greetd). The design in [`adopting-toren.md`](adopting-toren.md)
is preserved for reference.

Switching an existing GNOME desktop on the base layer over to the Toren shell, in place,
without reinstalling and without touching the user's data. Designed in
[`adopting-toren.md`](adopting-toren.md).

This is also the project's growth path: it is how someone decides whether they want Toren
before they commit to installing it. That is worth more than a landing page.

- [x] `toren adopt --check` — preflight. Reports what would change and changes nothing, needs
      no root, and is safe to run as often as the user likes
- [x] Eleven checks, each with its own fail condition: base release, desktop session, display
      manager, GNOME version, GPU and driver, composite support, portal availability, disk space,
      XBPS health, third-party extensions, boot chain
- [x] Blockers separated from report-only warnings, with three distinct exit codes so the same
      command is usable from a script
- [x] `--json`, which is how `toren adopt` re-runs the preflight as its own step zero rather
      than reimplementing any of it
- [x] The never-write promises encoded as data, so a test can assert against them instead of a
      comment being trusted
- [x] The adoption state file, written atomically and versioned. `--undo`, `toren doctor`
      and every failure path read it, and a truncated one read as empty is a state file that
      makes undo do nothing and report success
- [x] The adoption plan, derived from the machine rather than a fixed script. A registration
      already byte-identical to its source is not a step, because writing it again is a change
      that changes nothing and makes "what adoption did" a worse record
- [x] The undo script, generated from the same plan and written _before_ the first write, so
      it exists even if adoption dies half way through. A plain file rather than a subcommand,
      because the moment it is needed there may be no working desktop to run one from
- [x] `toren adopt` — execute (`desktop/cmd/toren/adopt.go`, `runAdoptExecute`:
      preflight, timestamped backup under `/etc/toren/adopt/backup/`, a generated
      restore script written before the first write, session and portal
      registrations, and a state record at `/etc/toren/adopt/state.json`). This is
      the shipped Void/glibc path, not the eleven-check legacy design above
- [x] A GNOME audit in the manifest verifier, in three parts: nothing GNOME in the
      `packages:` list, the metapackages that would pull a desktop in _transitively_ excluded,
      and no GNOME tool invoked anywhere in the tree. `gnome-keyring` is allowed and named
      with its reason; its transitive closure was verified by hand — 199 packages, no desktop
      component among them. `gsettings` is deliberately not treated as a GNOME tool: it is
      GLib's, it reads the same dconf the shell reads, and it is the interface GLib documents
- [x] `toren adopt --verify`, `--prune`, `--undo` (`runAdoptVerify`,
      `runAdoptPrune`, `runAdoptUndo` in `desktop/cmd/toren/adopt.go`)

Two decisions in the preflight are worth recording because they are counterintuitive.

**The GPU check never blocks.** Refusing adoption for a GPU this project does not recognise
would put a ceiling on reach at exactly the hardware the project exists to support, and adoption
installs no driver. So an unusual GPU is a warning naming it, and a blocker only appears when
the _portal backends cannot be installed_ — the one future-facing check that genuinely blocks,
because a desktop whose file choosers and screen sharing silently do not work is not a desktop.

**An xbps lock file is a warning, not a blocker.** A lock file existing is normal;
xbps creates one per operation. What cannot be established without `fuser` is _who_
holds it, so the honest answer is a warning that says so. A half-configured package is a
blocker — running xbps in that state is unsafe.

## M10 — Agent layer

The resident OS agent: a local knowledge vault, an index over the machine, and a dashboard.
Distro-independent by construction.

---

## M11 — Theming, sidebar, switching, plugins, rollback, agent, installer

_Recorded 2026-10-19, from a comparison against the project the shell was inspired
by. This is a scope decision, not a feature list discovered by reading someone
else's codebase._

**What is deliberately not being copied.** The project this shell was inspired by is an
Arch distribution whose desktop runs on Hyprland or niri, and whose base is rolling.
Toren keeps its Void Linux base layer and its single Hyprland compositor, and the
reasons are already recorded: the base layer is what gives the project its hardware
reach, and a second compositor is a second session to keep tested rather than a
feature. Those two are settled and are not revisited here.

**What is not taken from the vendored upstream.** Vendoring a component is not taking
all of it. The upstream is a complete desktop configuration, and most of that
configuration is not Toren's desktop: its Material theme loader and the palette
derivation behind it, its AI assistant, its booru image service, its weather
service, its Google Cloud translation and vision services, its JSON settings store,
and its Hyprland Lua configuration are all either in the tree or upstream of it, and
none of them is part of Toren. The reason they are not removed is structural rather
than diplomatic: dropping a file from a vendored tree is an edit to it, and an edit to
it is the one thing a vendored tree does not allow. So the rule is that a component
that is present and unused is inert, and a component that is absent is a diff against
upstream that has to be re-applied at every re-vendor. Carrying it and not starting
it is the answer.

**What is being taken**, in the order it is worth doing:

- [x] **Vendored upstream components.** The shell's surfaces are a vendored
      open-source Quickshell configuration, held byte-identical to a pinned upstream
      commit and re-themed rather than forked. The decision is a trade, and the trade is
      recorded rather than implied: Toren gives up writing a bar, a dock and a
      launcher from nothing, and takes on a dependency it does not control, pinned to a
      commit it has to re-vendor and re-check when upstream moves. What makes the trade
      worth taking is the byte-identical rule. The tree is upstream's; every change is a
      configuration value, an overlay or a patch; and the shell's design system reaches
      the components through three overlay files at upstream's own paths, so the desktop
      looks like Toren's without a vendored file being edited. The cost is stated
      rather than discovered: a re-vendor is a re-theme event, because the bridges are a
      contract that no linter checks. Adoptions are one surface at a time, and the first
      is the region selector's text recognition: a rectangle or a circle drawn on the
      screen, the words inside it read with `tesseract-ocr` and copied to the clipboard,
      on Super+Shift+T. Upstream's entry point registers an IPC handler and a shortcut
      for each of its five actions; Toren's overlay registers none of them and reaches
      the one action through the shell's own IPC bridge, because a chord registered
      inside a vendored file is a chord the keybinding catalogue does not know. The
      selector's drawing options — what a selection snaps to, the aim lines, the stroke
      and the padding — are schema keys behind a Hub page, and the actions Toren does
      not reach yet are not registered: an entry point for a missing command is a
      control that runs nothing.
- [x] **The monochrome re-theme.** Strict monochrome is now the whole desktop's rule
      and not only the shell's own surfaces. The vendored components are monochrome by
      configuration and not by exception: a token bridge answers upstream's Material
      property names with Toren's greys, and the handful of colours upstream hard-codes
      in its own files are a patch to make rather than an exception to grant. The
      wallpaper palette is namespaced and kept as the record of what the wallpaper would
      have said rather than as something the desktop draws with. The decision recorded
      here is the hard one: a component that cannot be made monochrome without being
      patched is a finding against vendoring it, not a reason to grant it an exception.
      An exception for one component is how a desktop ends up with two design systems,
      one of which is a coincidence.
- [x] **The shell daemon.** `toren-shell daemon` (run by the `torend` runit service) replaces the
      shell's two-second poll of `toren state` with a subscription to a streaming Go daemon
      speaking `toren-shell/1` over a Unix socket. The decision is where the parsing lives: it
      stays in Go, where it is tested against real captured output of tools that do not
      behave, and the shell reads a frame rather than interpreting a tool's output
      itself. `toren state` survives as a CLI of its own, so a terminal, a script and
      anything that is not Quickshell keep a way in; it probes its tools through
      `desktop/internal/desktopstate`, which the daemon, a port of the prior project's, does not use.
- [x] **Theming.** A wallpaper that recolours the desktop, with no matugen on the machine:
      `toren theme generate` makes the scheme and `toren theme render` fills the app
      templates, both in Go (`desktop/internal/theme`). The daemon runs them on every wallpaper
      change and writes `colors.json` and `tones.json` under `$XDG_CACHE_HOME/toren/`, and the
      shell reads them, so picking a wallpaper repaints the system and nothing restarts. The
      default scheme is `scheme-monochrome`: the wallpaper drives tone and not hue, unless a
      person picks a coloured scheme. See [`theming.md`](theming.md)
- [x] **The sidebar.** A slide-in panel for audio, network, bluetooth, display
      and media, on the right edge. Quick settings are a popover; this is the surface
      that belongs to the edge rather than to a keybinding. `toren state` probes all
      five tools in Go and emits JSON, and the sidebar QML (in the default desktop,
      `shell-desktop/modules/ii/sidebarRight/`) is a renderer that never
      interprets a tool's output itself — the same contract the Hub has. That split is
      the whole design: wpctl reporting `Volume: 1.53`, nmcli escaping the colons in a
      network hardware address, and bluetoothctl exiting 0 while printing an error are five parsers
      that would have had no tests in QML, so they are in Go with fixtures taken from
      real captured output. Nothing fails on absent hardware; a section with no
      adapter is hidden rather than shown as an error. The state comes from `torend`
      over its socket rather than from a two-second poll of the CLI, and a closed
      panel costs nothing because the daemon decides when to push. It opens through
      `togglePopover("sidebar")`, alongside the launcher and quick settings, and it
      now has a keybinding: Super+N runs `toren ipc call toren togglePopover sidebar`
      (`session/hyprland/binds.lua`, `session/binds.json`)
- [x] **Notifications in the sidebar.** The default desktop's right sidebar center
      is the notification list
      (`shell-desktop/modules/ii/sidebarRight/notifications/NotificationList.qml`),
      mounted by `CenterWidgetGroup` from `SidebarRightContent.qml`
- [x] **Window switching.** A most-recently-used switcher over Hyprland, on
      Alt+Tab (Super+Tab opens the workspace overview instead). `toren windows`
      reads
      `hyprctl -j clients`, drops unmapped and scratchpad windows, and sorts by
      `focusHistoryID` — which is _inverted_ from what it looks like: Hyprland's
      history vector is oldest-first and the id is `size - index - 1`, so **lower is
      more recent** and zero is the window you are already in. Sorting descending,
      the obvious thing, is least-recently-used. That is the whole feature, so it is
      sorted in Go with tests rather than in QML. Also gotcha-shaped and worth
      writing down: scratchpad workspaces are `-99..-2`, so `id < 0` is _wrong_ — it
      also catches name-based normal workspaces, which start at -1337
- [x] **The binds.** The compositor configuration is in the repository now
      (`session/hyprland/`, Lua for Hyprland 0.57 — `hyprland.lua`, `binds.lua` —
      with hyprlang `.conf` equivalents alongside). Alt+Tab advances the switcher
      and its release, a `bindr`, closes it; Alt+Shift+Tab walks back; Super+Tab opens the
      workspace overview and Super+Alt+Tab steps its desktops. The first version put the
      switcher on Super+Tab and closed it with `bindl`, which is Hyprland's _locked_ flag and
      not release, so the card flashed for about 50 ms (`journal/2026-10-23.md`)
- [x] **Plugins.** A mechanism for shell plugins, and the thing that makes desktop
      widgets addable by anyone: `toren plugin`, the plugin runtime in `shell/plugins/` and
      the `qs.PluginKit` kit. See [`plugins.md`](plugins.md)
- [x] **Rollback.** Btrfs snapshots around every update. `toren update` creates
      a Btrfs root snapshot (`.snapshots/pre-update-<timestamp>`) before updating
      packages, and `toren rollback --system` lists and restores them.
- [ ] **The agent.** M10: a local knowledge vault, an index over the machine, and
      a dashboard. The daemon, the vault and the dashboard are built as Toren Agent
      (`toren-agent`, off until the user switches it on; [`agent.md`](agent.md)), but no
      engine ships, so this stays open until one is wired to its `engine.command` seam
- [x] **The installer.** Done in M4: `installation/toren-installer.sh`, launched
      by `toren install` (`desktop/cmd/toren/install.go`) and the
      `toren-installer.desktop` entry, with CI end-to-end coverage in
      `installation/ci/installer-e2e.sh`

## Later, unsequenced

- A package index for the shell's plugins (the plugin mechanism itself is built)
- `toren benchmark` so performance regressions are visible rather than anecdotal
- A second base release, once hardware profiles justify it
