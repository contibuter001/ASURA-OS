package main

import (
	"bufio"
	"encoding/json"
	"fmt"
	"io"
	"os"
	"path/filepath"
	"regexp"
	"sort"
	"strings"
)

// The API keys AI tools read, and where this machine defines them. Only names,
// files and line numbers are ever reported: a key's value is never read into
// the output, so the settings window can show where a key comes from without
// showing the key.

// KeyVar is one environment variable an AI tool reads its key from.
type KeyVar struct {
	Name     string      `json:"name"`
	Provider string      `json:"provider"`
	Set      bool        `json:"set"` // set in this session's environment
	Sources  []KeySource `json:"sources"`
}

// KeySource is a line of a file that sets a key variable.
type KeySource struct {
	File string `json:"file"`
	Line int    `json:"line"`
}

// ToolLogin is a coding tool's own saved sign-in, which it uses instead of an
// environment variable. Only whether the file exists is reported.
type ToolLogin struct {
	Tool    string `json:"tool"`
	File    string `json:"file"`
	Present bool   `json:"present"`
}

// KeyReport is what `toren-agent keys --json` prints.
type KeyReport struct {
	Variables []KeyVar    `json:"variables"`
	Logins    []ToolLogin `json:"logins"`
}

var keyVars = []struct{ name, provider string }{
	{"ANTHROPIC_API_KEY", "Anthropic"},
	{"OPENAI_API_KEY", "OpenAI"},
	{"GEMINI_API_KEY", "Google Gemini"},
	{"GOOGLE_API_KEY", "Google"},
	{"OPENROUTER_API_KEY", "OpenRouter"},
	{"GROQ_API_KEY", "Groq"},
	{"MISTRAL_API_KEY", "Mistral"},
	{"DEEPSEEK_API_KEY", "DeepSeek"},
	{"XAI_API_KEY", "xAI"},
	{"PERPLEXITY_API_KEY", "Perplexity"},
	{"HF_TOKEN", "Hugging Face"},
	{"GITHUB_TOKEN", "GitHub"},
}

// keyFiles are the places a user sets environment variables, relative to home
// unless absolute; a glob is expanded.
var keyFiles = []string{
	".config/toren/session/toren-session.env",
	".profile", ".bash_profile", ".bashrc",
	".zshenv", ".zprofile", ".zshrc",
	".config/fish/config.fish",
	".config/environment.d/*.conf",
	".pam_environment",
	"/etc/environment",
}

var toolLogins = []struct{ tool, file string }{
	{"Claude Code", ".claude/.credentials.json"},
	{"Codex", ".codex/auth.json"},
	{"Gemini CLI", ".gemini/oauth_creds.json"},
	{"OpenCode", ".local/share/opencode/auth.json"},
	{"GitHub CLI", ".config/gh/hosts.yml"},
}

// assignment matches NAME=…, export NAME=…, set -gx NAME …, NAME DEFAULT=… and
// NAME OVERRIDE=…: the ways the files above set a variable.
func assignment(name string) *regexp.Regexp {
	n := regexp.QuoteMeta(name)
	return regexp.MustCompile(`^\s*(?:export\s+|set\s+-[a-zA-Z]*x[a-zA-Z]*\s+|setenv\s+)?` + n +
		`(?:\s*=|\s+(?:DEFAULT|OVERRIDE)=|\s+\S)`)
}

// Keys builds the report for home.
func Keys(home string) KeyReport {
	var files []string
	for _, f := range keyFiles {
		if !filepath.IsAbs(f) {
			f = filepath.Join(home, f)
		}
		if strings.ContainsAny(f, "*?[") {
			m, _ := filepath.Glob(f)
			sort.Strings(m)
			files = append(files, m...)
		} else {
			files = append(files, f)
		}
	}
	rep := KeyReport{Variables: []KeyVar{}, Logins: []ToolLogin{}}
	for _, kv := range keyVars {
		v := KeyVar{Name: kv.name, Provider: kv.provider, Set: os.Getenv(kv.name) != "", Sources: []KeySource{}}
		re := assignment(kv.name)
		for _, f := range files {
			for _, line := range matchingLines(f, re) {
				v.Sources = append(v.Sources, KeySource{File: tildePath(f, home), Line: line})
			}
		}
		rep.Variables = append(rep.Variables, v)
	}
	for _, tl := range toolLogins {
		_, err := os.Stat(filepath.Join(home, tl.file))
		rep.Logins = append(rep.Logins, ToolLogin{Tool: tl.tool, File: "~/" + tl.file, Present: err == nil})
	}
	return rep
}

func matchingLines(path string, re *regexp.Regexp) []int {
	f, err := os.Open(path)
	if err != nil {
		return nil
	}
	defer func() { _ = f.Close() }()
	var out []int
	sc := bufio.NewScanner(f)
	n := 0
	for sc.Scan() {
		n++
		line := sc.Text()
		if strings.HasPrefix(strings.TrimSpace(line), "#") {
			continue
		}
		if re.MatchString(line) {
			out = append(out, n)
		}
	}
	return out
}

func tildePath(p, home string) string {
	if home != "" && strings.HasPrefix(p, home+"/") {
		return "~/" + strings.TrimPrefix(p, home+"/")
	}
	return p
}

// KeysMain prints the report, as JSON or as text.
func KeysMain(args []string, w io.Writer) int {
	rep := Keys(getHome())
	for _, a := range args {
		if a == "--json" {
			b, _ := json.MarshalIndent(rep, "", "  ")
			_, _ = fmt.Fprintln(w, string(b))
			return 0
		}
	}
	for _, v := range rep.Variables {
		if !v.Set && len(v.Sources) == 0 {
			continue
		}
		state := "not set in this session"
		if v.Set {
			state = "set in this session"
		}
		_, _ = fmt.Fprintf(w, "%-20s %-14s %s\n", v.Name, v.Provider, state)
		for _, s := range v.Sources {
			_, _ = fmt.Fprintf(w, "%22s %s:%d\n", "", s.File, s.Line)
		}
	}
	for _, l := range rep.Logins {
		if l.Present {
			_, _ = fmt.Fprintf(w, "%-20s signed in (%s)\n", l.Tool, l.File)
		}
	}
	return 0
}
