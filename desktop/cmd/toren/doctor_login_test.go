package main

import (
	"os"
	"path/filepath"
	"strconv"
	"strings"
	"syscall"
	"testing"
	"time"

	"toren/desktop/internal/overlay"
)

// layOutGreeter writes the files a complete Toren login screen is made of into
// a fixture root, and links greetd as the enabled display manager.
func layOutGreeter(t *testing.T) string {
	t.Helper()
	root := t.TempDir()
	dirs := []string{
		"/etc/runit/runsvdir/default",
		"/etc/sv/greetd",
		"/etc/greetd",
		"/usr/bin",
		"/usr/share/toren/session/greetd",
		"/usr/share/toren/greeter",
	}
	for _, d := range dirs {
		if err := os.MkdirAll(filepath.Join(root, d), 0o755); err != nil {
			t.Fatal(err)
		}
	}
	write := func(path, content string, mode os.FileMode) {
		t.Helper()
		full := filepath.Join(root, path)
		if err := os.WriteFile(full, []byte(content), mode); err != nil {
			t.Fatal(err)
		}
	}
	for _, bin := range []string{"/usr/bin/greetd", "/usr/bin/weston", "/usr/bin/quickshell",
		"/usr/share/toren/session/toren-greeter", "/usr/share/toren/session/toren-session"} {
		write(bin, "#!/bin/sh\n", 0o755)
	}
	for _, file := range []string{
		"/etc/sv/greetd/run",
		"/usr/share/toren/greeter/shell.qml",
		"/usr/share/toren/session/greetd/config.toml",
		"/usr/share/toren/session/greetd/sudoers",
		"/usr/share/toren/session/greetd/agreety.toml",
		"/etc/greetd/config.toml",
	} {
		write(file, "# fixture\n", 0o644)
	}
	if err := os.Symlink("/etc/sv/greetd",
		filepath.Join(root, "/etc/runit/runsvdir/default/greetd")); err != nil {
		t.Fatal(err)
	}
	return root
}

// A machine whose login screen is complete passes, and says so.
func TestDoctorPassesACompleteLoginScreen(t *testing.T) {
	root := layOutGreeter(t)
	out, code := captureStdout(func() int { return reportLoginStack(root) })
	if code != exitOK {
		t.Fatalf("exit %d:\n%s", code, out)
	}
	if !strings.Contains(out, "greetd            enabled") {
		t.Errorf("the report does not name greetd:\n%s", out)
	}
}

// A greetd link with a missing piece is a black screen that restarts forever.
// The migration refuses to create it; doctor reports it if something else did.
func TestDoctorFailsAnIncompleteLoginScreen(t *testing.T) {
	root := layOutGreeter(t)
	if err := os.Remove(filepath.Join(root, "/usr/bin/quickshell")); err != nil {
		t.Fatal(err)
	}
	out, code := captureStdout(func() int { return reportLoginStack(root) })
	if code == exitOK {
		t.Fatalf("an incomplete login screen passed:\n%s", out)
	}
	if !strings.Contains(out, "/usr/bin/quickshell") {
		t.Errorf("the report does not name the missing piece:\n%s", out)
	}
}

// greetd without its configuration exits at boot, so the link alone is not a
// login screen.
func TestDoctorFailsGreetdWithoutItsConfiguration(t *testing.T) {
	root := layOutGreeter(t)
	if err := os.Remove(filepath.Join(root, "/etc/greetd/config.toml")); err != nil {
		t.Fatal(err)
	}
	out, code := captureStdout(func() int { return reportLoginStack(root) })
	if code == exitOK {
		t.Fatalf("greetd without a configuration passed:\n%s", out)
	}
	if !strings.Contains(out, "/etc/greetd/config.toml") {
		t.Errorf("the report does not name the missing configuration:\n%s", out)
	}
}

// SDDM is not Toren's login screen any more, but it is a working one: doctor
// reports the pending switch without failing the machine.
func TestDoctorAcceptsSDDMAsAWorkingLoginScreen(t *testing.T) {
	root := t.TempDir()
	if err := os.MkdirAll(filepath.Join(root, "/etc/runit/runsvdir/default"), 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.Symlink("/etc/sv/sddm",
		filepath.Join(root, "/etc/runit/runsvdir/default/sddm")); err != nil {
		t.Fatal(err)
	}
	out, code := captureStdout(func() int { return reportLoginStack(root) })
	if code != exitOK {
		t.Fatalf("exit %d:\n%s", code, out)
	}
	if !strings.Contains(out, "sddm") || !strings.Contains(out, "toren greeter enable") {
		t.Errorf("the report does not name SDDM and the switch:\n%s", out)
	}
}

// No display manager is the failure the user hit: the machine boots to a text
// console and nothing says why.
func TestDoctorFailsWhenNoDisplayManagerIsEnabled(t *testing.T) {
	root := t.TempDir()
	out, code := captureStdout(func() int { return reportLoginStack(root) })
	if code == exitOK {
		t.Fatalf("a machine with no display manager passed:\n%s", out)
	}
	if !strings.Contains(out, "no display manager") {
		t.Errorf("the report does not name the fault:\n%s", out)
	}
}

// A config tree the user owns passes, and a tree that is not writable fails
// with the command that fixes it.
func TestDoctorOwnership(t *testing.T) {
	home := t.TempDir()
	paths := overlay.Paths{
		Home:   home,
		Config: filepath.Join(home, ".config", "toren"),
		State:  filepath.Join(home, ".local", "state", "toren"),
	}
	for _, d := range []string{paths.Config, paths.State} {
		if err := os.MkdirAll(d, 0o755); err != nil {
			t.Fatal(err)
		}
	}
	out, code := captureStdout(func() int { return reportOverlayOwnership(paths) })
	if code != exitOK {
		t.Fatalf("an owned, writable tree failed (%d):\n%s", code, out)
	}

	if os.Geteuid() == 0 {
		// Root ignores the mode, so only ownership can make it fail.
		if err := os.Chown(filepath.Join(paths.Config), 1000, 1000); err != nil {
			t.Fatal(err)
		}
	} else if err := os.Chmod(paths.State, 0o555); err != nil {
		t.Fatal(err)
	}
	out, code = captureStdout(func() int { return reportOverlayOwnership(paths) })
	if code == exitOK {
		t.Fatalf("an unusable tree passed:\n%s", out)
	}
	if !strings.Contains(out, "sudo chown -R") {
		t.Errorf("the report does not name the fix:\n%s", out)
	}
}

// The fix names the account, not its number, so it can be pasted as it stands.
func TestChownFixNamesTheAccount(t *testing.T) {
	fix := chownFix(os.Getuid(), os.Getgid(), "/home/someone/.config/toren")
	if !strings.Contains(fix, "sudo chown -R ") || !strings.Contains(fix, "/home/someone/.config/toren") {
		t.Fatalf("got %q", fix)
	}
}

// The owner reader reports the real owner, not the process's.
func TestOwnerOfReadsTheFile(t *testing.T) {
	info, err := os.Stat(t.TempDir())
	if err != nil {
		t.Fatal(err)
	}
	st := info.Sys().(*syscall.Stat_t)
	if got, want := ownerOf(info), [2]int{int(st.Uid), int(st.Gid)}; got != want {
		t.Fatalf("got %v, want %v", got, want)
	}
}

// A stale desktop-quick-exits count must not fail doctor once quickshell has
// recovered and stayed running for at least 15 seconds.
func TestDesktopShellStableClearsStaleCrashLoop(t *testing.T) {
	state := t.TempDir()
	torenState := filepath.Join(state, "toren")
	if err := os.MkdirAll(torenState, 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(torenState, "desktop-quick-exits"), []byte("8\n"), 0o644); err != nil {
		t.Fatal(err)
	}
	staleStart := strconv.FormatInt(time.Now().Unix()-30, 10)
	if err := os.WriteFile(filepath.Join(torenState, "desktop-last-start"), []byte(staleStart+"\n"), 0o644); err != nil {
		t.Fatal(err)
	}
	alive := func(name string, args ...string) (string, error) {
		if name == "pgrep" {
			return "1234\n", nil
		}
		return "", nil
	}
	if !desktopShellStable(state, alive) {
		t.Fatal("expected stable running quickshell to suppress stale crash-loop report")
	}
	dead := func(name string, args ...string) (string, error) {
		return "", os.ErrNotExist
	}
	if desktopShellStable(state, dead) {
		t.Fatal("expected dead quickshell not to be considered stable")
	}
}
