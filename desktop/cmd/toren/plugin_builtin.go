package main

import (
	"os"
	"path/filepath"
)

// pluginBuiltin is one of the shell's built-in desktop pieces, exposed as a
// plugin. Built-ins ship under shell-desktop/plugins/<id>/ and are normally
// used only as the fallback for a slot; a user may also clone one.
type pluginBuiltin struct {
	ID      string
	Name    string
	Version string
	Dir     string
	Hosts   []string
}

// pluginBuiltinList is the closed set of built-in desktop pieces. The slot
// names are the only hosts where exactly one piece can be mounted; panel and
// overlay host many pieces at once.
var pluginBuiltinList = []pluginBuiltin{
	{"toren-bar-ii", "Toren Bar (classic)", "1.0.0", "", []string{"slot:bar"}},
	{"toren-bar-waffle", "Toren Bar (waffle)", "1.0.0", "", []string{"slot:bar"}},
	{"toren-background-ii", "Toren Background (classic)", "1.0.0", "", []string{"slot:background"}},
	{"toren-background-waffle", "Toren Background (waffle)", "1.0.0", "", []string{"slot:background"}},
	{"toren-lock-ii", "Toren Lock (classic)", "1.0.0", "", []string{"slot:lock"}},
	{"toren-lock-waffle", "Toren Lock (waffle)", "1.0.0", "", []string{"slot:lock"}},
	{"toren-launcher-ii", "Toren Launcher (classic)", "1.0.0", "", []string{"slot:launcher"}},
	{"toren-launcher-waffle", "Toren Launcher (waffle)", "1.0.0", "", []string{"slot:launcher"}},
	{"toren-notifications-ii", "Toren Notifications (classic)", "1.0.0", "", []string{"slot:notifications"}},
	{"toren-notifications-waffle", "Toren Notifications (waffle)", "1.0.0", "", []string{"slot:notifications"}},
	{"toren-osd-ii", "Toren OSD (classic)", "1.0.0", "", []string{"slot:osd"}},
	{"toren-osd-waffle", "Toren OSD (waffle)", "1.0.0", "", []string{"slot:osd"}},
	{"toren-session-ii", "Toren Session (classic)", "1.0.0", "", []string{"slot:session"}},
	{"toren-session-waffle", "Toren Session (waffle)", "1.0.0", "", []string{"slot:session"}},
	{"toren-action-center-waffle", "Waffle Action Center", "1.0.0", "", []string{"panel"}},
	{"toren-calendar-ii", "Calendar Popup", "1.0.0", "", []string{"panel"}},
	{"toren-cheatsheet", "Cheatsheet", "1.0.0", "", []string{"panel", "overlay"}},
	{"toren-dock", "Dock", "1.0.0", "", []string{"panel"}},
	{"toren-media-controls-ii", "Media Controls", "1.0.0", "", []string{"panel"}},
	{"toren-notification-center-waffle", "Waffle Notification Center", "1.0.0", "", []string{"panel"}},
	{"toren-on-screen-keyboard", "On-Screen Keyboard", "1.0.0", "", []string{"panel", "overlay"}},
	{"toren-overlay", "Overlay", "1.0.0", "", []string{"overlay"}},
	{"toren-polkit-ii", "Polkit", "1.0.0", "", []string{"panel"}},
	{"toren-polkit-waffle", "Waffle Polkit", "1.0.0", "", []string{"panel"}},
	{"toren-region-selector-ii", "Region Selector", "1.0.0", "", []string{"overlay"}},
	{"toren-screen-corners-ii", "Screen Corners", "1.0.0", "", []string{"overlay"}},
	{"toren-screen-snip-waffle", "Screen Snip", "1.0.0", "", []string{"overlay"}},
	{"toren-screen-translator", "Screen Translator", "1.0.0", "", []string{"panel", "overlay"}},
	{"toren-sidebar-right", "Sidebar Right", "1.0.0", "", []string{"panel"}},
	{"toren-task-view-waffle", "Waffle Task View", "1.0.0", "", []string{"panel"}},
	{"toren-wallpaper-selector", "Wallpaper Selector", "1.0.0", "", []string{"panel"}},
}

func pluginBuiltinByID(id string) (pluginBuiltin, bool) {
	for _, b := range pluginBuiltinList {
		if b.ID == id {
			return b, true
		}
	}
	return pluginBuiltin{}, false
}

// pluginBuiltinRoot finds the checkout's shell-desktop/plugins, the installed
// copy, or the test override. It is read at call time, like the other dirs.
func pluginBuiltinRoot() string {
	if dir := os.Getenv("TOREN_BUILTIN_PLUGINS_DIR"); dir != "" {
		return dir
	}
	if dir := os.Getenv("ASURA_BUILTIN_PLUGINS_DIR"); dir != "" {
		return dir
	}
	if _, err := os.Stat("/usr/share/toren/shell-desktop/plugins"); err == nil {
		return "/usr/share/toren/shell-desktop/plugins"
	}
	if dir, err := os.Getwd(); err == nil {
		for depth := 0; depth < 8; depth++ {
			candidate := filepath.Join(dir, "shell-desktop", "plugins")
			if _, err := os.Stat(candidate); err == nil {
				return candidate
			}
			dir = filepath.Dir(dir)
		}
	}
	return "/usr/share/toren/shell-desktop/plugins"
}
