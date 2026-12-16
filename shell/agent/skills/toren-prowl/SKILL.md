---
name: toren-prowl
description: >
  Use toren-prowl to search and read a project with secrets masked: cited
  path:line search (literal or regex, any glob), numbered line ranges, and the
  project's file list. Also over MCP (prowl_search, prowl_read, prowl_files)
  once it is wired into a coding tool. Use it whenever you search or read code
  or config in a project on Toren (finding where something is defined, reading
  a file around a line, listing the project's files), and above all where the
  project may hold keys, tokens or .env files, instead of grep or cat.
---

# toren-prowl

`toren-prowl` (`/usr/bin/toren-prowl`) searches and reads the current project for coding
agents, with secrets masked in everything it returns. It is light: no index, no database,
no server and no open port. Each search reads the files as they are (through ripgrep), and
the MCP server runs only while a coding tool has it open.

```sh
toren-prowl search <query>                 # path:line: text, secrets masked (--regex, --glob '*.go', --limit N)
toren-prowl read <path> [start [end]]      # numbered lines (at most 400), secrets masked
toren-prowl files [--glob '*.qml']         # the project's files, .gitignored and hidden ones skipped
toren-prowl wire --installed               # add prowl to installed coding tools' MCP settings
toren-prowl status                         # which coding tools have it
toren-prowl unwire [tool]                  # remove it again
```

All commands take `--root DIR` (default: the current directory).

## Rules

1. Prefer `toren-prowl search` (or MCP `prowl_search` and `prowl_read`) to broad `grep`
   loops when orienting in a repository: the results are cited and masked.
2. Never try to get around masking. Known API key formats, private keys,
   `password`/`token`/`secret`/`api_key` values and passwords in URLs come back redacted.
3. `wire` changes other tools' settings: run it only when the user asks. Toren's
   session already runs `toren-prowl wire --installed` at login, so a tool that
   is installed normally has it.
4. prowl reads only inside the project; paths (and symlinks) leading out of it are refused.
