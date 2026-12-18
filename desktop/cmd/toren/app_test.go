package main

import (
	"bytes"
	"encoding/json"
	"os"
	"path/filepath"
	"strings"
	"testing"
)

func appTestSandbox(t *testing.T) (home, dataHome, stateHome, sysData string, dbCalls *[]string) {
	t.Helper()
	root := t.TempDir()
	home = filepath.Join(root, "home")
	dataHome = filepath.Join(root, "data")
	stateHome = filepath.Join(root, "state")
	sysData = filepath.Join(root, "sysdata")
	for _, d := range []string{home, dataHome, stateHome, filepath.Join(sysData, "applications")} {
		if err := os.MkdirAll(d, 0o755); err != nil {
			t.Fatal(err)
		}
	}
	t.Setenv("HOME", home)
	t.Setenv("XDG_DATA_HOME", dataHome)
	t.Setenv("XDG_STATE_HOME", stateHome)
	t.Setenv("XDG_DATA_DIRS", sysData)

	var calls []string
	oldDB := appRunUpdateDesktopDB
	appRunUpdateDesktopDB = func(appsDir string) error {
		calls = append(calls, appsDir)
		return nil
	}
	t.Cleanup(func() { appRunUpdateDesktopDB = oldDB })
	return home, dataHome, stateHome, sysData, &calls
}

func runAppTestIO(args ...string) (int, string, string) {
	var out, errBuf bytes.Buffer
	pio := pluginIO{out: &out, err: &errBuf, in: strings.NewReader("")}
	code := appDispatch(args, pio)
	return code, out.String(), errBuf.String()
}

func TestAppNewShPythonQMLAndRemove(t *testing.T) {
	home, dataHome, stateHome, _, dbCalls := appTestSandbox(t)

	// 1. Default sh app with --name, --icon, --terminal.
	code, out, errOut := runAppTestIO("new", "pomodoro", "--name", "Pomodoro Timer", "--icon", "alarm-symbolic", "--terminal")
	if code != exitOK {
		t.Fatalf("app new failed (%d): %s\n%s", code, out, errOut)
	}
	binPath := filepath.Join(home, ".local", "bin", "pomodoro")
	desktopPath := filepath.Join(dataHome, "applications", "pomodoro.desktop")
	recPath := filepath.Join(stateHome, "toren", "apps", "pomodoro.json")

	info, err := os.Stat(binPath)
	if err != nil {
		t.Fatalf("missing bin %s: %v", binPath, err)
	}
	if info.Mode()&0o111 == 0 {
		t.Fatalf("bin %s must be executable, mode=%o", binPath, info.Mode())
	}
	binBody, _ := os.ReadFile(binPath)
	if !strings.HasPrefix(string(binBody), "#!/bin/sh\n") {
		t.Fatalf("expected sh shebang, got %q", string(binBody))
	}
	deskBody, err := os.ReadFile(desktopPath)
	if err != nil {
		t.Fatalf("missing desktop file %s: %v", desktopPath, err)
	}
	for _, want := range []string{
		"Name=Pomodoro Timer\n",
		"Exec=" + binPath + "\n",
		"Icon=alarm-symbolic\n",
		"Terminal=true\n",
	} {
		if !strings.Contains(string(deskBody), want) {
			t.Errorf("desktop entry missing %q:\n%s", want, string(deskBody))
		}
	}
	if _, err := os.Stat(recPath); err != nil {
		t.Fatalf("missing state record %s: %v", recPath, err)
	}
	if len(*dbCalls) != 1 || (*dbCalls)[0] != filepath.Join(dataHome, "applications") {
		t.Fatalf("expected update-desktop-database call, got %v", *dbCalls)
	}

	// Add an unrelated file in ~/.local/bin so we prove remove deletes only what app new wrote.
	otherFile := filepath.Join(home, ".local", "bin", "keep-me")
	if err := os.WriteFile(otherFile, []byte("#!/bin/sh\n"), 0o755); err != nil {
		t.Fatal(err)
	}

	code, _, errOut = runAppTestIO("remove", "pomodoro")
	if code != exitOK {
		t.Fatalf("app remove failed (%d): %s", code, errOut)
	}
	for _, gone := range []string{binPath, desktopPath, recPath} {
		if _, err := os.Stat(gone); !os.IsNotExist(err) {
			t.Errorf("expected %s to be deleted, stat err=%v", gone, err)
		}
	}
	if _, err := os.Stat(otherFile); err != nil {
		t.Errorf("unrelated file %s should still exist: %v", otherFile, err)
	}

	// 2. Python starter app + --exec wrapper + --qml Quickshell window with Tokens.
	code, _, errOut = runAppTestIO("new", "pyapp", "--lang", "python")
	if code != exitOK {
		t.Fatalf("python app new failed (%d): %s", code, errOut)
	}
	pyBody, _ := os.ReadFile(filepath.Join(home, ".local", "bin", "pyapp"))
	if !strings.HasPrefix(string(pyBody), "#!/usr/bin/env python3\n") {
		t.Errorf("expected python shebang, got %q", string(pyBody))
	}

	code, _, errOut = runAppTestIO("new", "wrapapp", "--exec", "htop -d 5")
	if code != exitOK {
		t.Fatalf("--exec app new failed (%d): %s", code, errOut)
	}
	wrapBody, _ := os.ReadFile(filepath.Join(home, ".local", "bin", "wrapapp"))
	if !strings.Contains(string(wrapBody), `exec htop -d 5 "$@"`) {
		t.Errorf("expected --exec wrapper, got %q", string(wrapBody))
	}

	code, _, errOut = runAppTestIO("new", "qmlapp", "--lang", "qml")
	if code != exitOK {
		t.Fatalf("--qml app new failed (%d): %s", code, errOut)
	}
	qmlFile := filepath.Join(dataHome, "toren", "apps", "qmlapp", "shell.qml")
	qmlBytes, err := os.ReadFile(qmlFile)
	if err != nil {
		t.Fatalf("missing qml file %s: %v", qmlFile, err)
	}
	for _, want := range []string{"import qs.Ui", "import qs.Ui.Singletons", "Tokens.paper", "FloatingWindow"} {
		if !strings.Contains(string(qmlBytes), want) {
			t.Errorf("qml app missing %q:\n%s", want, string(qmlBytes))
		}
	}
	var rec appRecord
	recRaw, _ := os.ReadFile(filepath.Join(stateHome, "toren", "apps", "qmlapp.json"))
	if err := json.Unmarshal(recRaw, &rec); err != nil {
		t.Fatal(err)
	}
	if code, _, errOut := runAppTestIO("remove", "qmlapp"); code != exitOK {
		t.Fatalf("qml app remove failed (%d): %s", code, errOut)
	}
	if _, err := os.Stat(qmlFile); !os.IsNotExist(err) {
		t.Errorf("qml file %s was not removed", qmlFile)
	}
}

func TestAppNewDryRunAndRefusals(t *testing.T) {
	home, dataHome, stateHome, sysData, dbCalls := appTestSandbox(t)

	// --dry-run writes nothing and does not invoke update-desktop-database.
	code, out, errOut := runAppTestIO("new", "preview-only", "--lang", "qml", "--dry-run")
	if code != exitOK {
		t.Fatalf("dry-run failed (%d): %s\n%s", code, out, errOut)
	}
	if !strings.Contains(out, "would write") {
		t.Errorf("dry-run output missing plan: %s", out)
	}
	for _, absent := range []string{
		filepath.Join(home, ".local", "bin", "preview-only"),
		filepath.Join(dataHome, "applications", "preview-only.desktop"),
		filepath.Join(stateHome, "toren", "apps", "preview-only.json"),
	} {
		if _, err := os.Stat(absent); !os.IsNotExist(err) {
			t.Errorf("dry-run must not write %s", absent)
		}
	}
	if len(*dbCalls) != 0 {
		t.Errorf("dry-run must not run update-desktop-database, got %v", *dbCalls)
	}

	// Bad IDs are refused.
	for _, bad := range []string{"../evil", "HasCaps", "-leading", "a/b"} {
		if c, _, _ := runAppTestIO("new", bad); c != exitUsage {
			t.Errorf("bad id %q returned %d, want exitUsage", bad, c)
		}
	}

	// System installed app clash is refused (even with --force).
	sysDesktop := filepath.Join(sysData, "applications", "firefox.desktop")
	if err := os.WriteFile(sysDesktop, []byte("[Desktop Entry]\nType=Application\nName=Firefox\nExec=firefox\n"), 0o644); err != nil {
		t.Fatal(err)
	}
	if c, _, errOut := runAppTestIO("new", "firefox"); c != exitFail || !strings.Contains(errOut, "clashes") {
		t.Errorf("expected clash failure for firefox, got code=%d err=%q", c, errOut)
	}
	if c, _, _ := runAppTestIO("new", "firefox", "--force"); c != exitFail {
		t.Errorf("expected clash failure even with --force, got %d", c)
	}

	// Existing file in ~/.local/bin without --force is refused; --force overwrites when app new owns it.
	existingBin := filepath.Join(home, ".local", "bin", "taken")
	_ = os.MkdirAll(filepath.Dir(existingBin), 0o755)
	_ = os.WriteFile(existingBin, []byte("#!/bin/sh\necho custom\n"), 0o755)
	if c, _, errOut := runAppTestIO("new", "taken"); c != exitFail || !strings.Contains(errOut, "already exists") {
		t.Errorf("expected overwrite refusal for existing bin, got code=%d err=%q", c, errOut)
	}

	// Create managed app, refuse duplicate without --force, overwrite with --force.
	if c, _, errOut := runAppTestIO("new", "mine", "--name", "First"); c != exitOK {
		t.Fatalf("create mine failed (%d): %s", c, errOut)
	}
	if c, _, _ := runAppTestIO("new", "mine", "--name", "Second"); c != exitFail {
		t.Errorf("duplicate without --force must fail, got %d", c)
	}
	if c, _, errOut := runAppTestIO("new", "mine", "--name", "Second", "--force"); c != exitOK {
		t.Fatalf("duplicate with --force failed (%d): %s", c, errOut)
	}
	desk, _ := os.ReadFile(filepath.Join(dataHome, "applications", "mine.desktop"))
	if !strings.Contains(string(desk), "Name=Second\n") {
		t.Errorf("--force did not update desktop name:\n%s", string(desk))
	}

	// Remove on unknown app fails cleanly.
	if c, _, _ := runAppTestIO("remove", "never-created"); c != exitFail {
		t.Errorf("remove missing record should fail, got %d", c)
	}
}
