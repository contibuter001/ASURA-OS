package main

import (
	"bytes"
	"encoding/json"
	"os"
	"path/filepath"
	"strings"
	"testing"
)

func pageTestSandbox(t *testing.T) (dataHome, configHome string) {
	t.Helper()
	root := t.TempDir()
	home := filepath.Join(root, "home")
	dataHome = filepath.Join(root, "data")
	configHome = filepath.Join(root, "config")
	stateHome := filepath.Join(root, "state")
	for _, d := range []string{home, dataHome, configHome, stateHome} {
		if err := os.MkdirAll(d, 0o755); err != nil {
			t.Fatal(err)
		}
	}
	t.Setenv("HOME", home)
	t.Setenv("XDG_DATA_HOME", dataHome)
	t.Setenv("XDG_CONFIG_HOME", configHome)
	t.Setenv("XDG_STATE_HOME", stateHome)
	return dataHome, configHome
}

func runPageTestIO(args ...string) (int, string, string) {
	var out, errBuf bytes.Buffer
	pio := pluginIO{out: &out, err: &errBuf, in: strings.NewReader("")}
	code := pageDispatch(args, pio)
	return code, out.String(), errBuf.String()
}

func TestPageNewListAuditRemove(t *testing.T) {
	dataHome, _ := pageTestSandbox(t)

	// Built-in section shadowing is refused.
	for _, builtin := range []string{"desktop-shell", "global", "displays", "addons", "about"} {
		if c, _, errOut := runPageTestIO("new", builtin); c != exitFail || !strings.Contains(errOut, "shadowed") {
			t.Errorf("builtin section %q should be refused, got code=%d err=%q", builtin, c, errOut)
		}
	}

	// --dry-run writes nothing.
	if c, out, _ := runPageTestIO("new", "notes", "--title", "Notes", "--dry-run"); c != exitOK || !strings.Contains(out, "would scaffold") {
		t.Fatalf("dry-run failed: code=%d out=%q", c, out)
	}
	if _, err := os.Stat(filepath.Join(dataHome, "toren", "hub", "pages", "notes")); !os.IsNotExist(err) {
		t.Fatalf("dry-run must not write files")
	}

	// Real page creation.
	if c, _, errOut := runPageTestIO("new", "notes", "--title", "My Notes", "--icon", "edit"); c != exitOK {
		t.Fatalf("page new failed (%d): %s", c, errOut)
	}
	pageDir := filepath.Join(dataHome, "toren", "hub", "pages", "notes")
	for _, f := range []string{"Page.qml", "schema.js", "manifest.json"} {
		if _, err := os.Stat(filepath.Join(pageDir, f)); err != nil {
			t.Fatalf("missing %s: %v", f, err)
		}
	}
	var mf pageManifest
	rawMF, _ := os.ReadFile(filepath.Join(pageDir, "manifest.json"))
	if err := json.Unmarshal(rawMF, &mf); err != nil {
		t.Fatal(err)
	}
	if mf.ID != "notes" || mf.Title != "My Notes" || mf.Icon != "edit" || mf.Group != "Yours" || len(mf.Keywords) == 0 {
		t.Errorf("unexpected manifest: %+v", mf)
	}

	// Audit passes cleanly on scaffolded page.
	if c, out, errOut := runPageTestIO("audit", "notes"); c != exitOK {
		t.Fatalf("page audit failed (%d): %s\n%s", c, out, errOut)
	}

	// page list --json finds the page and its schema rows.
	c, listOut, _ := runPageTestIO("list", "--json")
	if c != exitOK {
		t.Fatalf("page list --json failed (%d)", c)
	}
	var listed []pageListEntry
	if err := json.Unmarshal([]byte(listOut), &listed); err != nil {
		t.Fatalf("invalid page list JSON %q: %v", listOut, err)
	}
	if len(listed) != 1 || listed[0].ID != "notes" || !listed[0].AuditOK || len(listed[0].Rows) == 0 {
		t.Fatalf("unexpected page list entries: %+v", listed)
	}

	// page remove deletes only the page folder.
	if c, _, errOut := runPageTestIO("remove", "notes"); c != exitOK {
		t.Fatalf("page remove failed (%d): %s", c, errOut)
	}
	if _, err := os.Stat(pageDir); !os.IsNotExist(err) {
		t.Errorf("page dir still exists after remove")
	}
}

func TestPageAuditBlocksUnsafeImportsSudoAndUndeclaredCommands(t *testing.T) {
	dir := t.TempDir()
	_ = os.WriteFile(filepath.Join(dir, "manifest.json"), []byte(`{"id":"bad","title":"Bad","icon":"tune","group":"Yours","keywords":["bad"]}`), 0o644)
	_ = os.WriteFile(filepath.Join(dir, "schema.js"), []byte(".pragma library\nvar rows = [];\n"), 0o644)
	_ = os.WriteFile(filepath.Join(dir, "Page.qml"), []byte(`import QtQuick
import Quickshell.Io
import qs.hub
import ThirdParty.Module
Item {
    Process { command: ["sudo", "id"] }
    Process { command: ["python3", "-c", "print(1)"] }
}
`), 0o644)

	res := pageAudit(dir, nil)
	if !pluginRuleBlocks(res, "internal-import") {
		t.Errorf("expected internal-import blocking finding, got %+v", res)
	}
	if !pluginRuleBlocks(res, "escalation") {
		t.Errorf("expected escalation (sudo) blocking finding, got %+v", res)
	}
	if !pluginRuleBlocks(res, "undeclared-command") {
		t.Errorf("expected undeclared-command blocking finding, got %+v", res)
	}
}

func TestPluginNewWithPageAndForPlugin(t *testing.T) {
	dataHome, _ := pageTestSandbox(t)
	pluginDir := filepath.Join(t.TempDir(), "pomodoro-widget")

	var out, errBuf bytes.Buffer
	pio := pluginIO{out: &out, err: &errBuf, in: strings.NewReader("")}
	if c := pluginDispatch([]string{"new", "pomodoro-widget", "--with-page", "--author", "QA <qa@example.com>", "--to", pluginDir}, pio); c != exitOK {
		t.Fatalf("plugin new --with-page failed (%d): %s\n%s", c, out.String(), errBuf.String())
	}
	for _, f := range []string{"hub/Page.qml", "hub/schema.js", "hub/manifest.json", "manifest.json"} {
		if _, err := os.Stat(filepath.Join(pluginDir, f)); err != nil {
			t.Errorf("missing %s: %v", f, err)
		}
	}
	// Plugin audit must pass cleanly even with hub/Page.qml importing qs.Ui.
	if res := pluginAudit(pluginDir, nil); len(res.Blocking) > 0 {
		t.Errorf("pluginAudit failed on --with-page scaffold: %+v", res.Blocking)
	}

	// Installing the plugin installs its bundled Settings page under ~/.local/share/toren/hub/pages/.
	out.Reset()
	errBuf.Reset()
	if c := pluginDispatch([]string{"install", "--yes", pluginDir}, pio); c != exitOK {
		t.Fatalf("plugin install failed (%d): %s\n%s", c, out.String(), errBuf.String())
	}
	installedPageDir := filepath.Join(dataHome, "toren", "hub", "pages", "pomodoro-widget")
	if _, err := os.Stat(filepath.Join(installedPageDir, "Page.qml")); err != nil {
		t.Fatalf("bundled hub page not installed to %s: %v", installedPageDir, err)
	}

	// Also verify standalone `toren page new --for-plugin` reads installed plugin's metadata.settings.
	if c, _, errOut := runPageTestIO("new", "pomo-custom", "--for-plugin", "pomodoro-widget"); c != exitOK {
		t.Fatalf("page new --for-plugin failed (%d): %s", c, errOut)
	}
	pomoPage := filepath.Join(dataHome, "toren", "hub", "pages", "pomo-custom", "Page.qml")
	body, _ := os.ReadFile(pomoPage)
	if !strings.Contains(string(body), "pluginApi.saveSetting") {
		t.Errorf("--for-plugin Page.qml should use pluginApi.saveSetting:\n%s", string(body))
	}
}
