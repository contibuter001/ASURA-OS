# Vendored from `Toren-Linux/toren-lock`

`Wallpaper.qml`, `LockSurface.qml`, `shell.qml` and `run` are the Toren OS copy
of the standalone repository at <https://github.com/Toren-Linux/toren-lock>.
The desktop shell's `Wallpaper.qml` (`shell-desktop/modules/common/panels/lock/`)
is the same file, because the lock surface and the portable lock must draw a
still picture the same way.

When changing any of them, change the standalone repository too, then copy the
file back here. `session/toren-lock_test.sh` checks the properties that matter
(still-only background, fallback, wrapper paths) but cannot fetch the other
repository.
