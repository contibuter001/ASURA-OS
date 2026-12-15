# When something goes wrong

1. **Run `toren doctor`.** Every check, with what is wrong and often the fix.
2. **The desktop is blank or broken**: `tail -n 60 ~/.local/state/toren/quickshell.log`
   names the problem; `toren refresh` restarts the desktop.
   A login that never starts leaves its record in
   `~/.local/state/toren/session.log` (and `session-safe.log` for the
   safe-mode session), and the daemon logs to
   `~/.local/state/toren/torend.log`. System and kernel messages are kept
   by socklog under `/var/log/socklog/` (`kernel/current` and
   `unix/current`), which `journalctl` reads on Toren.
3. **No graphical login at all**: switch to a text console with
   **Ctrl+Alt+F3**, log in, and run `toren recovery` — a guided TTY menu
   covering doctor, a desktop reset, reinstalling shipped files,
   snapshots, the safe-mode session, and recent logs.
4. **The Toren login screen (greetd plus Quickshell) is the problem**:
   `toren greeter test` previews it for a minute. `toren greeter enable`
   checks what is installed and prints the commands that install
   `/etc/greetd/config.toml` and link the service; `toren greeter disable`
   prints the command that restores greetd's text greeter — neither switches
   it by itself. If the login screen fails, use the text console above and
   run that command (then `sudo sv restart greetd`) to return to the text
   greeter. Deleting the file is not a recovery: greetd exits without a
   configuration.
5. **It broke after an update**: `toren snapshot` lists the system
   snapshots; `sudo toren rollback --system NAME` restores one, taking
   effect at the next reboot. The current root is kept aside, and
   `/boot` is not rolled back.
6. **Your settings are the problem**: `toren rollback` (the default,
   `--config` mode) restores the previous config overlay revision;
   `toren reset PATH` puts one file back to Toren's version; and
   `toren reset --desktop` resets the desktop configuration to
   defaults, backing the current one up to a dated folder under
   `~/.local/state/toren/backups/`.
7. **No sound**: **Super + Shift + A** restarts audio (the PipeWire stack).
8. **Ask**: open an issue at https://github.com/mohitjoer/Toren-Linux/issues with
   the output of `toren version -v` and `toren doctor --json`.
