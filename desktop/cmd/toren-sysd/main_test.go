package main

import (
	"os"
	"path/filepath"
	"testing"
)

func TestDispatchSecurityAndBasics(t *testing.T) {
	if res := dispatch(Request{Action: "ping"}); res.Status != "ok" || res.Message != "pong" {
		t.Fatalf("ping = %+v, want ok/pong", res)
	}

	// pkg_install must remain disabled to prevent unauthenticated package installs / flag injection.
	if res := dispatch(Request{Action: "pkg_install"}); res.Status != "error" {
		t.Fatalf("pkg_install = %+v, want error", res)
	}

	if res := dispatch(Request{Action: "set_power_profile", Profile: "invalid-mode"}); res.Status != "error" {
		t.Fatalf("invalid power profile = %+v, want error", res)
	}

	if res := dispatch(Request{Action: "unknown_action"}); res.Status != "error" {
		t.Fatalf("unknown_action = %+v, want error", res)
	}
}

func TestSelectPlatformProfile(t *testing.T) {
	p := filepath.Join(t.TempDir(), "platform_profile_choices")
	if err := os.WriteFile(p, []byte("quiet balanced performance\n"), 0o644); err != nil {
		t.Fatal(err)
	}
	if got := selectPlatformProfile(p, []string{"quiet", "low-power"}); got != "quiet" {
		t.Fatalf("got %q, want quiet", got)
	}
	if err := os.WriteFile(p, []byte("low-power balanced performance\n"), 0o644); err != nil {
		t.Fatal(err)
	}
	if got := selectPlatformProfile(p, []string{"quiet", "low-power"}); got != "low-power" {
		t.Fatalf("got %q, want low-power", got)
	}
}
