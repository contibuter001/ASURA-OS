# Toren's package repository

Toren is built into one XBPS package, `toren`, holding everything
`installation/apply-repo.sh` installs: the Go tools, the desktop, the session,
the migrations and the system configuration. The `xbps-repo` workflow builds it
and publishes a signed repository.

## Two repositories

Toren machines install from two signed repositories, both listed in
`/etc/xbps.d/toren.conf` (`system/xbps.d/toren.conf`) before Void's:

| Repository | Holds | Built and published by |
| :--- | :--- | :--- |
| `https://mohitjoer.github.io/Toren-Linux/current` | `toren` | this repository (`xbps-repo`) |
| `https://toren-linux.github.io/void-packages/current` | the Hyprland stack | `Toren-Linux/void-packages` (`toren-publish`) |

Void does not package Hyprland, so Toren keeps the stack's recipes on the
`Toren` branch of its void-packages fork (`.toren/stack` lists them). Each
side checks the other before anything reaches a machine:

- **A stack change** (a new Hyprland, a rebuild for a Void library) is built
  on a push to `Toren`, only the packages whose version changed. Before it is
  published, the new Hyprland must parse `session/hyprland/hyprland.lua` from
  `dev-unstable` (`.toren/verify.sh` there). If it does not, nothing is
  published and machines keep the stack they have.
- **A configuration change** here must be accepted by the Hyprland that is
  published: the `ci` job `hyprland-config` runs
  `packaging/xbps/check-hyprland.sh`, and `Packages` waits for it.
- `toren` requires `hyprland>=0.57`, so xbps never installs a desktop on a
  compositor too old for its configuration.

The two publish independently: a stack update reaches machines on their next
`toren update` without a Toren commit, and a Toren commit no longer rebuilds
the stack. Both are signed with the same key (`XBPS_SIGNING_KEY` in both
repositories), the one the ISO trusts (`system/xbps-keys/`).

The ISO installs the stack as packages from the stack repository
(`installation/build-iso-void.sh`, `HYPR_REPOS`). Migration `1795970488`
adds the stack repository to machines installed before it existed.

## How it is built

1. `installation/apply-repo.sh --no-packages . build/stage` fills a staging
   tree, Go tools included.
2. `packaging/xbps/build-repo.sh OUT STAGE` (in a Void container) checks the
   stage holds the essentials, makes `toren-0.1.<commits>_1`, indexes `OUT`,
   and signs both when `XBPS_SIGNING_KEY` names a private key.
   - Files under `/etc` are configuration: a locally edited one is kept, and
     the new copy is installed beside it. `/etc/sv` service scripts always
     update.
   - `/etc/nftables.conf` and `/etc/turnstile/turnstile.conf` belong to other
     Void packages, so they stay out of the package; `apply-repo.sh` still
     installs Toren's copies.
3. The package is installed in a clean Void container with both
   repositories, so a broken package fails CI. Until the stack repository is
   published, the job builds the stack (`packaging/xbps/build-stack.sh`) into
   this repository, as before, so a publish never leaves machines and the ISO
   without Hyprland; once the stack repository answers, it stops.

Every pull request that touches the packaging, and every `dev-unstable` commit
whose `ci` workflow passed, runs this. The built repository is kept as the
`toren-xbps-repo` artifact for seven days.

## Turning publishing on (once, by the owner)

Nothing is published until these are done. An unsigned repository is never
published.

1. **Make the signing key** on your own machine, and keep it private:

   ```sh
   openssl genrsa -out toren-repo.pem 4096
   ```

2. **Add it to the repository** as the Actions secret `XBPS_SIGNING_KEY`
   (Settings → Secrets and variables → Actions), pasting the whole PEM file.
3. **Turn on Pages** with "GitHub Actions" as the source (Settings → Pages).
   Then allow it to deploy from `dev-unstable`: Settings → Environments →
   `github-pages` → Deployment branches → add `dev-unstable`.
4. Push to `dev-unstable` (or run the workflow by hand). Once `ci` passes, the
   repository is at `https://<owner>.github.io/<repo>/current`.

## When it publishes

Publishing is the last stage of the `ci` workflow (the `Packages` job): on a
push to `dev-unstable`, once every required job has passed, ci calls
`xbps-repo.yml`, which builds, signs and publishes. A run by hand (Actions →
xbps-repo → Run workflow, on `dev-unstable`) publishes too. `main` stays the
default branch; nothing here depends on it.

`toren update` does not wait for the `Packages` checks: publishing says
nothing about whether a commit works, so a publishing problem never holds
machines back.
