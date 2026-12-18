// Command toren is Toren's control tool.
//
// It is a small binary on purpose. Every subcommand here does one thing, prints
// something a human or a script can act on, and exits non-zero when it could not
// do it. There is no daemon in this file and no background work: a control tool
// that keeps running is a control tool whose state nobody can reason about.
//
// Exit codes are shared with the rest of the suite so a script can tell the
// cases apart:
//
//	0  success
//	1  the command failed — a probe could not run, a report was refused
//	2  bad usage — an unknown flag, a missing argument
//	3  the machine does not match a profile, or two profiles conflict
//
// Code 3 is distinct from 1 on purpose. "Toren does not know this machine" is
// not a failure of the tool; it is an answer, and a caller that treats it as an
// error will retry a machine that will never be recognised.
package main

import (
	"flag"
	"fmt"
	"os"
	"path/filepath"
)

var version = "0.2.5-beta.1"

func main() {
	os.Exit(run(os.Args[1:]))
}

// commands is the dispatch table.
//
// It is a map rather than a switch because the subcommand list is also the usage
// text, and one source for it cannot drift from the other.
var commands = map[string]func(args []string) int{
	"hardware":    runHardware,
	"update":      torenUpdate,
	"rollback":    torenRollback,
	"materialize": torenMaterialize,
	"reset":       torenReset,
	"config":      torenConfig,
	"apps":        configApps,
	"binds":       torenBinds,
	"ipc":         torenIpc,
	"theme":       torenTheme,
	"doctor":      torenDoctor,
	"status":      torenStatus,
	"state":       torenState,
	"windows":     torenWindows,
	"version":     runVersion,
}

// Exit codes. Declared once so a caller reading this file sees the contract in
// one place rather than scattered through the subcommands.
const (
	exitOK      = 0
	exitFail    = 1
	exitUsage   = 2
	exitNoMatch = 3
)

func run(args []string) int {
	if len(args) == 0 {
		usage(os.Stderr)
		return exitUsage
	}

	switch args[0] {
	case "-h", "--help", "help":
		usage(os.Stdout)
		return exitOK
	case "-V", "--version":
		return runVersion(nil)
	}

	// `toren <command> --help` prints that command's usage and succeeds, the
	// same for every command, whether or not it parses flags of its own.
	if len(args) == 2 && (args[1] == "-h" || args[1] == "--help" || args[1] == "help") {
		if text, ok := helpText[args[0]]; ok {
			fmt.Print(text)
			return exitOK
		}
	}

	command, known := commands[args[0]]
	if !known {
		if extra, registered := extraCommands[args[0]]; registered {
			return extra.run(args[1:])
		}
		fmt.Fprintf(os.Stderr, "%s: unknown command %q\n\n", toolName(), args[0])
		usage(os.Stderr)
		return exitUsage
	}
	return command(args[1:])
}

func toolName() string {
	if len(os.Args) > 0 && filepath.Base(os.Args[0]) == "toren" {
		return "toren"
	}
	return "toren"
}

func usage(w *os.File) {
	name := toolName()
	fmt.Fprintf(w, `%s %s — Toren Linux control tool

Usage:
  %s <command> [flags]

Commands:
  hardware      read this machine, and the profile database
  update        pull Toren, update packages, refresh the desktop
  rollback      re-materialize the previous revision
  materialize   re-lay the base, clobbering shipped content
  reset PATH    drop one user edit back to the base
  config        read and write Toren's settings
  apps          the applications on this machine, as JSON, for the launcher
  binds         the keybinding catalogue, as JSON, for the cheat sheet
  ipc           call the running shell's IPC surface, as the keybinds do
  theme         take the desktop's colours from one image
  doctor        check this machine: config drift, services, session, desktop
  status        revision, paths, and how much drift
  state         live desktop state as JSON, for the sidebar
  windows       switchable windows, most recently focused first
  version       print the version
`, name, version, name)
	printExtraUsage(w)
	fmt.Fprintf(w, "\nRun \"%s <command> --help\" for that command's own usage.\n", name)
}

// helpText is each command's usage, for `toren <command> --help`. A command
// that is missing here still answers --help itself.
var helpText = map[string]string{
	"hardware":    "Usage: toren hardware report|match|lint-profiles|capture [flags]\n",
	"update":      updateUsage,
	"rollback":    rollbackUsage,
	"materialize": materializeUsage,
	"reset":       resetUsage,
	"config":      configUsage,
	"apps":        "Usage: toren apps\n       toren apps defaults [--check]\n\nPrints the applications on this machine as JSON, for the launcher.\n",
	"app":         appUsageText,
	"binds":       bindsUsage,
	"ipc":         ipcUsage,
	"theme":       themeUsage,
	"page":        pageUsageText,
	"doctor":      doctorUsage,
	"status":      statusUsage,
	"state":       "Usage: toren state\n\nPrints the live desktop state as JSON, for the sidebar.\n",
	"windows":     "Usage: toren windows\n\nPrints the switchable windows as JSON, most recently focused first.\n",
	"version":     "Usage: toren version [--commit | -v]\n\n  (none)    the edition, e.g. 0.2.5-beta.1\n  --commit  the commit applied to this system\n  -v        both\n",
	"brightness":  brightnessUsage,
	"channel":     channelUsage,
	"gpu":         gpuUsage,
	"greeter":     greeterUsage,
	"icons":       iconsUsage,
	"install":     installUsage,
	"menu":        menuUsage,
	"pkg":         pkgUsage,
	"plugin":      pluginUsageText,
	"power":       powerUsage,
	"refresh":     refreshUsage,
	"migrate":     migrateUsage,
	"reload":      reloadUsage,
	"role":        roleUsage,
	"wm":          wmUsage,
	"reinstall":   reinstallUsage,
	"recovery":    recoveryUsage,
}

// runVersion prints the edition (the line the shell's About page and the Hub
// parse, unchanged) or, with --commit, the commit applied to this
// system, which is what "the latest version" means for an update; -v prints
// both.
func runVersion(args []string) int {
	commit := appliedCommit("")
	switch {
	case len(args) == 0:
		fmt.Println(version)
	case args[0] == "--commit":
		if commit == "" {
			fmt.Fprintln(os.Stderr, "toren version: no applied commit recorded; toren update records one")
			return exitFail
		}
		fmt.Println(commit)
	case args[0] == "-v" || args[0] == "--verbose":
		fmt.Printf("toren %s\n", version)
		fmt.Printf("commit %s\n", orUnknown(commit))
	default:
		fmt.Fprint(os.Stderr, helpText["version"])
		return exitUsage
	}
	return exitOK
}

// hardwareSubcommands is the dispatch table for "toren hardware".
var hardwareSubcommands = map[string]func(args []string) int{
	"report":        hardwareReport,
	"match":         hardwareMatch,
	"lint-profiles": hardwareLintProfiles,
	"capture":       hardwareCapture,
	"quirks":        hardwareQuirks,
}

func runHardware(args []string) int {
	if len(args) == 0 {
		hardwareUsage(os.Stderr)
		return exitUsage
	}

	switch args[0] {
	case "-h", "--help", "help":
		hardwareUsage(os.Stdout)
		return exitOK
	}

	subcommand, known := hardwareSubcommands[args[0]]
	if !known {
		fmt.Fprintf(os.Stderr, "toren hardware: unknown subcommand %q\n\n", args[0])
		hardwareUsage(os.Stderr)
		return exitUsage
	}
	return subcommand(args[1:])
}

func hardwareUsage(w *os.File) {
	fmt.Fprint(w, `Usage: toren hardware <subcommand> [flags]

  report           this machine, redacted; safe to paste into an issue
  match            which profile claims this machine, and at what tier
  lint-profiles    check the profile database against the schema rules
  capture          write this machine's raw sysfs tree to a directory
  quirks           model-specific hardware fixes and device tuning

Run a subcommand with --help for its own flags.

Exit codes:
  0  success
  1  the command failed
  2  bad usage
  3  no profile matches this machine, or two profiles conflict
`)
}

// newFlags builds a flag set that reports a usage error the way this tool does:
// the message on stderr and exit 2, never a panic.
func newFlags(name string, usageText string) *flag.FlagSet {
	set := flag.NewFlagSet("toren "+name, flag.ContinueOnError)
	set.Usage = func() { fmt.Fprint(os.Stderr, usageText) }
	return set
}

// parseFlags parses arguments and returns the positional ones.
//
// The standard flag package stops at the first non-flag argument, which makes
// "toren reset ghostty/config --root DIR" silently drop the --root flag: the
// path becomes the only positional and the flag is never seen. That is a trap in
// a tool a person types by hand, so flags after a positional are honoured too.
//
// The arguments are consumed one positional at a time and the remainder is
// re-parsed, which is what makes interspersed flags work. A single re-parse of
// the whole remainder does not: its own first argument is the positional that
// stopped the previous parse, so it stops there again.
func parseFlags(set *flag.FlagSet, args []string) ([]string, error) {
	var positional []string
	rest := args

	for {
		if err := set.Parse(rest); err != nil {
			return nil, err
		}
		rest = set.Args()
		if len(rest) == 0 {
			return positional, nil
		}
		positional = append(positional, rest[0])
		rest = rest[1:]
	}
}
