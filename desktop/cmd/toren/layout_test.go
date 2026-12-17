package main

import (
	"bytes"
	"os"
	"strings"
	"testing"

	"toren/desktop/internal/runner/runnertest"
)

func TestRenderLayoutLua(t *testing.T) {
	st := layoutState{Workspaces: map[string]string{"10": "master", "2": "scroll", "5": "float", "1": "tile"}}
	got := renderLayoutLua(st)
	for _, want := range []string{
		`hl.workspace_rule({ workspace = "1", layout = "dwindle" })`,
		`hl.workspace_rule({ workspace = "2", layout = "scrolling" })`,
		`hl.window_rule({ name = "toren-layout-float-5", match = { workspace = "5" }, float = true })`,
		`hl.workspace_rule({ workspace = "10", layout = "master" })`,
	} {
		if !strings.Contains(got, want) {
			t.Errorf("layouts.lua lacks %s:\n%s", want, got)
		}
	}
	if strings.Index(got, `workspace = "2"`) > strings.Index(got, `workspace = "10"`) {
		t.Errorf("workspaces are not in numeric order:\n%s", got)
	}
}

func TestNextLayoutCycles(t *testing.T) {
	if got := nextLayout("tile", 1); got != "scroll" {
		t.Errorf("after tile: %s", got)
	}
	if got := nextLayout("float", 1); got != "tile" {
		t.Errorf("after float: %s", got)
	}
	if got := nextLayout("tile", -1); got != "float" {
		t.Errorf("before tile: %s", got)
	}
}

func TestLayoutSetFloatAndBack(t *testing.T) {
	cfg := t.TempDir()
	t.Setenv("XDG_CONFIG_HOME", cfg)
	t.Setenv("XDG_RUNTIME_DIR", t.TempDir())

	clients := `[{"address":"0xa","floating":false,"workspace":{"id":3}},` +
		`{"address":"0xb","floating":true,"workspace":{"id":3}},` +
		`{"address":"0xc","floating":false,"workspace":{"id":4}}]`
	fake := runnertest.New().
		Out("hyprctl -j activeworkspace", `{"id":3,"name":"3"}`).
		Out("hyprctl reload", "ok").
		Out("hyprctl -r eval return true", "ok").
		Out("hyprctl -j clients", clients).
		Out(`hyprctl dispatch hl.dsp.window.float({ action = "enable", window = "address:0xa" })`, "ok").
		Out(`notify-send -a Toren -r 47213 -t 1500 -i view-grid-symbolic Workspace 3: Floating layout`, "")

	var out, errOut bytes.Buffer
	if code := layoutMain([]string{"set", "float"}, &out, &errOut, fake.Run); code != exitOK {
		t.Fatalf("set float = %d: %s", code, errOut.String())
	}
	// only the tiled window on workspace 3 was floated
	if !fake.Ran(`hyprctl dispatch hl.dsp.window.float({ action = "enable", window = "address:0xa" })`) {
		t.Error("the tiled window was not floated")
	}
	for _, c := range fake.Calls() {
		if strings.Contains(c, "0xb") || strings.Contains(c, "0xc") {
			t.Errorf("touched a window it should not: %s", c)
		}
	}
	lua, _ := os.ReadFile(layoutLuaPath())
	if !strings.Contains(string(lua), `"toren-layout-float-3"`) {
		t.Errorf("layouts.lua has no float rule for workspace 3:\n%s", lua)
	}

	// back to tiling: only the window toren floated is tiled again
	clientsFloated := `[{"address":"0xa","floating":true,"workspace":{"id":3}},` +
		`{"address":"0xb","floating":true,"workspace":{"id":3}}]`
	fake = runnertest.New().
		Out("hyprctl -j activeworkspace", `{"id":3,"name":"3"}`).
		Out("hyprctl reload", "ok").
		Out("hyprctl -r eval return true", "ok").
		Out("hyprctl -j clients", clientsFloated).
		Out(`hyprctl dispatch hl.dsp.window.float({ action = "disable", window = "address:0xa" })`, "ok").
		Out(`notify-send -a Toren -r 47213 -t 1500 -i view-grid-symbolic Workspace 3: Tiling layout`, "")
	out.Reset()
	if code := layoutMain([]string{"set", "tile"}, &out, &errOut, fake.Run); code != exitOK {
		t.Fatalf("set tile = %d: %s", code, errOut.String())
	}
	if !fake.Ran(`hyprctl dispatch hl.dsp.window.float({ action = "disable", window = "address:0xa" })`) {
		t.Error("the window toren floated was not tiled again")
	}
	if fake.Ran(`hyprctl dispatch hl.dsp.window.float({ action = "disable", window = "address:0xb" })`) {
		t.Error("a window the app floated itself was tiled")
	}
	if st := loadLayoutState(layoutStatePath()); st.Workspaces["3"] != "tile" {
		t.Errorf("state = %v", st.Workspaces)
	}
}

func TestFloatShrinksTheWindowsItFloats(t *testing.T) {
	t.Setenv("XDG_CONFIG_HOME", t.TempDir())
	t.Setenv("XDG_RUNTIME_DIR", t.TempDir())

	// One tiled window filling a 1920x1080 monitor with a 40 px bar on top, and
	// one window the app floated itself.
	before := `[{"address":"0xa","floating":false,"monitor":0,"at":[0,40],"size":[1920,1040],"workspace":{"id":2}},` +
		`{"address":"0xb","floating":true,"monitor":0,"at":[100,100],"size":[400,300],"workspace":{"id":2}}]`
	after := `[{"address":"0xa","floating":true,"monitor":0,"at":[0,40],"size":[1920,1040],"workspace":{"id":2}},` +
		`{"address":"0xb","floating":true,"monitor":0,"at":[100,100],"size":[400,300],"workspace":{"id":2}}]`
	shrunk := `[{"address":"0xa","floating":true,"monitor":0,"at":[384,222],"size":[1152,676],"workspace":{"id":2}},` +
		`{"address":"0xb","floating":true,"monitor":0,"at":[100,100],"size":[400,300],"workspace":{"id":2}}]`
	monitors := `[{"id":0,"x":0,"y":0,"width":1920,"height":1080,"scale":1,"reserved":[0,40,0,0]}]`
	fake := runnertest.New().
		Out("hyprctl -j activeworkspace", `{"id":2,"name":"2"}`).
		Out("hyprctl reload", "ok").
		Out("hyprctl -r eval return true", "ok").
		Out("hyprctl -j clients", before).
		Out("hyprctl -j clients", after).
		Out("hyprctl -j clients", shrunk).
		Out("hyprctl -j monitors", monitors).
		Out(`hyprctl dispatch hl.dsp.window.float({ action = "enable", window = "address:0xa" })`, "ok").
		Out(`hyprctl dispatch hl.dsp.window.resize({ x = 1152, y = 676, window = "address:0xa" })`, "ok").
		Out(`hyprctl dispatch hl.dsp.window.move({ x = 384, y = 222, window = "address:0xa" })`, "ok").
		Out(`notify-send -a Toren -r 47213 -t 1500 -i view-grid-symbolic Workspace 2: Floating layout`, "")

	var out, errOut bytes.Buffer
	if code := layoutMain([]string{"set", "float"}, &out, &errOut, fake.Run); code != exitOK {
		t.Fatalf("set float = %d: %s", code, errOut.String())
	}
	if !fake.Ran(`hyprctl dispatch hl.dsp.window.resize({ x = 1152, y = 676, window = "address:0xa" })`) {
		t.Errorf("the floated window was not shrunk to 60%% x 65%% of the usable area; calls:\n%s",
			strings.Join(fake.Calls(), "\n"))
	}
	if !fake.Ran(`hyprctl dispatch hl.dsp.window.move({ x = 384, y = 222, window = "address:0xa" })`) {
		t.Error("the floated window was not centred in the usable area")
	}
	for _, c := range fake.Calls() {
		if strings.Contains(c, "0xb") {
			t.Errorf("touched a window the app floated itself: %s", c)
		}
	}
}

func TestFloatBoxCascades(t *testing.T) {
	x0, y0, _, _ := floatBox(0, 3, 0, 0, 1000, 1000)
	x1, y1, _, _ := floatBox(1, 3, 0, 0, 1000, 1000)
	if x1-x0 != floatStep || y1-y0 != floatStep {
		t.Errorf("second window at (%d,%d), first at (%d,%d): want a %d px step", x1, y1, x0, y0, floatStep)
	}
	if x, y, w, h := floatBox(2, 3, 0, 0, 1000, 1000); x+w > 1000 || y+h > 1000 {
		t.Errorf("last window (%d,%d %dx%d) leaves the area", x, y, w, h)
	}
}

func TestLayoutRejectsUnknown(t *testing.T) {
	t.Setenv("XDG_CONFIG_HOME", t.TempDir())
	fake := runnertest.New().Out("hyprctl -j activeworkspace", `{"id":1,"name":"1"}`)
	var out, errOut bytes.Buffer
	if code := layoutMain([]string{"set", "spiral"}, &out, &errOut, fake.Run); code != exitUsage {
		t.Errorf("set spiral = %d, want %d", code, exitUsage)
	}
}

func TestLayoutSetAllWorkspaces(t *testing.T) {
	cfg := t.TempDir()
	t.Setenv("XDG_CONFIG_HOME", cfg)
	t.Setenv("XDG_RUNTIME_DIR", t.TempDir())

	fake := runnertest.New().
		Out("hyprctl workspaces -j", `[{"id":1,"name":"1"},{"id":2,"name":"2"}]`).
		Out("hyprctl reload", "ok").
		Out("hyprctl -r eval return true", "ok").
		Out("notify-send -a Toren -r 47213 -t 1500 -i view-grid-symbolic Workspace 1: Tiling layout", "").
		Out("notify-send -a Toren -r 47213 -t 1500 -i view-grid-symbolic Workspace 2: Tiling layout", "")
	var out, errOut bytes.Buffer
	if code := layoutMain([]string{"set", "tile", "--workspace", "all"}, &out, &errOut, fake.Run); code != exitOK {
		t.Fatalf("set tile --workspace all = %d: %s", code, errOut.String())
	}
	st := loadLayoutState(layoutStatePath())
	if st.Workspaces["1"] != "tile" || st.Workspaces["2"] != "tile" {
		t.Errorf("state = %v, want both workspaces set to tile", st.Workspaces)
	}
}

func TestLayoutSetAllWorkspacesFloat(t *testing.T) {
	cfg := t.TempDir()
	t.Setenv("XDG_CONFIG_HOME", cfg)
	t.Setenv("XDG_RUNTIME_DIR", t.TempDir())

	clients := `[{"address":"0xa","floating":false,"workspace":{"id":1}},{"address":"0xb","floating":true,"workspace":{"id":1}}]`
	fake := runnertest.New().
		Out("hyprctl workspaces -j", `[{"id":1,"name":"1"}]`).
		Out("hyprctl reload", "ok").
		Out("hyprctl -r eval return true", "ok").
		Out("hyprctl -j clients", clients).
		Out(`hyprctl dispatch hl.dsp.window.float({ action = "enable", window = "address:0xa" })`, "ok").
		Out("notify-send -a Toren -r 47213 -t 1500 -i view-grid-symbolic Workspace 1: Floating layout", "")
	var out, errOut bytes.Buffer
	if code := layoutMain([]string{"set", "float", "--workspace", "all"}, &out, &errOut, fake.Run); code != exitOK {
		t.Fatalf("set float --workspace all = %d: %s", code, errOut.String())
	}
	if !fake.Ran(`hyprctl dispatch hl.dsp.window.float({ action = "enable", window = "address:0xa" })`) {
		t.Error("the tiled window was not floated")
	}
	st := loadLayoutState(layoutStatePath())
	if st.Workspaces["1"] != "float" {
		t.Errorf("state = %v, want workspace 1 float", st.Workspaces)
	}
}
