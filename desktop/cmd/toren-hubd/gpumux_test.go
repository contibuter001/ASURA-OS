package main

import (
	"os"
	"path/filepath"
	"testing"
)

func TestGpuMuxNeedsSubcommand(t *testing.T) {
	err := runGpuMux(nil)
	if err == nil {
		t.Fatal("expected error with no arguments, got nil")
	}
}

func TestGpuMuxSetRequiresMode(t *testing.T) {
	err := runGpuMux([]string{"set"})
	if err == nil {
		t.Fatal("expected error with no mode, got nil")
	}
}

func TestGpuMuxMockGet(t *testing.T) {
	tmp := t.TempDir()
	bin := filepath.Join(tmp, "toren-gpu")
	script := `#!/bin/sh
if [ "$1" = "mux" ] && [ "$2" = "get" ]; then
    echo '{"capable":true,"mode":"hybrid","reboot_pending":false}'
    exit 0
fi
exit 1
`
	if err := os.WriteFile(bin, []byte(script), 0755); err != nil {
		t.Fatal(err)
	}
	t.Setenv("ASURA_GPU_BIN", bin)
	t.Setenv("PATH", tmp+":"+os.Getenv("PATH"))

	if err := runGpuMux([]string{"get"}); err != nil {
		t.Fatalf("runGpuMux get failed: %v", err)
	}
}

// TestGpuMuxSetGoesThroughPkexecForAUser pins the fix for "permission denied
// writing to MUX node": a user's write is wrapped in pkexec with the helper's
// absolute path, and an ASURA_GPU_BIN helper (tests, development) is run as is.
func TestGpuMuxSetGoesThroughPkexecForAUser(t *testing.T) {
	if os.Geteuid() == 0 {
		t.Skip("root runs the helper directly")
	}
	tmp := t.TempDir()
	for _, name := range []string{"pkexec", "toren-gpu"} {
		if err := os.WriteFile(filepath.Join(tmp, name), []byte("#!/bin/sh\nexit 0\n"), 0755); err != nil {
			t.Fatal(err)
		}
	}
	t.Setenv("PATH", tmp)
	t.Setenv("ASURA_GPU_BIN", "")
	cmd := muxSetCommand("toren-gpu", "discrete")
	want := []string{filepath.Join(tmp, "pkexec"), filepath.Join(tmp, "toren-gpu"), "mux", "set", "discrete"}
	if len(cmd.Args) != len(want) {
		t.Fatalf("args = %v, want %v", cmd.Args, want)
	}
	for i := range want {
		if cmd.Args[i] != want[i] {
			t.Fatalf("args = %v, want %v", cmd.Args, want)
		}
	}

	t.Setenv("ASURA_GPU_BIN", filepath.Join(tmp, "toren-gpu"))
	if got := muxSetCommand(filepath.Join(tmp, "toren-gpu"), "hybrid").Args[0]; got != filepath.Join(tmp, "toren-gpu") {
		t.Fatalf("an ASURA_GPU_BIN helper went through %s", got)
	}
}
