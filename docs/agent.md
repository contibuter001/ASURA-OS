# Toren Agent

Toren Agent (`toren-agent`) connects local coding assistants and resident agents directly to the
Toren Linux desktop and system state. It lives in `desktop/cmd/toren-agent` and provides both the
CLI wiring harness for local coding agents and the knowledge skill suite.

---

## The CLI Wiring Harness

The `toren-agent` binary automatically detects, wires, and inspects agent harnesses installed on
the machine.

### Commands

```sh
# Report detection in PATH and skill wiring status for all supported agents
toren-agent status [--json]

# Symlink the Toren skill suite into all or a specific agent
toren-agent wire [agent]

# Wire every supported agent that is installed (toren-session runs this at login)
toren-agent wire --installed

# Remove the Toren skill symlink from all or a specific agent
toren-agent unwire [agent]

# Write the resident agent knowledge vault and engine config (missing files only)
toren-agent vault

# Where AI API keys are set (file and line, never the value)
toren-agent keys [--json]

# First-boot / crash triage: doctor report + recent logs, handed to the default agent
toren-agent diagnose [--app NAME] [--summary TEXT] [--file PATH]

# Hand an app crash dump to the default agent
toren-agent diagnose-crash [--app NAME] [--summary TEXT] [--file PATH]
```

`toren-agent` is installed with the system (`/usr/bin/toren-agent`), and every login wires the
skills into the assistants that are on PATH, so OpenCode (shipped in the ISO) knows Toren out of
the box. Assistants that are not installed get no folders.

`toren-session` then runs `toren-prowl wire --installed`, which registers prowl's MCP search
(`prowl_search`, `prowl_read`, `prowl_files`) in those same installed tools. It is idempotent,
leaves tools that are not installed alone, and never starts a server: a tool starts
`toren-prowl mcp` when it needs it and stops it with itself.

`toren-agent vault` writes the resident agent knowledge vault under `~/.local/share/toren/agent/`
and the pluggable ACP engine config at `~/.config/toren/agent/config.json`.
`toren-agent diagnose` collects the machine evidence a first boot or a crash leaves behind (the
`toren doctor` report and the recent logs) and hands the triage brief to the default agent.

### The shell panels (`ask`, `chat`)

`toren-agent ask` and `toren-agent chat` were written for the quick-ask and chat panels
of Toren's older shell, which has been removed. Toren does not ship a resident assistant, so they hand the question to
OpenCode in a terminal (`toren-app terminal -- opencode`) and answer in the panels' line
protocols (`@answer {json}` for ask; JSON lines ending in `{"type":"done"}` for chat), instead of
failing. `toren-agent chat --skills` lists the wired skills.

### Supported Agents

| Agent                        | Configured Skill Target Path      |
| ---------------------------- | --------------------------------- |
| **OpenCode**                 | `~/.config/opencode/skills/toren` |
| **Pi**                       | `~/.pi/agent/skills/toren`        |
| **Claude Code**              | `~/.claude/skills/toren`          |
| **Gemini CLI / Antigravity** | `~/.gemini/skills/toren`          |

When wired, the agent gains direct access to the Toren skill suite (`shell/agent/skills/toren`),
the creation guide (`shell/agent/skills/toren-create`), prowl's code-intelligence skill
(`shell/agent/skills/toren-prowl`), runit system shims (`shell/agent/skills/systemd-bridge`)
and Anthropic's `skill-creator` (`shell/agent/skills/skill-creator`, Apache-2.0, shipped
unchanged; see `NOTICE.md`) for writing and improving skills.

A folder that an earlier install copied in place of a link is moved to
`~/.local/state/toren/skill-backups/` and replaced by the link; a folder holding any file of
the user's own is left alone and reported. New homes get links, not copies.

---

## The Skill Suite

The skills located in `shell/agent/skills/` (and staged to `/usr/share/toren/shell/agent/skills/` on
installed systems) expose deep OS integration to coding agents:

- **`toren`**: the system skill. `SKILL.md` sets the rules (never edit shipped files, user files
  and commands instead) and routes to:
  - `desktop.md`: the default desktop: its settings file, Hyprland files, keybind functions,
    and the overlay rule for changing desktop code.
  - `update.md`: `toren update`, the CI gate, `--check`/`--wait`/`--force`, rollback.
  - `store.md`: installing apps, themes and plugins with `toren-store`.
  - `diagnostics.md`: `toren doctor --json`, logs, runit services, a desktop that will not load.
  - `prowl.md`: `toren-prowl` and the masked project search the session wires into coding tools.
  - `plugins.md`: shell plugins; the desktop has no plugin host yet.
- **`toren-create`**: making something new on the machine: a desktop app, a shell plugin, a look
  (theme, colours, wallpaper) or an agent skill (through `skill-creator`).
- **`skill-creator`**: Anthropic's skill for drafting, testing and improving skills; its
  `TOREN.md` says where a skill goes on Toren.
- **`toren-prowl`**: The `toren-prowl` command and its MCP tools (`prowl_search`,
  `prowl_read`, `prowl_files`), with the rules for using a masked search.
- **`systemd-bridge`**: Bridges traditional `systemctl` and `journalctl` invocations to native
  Void Linux `runit` (`sv`) and `svlogd` logging structures.

A Go test (`desktop/cmd/toren/skills_commands_test.go`) fails when a skill names an `toren`
subcommand or `toren-*` tool that does not exist, so the skills cannot drift from the commands.

---

## The Resident Agent

The resident agent is planned; what ships today is the groundwork and the triage:

- **Knowledge vault**: `toren-agent vault` writes markdown documents (front matter with
  `okf: v0.1`, then sections) under `~/.local/share/toren/agent/` (`index.md`, `system.md`,
  `desktop.md`, `packages.md`, `habits.md`). It only writes the documents that are missing, so
  what is added to them (`habits.md` above all) survives running it again. Nothing reads the vault
  yet.
- **Engine config**: the same command writes `~/.config/toren/agent/config.json`
  (`engine.command`, default `opencode`) when there is none, and keeps one the user changed.
  Nothing connects to an engine over ACP yet.
- **Crash and first-boot triage**: `toren-agent diagnose [--app NAME] [--summary TEXT] [--file PATH]`
  collects the `toren doctor` report and the recent logs, and hands the brief to OpenCode.
  `toren-agent diagnose-crash` does the same for one app crash dump; the desktop offers it on a
  notification that reports a crash. Everything quoted into the brief (notification text, dumps,
  logs) is fenced as data the assistant must not take instructions from, and OpenCode asks before
  it runs a command.
- **Key locations**: `toren-agent keys [--json]` reports which AI API key variables are set, and
  the file and line, and never the value.

The shell's quick-ask and chat panels call `toren-agent ask` and `toren-agent chat`; both open
OpenCode in a terminal (through `toren-app`). Terminal command safety tiers remain planned.
