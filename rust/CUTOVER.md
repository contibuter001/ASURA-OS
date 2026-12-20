# Go to Rust binary cutover

This plan lists every current build or reference of the Go control binaries in
`installation/`, `packaging/xbps/`, `tests/contract/`, `session/`, and
`.github/workflows/`. Line numbers are from the tree as of this writing.

The eight binaries that the Rust workspace already builds, and that packaging
currently compiles from `desktop/cmd/`, are:

| Installed name     | Go source                 | Rust crate                      |
| ------------------ | ------------------------- | ------------------------------- |
| `toren`            | `desktop/cmd/toren`       | `rust/crates/toren`             |
| `toren-sysd`       | `desktop/cmd/toren-sysd`  | `rust/crates/toren-sysd`        |
| `toren-userd`      | `desktop/cmd/toren-userd` | `rust/crates/toren-userd`       |
| `tpm`              | `desktop/cmd/tpm`         | `rust/crates/tpm`               |
| `toren-agent`      | `desktop/cmd/toren-agent` | `rust/crates/toren-agent`       |
| `toren-hubd`       | `desktop/cmd/toren-hubd`  | `rust/crates/toren-hubd`        |
| `toren-shell`      | `desktop/cmd/toren-shell` | `rust/crates/toren-shell`       |
| `toren-wallpaper`  | `desktop/cmd/toren-wallpaper` | `rust/crates/toren-wallpaper` |

Keep the installed names. Session scripts, runit services, Hyprland binds, and
the greeter already call those names; they do not need a rename if the Rust
binaries land at the same `/usr/bin` paths.

`toren-store` and `toren-prowl` are **not** in that table. Both have since
been ported to Rust outside this eight-binary cutover; see
[toren-store](#toren-store) and [Out of this cutover](#out-of-this-cutover).

`system/hardware/` is a Go library module (`toren/hardware`), not a shipped
CLI. ISO and `apply-repo.sh` copy its `models/` and `components/` data. The
desktop module replaces that library in-tree. After the eight CLIs move to
Rust, CI can keep testing `system/hardware/` until the hardware library itself
is retired; the data copies stay.

Offline CLI comparison before any packaging change:
`sh tests/rust-parity.sh` (Rust smoke) and `sh tests/rust-parity.sh --go`
(Go vs Rust). Defaults: `TOREN_RUST_TARGET=/tmp/toren-parity-rust`,
`TOREN_GO_BIN=/tmp/toren-parity-go`.

---

## Suggested order

1. Finish CLI parity (`tests/rust-parity.sh --go`) for help, version, bogus
   argv, `toren state`, and `toren windows`.
2. Point ISO and `apply-repo.sh` at `cargo build` of the eight crates, still
   installing the same `/usr/bin` names. (`toren-store` and `toren-prowl` now
   build with cargo from their Rust crates as well.)
3. Switch CI smoke, contract, and package jobs from `setup-go` + `go build` of
   those eight commands to the Rust workspace. Keep Go jobs only for
   `system/hardware/` and any other remaining Go module.
4. Retarget contract scanners from `desktop/cmd/NAME/*.go` to the Rust crate
   sources.
5. Update session comments that name Go files (`config.go`, `settings.go`).
6. The standalone store repository is now Rust; `store-sync.yml` runs
   `cargo fmt --check` and `cargo test --locked` and keeps the byte-identical
   mirror at `desktop/cmd/toren-store`.

---

## `installation/`

### `installation/build-iso-void.sh`

| Line | Current | Cutover |
| ---- | ------- | ------- |
| 508 | Comment: `toren-agent` runs at login. | Keep. Name stays. |
| 520–524 | Copies `system/hardware/models` and `system/hardware/components`. | Keep. Data, not a Go binary. |
| 653–654 | Comment and echo: "building Toren Go binaries". | Say Rust (or "control") binaries. |
| 655–658 | `GOWORK=off`, `GOFLAGS=-buildvcs=false`, `cd desktop`. | Replace with a cargo build from `rust/`. |
| 660 | `CGO_ENABLED=0 go build -o .../toren ./cmd/toren` | `cargo build` `-p toren`, install `toren`. |
| 661 | `go build ... toren-sysd ./cmd/toren-sysd` | `-p toren-sysd`. |
| 662 | `go build ... toren-userd ./cmd/toren-userd` | `-p toren-userd`. |
| 663 | `go build ... toren-hubd ./cmd/toren-hubd` | `-p toren-hubd`. |
| 664 | `go build ... toren-shell ./cmd/toren-shell` | `-p toren-shell`. |
| 665 | `go build ... toren-wallpaper ./cmd/toren-wallpaper` | `-p toren-wallpaper`. |
| 666 | `go build ... tpm ./cmd/tpm` | `-p tpm`. |
| 667 | `go build ... toren-agent ./cmd/toren-agent` | `-p toren-agent`. |
| 668–691 | Builds `toren-store` from the standalone repo or `./cmd/toren-store`. | Now builds with cargo from `$STORE_SRC/cmd/toren-store/Cargo.toml` or `desktop/cmd/toren-store/Cargo.toml`. |
| 694–698 | Calls `packaging/xbps/build-prowl.sh`. | Leave; the helper now builds the root Rust crate with cargo. |
| 702 | `ln -sf toren .../os-ctl` | Keep. Name stays. |
| 953–954 | Stages runit `toren-sysd`. | Keep. Service still execs `/usr/bin/toren-sysd`. |
| 1188 | Enables runit `toren-sysd`. | Keep. |

### `installation/build-iso.sh`

Same Go build block as `build-iso-void.sh` (this file's header still names
`build-iso-void.sh`). Apply the same replacements.

| Line | Current | Cutover |
| ---- | ------- | ------- |
| 508 | `toren-agent` login comment. | Keep. |
| 520–524 | `system/hardware/models` and `components` copies. | Keep. |
| 653–667 | Same eight `go build` lines as `build-iso-void.sh`. | Same cargo install as above. |
| 668–691 | `toren-store` Go builds. | Now cargo build of the standalone or mirrored Rust crate. |
| 694–698 | `build-prowl.sh`. | Leave; now builds the Rust crate with cargo. |
| 953–954, 1188 | `toren-sysd` service staging. | Keep. |

### `installation/apply-repo.sh`

This is what `toren update` and the XBPS package job run.

| Line | Current | Cutover |
| ---- | ------- | ------- |
| 10 | `--no-build     do not rebuild the Go tools` | Updated to control binaries (Go tools, `toren-store`, `toren-prowl`). |
| 92 | `put desktop/catalog` (store catalogue). | Keep with `toren-store`. |
| 94–95 | `put system/hardware/models` and `components`. | Keep. |
| 233 | Section header `The Go tools`. | Renamed to the control binaries. |
| 235–236 | Builds only if `go` is installed; log "building the Go tools". | Go and cargo steps are separate; `toren-store` and `toren-prowl` build whenever cargo is installed. |
| 239–240 | `cd desktop`; `GOWORK=off GOFLAGS=-buildvcs=false CGO_ENABLED=0`. | Build from `rust/` with `cargo build --offline --locked` (or the release profile packaging wants). |
| 241–242 | `go build -o "$out/" ./cmd/toren ./cmd/toren-sysd ./cmd/toren-userd ./cmd/toren-hubd ./cmd/toren-shell ./cmd/toren-wallpaper ./cmd/tpm ./cmd/toren-store ./cmd/toren-agent` | Build the eight Rust bins into `$out/`. `toren-store` now builds separately with cargo from `desktop/cmd/toren-store/Cargo.toml`. |
| 243–248 | `build-prowl.sh`. | Leave; now builds the Rust crate with cargo. |
| 253 | Log "the Go build failed". | Match the new builder. |
| 263 | Log "go is not installed; the Go tools are unchanged". | Same, for the remaining Go pieces; cargo logs for store/prowl separately. |
| 283 | Enables runit `toren-sysd`. | Keep. |

### `installation/apply-repo_test.sh`

| Line | Current | Cutover |
| ---- | ------- | ------- |
| 19–21 | Comment: ISO may build store from `../toren-store`; `apply-repo.sh` builds `desktop/cmd/toren-store`, kept identical by store-sync. | Keep until the store cutover. |
| 25 | `LIVE_ONLY` includes `../toren-store`. | Keep. |

### `installation/build-iso-void_test.sh`

These lines assert that the ISO script still mentions the installed names.
They do not compile Go. After cutover they should still pass if names stay.

| Line | Current | Cutover |
| ---- | ------- | ------- |
| 42 | `grep -Fq 'toren-sysd'` | Keep if the name stays. |
| 43 | `grep -Fq 'toren-userd'` | Keep. |
| 44 | `grep -Fq 'etc/sv/toren-sysd'` | Keep. |
| 75, 87–89 | `toren-store` presence checks. | Keep; store is separate. |
| 127 | Comment: `toren-sysd` owns governor/EPP. | Keep. |
| 238–239 | `system/runit/services/toren-sysd/log/run`. | Keep. |

### `installation/ci/verify-iso-rootfs.sh`

| Line | Current | Cutover |
| ---- | ------- | ------- |
| 60 | `check_binary "/usr/bin/toren"` | Keep. Optionally assert the file is a Rust binary (`file` / no Go buildinfo) after cutover. |
| 61 | `check_binary "/usr/bin/toren-shell"` | Same. |
| 62 | `check_binary "/usr/bin/toren-sysd"` | Same. |

### `installation/toren-installer.sh`

| Line | Current | Cutover |
| ---- | ------- | ------- |
| 1523 | Comment: `toren-hubd` renders `desktop.json`. | Keep. Name stays. |
| 1731 | Enables installed-system `toren-sysd`. | Keep. |
| 1857–1858 | `chroot ... /usr/bin/toren hardware quirks apply` | Keep the path. Confirm the Rust `toren` implements this verb before cutover (`rust/crates/toren/src/hardware.rs` currently reports quirks as deferred). |

### `installation/` files with no Go-binary build

`installation/ci/installer-e2e.sh`, `installation/ci/qemu-boot-test.sh`,
`installation/binary-checksums.txt`, and the installer tests do not invoke
`go build` or `desktop/cmd/`. No change unless they start checking Go
buildinfo.

---

## `packaging/xbps/`

The `toren` XBPS package does not compile Go itself. `apply-repo.sh` fills
the stage; `build-repo.sh` packs it.

### `packaging/xbps/build-repo.sh`

| Line | Current | Cutover |
| ---- | ------- | ------- |
| 6–7 | Comment: stage already filled "with the Go tools built". | Say the control binaries (Rust) are already in the stage. |
| 33 | Requires `usr/bin/toren` in the stage. | Keep the path. |
| 46 | Requires `usr/bin/toren` executable. | Keep. |

### `packaging/xbps/build-prowl.sh`

| Line | Current | Cutover |
| ---- | ------- | ------- |
| 52–53 | `CGO_ENABLED=0 ... go build ... ./cmd/toren-prowl` | Now `cargo build --release --locked` of the root Rust crate with a temp target dir. |

### `packaging/xbps/toren-prowl/template`

| Line | Current | Cutover |
| ---- | ------- | ------- |
| 4–6 | `build_style=go`, `go_package="./cmd/toren-prowl"` | Now `build_style=cargo` with `make_install_args="--path . --bin toren-prowl"` for the root crate. |

### Other `packaging/xbps/` files

`build-stack.sh`, `check-hyprland.sh`, `ananicy-cpp/template`, and
`conf/xbps-v3.conf` do not build or reference the eight Go control binaries.

---

## `tests/contract/`

### `tests/contract/run.sh`

| Line | Current | Cutover |
| ---- | ------- | ------- |
| 6 | `--no-go` skips `go vet` / `go test`. | Keep a skip flag; point it at remaining Go (`system/hardware/`) or replace with cargo. |
| 9 | Scans "Go" callers. | Also scan Rust once Go callers are gone. |
| 14–15 | `daemon.py` checks verbs in Go source. | Point at Rust. |
| 20 | `go vet` and `go test` in `desktop/` and `system/hardware/`. | After CLI cutover: `cargo test` in `rust/`; keep `system/hardware/` Go tests until that module is retired. |
| 23 | `release/build.d/*.build` sources may be `desktop/cmd` dirs. | If those manifests return, list `rust/crates/...` instead. |
| 31 | `--no-go` parser. | Update with the flag rename if any. |
| 43 | `gotest() { go vet ./... && go test ./... }`. | Split: cargo for Rust crates; Go only for remaining modules. |
| 51–53 | Runs `gotest` on `desktop` and `system/hardware`. | Same split. |

### `tests/contract/daemon.py`

| Line | Current | Cutover |
| ---- | ------- | ------- |
| 2–3 | Verbs must appear in `desktop/cmd/NAME/*.go`. | Read `rust/crates/toren`, `toren-shell`, `toren-hubd`, `toren-wallpaper` sources (or a generated verb list). |
| 11–13 | `glob desktop/cmd/{n}/*.go`. | Same retarget. |
| 26 | "no Go source for {n} yet". | "no Rust source". |
| 30 | Error text `not a verb in desktop/cmd/{name}`. | Name the Rust crate. |

### `tests/contract/commands.py`

| Line | Current | Cutover |
| ---- | ------- | ------- |
| 5 | Scans "Go exec.Command". | Also scan Rust `Command::new` once Go is gone. |
| 99 | Resolves build-line sources under `desktop` and `desktop/cmd`. | Also accept `rust/crates/...`. |
| 122–127 | Treats every directory in `desktop/cmd` as a built `/usr/bin` name. | After cutover, take names from the Rust `[[bin]]` targets (and keep `toren-store`, now Rust). |

### `tests/contract/extract.py`

| Line | Current | Cutover |
| ---- | ------- | ------- |
| 5 | Extracts Go `exec.Command`. | Add Rust command extraction, or keep Go extraction only for `system/hardware`. |
| 92 | `SCAN_ROOTS` includes `desktop` and `system/hardware`. | Add `rust/crates` when Go desktop commands are no longer the callers. |

### `tests/contract/optional.txt`

| Line | Current | Cutover |
| ---- | ------- | ------- |
| 37 | `tlp` gated by LookPath in `toren-sysd`. | Keep. Rust `toren-sysd` still probes tools by name. |
| 38 | `xbps-install` gated by LookPath in `toren-sysd`. | Keep. |

`tests/contract/jslex.py` line 9 only mentions the name `toren-shell`. No
cutover change.

---

## `session/`

Installed names stay. Most of these files need no edit if `/usr/bin/toren*`
and `/usr/bin/tpm` keep their names. Listed so the cutover does not miss a
caller. Comments that point at Go files do need an edit.

### Binary-name callers (keep names)

| File | Lines | Reference | Cutover |
| ---- | ----- | --------- | ------- |
| `session/binds.json` | 96, 113, 122 | `"action": "toren-shell"` | Keep. |
| `session/binds.json` | 131, 140 | `"action": "toren-wallpaper"` | Keep. |
| `session/hyprland/binds.conf` | 31, 37, 38 | `toren-shell lock/hub/voice` | Keep. |
| `session/hyprland/binds.conf` | 39–40 | `toren-wallpaper wallpaper ui/random` | Keep. |
| `session/hyprland/binds.lua` | 27, 33–36 | Same binds in Lua. | Keep. |
| `session/hyprland/hypridle.conf` | 13–14, 45, 53 | `toren-shell lock/suspend` | Keep. |
| `session/hyprland/hyprland.conf` | 46 | Comment: `toren-hubd` writes settings. | Keep. |
| `session/hyprland/layer-rules.conf` | 22 | Layer namespace `toren-wallpaper`. | Keep. |
| `session/hyprland/layer-rules.lua` | 20 | Same namespace. | Keep. |
| `session/toren-session` | 357–358 | `toren-agent wire --installed` | Keep. |
| `session/runit/toren-user-services` | 5 | Comment names `toren-hubd`, `toren-wallpaper`. | Keep. |
| `session/runit/toren-user-services` | 109 | Starts `toren-userd`, `toren-wallpaper`. | Keep. |
| `session/runit/toren-user-services` | 138–140 | `pkill` `toren-userd`, `toren-wallpaper`, `toren-hubd`. | Keep. |
| `session/toren-greeter` | 110 | `TOREN_BIN` default `/usr/bin/toren`. | Keep. |
| `session/greeter/shell.qml` | 24 | Same `/usr/bin/toren`. | Keep. |
| `session/greetd/sudoers` | 14 | `/usr/bin/toren greeter wallpaper follow`. | Keep. |
| `session/greeter_test.sh` | 354, 437 | Asserts that sudoers line. | Keep. |
| `session/applications/toren-hub.desktop` | 6 | `Exec=toren-shell hub open`. | Keep. |
| `session/toren-idle` | 10 | Comment: `toren-shell` starts this. | Keep. |
| `session/toren-wallpaper-ui` | 2–3 | Comment: `toren-wallpaper` daemon. | Keep. |
| `session/toren-store` | 7 | `/usr/bin/toren-store` is the CLI. | Keep; store is Rust now. |
| `session/session_test.sh` | 343, 376, 391 | `toren-shell.service` ( `session/units/` is not in this tree today). | Keep names. |

Runit units live under `system/runit/`, outside the five directories this
inventory was asked to cover. For the cutover they still matter:
`system/runit/services/toren-sysd/run` execs `/usr/bin/toren-sysd run`;
`system/runit/user-services/toren-userd/run` execs `/usr/bin/toren-userd`;
`system/runit/user-services/toren-wallpaper/run` execs `toren-wallpaper`;
`system/runit/user-services/torend/run` execs `/usr/bin/toren-shell daemon`.
Those paths stay valid if the Rust binaries keep the same names.

### Go source references (must change)

| File | Line | Current | Cutover |
| ---- | ---- | ------- | ------- |
| `session/toren-hub` | 48 | Comment: keep equal to `settingsDir` in `desktop/cmd/toren/config.go`. | Point at `SETTINGS_DIR` in `rust/crates/toren/src/config.rs` (same path `/usr/share/glib-2.0/schemas`). |
| `session/session_test.sh` | 437 | Greps `const settingsDir` from `desktop/cmd/toren/config.go`. | Grep `const SETTINGS_DIR` from `rust/crates/toren/src/config.rs` (or a shared generated file). |
| `session/hyprland/animations.conf` | 11 | Comment: `toren-hubd settings.go`. | Point at the Rust hubd settings module. |

---

## `.github/workflows/`

### `.github/workflows/ci.yml`

| Line | Current | Cutover |
| ---- | ------- | ------- |
| 3 | Header: "two Go modules, the Rust workspace". | After cutover, desktop Go is gone (hardware stays until retired). |
| 39–60 | Job `go-hardware`: `setup-go` from `system/hardware/go.mod`, `go vet`/`go test`. | Keep until the hardware library is ported. Not one of the eight CLIs. |
| 62–87 | Job `go-desktop`: `setup-go` from `desktop/go.mod`, vet/test whole `desktop/`. | Narrow to remaining Go or drop when desktop Go is gone. |
| 90–118 | Job `rust`: `cargo check` / `cargo test --workspace`. | Keep; this becomes the CLI gate. Add `cargo build` of the eight bins if packaging needs it here. |
| new | Job `store`: `cargo test` and `cargo build --release --locked` on `desktop/cmd/toren-store/Cargo.toml` when present. | Keep; skips cleanly before the mirror crate exists. |
| 123–137 | Job `go-version-check` compares `system/hardware/go.mod` and `desktop/go.mod`. | Keep while both modules exist. |
| 148–157 | Job `cli-smoke`: `setup-go`, `go build -o ... ./cmd/toren`. | `cargo build -p toren`, then the same `state`/`windows` JSON checks. |
| 158–166 | Runs `toren state` and `toren windows`, requires JSON. | Keep the checks; they already match `tests/rust-parity.sh`. |
| 208–214 | `setup-go` and `go test ... ./internal/shell` for binds parity. | Port or replace that Go test with the Rust shell-lib binds tests. |
| 352–361 | Contract job `setup-go` then `sh tests/contract/run.sh`. | Install Rust (already elsewhere); keep Go only for remaining Go contract steps. |
| 479–493 | `packages` needs `go-hardware`, `go-desktop`, `go-version-check`, `cli-smoke`, `contract-tests`, `iso`. | Drop or narrow the Go needs once those jobs no longer gate the eight CLIs. |

### `.github/workflows/xbps-repo.yml`

| Line | Current | Cutover |
| ---- | ------- | ------- |
| 59–63 | `setup-go` from `desktop/go.mod` so `apply-repo.sh` can `go build`. | Now installs both Go and Rust; store/prowl build with cargo. |
| 66–68 | `apply-repo.sh --no-packages`; `test -x build/stage/usr/bin/toren`. | Keep the path check. |
| 180–182 | Installed package: `test -x /usr/bin/toren` and `/usr/bin/toren version`. | Keep. Rust `toren version` must keep working. |

### `.github/workflows/nightly.yml`

| Line | Current | Cutover |
| ---- | ------- | ------- |
| 22–29 | `setup-go` with `desktop/go.mod` and `system/hardware/go.mod`. | Same split as CI. |
| 30–32 | `go test -race` in `system/hardware`. | Keep until hardware is ported. |
| 33–35 | `go test -race` in `desktop`. | Narrow to remaining Go packages. |
| 41–42 | `sh tests/contract/run.sh`. | Follow the contract cutover. |
| 67 | ISO via `./.github/actions/build-iso`. | That action installs Go and Rust; see note below. |

### `.github/workflows/release.yml`

No `go build` of its own. Lines 87–89 call `./.github/actions/build-iso`,
which installs Go and runs `installation/build-iso-void.sh`. After the ISO
script builds Rust binaries, the action must install the Rust toolchain.

### `.github/workflows/store-sync.yml`

This workflow is the `toren-store` gate and now runs the Rust parity checks
(`cargo fmt --check`, `cargo test --locked`, and the byte-identical diff).
Full note in [toren-store](#toren-store).

### Workflows with no Go-binary build

`licence.yml` and `pull-request.yml` do not build or reference the Go CLIs.

### Related CI action (outside the five trees, required by ISO jobs)

`.github/actions/build-iso/action.yml` lines 31–36 run `setup-go` from
`system/hardware/go.mod` and `desktop/go.mod`, plus
`dtolnay/rust-toolchain@stable`, before `installation/build-iso-void.sh`.
Cutover: drop desktop Go once the ISO no longer compiles the Go tools; Rust is
already installed for `toren-store`, `toren-prowl`, and the eight crates.

---

## toren-store

`toren-store` is now a Rust crate. The standalone repository
`github.com/Toren-Linux/toren-store` holds it at `cmd/toren-store/`
(`Cargo.toml`, `src/`), and `desktop/cmd/toren-store/` is the byte-identical
mirror. `store-sync.yml` enforces parity and runs `cargo fmt --check` and
`cargo test --locked`.

| Place | Lines | Role |
| ----- | ----- | ---- |
| `.github/workflows/store-sync.yml` | 3–8 | Documents that the ISO builds from the standalone repo, and that `desktop/cmd/toren-store/` is a byte-identical copy. |
| same | 20, 28 | Path filters on `desktop/cmd/toren-store/**`. |
| same | 53 | Checks out `Toren-Linux/toren-store`. |
| same | 58–63 | `dtolnay/rust-toolchain@stable` with rustfmt. |
| same | 72–79 | `cargo fmt --check` and `cargo test --locked` on `desktop/cmd/toren-store/Cargo.toml`. |
| same | 86–89 | `diff -r desktop/cmd/toren-store store-upstream/cmd/toren-store`. **This is the byte-identical gate.** |
| `installation/build-iso-void.sh` | 668–706 | Builds store with cargo from `$STORE_SRC/cmd/toren-store/Cargo.toml` or the in-tree `desktop/cmd/toren-store/Cargo.toml`. |
| `installation/build-iso.sh` | 668–691 | Legacy copy, still Go; not wired to CI. |
| `installation/apply-repo.sh` | 257–279 | Builds `toren-store` with cargo from `desktop/cmd/toren-store/Cargo.toml`, separate from the Go tools list. |
| `installation/apply-repo_test.sh` | 19–21, 25 | Documents the in-tree copy and marks `../toren-store` live-only. |
| `session/toren-store` | 7 | Wrapper; `/usr/bin/toren-store` remains the CLI. |

Mirror rule: ship the Rust store only after the change lands in the
standalone repository and is mirrored here byte-for-byte, or `store-sync.yml`
fails.

---

## Out of this cutover

- **`toren-prowl`** (now ported): `packaging/xbps/build-prowl.sh` builds the
  root Rust crate with cargo into a temp target dir, and
  `packaging/xbps/toren-prowl/template` uses `build_style=cargo`; the ISO and
  `apply-repo.sh` still call the helper.
- **`system/hardware/` Go module tests** in `ci.yml` and `nightly.yml`.
  Library and profiles, not one of the eight CLIs.
- **Hardware profile data copies** (`system/hardware/models`,
  `system/hardware/components`) in the ISO scripts and `apply-repo.sh`.

---

## Packaging build sketch

Replace each eight-binary `go build` with something equivalent to:

```sh
cargo build --offline --locked --manifest-path "$REPO/rust/Cargo.toml" \
  --target-dir "$BUILD_DIR" --release \
  -p toren -p toren-sysd -p toren-userd -p tpm \
  -p toren-agent -p toren-hubd -p toren-shell -p toren-wallpaper
install -m 0755 "$BUILD_DIR/release/toren" "$DEST/usr/bin/toren"
# ... same for the other seven names ...
```

`toren-store` and `toren-prowl` already build with cargo from their own
crates. Run `sh tests/rust-parity.sh --go` before switching the remaining
ISO and package jobs.

## Cutover status (done)

- ISO (`installation/build-iso-void.sh`) and `installation/apply-repo.sh` now
  build the eight control binaries from `rust/` with `cargo --locked --release`,
  and still build `toren-store` (mirrored/standalone Rust crate) and
  `toren-prowl` (Rust crate) with cargo.
- `desktop/` Go module sources and `system/hardware/` Go sources were removed;
  `system/hardware/` keeps data (`models/`, `components/`, `profiles/`,
  `testdata/`, `tiers.yaml`, README) used by `toren-hardware` tests.
- GitHub workflows/actions were updated to Rust-only (`cargo` workspace tests,
  store mirror fmt/test/build, contract scanners with `--no-cargo` where the
  workspace is already gated). No `setup-go` / `go build` / `go vet` / `gofmt`
  steps remain.
- Contract scanners and session path checks point at `rust/crates/*` sources.
- Standalone `Toren-store` and `Toren-prowl` repos contain no Go files.
