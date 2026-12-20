# Toren Store

Toren Store is the package and customization showroom window and CLI data plane for Toren Linux. It provides browsing, discovery, and management of native packages, plugins, themes, and UI customizations, with privilege escalation safely handled through polkit.

The canonical standalone repository is hosted at **[github.com/Toren-Linux/toren-store](https://github.com/Toren-Linux/toren-store)**.
The tree in this repository keeps byte-identical mirrors of the standalone store:

- `desktop/cmd/toren-store/` mirrors `cmd/toren-store/` (a Rust crate mirror)
- `shell/store/` and `shell/store.qml` mirror `ui/`
- `desktop/catalog/` mirrors `catalog/`

CI parity is checked by `.github/workflows/store-sync.yml` on pushes and pull requests that touch the store tree (`desktop/cmd/toren-store/`, `shell/store/`, `shell/store.qml`, `desktop/catalog/`, and the workflow itself), and once a day.

| Component                     | Path                                                            | Function                                                                                   |
| ----------------------------- | --------------------------------------------------------------- | ------------------------------------------------------------------------------------------ |
| `toren-store` (`toren-store`) | `desktop/cmd/toren-store` (binary `/usr/bin/toren-store`)       | The Rust data plane: catalogue, search, check, install, remove, open, settings.            |
| Store Window                  | `shell/store.qml`, `shell/store/` (`/usr/share/toren/shell/store.qml`, `/usr/share/toren/shell/store/`) | Quickshell showroom window: discover stage, search shelf, product overlays. The launcher and `toren-store open` both start `/usr/share/toren/shell/store.qml`. |
| Catalog                       | `desktop/catalog/` (`/usr/share/toren/store/catalog/`)          | Local catalogue JSON (`plugins/`, `themes/`). Updated without recompilation. |
| Launcher                      | `session/toren-store` (`/usr/share/toren/session/toren-store`)  | Starts the store window under a single-instance lock.                                      |

## How an Install Happens

The store UI executes `toren-store install CATEGORY ID`. The data plane outputs JSON progress events on stdout (`{"stage":"...", "percent":...}`) and status or error messages on stderr.

Before a non-app install, the window-manager gate (below) can refuse the item. Native `apps` skip that check.

### The window-manager gate

A catalogue item may name the window manager it was written for (`requiredWindowManager`). `toren-store install` reads the running provider from `toren wm status` (`Provider: <name>`) and refuses the install when the names differ. An item that names no manager is installed on any session. A missing or unreadable `toren wm status` leaves the item installable. Removal goes straight to the provider, so an installed copy can still be removed. `apps` skip this check.

### 1. Applications (`apps`)

The apps shelf mixes curated native packages with Flatpak application ids.

1. Native packages are queried with `xbps-query` and changed with `xbps-install -y` or `xbps-remove -y`.
2. Those transactions run through `pkexec`, which asks the desktop authentication agent (`toren-shell`'s polkit agent). This path is separate from `toren pkg` / `tpm`: that front end runs `xbps-install` behind `sudo` in the terminal (`desktop/cmd/toren/pkg.go`).
3. A native install emits `AUTHORIZING`, then `INSTALLING`. A native removal emits `AUTHORIZING`, then `REMOVING`.
4. When `pkexec` exits 126 or 127, the store reports that authorization was declined or that no authentication agent is running.
5. An id with at least three dot-separated labels (the Flatpak application-id shape, such as `org.mozilla.firefox`) is installed or removed with `flatpak` for the current user. Install adds the `flathub` remote when it is missing (`flatpak remote-add --user --if-not-exists`), then runs `flatpak install --user -y --noninteractive flathub ID`. Install emits `AUTHORIZING` then `INSTALLING`; removal runs `flatpak uninstall --user -y` and emits `REMOVING`.
6. `toren-store` ignores `SIGPIPE` and `SIGHUP` so a package transaction continues if the window closes. `SIGTERM` and `SIGINT` cancel it.

### 2. Plugins (`plugins`)

Plugins extend Toren Linux capabilities:

1. The catalogue entry references the canonical upstream repository.
2. The store runs `toren plugin install <upstream> --yes` (removal runs `toren plugin remove <id>`), matching the Hub Add-ons manager.
3. Installed plugins reside in `~/.local/share/toren/plugins`.

### 3. Themes (`themes`)

Themes modify desktop styling and colors:

1. Installing an existing theme writes its identifier into `~/.config/toren/current/theme.name`, picked up live by the shell.
2. Removal protects the currently active theme, refusing to delete active configurations.

## CLI Commands

```text
toren-store catalog [--refresh] [--category ID]    JSON: categories and items
toren-store check                                  JSON: {"revision","updateAvailable","offline"}
toren-store search QUERY                           JSON: {"items": [...]} from xbps and flatpak
toren-store install CATEGORY ID                    Streamed progress lines on stdout, status on stderr
toren-store remove CATEGORY ID                     Streamed progress lines on stdout, status on stderr
toren-store open SECTION                           discover | library | window section
toren-store settings CATEGORY [ID]                 Hub page for that category via toren-shell hub open; the id is unused
```

### Catalog Categories

- `apps`: Curated desktop applications, native packages and Flatpak ids, with summaries, descriptions, and install status from `xbps-query -l` or `flatpak list`.
- `plugins`: Toren Linux plugins whose catalogue entries name an upstream repository. The two entries shipped in `desktop/catalog/plugins/` are `media-hud` and `sysmon-glance`.
- `themes`: Local and curated desktop themes.

## Revisions and Update Checks

Every freshly built catalog computes a deterministic revision hash (SHA-256 over item attributes, versions, manifests, and declared links).

- Viewing the catalog acknowledges the revision at `~/.cache/toren-store/seen-revision`.
- `toren-store check` inspects the active catalog and reports `{"revision","updateAvailable","offline"}`.
- When an unseen catalog update is available, the store UI illuminates the refresh indicator.

## Search

`toren-store search <query>` runs `xbps-query -Rs` and, when `flatpak` is installed, `flatpak search`. Hits are ranked exact name, then prefix, then substring, capped at 60, and each row includes installed state from `xbps-query -l` or `flatpak list`.

## Deep Links & Settings Navigation

- `toren-store open SECTION` starts `session/toren-store` (the single-instance lock drops a second start) and then calls `quickshell ipc` `nav open` on that section. The section is required. Accepted names include `discover`, `library`, `apps`, `themes`, and `plugins`.
- `toren-store settings CATEGORY [ID]` runs `toren-shell hub open` on the Hub page for that category: `themes` and `rices` open `appearance`, `plugins` and `bundles` open `addons`, and `fastfetch` opens `fastfetch`. The optional id is accepted and left unused. Any other category is rejected.

## Test Suite

```sh
# Data plane verification
cargo fmt --manifest-path desktop/cmd/toren-store/Cargo.toml --check
cargo test --manifest-path desktop/cmd/toren-store/Cargo.toml --locked

# UI logic verification
node --test shell/store/lib/store.test.mjs
```
