package main

import (
	"path/filepath"
	"testing"
)

func TestGetUserSocketPathUsesRuntimeDir(t *testing.T) {
	rt := t.TempDir()
	t.Setenv("XDG_RUNTIME_DIR", rt)
	want := filepath.Join(rt, "toren-user.sock")
	if got := getUserSocketPath(); got != want {
		t.Fatalf("getUserSocketPath() = %q, want %q", got, want)
	}
}

func TestHandleRequestGetConfigAndUnknown(t *testing.T) {
	d := &UserDaemon{
		config: ShellConfig{Theme: "Adwaita-dark", PowerMode: "balanced"},
	}

	res := d.handleRequest(UserIPCRequest{Action: "get_config"})
	if res.Status != "ok" {
		t.Fatalf("get_config status = %q, want ok", res.Status)
	}

	bad := d.handleRequest(UserIPCRequest{Action: "nope"})
	if bad.Status != "error" {
		t.Fatalf("unknown action status = %q, want error", bad.Status)
	}
}
