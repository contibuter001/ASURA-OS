# toren-prowl (project search with secrets masked)

`toren-prowl` is installed at `/usr/bin/toren-prowl`. It searches and reads the project
for coding agents and masks secrets in what it returns. Nothing runs in the background:
there is no index, database, server or port, and the MCP server lives only while a
coding tool uses it. The `toren-prowl` skill has the commands and rules.

```sh
toren-prowl search --root . <query>         # cited path:line search
toren-prowl read --root . <path> 10 60      # a masked line range
toren-prowl files --root . --glob '*.go'    # the project's files
toren-prowl wire --installed                # register in coding tools (only when the user asks)
toren-prowl status
```
