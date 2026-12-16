package main

import (
	"os"
	"path/filepath"
	"strings"
	"testing"
	"time"

	"toren/desktop/internal/runner/runnertest"
)

func TestMachineMapWritesTheFourFiles(t *testing.T) {
	sys, home, out := t.TempDir(), t.TempDir(), t.TempDir()
	put := func(root, rel, body string) {
		p := filepath.Join(root, rel)
		_ = os.MkdirAll(filepath.Dir(p), 0o755)
		if err := os.WriteFile(p, []byte(body), 0o644); err != nil {
			t.Fatal(err)
		}
	}
	put(sys, "etc/os-release", "NAME=Toren\nPRETTY_NAME=\"Toren Linux\"\n")
	put(sys, "sys/class/dmi/id/sys_vendor", "ASUSTeK COMPUTER INC.\n")
	put(sys, "sys/class/dmi/id/product_name", "TUF Gaming F15\n")
	put(sys, "proc/cpuinfo", "processor\t: 0\nmodel name\t: 12th Gen Intel(R) Core(TM) i5-12500H\nprocessor\t: 1\nmodel name\t: 12th Gen Intel(R) Core(TM) i5-12500H\n")
	put(sys, "proc/meminfo", "MemTotal:       16169940 kB\n")
	put(sys, "sys/class/power_supply/BAT1/capacity", "47\n")
	put(sys, "sys/class/power_supply/BAT1/status", "Discharging\n")
	put(sys, "sys/class/power_supply/BAT1/charge_control_end_threshold", "80\n")
	put(sys, "etc/toren/charge-limit", "80\n")
	put(sys, "usr/share/toren/shell-desktop/shell.qml", "ShellRoot {}\n")
	put(home, ".local/share/toren/plugins/sysmon-glance/manifest.json", `{"id":"sysmon-glance","version":"1.2.0"}`)
	put(home, ".config/toren/user_edits/hyprland/user.lua", "-- secret line\n")
	put(home, ".config/toren/desktop/config.json", `{"apiKey":"SECRETVALUE"}`)

	fake := runnertest.New().
		Out("toren channel get", "unstable").
		Out("uname -r", "6.18.4_1").
		Out("hyprctl version -j", `{"version":"0.57.2"}`).
		Out("lspci -mm", `00:02.0 "VGA compatible controller" "Intel Corporation" "Alder Lake-P GT1" -r0c "ASUSTeK" "Device"`+"\n"+
			`01:00.0 "3D controller" "NVIDIA Corporation" "GA107M [GeForce RTX 3050]" -ra1 "ASUSTeK" "Device"`).
		Out("hyprctl monitors -j", `[{"name":"eDP-1","description":"BOE 0x0A1C","width":1920,"height":1080,"refreshRate":144.0,"scale":1}]`).
		Out("xbps-query -m", "firefox-150.0_1\nbtop-1.4_1\n").
		Out("flatpak list --app --columns=application,version", "com.spotify.Client\t1.2\n")

	m := machineMap{run: fake.Run, sys: sys, home: home, now: time.Date(2026, 11, 29, 10, 0, 0, 0, time.UTC)}
	if err := m.write(out); err != nil {
		t.Fatal(err)
	}
	read := func(name string) string {
		b, err := os.ReadFile(filepath.Join(out, name))
		if err != nil {
			t.Fatal(err)
		}
		return string(b)
	}
	for name, wants := range map[string][]string{
		"README.md":   {"Toren Linux", "| Channel | unstable |", "6.18.4_1", "the Toren desktop", "| Hyprland | 0.57.2 |", "2026-11-29 10:00"},
		"hardware.md": {"ASUSTeK COMPUTER INC. TUF Gaming F15", "i5-12500H (2 threads)", "15.4 GiB", "NVIDIA Corporation GA107M [GeForce RTX 3050]", "| eDP-1 | BOE 0x0A1C | 1920x1080 @ 144 Hz | 1 |", "BAT1: 47%, discharging, charge limit 80%", "**Configured charge limit:** 80%"},
		"software.md": {"Packages installed by hand (2)", "- btop-1.4_1", "- com.spotify.Client 1.2", "- sysmon-glance (1.2.0)"},
		"changes.md":  {"- hyprland/user.lua", "`~/.config/toren/desktop/config.json`"},
	} {
		body := read(name)
		for _, w := range wants {
			if !strings.Contains(body, w) {
				t.Errorf("%s lacks %q:\n%s", name, w, body)
			}
		}
		if strings.Contains(body, "SECRETVALUE") || strings.Contains(body, "secret line") {
			t.Errorf("%s copied a file's contents", name)
		}
	}
}
