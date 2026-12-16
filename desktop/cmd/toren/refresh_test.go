package main

import (
	"bytes"
	"os"
	"path/filepath"
	"strings"
	"testing"

	"toren/desktop/internal/runner/runnertest"
)

// The update's last step: services re-synced without touching runit's state or
// the user's `down`, the look written for the chosen shell, Hyprland reloaded,
// the shell restarted (by pkill when sv cannot), running daemons restarted.
func TestRefresh(t *testing.T) {
	home := t.TempDir()
	t.Setenv("HOME", home)
	t.Setenv("XDG_CONFIG_HOME", filepath.Join(home, ".config"))
	rt := t.TempDir()
	t.Setenv("XDG_RUNTIME_DIR", rt)
	t.Setenv("HYPRLAND_INSTANCE_SIGNATURE", "sig1")
	t.Setenv("ASURA_DESKTOP_SHELL", "desktop")

	src := t.TempDir()
	write := func(p, s string, mode os.FileMode) {
		t.Helper()
		if err := os.MkdirAll(filepath.Dir(p), 0o755); err != nil {
			t.Fatal(err)
		}
		if err := os.WriteFile(p, []byte(s), mode); err != nil {
			t.Fatal(err)
		}
	}
	write(filepath.Join(src, "quickshell", "run"), "new run\n", 0o755)
	write(filepath.Join(src, "quickshell", "log", "run"), "new log\n", 0o755)
	write(filepath.Join(src, "torend", "run"), "daemon\n", 0o755)
	write(filepath.Join(src, "torend", "down"), "", 0o644)

	svc := filepath.Join(home, ".config", "service")
	write(filepath.Join(svc, "quickshell", "run"), "old run\n", 0o755)
	write(filepath.Join(svc, "quickshell", "supervise", "stat"), "run\n", 0o644)

	look := filepath.Join(t.TempDir(), "hyprland.conf")
	write(look, "# look\n", 0o644)
	oldSrc, oldLook := refreshServicesSrc, refreshShellLook
	refreshServicesSrc, refreshShellLook = src, look
	t.Cleanup(func() { refreshServicesSrc, refreshShellLook = oldSrc, oldLook })

	shellRestart := "sv restart " + filepath.Join(svc, "quickshell")
	fake := runnertest.New().
		Out("env HYPRLAND_INSTANCE_SIGNATURE=sig1 hyprctl reload", "ok").
		Fail(shellRestart, runnertest.Exit(1, "timeout: run: quickshell\n")).
		Out("pkill -x quickshell", "").
		Out("sv status "+filepath.Join(svc, "torend"), "run: torend\n").
		Out("sv restart "+filepath.Join(svc, "torend"), "")

	var out, errOut bytes.Buffer
	if code := refreshMain(&out, &errOut, fake.Run); code != exitOK {
		t.Fatalf("exit %d; stderr %q; stdout %q", code, errOut.String(), out.String())
	}
	for _, w := range []string{"services:   2 synced", "compositor: reloaded", "shell:      restarted", "daemons:    restarted torend"} {
		if !strings.Contains(out.String(), w) {
			t.Errorf("stdout lacks %q:\n%s", w, out.String())
		}
	}
	if b, _ := os.ReadFile(filepath.Join(svc, "quickshell", "run")); string(b) != "new run\n" {
		t.Errorf("run script not synced: %q", b)
	}
	if b, _ := os.ReadFile(filepath.Join(svc, "quickshell", "supervise", "stat")); string(b) != "run\n" {
		t.Errorf("runit state was touched: %q", b)
	}
	if _, err := os.Stat(filepath.Join(svc, "torend", "down")); err == nil {
		t.Error("an installed `down` was copied over the user's choice")
	}
	b, _ := os.ReadFile(filepath.Join(home, ".config", "toren", "hyprland", "shell.conf"))
	if !strings.Contains(string(b), "source = "+look) {
		t.Errorf("shell.conf does not source the desktop look: %q", b)
	}

	// ASURA's own shell: the look file is empty of sources.
	t.Setenv("ASURA_DESKTOP_SHELL", "toren")
	if err := writeShellLook(runnertest.New().Run); err != nil {
		t.Fatal(err)
	}
	b, _ = os.ReadFile(filepath.Join(home, ".config", "toren", "hyprland", "shell.conf"))
	if strings.Contains(string(b), "source") {
		t.Errorf("ASURA's shell got the desktop look: %q", b)
	}
}

func TestSyncUserServicesNeedsAServiceDir(t *testing.T) {
	src := t.TempDir()
	if err := os.MkdirAll(filepath.Join(src, "quickshell"), 0o755); err != nil {
		t.Fatal(err)
	}
	n, err := syncUserServices(src, filepath.Join(t.TempDir(), "missing"))
	if err != nil || n != 0 {
		t.Fatalf("got %d, %v; want nothing done", n, err)
	}
}

// A refresh from a text console or over ssh has no compositor to reload and no
// shell to restart. It still syncs the services for the next login, and it is
// a success: `sudo toren update` runs it and must not report a broken desktop
// when the desktop is simply not running.
func TestRefreshWithoutADesktopSession(t *testing.T) {
	home := t.TempDir()
	t.Setenv("HOME", home)
	t.Setenv("XDG_CONFIG_HOME", filepath.Join(home, ".config"))
	rt := t.TempDir()
	t.Setenv("XDG_RUNTIME_DIR", rt)
	t.Setenv("HYPRLAND_INSTANCE_SIGNATURE", "")
	t.Setenv("ASURA_DESKTOP_SHELL", "desktop")
	svc := filepath.Join(home, ".config", "service")
	if err := os.MkdirAll(filepath.Join(svc, "quickshell"), 0o755); err != nil {
		t.Fatal(err)
	}

	var out, errOut bytes.Buffer
	if code := refreshMain(&out, &errOut, runnertest.New().Run); code != exitOK {
		t.Fatalf("exit %d; stderr %q; stdout %q", code, errOut.String(), out.String())
	}
	for _, w := range []string{"compositor: no desktop session; skipped", "shell:      no desktop session; skipped"} {
		if !strings.Contains(out.String(), w) {
			t.Errorf("stdout lacks %q:\n%s", w, out.String())
		}
	}
	if strings.Contains(errOut.String(), "not restarted") {
		t.Errorf("a missing session was reported as a broken shell: %q", errOut.String())
	}
}

// A compositor with no shell is a login that has not reached the shell yet, or
// a shell that is between restarts. There is nothing to restart, which is not
// the same as failing to restart something.
func TestRefreshSaysWhenTheShellIsNotRunning(t *testing.T) {
	home := t.TempDir()
	t.Setenv("HOME", home)
	t.Setenv("XDG_CONFIG_HOME", filepath.Join(home, ".config"))
	t.Setenv("XDG_RUNTIME_DIR", t.TempDir())
	t.Setenv("HYPRLAND_INSTANCE_SIGNATURE", "sig1")
	t.Setenv("ASURA_DESKTOP_SHELL", "desktop")
	svc := filepath.Join(home, ".config", "service")
	if err := os.MkdirAll(filepath.Join(svc, "quickshell"), 0o755); err != nil {
		t.Fatal(err)
	}
	shellPath := filepath.Join(svc, "quickshell")
	fake := runnertest.New().
		Out("env HYPRLAND_INSTANCE_SIGNATURE=sig1 hyprctl reload", "ok").
		Fail("sv restart "+shellPath, runnertest.Exit(1, "timeout: run: quickshell\n")).
		Fail("pkill -x quickshell", runnertest.Exit(1, "")). // exits 1 when nothing matched
		Fail("pgrep -x quickshell", runnertest.Exit(1, ""))

	var out, errOut bytes.Buffer
	if code := refreshMain(&out, &errOut, fake.Run); code != exitOK {
		t.Fatalf("exit %d; stderr %q; stdout %q", code, errOut.String(), out.String())
	}
	if !strings.Contains(out.String(), "shell:      not running; nothing to restart") {
		t.Errorf("stdout does not explain the missing shell:\n%s", out.String())
	}
}

// A shell that is alive but could be neither signalled nor ended is a failure,
// and stays one: there is something to restart and the refresh did not.
func TestRefreshFailsWhenALiveShellCannotBeRestarted(t *testing.T) {
	home := t.TempDir()
	t.Setenv("HOME", home)
	t.Setenv("XDG_CONFIG_HOME", filepath.Join(home, ".config"))
	t.Setenv("XDG_RUNTIME_DIR", t.TempDir())
	t.Setenv("HYPRLAND_INSTANCE_SIGNATURE", "sig1")
	t.Setenv("ASURA_DESKTOP_SHELL", "desktop")
	svc := filepath.Join(home, ".config", "service")
	if err := os.MkdirAll(filepath.Join(svc, "quickshell"), 0o755); err != nil {
		t.Fatal(err)
	}
	shellPath := filepath.Join(svc, "quickshell")
	fake := runnertest.New().
		Out("env HYPRLAND_INSTANCE_SIGNATURE=sig1 hyprctl reload", "ok").
		Fail("sv restart "+shellPath, runnertest.Exit(1, "timeout\n")).
		Fail("pkill -x quickshell", runnertest.Exit(1, "permission denied\n")).
		Out("pgrep -x quickshell", "1234\n")

	var out, errOut bytes.Buffer
	if code := refreshMain(&out, &errOut, fake.Run); code == exitOK {
		t.Fatalf("a live shell that was not restarted passed; stdout %q", out.String())
	}
	if !strings.Contains(errOut.String(), "not restarted") {
		t.Errorf("stderr does not report the failure: %q", errOut.String())
	}
}
