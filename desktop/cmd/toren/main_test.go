package main

import (
	"os"
	"testing"
)

// TestMain keeps every test off the real desktop session, real wallpaper
// switcher, real desktop database, and live shell IPC.
func TestMain(m *testing.M) {
	os.Setenv("HYPRLAND_INSTANCE_SIGNATURE", "")
	os.Setenv("WAYLAND_DISPLAY", "")
	themeRunSwitcher = func(...string) error { return nil }
	appRunUpdateDesktopDB = func(string) error { return nil }
	ipcExec = func([]string) error { return nil }
	os.Exit(m.Run())
}
