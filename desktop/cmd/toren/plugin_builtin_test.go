package main

import (
	"bytes"
	"encoding/json"
	"os"
	"path/filepath"
	"strings"
	"testing"
)

func pluginTestPIO(out *bytes.Buffer) pluginIO {
	return pluginIO{out: out, err: &bytes.Buffer{}}
}

func TestPluginKnownHostsIncludeDesktopPieces(t *testing.T) {
	for _, host := range []string{
		"slot:bar", "slot:background", "slot:lock", "slot:launcher",
		"slot:notifications", "slot:osd", "slot:session", "panel", "overlay",
	} {
		if !pluginKnownHosts[host] {
			t.Errorf("host %s is not known", host)
		}
	}
	if !pluginContains(pluginSlotHosts, "slot:bar") {
		t.Error("slot:bar missing from pluginSlotHosts")
	}
}

func TestPluginInterfaceIDForHosts(t *testing.T) {
	cases := map[string]string{
		"slot:bar":           "bar@1",
		"slot:background":    "background@1",
		"slot:lock":          "lock@1",
		"slot:launcher":      "launcher@1",
		"slot:notifications": "notifications@1",
		"slot:osd":           "osd@1",
		"slot:session":       "session@1",
		"panel":              "panel@1",
		"overlay":            "overlay@1",
	}
	for host, want := range cases {
		if got := pluginInterfaceID(host); got != want {
			t.Errorf("pluginInterfaceID(%s) = %s, want %s", host, got, want)
		}
	}
}

func TestPluginBuiltinListMatchesGeneratedManifests(t *testing.T) {
	// The generated manifests are the source of truth for ids and hosts.
	entries, err := os.ReadDir("../../../shell-desktop/plugins")
	if err != nil {
		t.Skipf("built-in plugin tree not found: %v", err)
	}
	seen := map[string]bool{}
	for _, entry := range entries {
		if !entry.IsDir() {
			continue
		}
		path := filepath.Join("../../../shell-desktop/plugins", entry.Name(), "manifest.json")
		body, err := os.ReadFile(path)
		if err != nil {
			t.Fatalf("read %s: %v", path, err)
		}
		var man struct {
			ID    string   `json:"id"`
			Hosts []string `json:"hosts"`
		}
		if err := json.Unmarshal(body, &man); err != nil {
			t.Fatalf("parse %s: %v", path, err)
		}
		if seen[man.ID] {
			t.Errorf("duplicate builtin id %s", man.ID)
		}
		seen[man.ID] = true
	}
	for _, b := range pluginBuiltinList {
		if !seen[b.ID] {
			t.Errorf("builtin %s has no generated manifest", b.ID)
		}
	}
	if len(pluginBuiltinList) != len(seen) {
		t.Errorf("builtin list has %d, manifests %d", len(pluginBuiltinList), len(seen))
	}
}

func TestPluginCatalogSlotFilter(t *testing.T) {
	out := &bytes.Buffer{}
	code := pluginDispatch([]string{"catalog", "--json", "--slot", "slot:bar"}, pluginTestPIO(out))
	if code != exitOK {
		t.Fatalf("catalog exit %d: %s", code, out.String())
	}
	var entries []pluginCatalogEntry
	if err := json.Unmarshal(out.Bytes(), &entries); err != nil {
		t.Fatalf("catalog json: %v: %s", err, out.String())
	}
	if len(entries) == 0 {
		t.Fatal("no entries for slot:bar")
	}
	for _, e := range entries {
		if !strings.Contains(strings.Join(e.Hosts, ","), "slot:bar") {
			t.Errorf("entry %s lacks slot:bar host: %v", e.ID, e.Hosts)
		}
	}
}

func TestPluginCloneBuiltin(t *testing.T) {
	root := t.TempDir()
	t.Setenv("TOREN_BUILTIN_PLUGINS_DIR", "../../../shell-desktop/plugins")
	t.Setenv("HOME", root)
	out := &bytes.Buffer{}
	code := pluginDispatch([]string{"clone", "toren-bar-ii", "--to", root, "--id", "bar-copy"}, pluginTestPIO(out))
	if code != exitOK {
		t.Fatalf("clone exit %d: %s", code, out.String())
	}
	body, err := os.ReadFile(filepath.Join(root, "bar-copy", "manifest.json"))
	if err != nil {
		t.Fatalf("clone left no manifest: %v", err)
	}
	var man struct {
		ID       string `json:"id"`
		Official bool   `json:"official"`
	}
	if err := json.Unmarshal(body, &man); err != nil {
		t.Fatal(err)
	}
	if man.ID != "bar-copy" || man.Official {
		t.Fatalf("clone manifest = %+v", man)
	}
}

func TestPluginEnableBuiltinSlotSwap(t *testing.T) {
	_, _ = pluginTestEnv(t)
	place := filepath.Join("..", "..", "..", "shell", "scripts", "toren-plugins-place")
	t.Setenv("ASURA_PLUGINS_PLACE", place)
	out := &bytes.Buffer{}
	code := pluginDispatch([]string{"enable", "toren-bar-ii", "--slot", "slot:bar"}, pluginTestPIO(out))
	if code != exitOK {
		t.Fatalf("enable exit %d: %s", code, out.String())
	}
	state := pluginReadState()
	st, ok := state["toren-bar-ii"]
	if !ok || !st.enabled || st.host != "slot:bar" {
		t.Fatalf("slot state = %+v", state)
	}
}

func TestPluginDisableBuiltinSlot(t *testing.T) {
	_, _ = pluginTestEnv(t)
	place := filepath.Join("..", "..", "..", "shell", "scripts", "toren-plugins-place")
	t.Setenv("ASURA_PLUGINS_PLACE", place)
	out := &bytes.Buffer{}
	pio := pluginTestPIO(out)
	if code := pluginDispatch([]string{"enable", "toren-bar-ii", "--slot", "slot:bar"}, pio); code != exitOK {
		t.Fatalf("enable exit %d: %s", code, out.String())
	}
	out.Reset()
	if code := pluginDispatch([]string{"disable", "toren-bar-ii"}, pio); code != exitOK {
		t.Fatalf("disable exit %d: %s", code, out.String())
	}
	state := pluginReadState()
	st, ok := state["toren-bar-ii"]
	if !ok || st.enabled {
		t.Fatalf("slot state after disable = %+v", state)
	}
}

func TestPluginBuiltinManifestsValidate(t *testing.T) {
	for _, b := range pluginBuiltinList {
		path := filepath.Join("../../../shell-desktop/plugins", b.ID)
		if _, err := pluginValidateManifest(path, map[string]bool{}); err != nil {
			t.Errorf("builtin %s: %v", b.ID, err)
		}
	}
}
