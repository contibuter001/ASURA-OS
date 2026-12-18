package main

import (
	"encoding/json"
	"os"
	"path/filepath"
	"strings"
	"testing"
)

func pluginTestWriteFolder(t *testing.T, root, id, manifest string) {
	t.Helper()
	dir := filepath.Join(root, id)
	if err := os.MkdirAll(dir, 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(dir, "manifest.json"), []byte(manifest), 0o644); err != nil {
		t.Fatal(err)
	}
	for _, f := range []string{"main/Main.qml", "content/Widget.qml"} {
		p := filepath.Join(dir, f)
		if err := os.MkdirAll(filepath.Dir(p), 0o755); err != nil {
			t.Fatal(err)
		}
		if err := os.WriteFile(p, []byte("import QtQuick\n"), 0o644); err != nil {
			t.Fatal(err)
		}
	}
}

const pluginTestDesktopWidgetManifest = `{
  "id": "testwidget",
  "name": "Test Widget",
  "version": "1.0.0",
  "hosts": ["desktopWidget"],
  "entryPoints": {"main": "main/Main.qml", "content": "content/Widget.qml"}
}`

const pluginTestOldInterfaceManifest = `{
  "id": "oldiface",
  "name": "Old Interface",
  "version": "1.0.0",
  "hosts": ["slot:bar"],
  "interfaces": {"slot:bar": "0.9"},
  "entryPoints": {"main": "main/Main.qml", "content": "content/Widget.qml"}
}`

// TestReportPluginsEmptySlots: with no placement, every slot is empty and
// doctor fails, naming the built-in fallback for each.
func TestReportPluginsEmptySlots(t *testing.T) {
	_, _ = pluginTestEnv(t)
	out, code := captureStdout(func() int { return reportPlugins("", false) })
	if code != exitFail {
		t.Fatalf("reportPlugins(empty) code = %d, want %d", code, exitFail)
	}
	if !strings.Contains(out, "slot:bar is empty or broken; falls back to the built-in toren-bar-ii") {
		t.Fatalf("output missing the slot:bar fallback line: %s", out)
	}
	if !strings.Contains(out, "the lock must never be empty or broken") {
		t.Fatalf("output missing the lock rule note: %s", out)
	}
	if !strings.Contains(out, "toren plugin enable toren-lock-ii") {
		t.Fatalf("output missing the lock fix hint: %s", out)
	}
}

// TestReportPluginsBadManifest: an installed plugin whose manifest is invalid
// is reported.
func TestReportPluginsBadManifest(t *testing.T) {
	_, _ = pluginTestEnv(t)
	pluginTestWriteFolder(t, pluginDataRoot(), "bad", `{"id":"bad","version":"1.0.0","hosts":["desktopWidget"]}`)
	out, code := captureStdout(func() int { return reportPlugins("", false) })
	if code != exitFail {
		t.Fatalf("reportPlugins(bad manifest) code = %d, want %d", code, exitFail)
	}
	if !strings.Contains(out, "plugin bad manifest is invalid") {
		t.Fatalf("output missing the bad manifest problem: %s", out)
	}
}

// TestReportPluginsOldInterfaceVersion: a plugin written for an older
// interface version is flagged "needs update".
func TestReportPluginsOldInterfaceVersion(t *testing.T) {
	_, _ = pluginTestEnv(t)
	pluginTestWriteFolder(t, pluginDataRoot(), "oldiface", pluginTestOldInterfaceManifest)
	out, code := captureStdout(func() int { return reportPlugins("", false) })
	if code != exitFail {
		t.Fatalf("reportPlugins(old interface) code = %d, want %d", code, exitFail)
	}
	if !strings.Contains(out, "plugin oldiface needs update") {
		t.Fatalf("output missing the needs update problem: %s", out)
	}
}

// TestReportPluginsDuplicateID: the same id in two dev folders is a problem.
func TestReportPluginsDuplicateID(t *testing.T) {
	data, _ := pluginTestEnv(t)
	dev1 := filepath.Join(data, "dev1")
	dev2 := filepath.Join(data, "dev2")
	for _, d := range []string{dev1, dev2} {
		pluginTestWriteFolder(t, d, "dup", pluginTestDesktopWidgetManifest)
	}
	t.Setenv("ASURA_PLUGINS_DIR", dev1+":"+dev2)
	out, code := captureStdout(func() int { return reportPlugins("", false) })
	if code != exitFail {
		t.Fatalf("reportPlugins(duplicate) code = %d, want %d", code, exitFail)
	}
	if !strings.Contains(out, "duplicate plugin id testwidget") {
		t.Fatalf("output missing the duplicate id problem: %s", out)
	}
}

// TestReportPluginsFixResetsSlot: with --fix, a slot with no plugin is reset
// to its built-in default, and a second run then passes.
func TestReportPluginsFixResetsSlot(t *testing.T) {
	_, _ = pluginTestEnv(t)
	_, _ = captureStdout(func() int { return reportPlugins("", true) })
	body, err := os.ReadFile(pluginConfigFile())
	if err != nil {
		t.Fatal(err)
	}
	var state map[string]map[string]any
	if err := json.Unmarshal(body, &state); err != nil {
		t.Fatal(err)
	}
	for _, id := range []string{"toren-bar-ii", "toren-background-ii", "toren-lock-ii", "toren-launcher-ii", "toren-notifications-ii", "toren-osd-ii", "toren-session-ii"} {
		entry, ok := state[id]
		if !ok || entry["enabled"] != true {
			t.Fatalf("after fix, %s is not enabled: %v", id, state)
		}
	}
	out, code := captureStdout(func() int { return reportPlugins("", false) })
	if code != exitOK {
		t.Fatalf("reportPlugins after fix code = %d, want %d; out: %s", code, exitOK, out)
	}
}
