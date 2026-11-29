# Licensing in Toren Linux

Toren Linux is not licensed under a single licence, and it would be misleading to say that it is.
Toren Linux is a distribution: it ships its own code, plus software from its base layer, plus
firmware that is not entirely free. This document explains the split so the obligations are
clear before you build on Toren. For policy regarding use of the project's name, brand, and logos, see [TRADEMARKS.md](TRADEMARKS.md).

## Summary

| What                                                    | Licence                                                      | Where it is recorded                                                                                         |
| ------------------------------------------------------- | ------------------------------------------------------------ | ------------------------------------------------------------------------------------------------------------ |
| Toren's own code                                        | GPL-3.0                                                      | [`LICENSE`](LICENSE)                                                                                         |
| The base layer and every Void Linux package             | whatever each package declares                               | `/usr/share/doc/<pkg>/copyright` on an installed system                                                      |
| The shell's engine, built by Toren                      | LGPL-3.0-only                                                | the built package's own copyright file; see below                                                            |
| The desktops' inherited code                            | GPL-3.0-only and Apache-2.0, by part                         | `shell/vendor/COPYING`, `shell/vendor/LICENSE.apache-2.0`; see "Code Toren inherited" below                  |
| Firmware blobs                                          | mixed: most free, some proprietary, each separately licensed | per-package copyright files; see below                                                                       |
| Hardware profiles in `system/hardware/profiles/`        | GPL-3.0 by convention, but data is data                      | the profile's own `license:` field                                                                           |

The shell is two things, and the table is where the two are kept apart. The **engine** is
Quickshell: an LGPL-3.0-only binary, built by Toren and shipped unmodified. The **surfaces**
are the bar, the dock, the launcher, the popouts and the widgets, and a good part of them is
code Toren inherited under GPL-3.0. The composed shell is therefore **GPL-3.0**. Any
sentence of the form "the shell is LGPL" is true of the engine and false of the shell, and
this document is written so that a reader cannot take it to mean the whole thing.

## Toren's own code

Everything authored for Toren is GPL-3.0. This is deliberate: the base is GPL, GPL-3.0 is
what every serious Linux distribution uses, and it guarantees that anyone receiving Toren can
modify and redistribute the parts that are Toren's own, forever.

Contributions are made under the Developer Certificate of Origin. Commit sign-off makes the
licence unambiguous and is the only contribution requirement.

### "GPL-3.0" and "GPL-3.0-or-later" are not the same grant

`release/mkdeb/copyright` says **GPL-3.0-or-later**, and the summary table above says
**GPL-3.0**. One of them is wrong, and the difference is not cosmetic: "or later" is a grant
that lets a recipient relicense the work under a later version of the GPL, and a bare
"GPL-3.0" is not.

The position is **GPL-3.0**, and it is the position the root `LICENSE` already takes: that
file is the canonical, unmodified GNU GPL v3 text, and the tree's own sources carry no
per-file header that grants a later version.

The `release/mkdeb/copyright` file is also **not what the build installs**.
`release/build-debs.sh` copies the root `LICENSE` into
`/usr/share/doc/<pkg>/copyright` instead, so the copyright file on an installed system
says GPL-3.0 and matches this document. The discrepancy is therefore between a dead file
and the position, not between two shipped things.

Reconciling it is a change in `release/`, and it is deliberately left to whoever owns that
tree: either delete the unused file, or bring it into line at GPL-3.0. Leaving it as it is
means the repository says two things about its own licence, and the thing it says in the
place nobody reads is the one that is wrong.

### Historical code

This repository was formerly `zeo-widgets`, a collection of GNOME Shell extensions. That
code remains in the Git history before the project became ASURA OS (now Toren Linux) and is not part of Toren. It
was GPL-3.0 and it stays GPL-3.0 in history — relicensing history is not possible and is not
attempted.

Toren replaces GNOME Shell with Hyprland and a Quickshell-drawn shell, so GNOME Shell
extensions are not a Toren extension mechanism. The GNOME Shell internals those extensions
depended on are archived in [`agents/gnome-shell-notes.md`](agents/gnome-shell-notes.md) as
reference material only.

## The base layer and its packages

Void Linux supplies Toren's base layer. Its packages are individually licensed — mostly GPL-family,
some LGPL, some Apache-2.0, some BSD, some public domain — and each ships its own copyright
file. Toren neither relicenses nor overrides them, and by policy never modifies them in place.

Redistributing Toren means redistributing that base layer, so the per-package licences apply.
This is not optional legal fine print; it is the most common way a distribution goes wrong.

## The shell's engine is LGPL, and the binary is shipped unmodified

Toren builds Quickshell, because no component of the base layer carries it. Quickshell is
**LGPL-3.0-only** — it has been, in every release from the first, and this document
previously said MIT, which was wrong.

That sentence is about the **engine**, and only about the engine. The surfaces the engine
draws are a separate matter with a separate answer, and they are set out in
[code Toren inherited](#code-toren-inherited): the composed shell is GPL-3.0, because a
good part of the surfaces is inherited code under GPL-3.0. Anyone reading
this section as a statement about the whole shell has read it wrongly, which is why the
section is titled with the word "engine" in it.

The obligation under LGPL-3 is short, and Toren's build satisfies it:

- The binary is shipped **unmodified**. Toren does not patch Quickshell, does not link its
  own code into it, and does not distribute it as source it has modified. The shell talks to
  it over a socket and a command line, which is what a separate program does.
- The package carries Quickshell's own copyright file and a copy of the LGPL-3 text, so
  anyone receiving it can read the licence and the source-offer terms that come with it.
  The LGPL text is in the base layer at `/usr/share/common-licenses/LGPL-3`.
- Anyone who wants to modify Quickshell can, under the LGPL's own terms, and can have the
  modifications removed by replacing the package. Nothing Toren ships prevents that.

The practical consequence for a rebase: a base layer that gains a `quickshell` package ends
this exception, the way the base layer's own `quickshell` package already does in the
releases after 26.04. The manifest's `toren_built:` key is the thing that notices, and
that is the point of it.

**One thing this section used to get wrong.** It said that the shell was the only thing in
the stack Toren compiles for itself, and that "there is no vendored blob". The first half
is still true — Quickshell is still the only binary Toren builds. The second half is not:
much of the shell's source is inherited code. It is GPL-3.0, and it is described in
[code Toren inherited](#code-toren-inherited).

## Code Toren inherited

Most of Toren's two Quickshell desktops began as a fork of another Quickshell configuration
and is now Toren's own code, maintained and changed here directly; nothing is pulled from
upstream any more. Forking does not change the licence, so this is the notice the licences
require. It is the one place the original authors are named.

| Code                                                                                                          | Copyright and origin                                                                                                                       | Licence      | Licence text                     |
| ------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------ | ------------ | -------------------------------- |
| `shell-desktop/` (except `toren/`), `shell/modules/`, `shell/services/`                                       | Copyright (C) the [end-4/dots-hyprland](https://github.com/end-4/dots-hyprland) contributors; modified by Toren Linux since November 2026 | GPL-3.0-only | `shell/vendor/COPYING`           |
| `shell-desktop/modules/common/widgets/shapes/`, `shell/modules/common/widgets/shapes/`                        | Copyright the [end-4/rounded-polygon-qmljs](https://github.com/end-4/rounded-polygon-qmljs) contributors; unmodified                      | Apache-2.0   | `shell/vendor/LICENSE.apache-2.0` |

What this means in practice:

- The whole of each desktop is distributed under the GPL-3.0 (§5(c)), and its corresponding
  source is this repository (§6(d)): Toren publishes it beside its packages.
- The GPL-3.0 text travels with the code (§4): `shell/vendor/COPYING`, and the same text in
  `shell-desktop/toren/COPYING`. The Apache-2.0 text likewise (`LICENSE.apache-2.0`, §4(a));
  the widget kit ships no NOTICE file.
- The table above is the modification notice §5(a) asks for: the code was changed by Toren
  Linux, and from November 2026 it is changed in this repository like the rest of Toren.
- The original interfaces display no Appropriate Legal Notices, so §5(d) does not ask Toren's
  to (the licence's own exception).
- Keep this section, the two licence texts and the copyright lines: removing them would break
  the licences the code is under.

## Firmware is the exception

WiFi adapters, GPUs and many laptops need firmware blobs that are redistributable only as
opaque binaries, under their own licences, frequently with no source available. The base
layer ships them in the `linux-firmware` family: the `linux-firmware` metapackage, the
per-vendor `linux-firmware-<vendor>` packages it pulls in, and `firmware-sof-signed` for the
audio codecs that need signed firmware.

Most of that is free software. Intel WiFi, AMD GPU, much of MediaTek and Atheros firmware is
free. Some of it is not: NVIDIA's GSP firmware, Broadcom's full-FMAC blob, some Realtek NVMe
and WiFi firmware, and several audio codec firmwares are proprietary binaries, and those
laptops have no free driver to fall back on. There is no `non-free-firmware` component to
enable: firmware lives in the packages above, and that split is a property of the archive
rather than of Toren.

Consequences you must accept if you redistribute Toren:

- A Toren Linux ISO is **not** fully free software and must not be presented as though it is. See
  the firmware and free software section of
  [`docs/architecture.md`](docs/architecture.md) for exactly what is and is not free.
- Firmware must be traceable per file. The policy lives with the package manifest in
  [`system/packages-void.yaml`](system/packages-void.yaml), and the packages a given machine needs are
  declared by its profile under `system/hardware/profiles/`. Neither may contain firmware
  files, only firmware package names.
- Toren **references** the base layer's `linux-firmware-*` packages rather than repackaging
  firmware itself. This is deliberate: it keeps Toren's own repository entirely free software,
  and it means Toren never takes on a redistribution it has no right to. Some firmware forbids
  redistribution outright; those must never enter a Toren package.

## Practical guidance

- **Building on Toren.** GPL-3.0 is copyleft. If you distribute a modified Toren you must release
  your modifications under GPL-3.0 too. Linking Toren's code into a closed-source product is
  not permitted.
- **Contributing a hardware profile.** Profiles are configuration data — kernel version,
  package list, firmware set. They are conventionally GPL-3.0 for consistency, but they are
  usually not creative works in the first place.
- **Third-party code.** Code Toren builds as a separate program goes in as a proper package
  under `release/`, with its own licence file. Code taken into this tree as source becomes
  Toren's to maintain, keeps its licence texts and copyright lines, and is listed in
  [code Toren inherited](#code-toren-inherited).

## Licence hygiene in this repository

- `LICENSE` is the canonical, unmodified GNU GPL v3 text. Do not edit it and do not append
  project-specific terms to it.
- Any directory that is independently distributable carries its own `LICENSE` copy.
- Per-directory licence files must match `LICENSE` at the root. If one changes, all change.
  The `licence` workflow enforces it by comparing every tracked file whose path matches
  `(^|/)LICENSE$` against the root file, byte for byte.

### The rule for inherited licence files

Inherited code brings its own licence text, which is not the root licence, so it is never
named `LICENSE` (a file of that name is held to the rule above). It is named after the
licence it carries (`COPYING` for the GPL-3.0 text, `LICENSE.apache-2.0`), and it is kept
verbatim: an edited licence file is a different legal instrument.

