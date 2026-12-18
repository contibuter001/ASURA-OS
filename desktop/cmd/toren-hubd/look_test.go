package main

import (
	"bytes"
	"encoding/json"
	"os"
	"path/filepath"
	"testing"
)

func TestLookMode(t *testing.T) {
	home := t.TempDir()
	t.Setenv("HOME", home)
	t.Setenv("XDG_CONFIG_HOME", filepath.Join(home, ".config"))
	t.Setenv("XDG_STATE_HOME", filepath.Join(home, ".local", "state"))

	// Default mode
	if m := currentMode(); m != "dark" {
		t.Errorf("expected default mode 'dark', got %q", m)
	}

	// Set mode to light
	if err := setMode("light"); err != nil {
		t.Fatalf("setMode failed: %v", err)
	}
	if m := currentMode(); m != "light" {
		t.Errorf("expected mode 'light', got %q", m)
	}

	// Reject invalid mode
	if err := setMode("neon"); err == nil {
		t.Fatal("expected error for invalid mode 'neon', got nil")
	}

	// Write a user look and confirm listLooks includes it with yours=true.
	lookDir := filepath.Join(home, ".config", "toren", "themes", "custom-look")
	if err := os.MkdirAll(lookDir, 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(lookDir, "theme.json"), []byte(`{"name":"custom-look","title":"Custom Look","wallpaper":"pic.png","mode":"dark","scheme":"scheme-tonal-spot"}`), 0o644); err != nil {
		t.Fatal(err)
	}

	// Capture stdout from listLooks.
	oldStdout := os.Stdout
	r, w, err := os.Pipe()
	if err != nil {
		t.Fatal(err)
	}
	os.Stdout = w
	listErr := listLooks()
	_ = w.Close()
	os.Stdout = oldStdout
	if listErr != nil {
		t.Fatalf("listLooks failed: %v", listErr)
	}
	var buf bytes.Buffer
	_, _ = buf.ReadFrom(r)
	var out struct {
		Looks []namedLook `json:"looks"`
	}
	if err := json.Unmarshal(buf.Bytes(), &out); err != nil {
		t.Fatalf("invalid listLooks json %q: %v", buf.String(), err)
	}
	var found bool
	for _, l := range out.Looks {
		if l.Name == "custom-look" && l.Yours && l.WallpaperPath == filepath.Join(lookDir, "pic.png") {
			found = true
		}
	}
	if !found {
		t.Fatalf("expected user look with yours=true in listLooks output, got %+v", out.Looks)
	}
}
