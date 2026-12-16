package main

import (
	"os"
	"os/exec"
	"path/filepath"
	"strings"
)

// The desktop shell draws its own
// background, wallpaper and palette, over this daemon's layer. When a wallpaper
// is applied, applyDesktopWallpaper forwards the image to the desktop's switchwall.sh
// so the background and Material 3 color palette stay synchronized.

// desktopShellDir is where the desktop shell is installed.
const desktopShellDir = "/usr/share/toren/shell-desktop"

// isDesktopShell reports whether the desktop is installed (Toren has one
// desktop shell; a machine without its tree has nothing to forward to).
var isDesktopShell = func() bool {
	_, err := os.Stat(desktopShellDir)
	return err == nil
}

// callDesktopIPC calls one of the desktop shell's IPC functions.
var callDesktopIPC = func(target, fn string) string {
	cmd := exec.Command("quickshell", "ipc", "--path", desktopShellDir, "--any-display", "call", target, fn)
	if out, err := cmd.CombinedOutput(); err != nil {
		return "err wallpaper: the desktop did not answer: " + strings.TrimSpace(string(out))
	}
	return "ok"
}

// applyDesktopWallpaper runs the desktop's switchwall.sh script asynchronously so the
// desktop background and matugen color palette update to match the applied wallpaper.
var applyDesktopWallpaper = func(path string) {
	if !isDesktopShell() || path == "" {
		return
	}
	script := filepath.Join(desktopShellDir, "scripts", "colors", "switchwall.sh")
	if _, err := os.Stat(script); err != nil {
		return
	}
	cmd := exec.Command(script, "--image", path)
	_ = cmd.Start()
}
