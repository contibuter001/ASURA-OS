package main

import (
	"fmt"
	"os"
	"os/exec"
)

// runGpuMux routes `toren-hubd gpu mux get|set` to the toren-gpu helper.
// The Hub GPU page polls `gpu mux get` to detect if the laptop has a
// hardware display-routing switch (e.g. ASUS ROG / TUF WMI mux, Lenovo Legion,
// apple-gmux, or vga_switcheroo), and displays the Hybrid/Discrete switch if capable.
func runGpuMux(args []string) error {
	if len(args) == 0 {
		return fmt.Errorf("gpu mux needs get|set")
	}
	bin := torenGpuBin()
	switch args[0] {
	case "get":
		cmd := exec.Command(bin, "mux", "get")
		out, err := cmd.Output()
		if err != nil {
			return printJSON(map[string]any{"capable": false, "mode": "hybrid", "reboot_pending": false})
		}
		os.Stdout.Write(out)
		return nil
	case "set":
		if len(args) < 2 {
			return fmt.Errorf("gpu mux set needs hybrid|discrete")
		}
		cmd := muxSetCommand(bin, args[1])
		cmd.Stdout = os.Stdout
		cmd.Stderr = os.Stderr
		return cmd.Run()
	default:
		return fmt.Errorf("unknown gpu mux command: %s", args[0])
	}
}

// muxSetCommand builds the MUX write. The MUX node in sysfs is root's, and the
// Hub runs as the user, so a plain call failed with "permission denied writing
// to MUX node". The write goes through pkexec, which asks for the password the
// way the charge limit does (pkexec toren power threshold); pkexec needs the
// helper's absolute path. Root, or a helper named by ASURA_GPU_BIN (tests and
// development), runs it directly.
func muxSetCommand(bin, mode string) *exec.Cmd {
	if os.Geteuid() == 0 || os.Getenv("ASURA_GPU_BIN") != "" {
		return exec.Command(bin, "mux", "set", mode)
	}
	pkexec, err := exec.LookPath("pkexec")
	if err != nil {
		return exec.Command(bin, "mux", "set", mode)
	}
	abs, err := exec.LookPath(bin)
	if err != nil {
		abs = bin
	}
	return exec.Command(pkexec, abs, "mux", "set", mode)
}
