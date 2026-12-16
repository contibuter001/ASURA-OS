package main

import (
	"encoding/json"
	"os"
	"path/filepath"
	"strings"
	"testing"
)

func TestGenerateVaultWritesOKFDocuments(t *testing.T) {
	home := t.TempDir()

	paths, err := GenerateVault(home)
	if err != nil {
		t.Fatalf("GenerateVault: %v", err)
	}
	want := []string{"index.md", "system.md", "desktop.md", "packages.md", "habits.md"}
	if len(paths) != len(want) {
		t.Fatalf("GenerateVault wrote %d documents (%v), want %d", len(paths), paths, len(want))
	}
	for _, name := range want {
		p := VaultFilePath(home, name)
		if _, err := os.Stat(p); err != nil {
			t.Errorf("vault document %s missing: %v", name, err)
		}
	}

	b, err := os.ReadFile(VaultFilePath(home, "index.md"))
	if err != nil {
		t.Fatal(err)
	}
	doc := string(b)
	for _, want := range []string{
		"---\n", "type: knowledge\n", "title: Toren Linux knowledge vault\n", "agent: toren-agent\n", "okf: v0.1\n",
		"# Toren Linux knowledge vault",
	} {
		if !strings.Contains(doc, want) {
			t.Errorf("index.md missing %q:\n%s", want, doc)
		}
	}

	for _, f := range vaultFiles {
		if !strings.HasSuffix(f.Name, ".md") {
			t.Errorf("vault file %q is not a markdown document", f.Name)
		}
	}
}

func TestGenerateVaultIsIdempotent(t *testing.T) {
	home := t.TempDir()
	if _, err := GenerateVault(home); err != nil {
		t.Fatalf("first GenerateVault: %v", err)
	}
	first, err := os.ReadFile(VaultFilePath(home, "system.md"))
	if err != nil {
		t.Fatal(err)
	}
	if _, err := GenerateVault(home); err != nil {
		t.Fatalf("second GenerateVault: %v", err)
	}
	second, err := os.ReadFile(VaultFilePath(home, "system.md"))
	if err != nil {
		t.Fatal(err)
	}
	if string(first) != string(second) {
		t.Errorf("GenerateVault is not idempotent:\n%s\n---\n%s", first, second)
	}
}

func TestGenerateResidentWritesVaultAndEngineConfig(t *testing.T) {
	home := t.TempDir()

	paths, err := GenerateResident(home)
	if err != nil {
		t.Fatalf("GenerateResident: %v", err)
	}
	if len(paths) != len(vaultFiles) {
		t.Fatalf("GenerateResident wrote %d vault documents (%v), want %d", len(paths), paths, len(vaultFiles))
	}
	if _, err := os.Stat(ACPConfigPath(home)); err != nil {
		t.Errorf("ACP engine config missing: %v", err)
	}

	// The engine config points at the default agent over ACP JSON-RPC.
	cfg, err := LoadAgentConfig(home)
	if err != nil {
		t.Fatalf("LoadAgentConfig: %v", err)
	}
	if cfg.Engine.Command == "" {
		t.Error("the ACP engine config has no command")
	}
}

func TestWriteAgentConfig(t *testing.T) {
	home := t.TempDir()

	if err := WriteAgentConfig(home); err != nil {
		t.Fatalf("WriteAgentConfig: %v", err)
	}
	b, err := os.ReadFile(ACPConfigPath(home))
	if err != nil {
		t.Fatal(err)
	}
	var cfg AgentConfig
	if err := json.Unmarshal(b, &cfg); err != nil {
		t.Fatalf("the ACP config is not valid JSON (%v):\n%s", err, b)
	}
	if cfg.Engine.Command != "opencode" {
		t.Errorf("engine.command = %q, want the default agent (opencode)", cfg.Engine.Command)
	}
	if _, err := os.Stat(filepath.Dir(ACPConfigPath(home))); err != nil {
		t.Errorf("the ACP config dir was not created: %v", err)
	}
}

// Running `toren-agent vault` again keeps what was added to the vault and the
// engine the user chose.
func TestGenerateResidentKeepsWhatIsThere(t *testing.T) {
	home := t.TempDir()
	if _, err := GenerateResident(home); err != nil {
		t.Fatal(err)
	}
	habits := VaultFilePath(home, "habits.md")
	learned := "# habits\n\n- 2026-12-16: prefers a dark theme\n"
	if err := os.WriteFile(habits, []byte(learned), 0o644); err != nil {
		t.Fatal(err)
	}
	chosen := "{\n  \"engine\": {\n    \"command\": \"pi\"\n  }\n}\n"
	if err := os.WriteFile(ACPConfigPath(home), []byte(chosen), 0o644); err != nil {
		t.Fatal(err)
	}
	if err := os.Remove(VaultFilePath(home, "system.md")); err != nil {
		t.Fatal(err)
	}

	if _, err := GenerateResident(home); err != nil {
		t.Fatal(err)
	}
	if b, _ := os.ReadFile(habits); string(b) != learned {
		t.Errorf("habits.md was overwritten:\n%s", b)
	}
	if b, _ := os.ReadFile(ACPConfigPath(home)); string(b) != chosen {
		t.Errorf("the engine config was overwritten:\n%s", b)
	}
	if _, err := os.Stat(VaultFilePath(home, "system.md")); err != nil {
		t.Errorf("a missing document was not written again: %v", err)
	}
}
