# Packaging & XBPS Repository Architecture

Toren Linux uses the native **XBPS (X Binary Package System)** package manager from Void Linux.
System components, desktop shells, and tools are built and distributed as XBPS binary packages.

The packaging infrastructure resides in `packaging/xbps/`. The machine package is one, `toren`. `packaging/xbps/build-repo.sh` builds it with `xbps-create` from the staging tree `installation/apply-repo.sh` fills. It is not a void-packages template.

---

## Package Templates

Two void-packages templates live under `packaging/xbps/`, for a void-packages checkout. They are separate from the `toren` package.

| Package Template       | Description                                                                                                                                          |
| ---------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------- |
| `toren-prowl/template` | `toren-prowl`, the masked project search served to coding agents over MCP. Source is Toren-Linux/Toren-prowl.                                        |
| `ananicy-cpp/template` | `ananicy-cpp`, the auto-nice daemon. The recipe turns systemd off (`-DENABLE_SYSTEMD=OFF`) and installs a runit service.                            |

The `toren` package also carries the `toren-prowl` binary. `installation/apply-repo.sh` and the ISO (`installation/build-iso-void.sh`) build it with `packaging/xbps/build-prowl.sh` from `$TOREN_PROWL_SRC`, a checkout beside this repository (`../Toren-prowl`, `../toren-prowl`, or `../prowl`), or a shallow clone of Toren-Linux/Toren-prowl. `build-repo.sh` refuses a stage that has no `usr/bin/toren-prowl`. The template builds `toren-prowl` as its own package.

---

## Building Binary Packages & Repository (`build-repo.sh`)

Binary packages are created using `xbps-create` and indexed with `xbps-rindex`.
The build workflow is driven by `packaging/xbps/build-repo.sh`.

### Package Build Pipeline

1. **Compilation**: `installation/apply-repo.sh` builds the Rust control binaries with `cargo` from `rust/` (`toren`, `tpm`, the daemons, and the VM helpers), plus `toren-store` from its mirrored/standalone Rust crate and `toren-prowl` from its Rust crate. On a running system the build directory is kept in `/var/cache/toren/cargo-target`, so an update recompiles only what changed, and the Rust build is skipped when nothing under `desktop/`, `Cargo.toml` or `Cargo.lock` changed since the commit in `/usr/share/toren/applied-commit` and every binary is installed (`TOREN_FORCE_BUILD=1` rebuilds anyway). Delete that directory to reclaim its space; the next update rebuilds from scratch.
2. **Directory Staging**: Files are placed into target staging roots following Void filesystem hierarchy (`/usr/bin/`, `/usr/share/toren/`, `/etc/sv/`). `build-repo.sh` refuses a stage missing `usr/bin/toren`, `usr/bin/toren-session`, `usr/bin/toren-prowl`, `usr/share/toren/session/toren-activate`, `usr/share/toren/shell-desktop/shell.qml`, `usr/share/toren/hyprland/hyprland.lua`, `usr/share/toren/hyprland/hyprland.conf`, or `usr/share/toren/migrations`. `usr/bin/toren`, `usr/bin/toren-session`, `usr/bin/toren-prowl`, and `usr/share/toren/session/toren-activate` must be executable.
3. **Metadata Specification** (from `build-repo.sh`):
   - `architecture`: `x86_64`
   - `pkgver`: `toren-0.1.<commits>_1` (`0.1.` plus the number of commits on the branch, revision `1`). `ASURA_PKG_VERSION` overrides the `0.1.<commits>` part.
   - `maintainer`: `mohitjoer <mohitjoe.r@gmail.com>`
   - `license`: `GPL-3.0-only`
   - `homepage`: `https://github.com/mohitjoer/Toren-Linux`
   - `short_desc`: `Toren Linux: the desktop, its tools, and its system configuration`
   - depends: `hyprland>=0.57`, `hyprland-guiutils>=0`, `quickshell>=0`, `seatd>=0`, `turnstile>=0`
4. **Package Creation**:
   ```sh
   xbps-create \
     -A x86_64 \
     -n "toren-0.1.<commits>_1" \
     -s "Toren Linux: the desktop, its tools, and its system configuration" \
     -m "mohitjoer <mohitjoe.r@gmail.com>" \
     -l "GPL-3.0-only" \
     -H "https://github.com/mohitjoer/Toren-Linux" \
     -D "hyprland>=0.57 hyprland-guiutils>=0 quickshell>=0 seatd>=0 turnstile>=0" \
     destdir
   ```
   Files under `/etc` other than `/etc/sv` are passed with `-F`, so xbps keeps a locally edited file and installs the new copy beside it. Service scripts in `/etc/sv` always update. Before creating the package, `build-repo.sh` removes `/etc/nftables.conf`, `/etc/turnstile/turnstile.conf`, and `/usr/bin/hyprland-dialog`: other packages own those paths.
5. **Repository Indexing** (signing only when `XBPS_SIGNING_KEY` names a private key):
   ```sh
   xbps-rindex -a "toren-0.1.<commits>_1.x86_64.xbps"
   xbps-rindex --sign --signedby "Toren Linux" --privkey "$XBPS_SIGNING_KEY" "$OUT_DIR"
   xbps-rindex --sign-pkg --privkey "$XBPS_SIGNING_KEY" "$OUT_DIR/toren-0.1.<commits>_1.x86_64.xbps"
   ```

---

## Target System Configuration

The published repository, how it is signed, and how machines are pointed at it
are in [`package-repo.md`](package-repo.md). The package is one, `toren`:

```sh
sudo xbps-install -S toren     # once the repository is configured
```
