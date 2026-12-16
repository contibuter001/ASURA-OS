---
name: toren-create
description: >
  Make something new on Toren Linux from a plain request: a desktop app or
  script that shows up in the launcher, a shell plugin (a bar or desktop
  widget), a look (theme, colours, wallpaper), or a new agent skill. Use this
  skill whenever the user asks to build, make, add or "create me" an app,
  launcher entry, widget, plugin, theme, colour scheme or skill on this
  machine, even if they do not say "Toren" or name the tool. For changing an
  existing setting instead, use the toren skill.
---

# Creating apps, plugins, looks and skills on Toren Linux

Toren replaces everything under `/usr/share/toren/` on each update, so a new
thing always lives in the user's own folders and is added through Toren's
commands. Build it there, check it, then tell the user how to open it.

Start by asking yourself which of the four the user wants; if it is unclear
("make me a clock"), ask whether they mean an app window or a bar widget,
because they are built differently.

## A desktop app

An app is any program plus a desktop entry, which is what puts it in the
launcher (Super+Space) and the dock.

1. Put the program at `~/.local/bin/<app-id>` and make it executable
   (`chmod +x`). A script needs a shebang line.
2. Write `~/.local/share/applications/<app-id>.desktop`:

   ```ini
   [Desktop Entry]
   Type=Application
   Name=Pomodoro
   Exec=/home/USER/.local/bin/pomodoro
   Icon=alarm
   Categories=Utility;
   Terminal=false
   ```

   Use the full path in `Exec=`, since the launcher does not read the shell's
   PATH. A terminal program needs `Terminal=true`.
3. If `update-desktop-database` exists, run
   `update-desktop-database ~/.local/share/applications`. The launcher then
   lists the app straight away.

An app that needs packages: install them with `toren pkg install NAME` (XBPS,
or Flatpak for an `org.example.Name` id) after saying what you will install.

## A shell plugin (bar or desktop widget)

Plugins run only in Toren's own shell. Check first:

```sh
gsettings get org.toren.shell desktop-shell   # plugins need 'toren'
```

On the default desktop (`'desktop'`) there is no plugin host. Say so, and
offer an app instead, or a setting from the toren skill's `desktop.md`.

On Toren's own shell:

```sh
toren plugin new <id> --bar            # or --desktop / --popout
```

This scaffolds `$(xdg-user-dir DOCUMENTS)/toren-plugins/<id>/` (or
`~/toren-plugins/<id>/`) with an `AGENTS.md`. Read that file before writing
any QML: it holds the rules the audit enforces. For example, imports are only
`QtQuick*`, `Quickshell*` and `qs.PluginKit`, never the shell's other `qs.*`
modules. Then:

```sh
toren plugin audit <folder>            # must pass: blocking findings stop install
toren plugin install <folder> --bar --yes
toren plugin enable <id> --bar
```

The toren skill's `plugins.md` has the whole guide.

## A look (theme, colours, wallpaper)

The desktop's colours come from the wallpaper, so a "theme" is mostly a
wallpaper and a light or dark choice:

- `toren theme set` lists the named looks, and `toren theme set NAME` applies one
  (wallpaper, mode, colours, recolouring the shell, terminal, btop and GTK apps).
- A custom look starts from an image: `toren-wallpaper wallpaper set PATH`
  sets it, and the palette follows. `toren theme list IMAGEDIR` previews what
  each image in a folder would produce.
- Themes and bar styles from the catalogue install with `toren-store` (the
  toren skill's `store.md`).

Do not edit the shipped `themes.json` or the palette files the desktop writes;
change the wallpaper or the mode instead.

## An agent skill

Use the `skill-creator` skill: it covers interviewing the user, drafting
`SKILL.md`, testing it on real prompts and tightening its description. On
Toren, put a skill for the user in `~/.agents/skills/<name>/` (read by every
tool) or the tool's own folder, such as `~/.config/opencode/skills/<name>/`,
never under `/usr/share/toren/`. `skill-creator/TOREN.md` has the details,
including how a skill for Toren itself is added to the repository.

## When it is done

Tell the user what you made, where it lives, and how to open or remove it:
delete the `.desktop` file and the program, `toren plugin remove <id>`, or
`toren theme set` with another look.
