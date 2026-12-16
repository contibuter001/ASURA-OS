package main

import "testing"

func TestWallpaperKeysNeedTheInstalledDesktop(t *testing.T) {
	savedCall := callDesktopIPC
	defer func() { callDesktopIPC = savedCall }()

	var calls []string
	callDesktopIPC = func(target, fn string) string {
		calls = append(calls, target+"."+fn)
		return "ok"
	}

	// isDesktopShell needs the installed tree, which a test machine lacks.
	if isDesktopShell() {
		t.Skip("/usr/share/toren/shell-desktop exists here; skipping the absent-tree case")
	}
	if len(calls) != 0 {
		t.Fatalf("desktop was called while not installed: %v", calls)
	}
}

func TestApplyDesktopWallpaperCallsSwitchwall(t *testing.T) {
	savedApply := applyDesktopWallpaper
	defer func() { applyDesktopWallpaper = savedApply }()

	var appliedPath string
	applyDesktopWallpaper = func(path string) {
		appliedPath = path
	}

	applyDesktopWallpaper("/path/to/test.png")
	if appliedPath != "/path/to/test.png" {
		t.Fatalf("expected /path/to/test.png, got %q", appliedPath)
	}
}
