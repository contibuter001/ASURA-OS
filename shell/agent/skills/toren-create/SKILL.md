---
name: toren-create
description: >
  Make something new on Toren Linux from a plain request: a desktop app or
  script that shows up in the launcher, a shell plugin (bar/desktop widget or
  desktop piece slot), a named look (theme, colours, wallpaper), a Settings
  page, or a new agent skill. Use this skill whenever the user asks to build,
  make, add or "create me" an app, launcher entry, widget, plugin, theme,
  look, settings page or skill on this machine, even if they do not say "Toren"
  or name the tool. For changing an existing setting instead, use the toren
  skill.
---

# Creating apps, plugins, looks, Settings pages and skills on Toren Linux

Toren replaces everything under `/usr/share/toren/` on each update, so anything
the user creates always lives in their home folder (`~/.local/`, `~/.config/`,
`~/toren-plugins/`, `~/.agents/`) and is scaffolded through Toren's commands.

Pick the right tool first; if a request is ambiguous ("make me a timer"), ask
whether they want a standalone app window, a desktop/bar plugin, or a Settings
page:

| Request | Command / Skill |
| --- | --- |
| Standalone app / script / wrapper in launcher | `toren app new <id>` |
| Shell widget or desktop piece slot (`slot:*`, `panel`, `overlay`) | `toren plugin new <id>` |
| Named look (wallpaper + mode + Material scheme + optional accent) | `toren theme new <name> --from <image>` |
| Custom page in Settings (`Toren Settings` -> **Yours**) | `toren page new <id>` |
| Agent skill (`SKILL.md`) | `skill-creator` skill |

---

## 1. A desktop app (`toren app new`)

- **When to pick it:** Any standalone GUI window (`--lang qml`, using the same
  `Tokens` as Settings), shell script (`--lang sh`), Python tool (`--lang python`),
  or launcher wrapper around an existing binary/command (`--exec CMD`) that
  should appear in the launcher (`Super+Space`).
- **Command:**
  ```sh
  toren app new <id> [--name "Display Name"] [--icon icon-name] [--terminal] \
    [--exec CMD | --lang sh|python|qml] [--force] [--dry-run]
  ```
  Refuses ids that clash with an installed app and never overwrites existing
  files without `--force`. Needs extra packages? Check first, explain, then run
  `toren pkg install NAME`.
- **Where the files land:**
  - Executable starter/wrapper script: `~/.local/bin/<id>` (mode `0755`, with shebang)
  - Desktop entry (`Exec=` with full path): `~/.local/share/applications/<id>.desktop`
  - For `--lang qml`: Quickshell entry at `~/.local/share/toren/apps/<id>/shell.qml`
  - Tracking record (so `remove` deletes only created files): `~/.local/state/toren/apps/<id>.json`
- **Check the result:**
  - Run `~/.local/bin/<id>` directly, or confirm `toren apps` lists `<id>` in JSON.
- **Undo it:**
  ```sh
  toren app remove <id>
  ```
  Deletes only the files recorded by `toren app new` and refreshes
  `update-desktop-database`.

---

## 2. A shell plugin (`toren plugin new`)

- **When to pick it:** A bar mark + panel (`--bar`), desktop widget
  (`--desktop`), frame popout (`--popout`), or a desktop piece replacement for
  one of the slots (`slot:bar`, `slot:background`, `slot:lock`, `slot:launcher`,
  `slot:notifications`, `slot:osd`, `slot:session`, plus additive `panel` and
  `overlay`).
- **What is wired up today vs not yet wired up:**
  - **Wired up today:** `qs.PluginKit` exposes the versioned `1.0` interfaces
    (`SlotBar`, `SlotBackground`, `SlotLock`, `SlotLauncher`, `SlotNotifications`,
    `SlotOsd`, `SlotSession`, `Panel`, `Overlay`) alongside `PluginSurface` /
    `PluginObjectSlot`; `shell-desktop/plugins/` ships 21 built-in desktop-piece
    manifests; `toren plugin` + `toren-plugins-place` + `plugins/discover.sh` +
    Settings **Add-ons** manage enablement, slot selection, and settings in
    `~/.config/toren/plugins.json`. Pass `--with-page` (or `toren page new --for-plugin`)
    to wire a custom Settings page directly to `pluginApi.saveSetting`.
  - **Not wired up yet:** `shell-desktop/shell.qml` still renders `DesktopFamily`
    (`ii`) and `WaffleFamily` directly and does not yet mount custom user QML
    widgets or third-party `slot:*` QML components live on the desktop. Tell the
    user this plainly before they spend time expecting a live bar/desktop widget,
    and offer `toren app new --lang qml` if they want a live window today.
- **Command:**
  ```sh
  toren plugin new <id> [--bar|--desktop|--popout] [--name "Name"] [--with-page] [--dry-run]
  ```
- **Where the files land:**
  - Authoring repo: `$(xdg-user-dir DOCUMENTS)/toren-plugins/<id>/` (fallback
    `~/toren-plugins/<id>/`), git-initialised with `AGENTS.md`, `manifest.json`,
    `service/Main.qml`, `content/Widget.qml`, optional `content/Panel.qml`, and
    with `--with-page`, `hub/Page.qml`, `hub/schema.js`, `hub/manifest.json`.
  - Installed copy: `~/.local/share/toren/plugins/<id>/` (and bundled `hub/`
    page into `~/.local/share/toren/hub/pages/`).
- **Check the result:**
  ```sh
  toren plugin audit <dir>
  toren plugin install <dir> --bar --yes
  toren plugin list
  ```
  Read `AGENTS.md` in the scaffolded folder before editing QML (only `QtQuick*`,
  `Quickshell*`, and `qs.PluginKit` under `service/`/`content/`).
- **Undo it:**
  ```sh
  toren plugin remove <id>
  ```

---

## 3. A look (`toren theme new`)

- **When to pick it:** Switching or creating a desktop look — wallpaper, light/dark
  mode, Material colour scheme (`scheme-tonal-spot`, `scheme-monochrome`,
  `scheme-content`, `scheme-expressive`, `scheme-fidelity`, `scheme-fruit-salad`,
  `scheme-neutral`, `scheme-rainbow`), and optional fixed `#RRGGBB` accent.
- **Command:**
  ```sh
  toren theme new <name> --from <image> [--mode dark|light] [--scheme S] \
    [--accent #RRGGBB] [--title "Title"] [--dry-run]
  ```
  Never edit `/usr/share/toren/shell-desktop/toren/themes.json` or `/usr/share/toren/backgrounds/`.
  To apply an existing look: `toren theme set <name>`.
- **Where the files land:**
  - Look metadata & copied wallpaper image: `~/.config/toren/themes/<name>/theme.json`
    and `~/.config/toren/themes/<name>/<image>` (if `<name>` clashes with a shipped
    look, the user look wins).
- **Check the result:**
  - `toren theme list` shows the merged catalogue (marking user looks `(yours)`).
  - `toren theme set <name>` applies the look; Settings -> **Desktop** -> **Look**
    lists it under **Named looks** with **Apply** and **Remove** buttons.
  - Share or back up looks with `toren theme export <name> <file.tar.gz>` and
    `toren theme import <file.tar.gz>`.
- **Undo it:**
  ```sh
  toren theme remove <name>
  ```
  (Refuses shipped looks; removes user looks only. Also available as **Remove**
  in Settings -> **Desktop** -> **Look**.)

---

## 4. A Settings page (`toren page new`)

- **When to pick it:** Adding a dedicated page inside `Toren Settings` (under the
  **Yours** sidebar group), either standalone or bound to a plugin's settings via
  `--for-plugin <plugin-id>`.
- **Command:**
  ```sh
  toren page new <id> [--title "Title"] [--icon material-icon] \
    [--for-plugin <plugin-id>] [--dry-run]
  ```
  Refuses ids that shadow built-in Settings sections (`desktop-shell`, `global`,
  `displays`, `addons`, etc.).
- **Where the files land:**
  - `~/.local/share/toren/hub/pages/<id>/` (`Page.qml`, `schema.js`, `manifest.json`
    with `id`, `title`, `icon`, `group`, `keywords`, and optional `forPlugin`).
  - Settings passes only `qs.Ui` controls (`SettingCard`, `SettingRow`, `Btn`,
    `Seg`, `Toggle`/`Sw`, `Step`, `Slid`, `Field`, …) and `Tokens`. Broken or
    un-audited pages display an error card instead of a blank window.
- **Check the result:**
  ```sh
  toren page audit <id>     # enforces qs.Ui/QtQuick/Quickshell imports, no sudo, declared commands only
  toren page list
  ```
  Open `Toren Settings` (`toren-shell hub open <id>`) and verify it under **Yours**
  and via global search.
- **Undo it:**
  ```sh
  toren page remove <id>
  ```

---

## 5. An agent skill (`skill-creator`)

- **When to pick it:** Reusable instructions, domain rules, or workflows for
  coding agents (`SKILL.md` + optional scripts/references).
- **Command / workflow:** Follow the `skill-creator` skill (interview, draft
  `SKILL.md`, test on real prompts, tighten trigger description).
- **Where the files land:** `~/.agents/skills/<name>/SKILL.md` (read by every
  agent) or the tool's own skill dir (such as `~/.config/opencode/skills/<name>/`),
  never `/usr/share/toren/`.
- **Check the result:** Open a fresh agent session or verify `toren-agent status`
  and prompt against the trigger description.
- **Undo it:** Remove the `~/.agents/skills/<name>/` folder.
