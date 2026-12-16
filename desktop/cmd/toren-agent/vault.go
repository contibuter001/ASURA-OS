package main

import (
	"encoding/json"
	"fmt"
	"os"
	"path/filepath"
	"strings"
)

// The resident agent (planned): a knowledge vault in Toren's markdown knowledge
// shape ("okf: v0.1" front matter, then sections) and an Agent Client Protocol
// (ACP) engine config. Nothing reads them yet; the files are written so that
// a resident agent, when it comes, finds them in place. Both
// live under the user's own data and config directories, so they are written by
// the user-facing command and never by the shipped files themselves (the skill
// suite's one rule: never edit shipped files, user files instead).

// VaultFile is one OKF v0.1 knowledge document in the resident knowledge vault.
type VaultFile struct {
	Name  string // file name, e.g. "index.md"
	Title string // front-matter title
	Body  string // the document body, in markdown
}

// vaultFiles are the vault documents, in the order the index lists them.
var vaultFiles = []VaultFile{
	{
		Name:  "index.md",
		Title: "Toren Linux knowledge vault",
		Body: `# Toren Linux knowledge vault

Index over the machine knowledge the resident agent reads before answering.
Each document is one knowledge area, in the Google Open Knowledge Format (OKF
v0.1) markdown shape: front matter, then sections.

## Documents

- [system.md](system.md): what this machine runs, and how it runs it.
- [desktop.md](desktop.md): the default desktop, its settings and compositor.
- [packages.md](packages.md): software, installed and installable.
- [habits.md](habits.md): what the agent has learned about its user.

## Use

The resident agent reads the documents a question needs from this index instead
of re-deriving the answer from scratch, and appends what it learns to the
matching document.
`,
	},
	{
		Name:  "system.md",
		Title: "Toren Linux system knowledge",
		Body: `# Toren Linux system knowledge

## The base
Toren Linux is a Linux desktop built on a rolling Void Linux base: runit
supervises the session services, not systemd. "systemctl" and "journalctl" are
bridges over "sv" and the systemd-bridge skill.

## State
- logs: ~/.local/state/toren/*.log
- machine map: ~/.local/share/toren/machine/

## Checks
"toren doctor --json" reports drift, services and the session; it exits
non-zero when a check fails. A desktop that will not load is triaged from
"toren doctor" plus the logs under ~/.local/state/toren/.
`,
	},
	{
		Name:  "desktop.md",
		Title: "Toren Linux desktop knowledge",
		Body: `# Toren Linux desktop knowledge

## The default desktop
- settings: ~/.config/toren/desktop/config.json
- compositor: session/hyprland (Hyprland)
- shell: /usr/share/toren/shell-desktop (the one desktop shell)
- overlay: /usr/share/toren/shell-desktop/

## When the desktop will not load
- "tail -n 60 ~/.local/state/toren/quickshell.log" and "sv status ~/.config/service/quickshell"
- a "Reload failed" / "Failed to load configuration" names a QML file and line;
  the file in /usr/share/toren/shell-desktop/ is broken, do not edit it in place
- clear the crash guard and restart: "rm -f ~/.local/state/toren/desktop-quick-exits" then "sv restart ~/.config/service/quickshell"

## When a setting does nothing
the desktop ignores a settings file that is not valid JSON; check with "jq . ~/.config/toren/desktop/config.json".
`,
	},
	{
		Name:  "packages.md",
		Title: "Toren Linux package knowledge",
		Body: `# Toren Linux package knowledge

## Listing
"toren pkg search NAME" searches the package sources; "toren bundle" lists the curated
app sets (gaming, dev, editors, apps, creative, office), and "toren-store
search QUERY" searches the store.

## Installing
"toren pkg install NAME..." installs through XBPS; an org.example.Name id goes
to Flatpak. "toren bundle install NAME..." installs a curated set, snapshotting
first. "toren update" updates packages and refreshes the desktop.
`,
	},
	{
		Name:  "habits.md",
		Title: "Toren Linux agent habits",
		Body: `# Toren Linux agent habits

## Recording
The resident agent records what it learns about the user as dated entries in the
matching document of this vault, and indexes them from "index.md".

## Privacy
The vault lives under the user's own data directory; nothing here is shipped
content and nothing here is read from the machine without the user asking.
`,
	},
}

// VaultDir returns the resident agent knowledge vault root for home:
// ~/.local/share/toren/agent.
func VaultDir(home string) string {
	if home == "" {
		home = getHome()
	}
	return filepath.Join(home, ".local", "share", "toren", "agent")
}

// VaultFilePath returns the path of one vault document for home.
func VaultFilePath(home, name string) string {
	return filepath.Join(VaultDir(home), name)
}

// GenerateVault writes the vault documents that are missing under home and
// returns every document's path, in vaultFiles order. A document that is
// already there is kept as it is: the agent and the user add to them (habits.md
// above all), and running the command again must never throw that away.
func GenerateVault(home string) ([]string, error) {
	dir := VaultDir(home)
	if err := os.MkdirAll(dir, 0o755); err != nil {
		return nil, fmt.Errorf("creating vault dir %s: %w", dir, err)
	}
	var written []string
	for _, f := range vaultFiles {
		p := filepath.Join(dir, f.Name)
		if _, err := os.Lstat(p); err == nil {
			written = append(written, p)
			continue
		}
		if err := os.WriteFile(p, []byte(renderVaultFile(f)), 0o644); err != nil {
			return nil, fmt.Errorf("writing vault document %s: %w", p, err)
		}
		written = append(written, p)
	}
	return written, nil
}

// GenerateResident writes the missing parts of the resident agent knowledge
// vault under home and the ACP engine config (~/.config/toren/agent/config.json)
// when there is none, and returns the vault paths.
func GenerateResident(home string) ([]string, error) {
	paths, err := GenerateVault(home)
	if err != nil {
		return nil, err
	}
	if err := WriteAgentConfig(home); err != nil {
		return nil, err
	}
	return paths, nil
}

// renderVaultFile renders one vault document: OKF v0.1 front matter, then the
// markdown body.
func renderVaultFile(f VaultFile) string {
	var b strings.Builder
	b.WriteString("---\n")
	fmt.Fprintf(&b, "type: knowledge\n")
	fmt.Fprintf(&b, "title: %s\n", f.Title)
	fmt.Fprintf(&b, "agent: toren-agent\n")
	fmt.Fprintf(&b, "okf: v0.1\n")
	b.WriteString("---\n\n")
	b.WriteString(f.Body)
	if !strings.HasSuffix(f.Body, "\n") {
		b.WriteString("\n")
	}
	return b.String()
}

// AgentConfig is the resident agent's pluggable ACP engine configuration: the
// engine it connects to over JSON-RPC 2.0, via its command.
type AgentConfig struct {
	Engine struct {
		Command string `json:"command"`
	} `json:"engine"`
}

// ACPConfigPath returns the resident agent engine config path for home:
// ~/.config/toren/agent/config.json.
func ACPConfigPath(home string) string {
	if home == "" {
		home = getHome()
	}
	return filepath.Join(home, ".config", "toren", "agent", "config.json")
}

// DefaultAgentConfig returns the engine config the resident agent starts with.
func DefaultAgentConfig() AgentConfig {
	cfg := AgentConfig{}
	cfg.Engine.Command = "opencode"
	return cfg
}

// WriteAgentConfig writes the default ACP engine config
// (~/.config/toren/agent/config.json) when there is none; an engine the user
// chose is kept.
func WriteAgentConfig(home string) error {
	if _, err := os.Lstat(ACPConfigPath(home)); err == nil {
		return nil
	}
	cfg := DefaultAgentConfig()
	b, err := json.MarshalIndent(cfg, "", "  ")
	if err != nil {
		return err
	}
	b = append(b, '\n')
	p := ACPConfigPath(home)
	if err := os.MkdirAll(filepath.Dir(p), 0o755); err != nil {
		return err
	}
	return os.WriteFile(p, b, 0o644)
}

// LoadAgentConfig reads the pluggable ACP engine config, returning the default
// agent when the user has not written one yet.
func LoadAgentConfig(home string) (*AgentConfig, error) {
	p := ACPConfigPath(home)
	b, err := os.ReadFile(p)
	if err != nil {
		if os.IsNotExist(err) {
			cfg := DefaultAgentConfig()
			return &cfg, nil
		}
		return nil, err
	}
	var cfg AgentConfig
	if err := json.Unmarshal(b, &cfg); err != nil {
		return nil, fmt.Errorf("%s is not valid JSON: %w", p, err)
	}
	return &cfg, nil
}
