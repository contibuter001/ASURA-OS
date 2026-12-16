package main

import (
	"fmt"
	"os"
)

const usage = `toren-agent: Toren Linux local coding agent harness integration

Usage:
  toren-agent wire [agent]     Symlink the Toren skill suite into all or specified agent
  toren-agent unwire [agent]   Remove the Toren skill symlink from all or specified agent
  toren-agent status [--json]  Report detection in PATH and wiring status of local agents
  toren-agent keys [--json]    Where AI API keys are set (file and line, never the value)
  toren-agent wire --installed Wire every supported agent that is installed (run at login)
  toren-agent ask QUESTION     Ask Toren's assistant (opens OpenCode in a terminal)
  toren-agent chat MESSAGE     The same, for the shell's chat panel (JSON lines)
  toren-agent diagnose         First-boot / crash triage: doctor report + recent logs, to the agent
  toren-agent diagnose-crash  Hand an app crash dump to the default agent for diagnosis
  toren-agent vault            Write the missing knowledge vault documents and engine config

Supported agents:
  opencode    OpenCode CLI (~/.config/opencode/skills/toren)
  pi          Pi coding agent (~/.pi/agent/skills/toren)
  claude      Claude Code (~/.claude/skills/toren)
  gemini      Gemini CLI / Antigravity (~/.gemini/skills/toren)
`

func main() {
	if len(os.Args) < 2 {
		fmt.Print(usage)
		os.Exit(2)
	}

	switch os.Args[1] {
	case "wire":
		agent := ""
		if len(os.Args) > 2 {
			agent = os.Args[2]
		}
		if agent == "--installed" {
			if _, err := WireInstalled(); err != nil {
				fmt.Fprintf(os.Stderr, "toren-agent wire: %v\n", err)
				os.Exit(1)
			}
			return
		}
		if _, err := Wire(agent); err != nil {
			fmt.Fprintf(os.Stderr, "toren-agent wire: %v\n", err)
			os.Exit(1)
		}
	case "unwire":
		agent := ""
		if len(os.Args) > 2 {
			agent = os.Args[2]
		}
		if _, err := Unwire(agent); err != nil {
			fmt.Fprintf(os.Stderr, "toren-agent unwire: %v\n", err)
			os.Exit(1)
		}
	case "status":
		asJSON := false
		for _, arg := range os.Args[2:] {
			if arg == "--json" {
				asJSON = true
			}
		}
		if err := Status(asJSON); err != nil {
			fmt.Fprintf(os.Stderr, "toren-agent status: %v\n", err)
			os.Exit(1)
		}
	case "keys":
		os.Exit(KeysMain(os.Args[2:], os.Stdout))
	case "ask":
		os.Exit(Ask(os.Args[2:], os.Stdout))
	case "chat":
		os.Exit(Chat(os.Args[2:], os.Stdout))
	case "diagnose":
		os.Exit(Diagnose(os.Args[2:], os.Stdout))
	case "diagnose-crash":
		os.Exit(DiagnoseCrash(os.Args[2:], os.Stdout))
	case "vault":
		home := getHome()
		paths, err := GenerateResident(home)
		if err != nil {
			fmt.Fprintf(os.Stderr, "toren-agent vault: %v\n", err)
			os.Exit(1)
		}
		for _, p := range paths {
			fmt.Printf("generated %s\n", tildeAbbrev(p))
		}
		fmt.Printf("engine config %s\n", tildeAbbrev(ACPConfigPath(home)))
	case "_run-prompt":
		os.Exit(RunPromptFile(os.Args[2:]))
	case "agent":
		os.Exit(0) // the chat panel's engine picker: OpenCode is the only one
	case "-h", "--help", "help":
		fmt.Print(usage)
		os.Exit(0)
	default:
		fmt.Fprintf(os.Stderr, "unknown command: %s\n\n", os.Args[1])
		fmt.Print(usage)
		os.Exit(2)
	}
}
