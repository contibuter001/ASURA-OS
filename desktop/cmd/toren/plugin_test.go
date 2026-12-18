package main

import (
	"bytes"
	"encoding/json"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"testing"
)

// pluginTestWrite lays a plugin tree under a fresh temp dir: manifest.json plus
// the named entry files, each with placeholder content. It returns the dir.
func pluginTestWrite(t *testing.T, manifestJSON string, files ...string) string {
	t.Helper()
	dir := t.TempDir()
	if err := os.WriteFile(filepath.Join(dir, "manifest.json"), []byte(manifestJSON), 0o644); err != nil {
		t.Fatal(err)
	}
	for _, f := range files {
		p := filepath.Join(dir, f)
		if err := os.MkdirAll(filepath.Dir(p), 0o755); err != nil {
			t.Fatal(err)
		}
		if err := os.WriteFile(p, []byte("// placeholder\n"), 0o644); err != nil {
			t.Fatal(err)
		}
	}
	return dir
}

// a well-formed manifest with both entry points present.
const pluginGoodManifest = `{
  "id": "weathercard",
  "name": "Weather Card",
  "version": "1.2.0",
  "hosts": ["desktopWidget", "topbarGlyph"],
  "entryPoints": { "main": "service/Main.qml", "content": "content/Widget.qml" }
}`

func TestPluginValidateManifestGood(t *testing.T) {
	dir := pluginTestWrite(t, pluginGoodManifest, "service/Main.qml", "content/Widget.qml")
	m, err := pluginValidateManifest(dir, map[string]bool{"clock": true})
	if err != nil {
		t.Fatalf("valid manifest rejected: %v", err)
	}
	if m.ID != "weathercard" || m.Version != "1.2.0" {
		t.Fatalf("parsed %+v", m)
	}
}

func TestPluginValidateManifestRejections(t *testing.T) {
	reserved := map[string]bool{"clock": true, "launcher": true}
	cases := []struct {
		name     string
		manifest string
		files    []string
		want     string
	}{
		{
			name: "reserved id",
			manifest: `{"id":"clock","name":"Impostor","version":"1.0.0",
				"hosts":["topbarGlyph"],"entryPoints":{"main":"service/Main.qml","content":"content/Widget.qml"}}`,
			files: []string{"service/Main.qml", "content/Widget.qml"},
			want:  "reserved",
		},
		{
			name: "missing entry point file",
			manifest: `{"id":"noentry","name":"No Entry","version":"1.0.0",
				"hosts":["topbarGlyph"],"entryPoints":{"main":"service/Main.qml","content":"content/Widget.qml"}}`,
			files: []string{"service/Main.qml"}, // content missing
			want:  "does not exist",
		},
		{
			name: "escaping entry point",
			manifest: `{"id":"escape","name":"Escape","version":"1.0.0",
				"hosts":["topbarGlyph"],"entryPoints":{"main":"../outside.qml","content":"content/Widget.qml"}}`,
			files: []string{"content/Widget.qml"},
			want:  "relative path",
		},
		{
			name: "bad host",
			manifest: `{"id":"badhost","name":"Bad Host","version":"1.0.0",
				"hosts":["islandGlyph"],"entryPoints":{"main":"service/Main.qml","content":"content/Widget.qml"}}`,
			files: []string{"service/Main.qml", "content/Widget.qml"},
			want:  "unknown host",
		},
		{
			name: "no hosts",
			manifest: `{"id":"nohost","name":"No Host","version":"1.0.0",
				"hosts":[],"entryPoints":{"main":"service/Main.qml","content":"content/Widget.qml"}}`,
			files: []string{"service/Main.qml", "content/Widget.qml"},
			want:  "no hosts",
		},
		{
			name: "bad id",
			manifest: `{"id":"Bad Id","name":"Bad","version":"1.0.0",
				"hosts":["topbarGlyph"],"entryPoints":{"main":"service/Main.qml","content":"content/Widget.qml"}}`,
			files: []string{"service/Main.qml", "content/Widget.qml"},
			want:  "lowercase",
		},
		{
			name: "missing version",
			manifest: `{"id":"nover","name":"No Ver",
				"hosts":["topbarGlyph"],"entryPoints":{"main":"service/Main.qml","content":"content/Widget.qml"}}`,
			files: []string{"service/Main.qml", "content/Widget.qml"},
			want:  "version",
		},
	}
	for _, c := range cases {
		t.Run(c.name, func(t *testing.T) {
			dir := pluginTestWrite(t, c.manifest, c.files...)
			_, err := pluginValidateManifest(dir, reserved)
			if err == nil {
				t.Fatalf("want error containing %q, got nil", c.want)
			}
			if !strings.Contains(err.Error(), c.want) {
				t.Fatalf("error %q, want substring %q", err, c.want)
			}
		})
	}
}

// TestPluginValidateManifestSymlink rejects a plugin that ships a symlink
// anywhere in its tree.
func TestPluginValidateManifestSymlink(t *testing.T) {
	dir := pluginTestWrite(t, pluginGoodManifest, "service/Main.qml", "content/Widget.qml")
	if err := os.Symlink("/etc/passwd", filepath.Join(dir, "content", "sneaky.qml")); err != nil {
		t.Skipf("symlink not supported here: %v", err)
	}
	_, err := pluginValidateManifest(dir, map[string]bool{})
	if err == nil || !strings.Contains(err.Error(), "symlink") {
		t.Fatalf("symlink must be rejected, got %v", err)
	}
}

// TestPluginSafeRel pins the relative-path guard entry-point validation relies on.
func TestPluginSafeRel(t *testing.T) {
	good := []string{"a.qml", "service/Main.qml", "./x/y.qml"}
	bad := []string{"", "/abs/path.qml", "../escape.qml", "a/../../b.qml"}
	for _, p := range good {
		if !pluginSafeRel(p) {
			t.Errorf("pluginSafeRel(%q) = false, want true", p)
		}
	}
	for _, p := range bad {
		if pluginSafeRel(p) {
			t.Errorf("pluginSafeRel(%q) = true, want false", p)
		}
	}
}

// TestPluginReservedIDs checks the built-in widget ids are reserved, whether
// they come from the catalogue file or the fallback set, and that a made-up id
// is not.
func TestPluginReservedIDs(t *testing.T) {
	reserved := pluginReservedIDs()
	for _, id := range []string{"clock", "launcher", "cputemp", "ai"} {
		if !reserved[id] {
			t.Errorf("built-in id %q not reserved", id)
		}
	}
	if reserved["totally-made-up"] {
		t.Error("a non-built-in id must not be reserved")
	}
}

// pluginTestEnv points every directory the tool reads at a fresh temp tree and
// returns the data root and the dev-override root.
func pluginTestEnv(t *testing.T) (data, dev string) {
	t.Helper()
	root := t.TempDir()
	t.Setenv("HOME", root)
	t.Setenv("XDG_DATA_HOME", filepath.Join(root, "data"))
	t.Setenv("XDG_CONFIG_HOME", filepath.Join(root, "config"))
	t.Setenv("XDG_STATE_HOME", filepath.Join(root, "state"))
	t.Setenv("XDG_CACHE_HOME", filepath.Join(root, "cache"))
	dev = filepath.Join(root, "dev")
	t.Setenv("ASURA_PLUGINS_DIR", dev)
	return pluginDataRoot(), dev
}

func pluginTestPutManifest(t *testing.T, dir, manifest string) {
	t.Helper()
	if err := os.MkdirAll(dir, 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(dir, "manifest.json"), []byte(manifest), 0o644); err != nil {
		t.Fatal(err)
	}
}

// TestPluginListRows merges an installed plugin and a dev override with the
// plugins.json placement, marking each row's source.
func TestPluginListRows(t *testing.T) {
	data, dev := pluginTestEnv(t)
	installed := filepath.Join(data, "weathercard")
	pluginTestPutManifest(t, installed, pluginGoodManifest)
	devDir := filepath.Join(dev, "devcard")
	pluginTestPutManifest(t, devDir, `{"id":"devcard","name":"Dev Card","version":"9.9.9","hosts":["topbarGlyph"],
		"entryPoints":{"main":"service/Main.qml","content":"content/Widget.qml"}}`)
	if err := os.MkdirAll(filepath.Dir(pluginConfigFile()), 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(pluginConfigFile(), []byte(`{"weathercard":{"enabled":true,"host":"topbarGlyph"}}`), 0o644); err != nil {
		t.Fatal(err)
	}

	byID := map[string]pluginRow{}
	rows := pluginListRows()
	for _, r := range rows {
		byID[r.ID] = r
	}
	got, ok := byID["weathercard"]
	if !ok {
		t.Fatalf("installed plugin missing from list: %+v", rows)
	}
	if got.Source != "installed" || got.Version != "1.2.0" || !got.Enabled || got.Host != "topbarGlyph" || got.Dir != installed {
		t.Fatalf("installed row = %+v", got)
	}
	dev1, ok := byID["devcard"]
	if !ok || dev1.Source != "dev" || dev1.Version != "9.9.9" || dev1.Dir != devDir {
		t.Fatalf("dev row = %+v (rows %+v)", dev1, rows)
	}
	if len(rows) != 2 {
		t.Fatalf("want 2 rows, got %d: %+v", len(rows), rows)
	}
}

// TestPluginListDevShadowsInstalled checks a dev override shadows an installed
// plugin of the same id, listed once and marked dev, as discover.sh loads it.
func TestPluginListDevShadowsInstalled(t *testing.T) {
	data, dev := pluginTestEnv(t)
	pluginTestPutManifest(t, filepath.Join(data, "dup"), `{"id":"dup","name":"Dup","version":"1.0.0"}`)
	pluginTestPutManifest(t, filepath.Join(dev, "dup"), `{"id":"dup","name":"Dup","version":"2.0.0"}`)
	rows := pluginListRows()
	if len(rows) != 1 || rows[0].Source != "dev" || rows[0].Version != "2.0.0" {
		t.Fatalf("dev override must win: %+v", rows)
	}
}

func pluginTestGitEnv() []string {
	return append(os.Environ(),
		"GIT_AUTHOR_NAME=t", "GIT_AUTHOR_EMAIL=t@example.com",
		"GIT_COMMITTER_NAME=t", "GIT_COMMITTER_EMAIL=t@example.com")
}

func pluginTestRun(t *testing.T, dir string, args ...string) string {
	t.Helper()
	command := exec.Command("git", append([]string{"-C", dir}, args...)...)
	command.Env = pluginTestGitEnv()
	out, err := command.CombinedOutput()
	if err != nil {
		t.Fatalf("git %v: %v: %s", args, err, out)
	}
	return string(out)
}

func pluginTestManifest(id, name string) string {
	return `{
  "id": "` + id + `",
  "name": "` + name + `",
  "version": "1.0.0",
  "hosts": ["desktopWidget"],
  "entryPoints": {"main": "main/Main.qml", "content": "content/Widget.qml"}
}
`
}

// pluginTestSetupRepo creates a git repo with one commit containing the given
// manifest plus the entry point files.
func pluginTestSetupRepo(t *testing.T, dir, manifest string) string {
	t.Helper()
	if err := os.MkdirAll(dir, 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(dir, "manifest.json"), []byte(manifest), 0o644); err != nil {
		t.Fatal(err)
	}
	for _, f := range []string{"main/Main.qml", "content/Widget.qml"} {
		if err := os.MkdirAll(filepath.Dir(filepath.Join(dir, f)), 0o755); err != nil {
			t.Fatal(err)
		}
		if err := os.WriteFile(filepath.Join(dir, f), []byte("import QtQuick\nItem { }\n"), 0o644); err != nil {
			t.Fatal(err)
		}
	}
	pluginTestRun(t, dir, "init", "-q")
	pluginTestRun(t, dir, "add", ".")
	pluginTestRun(t, dir, "commit", "-q", "-m", "init")
	return dir
}

func TestPluginUpdatePullsAndReaudits(t *testing.T) {
	root := t.TempDir()
	data := filepath.Join(root, "data")
	t.Setenv("XDG_DATA_HOME", data)
	t.Setenv("HOME", root)
	dataRoot := filepath.Join(data, "toren", "plugins")
	if err := os.MkdirAll(dataRoot, 0o755); err != nil {
		t.Fatal(err)
	}
	origin := pluginTestSetupRepo(t, filepath.Join(root, "origin"), pluginTestManifest("up-test", "Up v1"))
	pluginDir := filepath.Join(dataRoot, "up-test")
	if out, err := exec.Command("git", "clone", "-q", origin, pluginDir).CombinedOutput(); err != nil {
		t.Fatalf("clone: %v: %s", err, out)
	}
	out := &bytes.Buffer{}
	pio := pluginIO{out: out}
	if err := pluginUpdatePlugin(pio, "up-test"); err != nil {
		t.Fatalf("update: %v (out: %s)", err, out.String())
	}
	if !strings.Contains(out.String(), "updated") {
		t.Fatalf("update output missing updated: %s", out.String())
	}
	if err := os.WriteFile(filepath.Join(origin, "manifest.json"), []byte(pluginTestManifest("up-test", "Up v2")), 0o644); err != nil {
		t.Fatal(err)
	}
	pluginTestRun(t, origin, "add", ".")
	pluginTestRun(t, origin, "commit", "-q", "-m", "v2")
	if err := pluginUpdatePlugin(pio, "up-test"); err != nil {
		t.Fatalf("update2: %v", err)
	}
	body, err := os.ReadFile(filepath.Join(pluginDir, "manifest.json"))
	if err != nil {
		t.Fatal(err)
	}
	var man struct {
		Name string `json:"name"`
	}
	if err := json.Unmarshal(body, &man); err != nil {
		t.Fatal(err)
	}
	if man.Name != "Up v2" {
		t.Fatalf("manifest name = %q, want Up v2", man.Name)
	}
}

func TestPluginUpdateRollsBackOnInvalidManifest(t *testing.T) {
	root := t.TempDir()
	data := filepath.Join(root, "data")
	t.Setenv("XDG_DATA_HOME", data)
	t.Setenv("HOME", root)
	dataRoot := filepath.Join(data, "toren", "plugins")
	if err := os.MkdirAll(dataRoot, 0o755); err != nil {
		t.Fatal(err)
	}
	origin := pluginTestSetupRepo(t, filepath.Join(root, "origin"), pluginTestManifest("up-bad", "Up v1"))
	pluginDir := filepath.Join(dataRoot, "up-bad")
	if out, err := exec.Command("git", "clone", "-q", origin, pluginDir).CombinedOutput(); err != nil {
		t.Fatalf("clone: %v: %s", err, out)
	}
	if err := os.WriteFile(filepath.Join(origin, "manifest.json"), []byte(`{"id":"up-bad","version":"1.0.0"}`), 0o644); err != nil {
		t.Fatal(err)
	}
	pluginTestRun(t, origin, "add", ".")
	pluginTestRun(t, origin, "commit", "-q", "-m", "bad")
	out := &bytes.Buffer{}
	pio := pluginIO{out: out}
	if err := pluginUpdatePlugin(pio, "up-bad"); err == nil {
		t.Fatal("update should fail on an invalid manifest")
	}
	body, err := os.ReadFile(filepath.Join(pluginDir, "manifest.json"))
	if err != nil {
		t.Fatal(err)
	}
	if !strings.Contains(string(body), "Up v1") {
		t.Fatalf("rollback did not restore the manifest: %s", body)
	}
}

func TestPluginUpdateCommandTarget(t *testing.T) {
	root := t.TempDir()
	data := filepath.Join(root, "data")
	t.Setenv("XDG_DATA_HOME", data)
	t.Setenv("HOME", root)
	dataRoot := filepath.Join(data, "toren", "plugins")
	if err := os.MkdirAll(dataRoot, 0o755); err != nil {
		t.Fatal(err)
	}
	origin := pluginTestSetupRepo(t, filepath.Join(root, "origin"), pluginTestManifest("up-cmd", "Up"))
	pluginDir := filepath.Join(dataRoot, "up-cmd")
	if out, err := exec.Command("git", "clone", "-q", origin, pluginDir).CombinedOutput(); err != nil {
		t.Fatalf("clone: %v: %s", err, out)
	}
	out := &bytes.Buffer{}
	pio := pluginIO{out: out, err: &bytes.Buffer{}}
	code := pluginDispatch([]string{"update", "up-cmd"}, pio)
	if code != exitOK {
		t.Fatalf("update exit %d: %s", code, out.String())
	}
	if !strings.Contains(out.String(), "updated") {
		t.Fatalf("update output: %s", out.String())
	}
}
