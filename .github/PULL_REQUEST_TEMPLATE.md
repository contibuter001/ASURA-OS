# Pull request

Keep this short. A reviewer should be able to tell what changed and why without opening five
other files.

## Type of change

- [ ] Hardware profile (`system/hardware/profiles/`)
- [ ] `toren` control tool
- [ ] Shell — `toren-shell`
- [ ] Settings application — `toren-hub` (`session/toren-hub`, window `shell/hub.qml`, daemon `toren-hubd`)
- [ ] Packaging (`packaging/xbps/`)
- [ ] Installer or ISO build (`installation/`)
- [ ] Kernel fleet or firmware (`system/kernel/`, `system/packages-void.yaml`)
- [ ] Documentation only
- [ ] Build, CI or tests

## What changed

Facts and files, not a narrative of the session. For a hardware profile, name the machine and
the tier it lands at.

## Why

The problem this solves. For a hardware profile, which support tier it moves the machine from
and to.

## Related issue

Fixes #

## Definition of Done

Copied from [`agents/agents.md`](../agents/agents.md), and binding:

- [ ] Lints pass (if configured)
- [ ] Tests pass (if present)
- [ ] Change maps back to a goal in [`docs/roadmap.md`](../docs/roadmap.md)
- [ ] Any new rule or style pattern discovered this session was recorded in
      [`agents/agents.md`](../agents/agents.md)
- [ ] `AGENTS.md`, `CLAUDE.md` and `GEMINI.md` still exist and still point to
      [`agents/agents.md`](../agents/agents.md)

And, for anything that is not documentation:

- [ ] No shipped file was edited in place — the change is in an override, the store the owning
      tool reads, or the tool itself
- [ ] The package still does not write into `~` or into another package's files. Tools install
      under `/usr/bin/`, payload under `/usr/share/toren/`, runit services under `/etc/sv/`
      (`system/runit/`), and other configuration under `/etc/` (`installation/apply-repo.sh`)
- [ ] Every new setting has exactly one owning tool
- [ ] `gofmt -l .` is empty in both `desktop/` and `system/hardware/` (each is its own module;
      there is no `go.mod` at the repository root)
- [ ] `(cd desktop && go vet ./... && go test ./...)` and
      `(cd system/hardware && go vet ./... && go test ./...)` are clean
- [ ] `glib-compile-schemas --strict --dry-run shell/` is clean (the schemas are
      `shell/org.toren.shell.gschema.xml` and `shell/org.toren.desktop.gschema.xml`)
- [ ] `sh shell/shell_test.sh`, `sh session/session_test.sh`, `sh session/greeter_test.sh`,
      `sh session/toren-lock_test.sh` and `sh tests/contract/qml.sh` pass. QML is under `shell/`, `shell-desktop/` and `session/`;
      there is no `desktop/shell/`
- [ ] Any new `LICENSE` matches the root `LICENSE`

For a hardware profile specifically:

- [ ] Submitted from real `toren hardware report` output on the machine it describes
- [ ] Kernel pinned to a flavour (`generic`, `hwe`, `cachyos-bore` or `oem`, the `key` list in
      `system/kernel/fleet.yaml`), never to a patch version
- [ ] No identifying data — no serials, hardware addresses, usernames, hostnames, home paths
- [ ] Firmware referenced as packages, never as files

## Licensing and sign-off

- [ ] Every commit carries a `Signed-off-by:` line (`git commit -s`)
- [ ] The contribution is under GPL-3.0, per [`LICENSING.md`](../LICENSING.md)
- [ ] No third-party code was pasted into the tree — it belongs in a package under
      `packaging/xbps/` with its own licence file
- [ ] No firmware blobs were added

## Notes for the reviewer

What you want looked at, what you are unsure about, and what you deliberately left alone.
