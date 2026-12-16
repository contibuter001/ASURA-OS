package main

import (
	"os"
	"path/filepath"
	"strconv"
	"strings"
	"testing"
)

func TestDiagnoseTriageHandsOff(t *testing.T) {
	stubAssistant(t, nil)

	t.Setenv("HOME", t.TempDir()) // no logs, no doctor binary on this test machine

	var gotPrompt string
	openInAssistant = func(prompt string) (string, error) {
		gotPrompt = prompt
		return "triage answer", nil
	}

	var out strings.Builder
	if code := Diagnose([]string{"--app", "toren-store", "SIGSEGV at 0x0"}, &out); code != 0 {
		t.Fatalf("expected exit 0, got %d (%s)", code, out.String())
	}
	if !strings.Contains(gotPrompt, "Triage this on Toren Linux") {
		t.Errorf("triage brief missing the triage header: %q", gotPrompt)
	}
	if !strings.Contains(gotPrompt, "App:\n<<<BEGIN APP>>>") || !strings.Contains(gotPrompt, "\ntoren-store\n<<<END APP>>>") {
		t.Errorf("triage brief missing the app: %q", gotPrompt)
	}
	if !strings.Contains(gotPrompt, "SIGSEGV at 0x0") {
		t.Errorf("triage brief missing the crash details: %q", gotPrompt)
	}
	// The triage hands the machine-wide evidence to the agent: the doctor
	// report and the recent logs.
	if !strings.Contains(gotPrompt, "Machine doctor report") {
		t.Errorf("triage brief missing the doctor report section: %q", gotPrompt)
	}
	if !strings.Contains(gotPrompt, "doctor unavailable") {
		t.Errorf("triage brief should fall back when the doctor cannot run: %q", gotPrompt)
	}
	if !strings.Contains(gotPrompt, "no recent Toren log files") {
		t.Errorf("triage brief should fall back when there are no logs: %q", gotPrompt)
	}
}

func TestDiagnoseAssistantError(t *testing.T) {
	stubAssistant(t, nil)

	t.Setenv("HOME", t.TempDir())
	openInAssistant = func(prompt string) (string, error) {
		return "", os.ErrNotExist
	}

	var out strings.Builder
	if code := Diagnose(nil, &out); code == 0 {
		t.Fatalf("expected a failure exit when the agent is unavailable, got 0 (%q)", out.String())
	}
	if !strings.HasPrefix(out.String(), "toren-agent diagnose:") {
		t.Errorf("missing the diagnose error line: %q", out.String())
	}
}

func TestParseHandoffArgs(t *testing.T) {
	a := parseHandoffArgs([]string{"--app", "toren-store", "--summary", "crash", "--file", "/tmp/dump", "SIGSEGV"})
	if a.App != "toren-store" || a.Summary != "crash" || a.DumpFile != "/tmp/dump" {
		t.Errorf("parsed = %+v", a)
	}
	if len(a.Rest) != 1 || a.Rest[0] != "SIGSEGV" {
		t.Errorf("rest = %v", a.Rest)
	}
}

func TestTriageLogsReadsRecentLines(t *testing.T) {
	home := t.TempDir()
	stateDir := filepath.Join(home, ".local", "state", "toren")
	if err := os.MkdirAll(stateDir, 0o755); err != nil {
		t.Fatal(err)
	}
	var log strings.Builder
	for i := 0; i < 40; i++ {
		log.WriteString("line-")
		if i < 10 {
			log.WriteString("0")
		}
		log.WriteString(strconv.Itoa(i))
		log.WriteString("\n")
	}
	if err := os.WriteFile(filepath.Join(stateDir, "session.log"), []byte(log.String()), 0o644); err != nil {
		t.Fatal(err)
	}

	got := triageLogs(home, 25)
	if !strings.Contains(got, "=== session.log ===") {
		t.Errorf("triage logs missing the file marker: %q", got)
	}
	if strings.Contains(got, "line-000") {
		t.Errorf("triage logs kept more than the tail: %q", got)
	}

	got = triageLogs(home, 40)
	if !strings.Contains(got, "line-39") {
		t.Errorf("triage logs tail wrong: %q", got)
	}

	if got := triageLogs(t.TempDir(), 25); !strings.Contains(got, "no recent Toren log files") {
		t.Errorf("triage logs should report missing logs: %q", got)
	}
}
