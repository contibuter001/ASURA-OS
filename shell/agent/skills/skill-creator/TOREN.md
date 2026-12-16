# skill-creator on Toren Linux

This skill is Anthropic's `skill-creator`, shipped unchanged from
https://github.com/anthropics/skills (commit c82f95bc9d46711013adb11f692bcd915f559ce0,
`skills/skill-creator/`) under the Apache License 2.0 in `LICENSE.txt`. This
note is Toren's addition; every other file is upstream's.

Toren wires it into every coding tool it supports (`toren-agent wire`), next to
the Toren skills, so any of them can write or improve a skill.

Where a new skill goes on Toren:

- A skill for the user goes in their own folder, never under `/usr/share/toren/`
  (shipped files are replaced on every update): `~/.agents/skills/<name>/` for
  every tool, or the tool's own folder (`~/.config/opencode/skills/<name>/`,
  `~/.claude/skills/<name>/`, `~/.pi/agent/skills/<name>/`,
  `~/.gemini/skills/<name>/`).
- A skill for Toren itself goes in the repository, `shell/agent/skills/<name>/`,
  and is added to `skillNames` in `desktop/cmd/toren-agent/wire.go` so it is wired.
  A skill that names a `toren` subcommand or `toren-*` tool is checked against
  the real commands by `desktop/cmd/toren/skills_commands_test.go`.

The description-optimisation loop (`scripts/run_loop.py`) runs `claude -p`, so it
needs Claude Code; in OpenCode, Pi or Gemini skip that step and test the skill by
hand, as the skill's own Claude.ai section describes.
