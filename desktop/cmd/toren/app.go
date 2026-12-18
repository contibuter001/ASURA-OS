package main

import (
	"encoding/json"
	"errors"
	"flag"
	"fmt"
	"io"
	"os"
	"os/exec"
	"path/filepath"
	"regexp"
	"strings"
)

func init() {
	register("app", "scaffold and remove user desktop apps", torenApp)
}

const appUsageText = `Usage: toren app <subcommand> [flags]

Create and remove personal desktop apps under ~/.local/bin and
~/.local/share/applications. Updates never touch ~/.local/.

Subcommands:
  new <id>      scaffold a new app launcher script and .desktop entry
  remove <id>   remove only the files that 'toren app new' created
`

const appNewUsage = `Usage: toren app new <id> [flags]

Scaffolds ~/.local/bin/<id> and ~/.local/share/applications/<id>.desktop,
recording created files under ~/.local/state/toren/apps/<id>.json.

  --name N       display name shown in the launcher (default: title-cased <id>)
  --icon I       freedesktop icon name or file path
  --terminal     mark Terminal=true in the .desktop entry
  --exec CMD     wrap CMD in ~/.local/bin/<id> instead of a starter script
  --lang LANG    starter language: sh (default), python, or qml
  --force        overwrite existing user files created for this id
  --dry-run      print what would be created without writing anything
`

const appRemoveUsage = `Usage: toren app remove <id>

Removes only the files recorded by 'toren app new <id>'.
`

var (
	appIDRe = regexp.MustCompile(`^[a-z0-9][a-z0-9-]*$`)
	// appRunUpdateDesktopDB is replaceable so tests never touch real desktop caches.
	appRunUpdateDesktopDB = func(appsDir string) error {
		bin, err := exec.LookPath("update-desktop-database")
		if err != nil {
			return nil
		}
		return exec.Command(bin, appsDir).Run()
	}
)

type appRecord struct {
	ID      string   `json:"id"`
	Name    string   `json:"name"`
	Lang    string   `json:"lang"`
	Files   []string `json:"files"`
	Dirs    []string `json:"dirs,omitempty"`
	AppsDir string   `json:"appsDir"`
}

func torenApp(args []string) int {
	return appDispatch(args, pluginStdIO())
}

func appDispatch(args []string, pio pluginIO) int {
	if len(args) == 0 {
		fmt.Fprint(pio.err, appUsageText)
		return exitUsage
	}
	switch args[0] {
	case "-h", "--help", "help":
		fmt.Fprint(pio.out, appUsageText)
		return exitOK
	case "new":
		return appCmdNew(args[1:], pio)
	case "remove":
		return appCmdRemove(args[1:], pio)
	default:
		fmt.Fprintf(pio.err, "toren app: unknown subcommand %q\n\n%s", args[0], appUsageText)
		return exitUsage
	}
}

func appStateDir() string {
	return filepath.Join(pluginXDG("XDG_STATE_HOME", ".local/state"), "toren", "apps")
}

func appRecordPath(id string) string {
	return filepath.Join(appStateDir(), id+".json")
}

func appTitleFromID(id string) string {
	parts := strings.Split(id, "-")
	for i, part := range parts {
		if part == "" {
			continue
		}
		parts[i] = strings.ToUpper(part[:1]) + part[1:]
	}
	return strings.Join(parts, " ")
}

func appCmdNew(args []string, pio pluginIO) int {
	set := flag.NewFlagSet("toren app new", flag.ContinueOnError)
	set.SetOutput(io.Discard)
	name := set.String("name", "", "display name")
	icon := set.String("icon", "", "icon name or path")
	terminal := set.Bool("terminal", false, "run inside a terminal")
	execCmd := set.String("exec", "", "command to wrap")
	lang := set.String("lang", "", "starter language: sh, python, or qml")
	force := set.Bool("force", false, "overwrite existing user files")
	dryRun := set.Bool("dry-run", false, "preview without writing")

	if len(args) == 1 && (args[0] == "-h" || args[0] == "--help") {
		fmt.Fprint(pio.out, appNewUsage)
		return exitOK
	}
	positional, code, ok := pluginParse(set, args)
	if !ok {
		if code == exitOK {
			fmt.Fprint(pio.out, appNewUsage)
			return exitOK
		}
		fmt.Fprint(pio.err, appNewUsage)
		return code
	}
	if len(positional) != 1 {
		fmt.Fprint(pio.err, appNewUsage)
		return exitUsage
	}

	id := positional[0]
	if !appIDRe.MatchString(id) {
		fmt.Fprintf(pio.err, "toren app new: invalid id %q (use lowercase letters, digits, hyphens, starting with a letter or digit)\n", id)
		return exitUsage
	}

	chosenExec := strings.TrimSpace(*execCmd)
	chosenLang := strings.TrimSpace(*lang)
	if chosenExec != "" && chosenLang != "" {
		fmt.Fprintln(pio.err, "toren app new: --exec and --lang cannot both be set")
		return exitUsage
	}
	if chosenExec == "" && chosenLang == "" {
		chosenLang = "sh"
	}
	if chosenExec == "" {
		switch chosenLang {
		case "sh", "python", "qml":
		default:
			fmt.Fprintf(pio.err, "toren app new: unknown --lang %q (expected sh, python, or qml)\n", chosenLang)
			return exitUsage
		}
	} else {
		chosenLang = "exec"
	}

	displayName := strings.TrimSpace(*name)
	if displayName == "" {
		displayName = appTitleFromID(id)
	}
	chosenIcon := strings.TrimSpace(*icon)
	if chosenIcon == "" {
		if *terminal {
			chosenIcon = "utilities-terminal"
		} else {
			chosenIcon = "application-x-executable"
		}
	}

	if err := appCheckClash(id, *force); err != nil {
		fmt.Fprintf(pio.err, "toren app new: %v\n", err)
		return exitFail
	}

	home := pluginHome()
	binPath := filepath.Join(home, ".local", "bin", id)
	appsDir := filepath.Join(pluginXDG("XDG_DATA_HOME", ".local/share"), "applications")
	desktopPath := filepath.Join(appsDir, id+".desktop")
	recordPath := appRecordPath(id)

	var extraDirs []string
	var planned []appPlannedFile

	var binBody string
	if chosenLang == "qml" {
		qmlDir := filepath.Join(pluginXDG("XDG_DATA_HOME", ".local/share"), "toren", "apps", id)
		qmlPath := filepath.Join(qmlDir, "shell.qml")
		extraDirs = append(extraDirs, qmlDir)
		planned = append(planned, appPlannedFile{
			path: qmlPath,
			body: appQMLTemplate(id, displayName),
			mode: 0o644,
		})
		binBody = appQMLLauncherScript(id)
	} else if chosenLang == "exec" {
		binBody = fmt.Sprintf("#!/bin/sh\nset -eu\nexec %s \"$@\"\n", chosenExec)
	} else if chosenLang == "python" {
		binBody = appPythonTemplate(id, displayName)
	} else {
		binBody = appShellTemplate(id, displayName)
	}

	desktopExec := binPath
	if strings.ContainsAny(desktopExec, " \t\"") {
		desktopExec = `"` + strings.ReplaceAll(desktopExec, `"`, `\"`) + `"`
	}
	desktopBody := fmt.Sprintf("[Desktop Entry]\nType=Application\nName=%s\nExec=%s\nIcon=%s\nTerminal=%t\nCategories=Utility;\n",
		displayName, desktopExec, chosenIcon, *terminal)

	planned = append(planned,
		appPlannedFile{path: binPath, body: binBody, mode: 0o755},
		appPlannedFile{path: desktopPath, body: desktopBody, mode: 0o644},
	)

	if !*force {
		for _, pf := range planned {
			if _, err := os.Stat(pf.path); err == nil {
				fmt.Fprintf(pio.err, "toren app new: %s already exists (pass --force to overwrite)\n", pf.path)
				return exitFail
			}
		}
	}

	recFiles := make([]string, 0, len(planned))
	for _, pf := range planned {
		recFiles = append(recFiles, pf.path)
	}
	rec := appRecord{
		ID:      id,
		Name:    displayName,
		Lang:    chosenLang,
		Files:   recFiles,
		Dirs:    extraDirs,
		AppsDir: appsDir,
	}
	recBytes, err := json.MarshalIndent(rec, "", "  ")
	if err != nil {
		fmt.Fprintf(pio.err, "toren app new: %v\n", err)
		return exitFail
	}
	recBytes = append(recBytes, '\n')

	if *dryRun {
		fmt.Fprintf(pio.out, "dry-run: would create app %q (%s)\n", id, displayName)
		for _, pf := range planned {
			fmt.Fprintf(pio.out, "  would write %s (mode %04o)\n", pf.path, pf.mode)
		}
		fmt.Fprintf(pio.out, "  would write %s (mode 0644)\n", recordPath)
		fmt.Fprintf(pio.out, "  would run update-desktop-database %s\n", appsDir)
		return exitOK
	}

	for _, pf := range planned {
		if err := os.MkdirAll(filepath.Dir(pf.path), 0o755); err != nil {
			fmt.Fprintf(pio.err, "toren app new: %v\n", err)
			return exitFail
		}
		if err := os.WriteFile(pf.path, []byte(pf.body), pf.mode); err != nil {
			fmt.Fprintf(pio.err, "toren app new: %v\n", err)
			return exitFail
		}
	}
	if err := os.MkdirAll(filepath.Dir(recordPath), 0o755); err != nil {
		fmt.Fprintf(pio.err, "toren app new: %v\n", err)
		return exitFail
	}
	if err := os.WriteFile(recordPath, recBytes, 0o644); err != nil {
		fmt.Fprintf(pio.err, "toren app new: %v\n", err)
		return exitFail
	}
	if err := appRunUpdateDesktopDB(appsDir); err != nil {
		fmt.Fprintf(pio.err, "toren app new: update-desktop-database: %v\n", err)
	}

	fmt.Fprintf(pio.out, "created app %s (%s)\n", id, displayName)
	for _, pf := range planned {
		fmt.Fprintf(pio.out, "  %s\n", pf.path)
	}
	return exitOK
}

type appPlannedFile struct {
	path string
	body string
	mode os.FileMode
}

func appCheckClash(id string, force bool) error {
	for _, f := range scanDesktopFiles(xdgDataDirs()) {
		if f.id != id {
			continue
		}
		if f.source != "user" {
			return fmt.Errorf("id %q clashes with an installed %s app (%s)", id, f.source, f.path)
		}
		if !force {
			return fmt.Errorf("id %q clashes with an existing user app (%s); pass --force to overwrite", id, f.path)
		}
		// Even with --force, refuse to clobber a hand-written user .desktop
		// unless `toren app new` created it (or it is the exact managed path).
		if _, err := os.Stat(appRecordPath(id)); err != nil {
			return fmt.Errorf("id %q belongs to an existing user app (%s) not created by 'toren app new'", id, f.path)
		}
	}
	return nil
}

func appShellTemplate(id, name string) string {
	return fmt.Sprintf(`#!/bin/sh
set -eu
echo "%s (%s)"
`, name, id)
}

func appPythonTemplate(id, name string) string {
	return fmt.Sprintf(`#!/usr/bin/env python3
"""Starter app for %s (%s)."""


def main() -> int:
    print("%s (%s)")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
`, name, id, name, id)
}

func appQMLLauncherScript(id string) string {
	return fmt.Sprintf(`#!/bin/sh
set -eu
SHELL_DIR=${ASURA_SHELL_DIR:-/usr/share/toren/shell}
DATA_HOME=${XDG_DATA_HOME:-"$HOME/.local/share"}
APPS_ROOT="$DATA_HOME/toren/apps"
APP_QML="$APPS_ROOT/%s/shell.qml"

# Expose Toren's qs.Ui and qs.Ui.Singletons (Tokens) without touching /usr/share/toren.
if [ -d "$SHELL_DIR" ]; then
    mkdir -p "$APPS_ROOT"
    ln -sfn "$SHELL_DIR" "$APPS_ROOT/qs"
    export QML_IMPORT_PATH="$APPS_ROOT${QML_IMPORT_PATH:+:$QML_IMPORT_PATH}"
fi

exec "${ASURA_QUICKSHELL:-quickshell}" -p "$APP_QML" "$@"
`, id)
}

func appQMLTemplate(id, name string) string {
	return fmt.Sprintf(`import QtQuick
import Quickshell
import qs.Ui
import qs.Ui.Singletons

// %s (%s): starter Quickshell application styled with the same Tokens as Toren Settings.
ShellRoot {
    FloatingWindow {
        id: win
        title: %q
        implicitWidth: 640
        implicitHeight: 420
        minimumSize: Qt.size(420, 280)
        color: Tokens.paper

        // Match Settings typography, sharp geometry, and card surface tokens.
        Binding { target: Tokens; property: "cards"; value: true }
        Binding { target: Tokens; property: "ui"; value: Tokens.mono }
        Binding { target: Tokens; property: "display"; value: Tokens.mono }
        Binding { target: Tokens; property: "radiusOverride"; value: 0 }
        Binding { target: Tokens; property: "radiusCardOverride"; value: 0 }

        Column {
            anchors { fill: parent; margins: Tokens.s5 }
            spacing: Tokens.s4

            Text {
                text: %q
                color: Tokens.ink
                font.family: Tokens.display
                font.pixelSize: Tokens.fTitle
                font.weight: Font.Bold
            }

            Text {
                width: parent.width
                text: "Edit ~/.local/share/toren/apps/%s/shell.qml to build your app."
                color: Tokens.inkMuted
                font.family: Tokens.ui
                font.pixelSize: Tokens.fBody
                wrapMode: Text.WordWrap
            }

            Btn {
                text: "Close"
                primary: true
                onAct: Qt.quit()
            }
        }
    }
}
`, name, id, name, name, id)
}

func appCmdRemove(args []string, pio pluginIO) int {
	set := flag.NewFlagSet("toren app remove", flag.ContinueOnError)
	set.SetOutput(io.Discard)
	if len(args) == 1 && (args[0] == "-h" || args[0] == "--help") {
		fmt.Fprint(pio.out, appRemoveUsage)
		return exitOK
	}
	positional, code, ok := pluginParse(set, args)
	if !ok {
		if code == exitOK {
			fmt.Fprint(pio.out, appRemoveUsage)
			return exitOK
		}
		fmt.Fprint(pio.err, appRemoveUsage)
		return code
	}
	if len(positional) != 1 {
		fmt.Fprint(pio.err, appRemoveUsage)
		return exitUsage
	}

	id := positional[0]
	if !appIDRe.MatchString(id) {
		fmt.Fprintf(pio.err, "toren app remove: invalid id %q\n", id)
		return exitUsage
	}
	recPath := appRecordPath(id)
	raw, err := os.ReadFile(recPath)
	if err != nil {
		if errors.Is(err, os.ErrNotExist) {
			fmt.Fprintf(pio.err, "toren app remove: no record for %q under %s\n", id, appStateDir())
			return exitFail
		}
		fmt.Fprintf(pio.err, "toren app remove: %v\n", err)
		return exitFail
	}

	var rec appRecord
	if err := json.Unmarshal(raw, &rec); err != nil {
		fmt.Fprintf(pio.err, "toren app remove: corrupt record %s: %v\n", recPath, err)
		return exitFail
	}

	for _, f := range rec.Files {
		if f == "" {
			continue
		}
		if err := os.Remove(f); err != nil && !errors.Is(err, os.ErrNotExist) {
			fmt.Fprintf(pio.err, "toren app remove: %v\n", err)
			return exitFail
		}
	}
	for _, d := range rec.Dirs {
		if d == "" {
			continue
		}
		_ = os.Remove(d)
	}
	if err := os.Remove(recPath); err != nil && !errors.Is(err, os.ErrNotExist) {
		fmt.Fprintf(pio.err, "toren app remove: %v\n", err)
		return exitFail
	}
	if rec.AppsDir != "" {
		_ = appRunUpdateDesktopDB(rec.AppsDir)
	}

	fmt.Fprintf(pio.out, "removed app %s\n", id)
	return exitOK
}
