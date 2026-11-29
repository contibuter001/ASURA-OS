package main

import (
	"bytes"
	"encoding/json"
	"os"
	"path/filepath"
	"strings"
	"testing"
)

func TestKeysReportsWhereNeverWhat(t *testing.T) {
	home := t.TempDir()
	write := func(rel, body string) {
		p := filepath.Join(home, rel)
		_ = os.MkdirAll(filepath.Dir(p), 0o755)
		if err := os.WriteFile(p, []byte(body), 0o600); err != nil {
			t.Fatal(err)
		}
	}
	write(".zshrc", "# export OPENAI_API_KEY=commented-out\nalias ll='ls -l'\nexport OPENAI_API_KEY=sk-proj-SECRETVALUE123\n")
	write(".config/fish/config.fish", "set -gx ANTHROPIC_API_KEY sk-ant-SECRETVALUE456\n")
	write(".config/environment.d/ai.conf", "GROQ_API_KEY=gsk_SECRETVALUE789\n")
	write(".claude/.credentials.json", `{"token":"SECRETVALUE000"}`)
	t.Setenv("HOME", home)
	t.Setenv("OPENAI_API_KEY", "sk-proj-SECRETVALUE123")
	t.Setenv("ANTHROPIC_API_KEY", "")

	rep := Keys(home)
	got := map[string]KeyVar{}
	for _, v := range rep.Variables {
		got[v.Name] = v
	}
	if v := got["OPENAI_API_KEY"]; !v.Set || len(v.Sources) != 1 || v.Sources[0].File != "~/.zshrc" || v.Sources[0].Line != 3 {
		t.Errorf("OPENAI_API_KEY = %+v, want set, from ~/.zshrc:3 (the commented line skipped)", v)
	}
	if v := got["ANTHROPIC_API_KEY"]; v.Set || len(v.Sources) != 1 || v.Sources[0].File != "~/.config/fish/config.fish" {
		t.Errorf("ANTHROPIC_API_KEY = %+v", v)
	}
	if v := got["GROQ_API_KEY"]; len(v.Sources) != 1 {
		t.Errorf("GROQ_API_KEY = %+v, want one source in environment.d", v)
	}
	claude := false
	for _, l := range rep.Logins {
		if l.Tool == "Claude Code" {
			claude = l.Present
		}
	}
	if !claude {
		t.Error("the Claude Code sign-in file was not seen")
	}

	var out bytes.Buffer
	KeysMain([]string{"--json"}, &out)
	if strings.Contains(out.String(), "SECRETVALUE") {
		t.Fatalf("a key's value reached the output:\n%s", out.String())
	}
	var parsed KeyReport
	if err := json.Unmarshal(out.Bytes(), &parsed); err != nil {
		t.Fatal(err)
	}
	out.Reset()
	KeysMain(nil, &out)
	if strings.Contains(out.String(), "SECRETVALUE") {
		t.Fatalf("a key's value reached the text output:\n%s", out.String())
	}
}
