# Creating apps, plugins, looks and skills

Making something new on this machine (a desktop app, a shell plugin, a look, or
an agent skill) has its own skill: read [`../toren-create/SKILL.md`](../toren-create/SKILL.md).
For writing or improving an agent skill, it hands over to `skill-creator`.

The short version: build it in the user's own folders, never under
`/usr/share/toren/`, and add it through Toren's commands (`toren plugin`,
`toren theme set`, `toren-wallpaper`, `toren pkg install`).
