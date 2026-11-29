package main

import (
	"bufio"
	"encoding/json"
	"fmt"
	"os"
	"path/filepath"
	"sort"
	"strings"
	"time"

	"toren/desktop/internal/runner"
)

func init() {
	register("map", "write a readable map of this machine for people and AI agents", torenMap)
}

const mapUsage = `Usage: toren map [--out DIR]

Writes a readable map of this machine as Markdown files, by default to
~/.local/share/toren/machine/:

  README.md     what this is, when it was written, the Toren and desktop in use
  hardware.md   the model, CPU, memory, graphics, screens, disks, battery
  software.md   the packages you installed, Flatpak apps, services that run
  changes.md    the Toren files you changed and your own settings files

It is written when you run it (the settings window's AI page has a button) and
read by coding agents through the toren skill. Nothing runs in the background,
and no file contents or secrets are copied: only names, models and counts.
`

func torenMap(args []string) int {
	out := ""
	for i := 0; i < len(args); i++ {
		switch args[i] {
		case "--out":
			if i+1 >= len(args) {
				fmt.Fprint(os.Stderr, mapUsage)
				return exitUsage
			}
			out = args[i+1]
			i++
		case "-h", "--help":
			fmt.Print(mapUsage)
			return exitOK
		default:
			fmt.Fprint(os.Stderr, mapUsage)
			return exitUsage
		}
	}
	if out == "" {
		out = defaultMapDir()
	}
	home, _ := os.UserHomeDir()
	m := machineMap{run: runner.Exec(20 * time.Second), sys: "/", home: home, now: time.Now()}
	if err := m.write(out); err != nil {
		fmt.Fprintln(os.Stderr, "toren map:", err)
		return exitFail
	}
	fmt.Println(out)
	return exitOK
}

func defaultMapDir() string {
	data := os.Getenv("XDG_DATA_HOME")
	if data == "" {
		home, _ := os.UserHomeDir()
		data = filepath.Join(home, ".local", "share")
	}
	return filepath.Join(data, "toren", "machine")
}

// machineMap gathers the map. sys is the filesystem root /proc, /sys and /etc
// are read under, so a test can hand it a fake one.
type machineMap struct {
	run  runner.Func
	sys  string
	home string
	now  time.Time
}

func (m machineMap) write(dir string) error {
	if err := os.MkdirAll(dir, 0o755); err != nil {
		return err
	}
	files := map[string]string{
		"README.md":   m.readme(),
		"hardware.md": m.hardware(),
		"software.md": m.software(),
		"changes.md":  m.changes(),
	}
	for name, body := range files {
		tmp := filepath.Join(dir, "."+name+".new")
		if err := os.WriteFile(tmp, []byte(body), 0o644); err != nil {
			return err
		}
		if err := os.Rename(tmp, filepath.Join(dir, name)); err != nil {
			return err
		}
	}
	return nil
}

func (m machineMap) file(rel string) string {
	b, err := os.ReadFile(filepath.Join(m.sys, rel))
	if err != nil {
		return ""
	}
	return strings.TrimSpace(string(b))
}

func (m machineMap) cmd(name string, args ...string) string {
	out, err := m.run(name, args...)
	if err != nil {
		return ""
	}
	return strings.TrimSpace(out)
}

func (m machineMap) readme() string {
	var b strings.Builder
	b.WriteString("# This machine\n\n")
	fmt.Fprintf(&b, "Written by `toren map` on %s. Run it again to refresh; nothing updates it in the background.\n\n", m.now.Format("2006-01-02 15:04"))
	b.WriteString("| | |\n|---|---|\n")
	row := func(k, v string) {
		if v != "" {
			fmt.Fprintf(&b, "| %s | %s |\n", k, v)
		}
	}
	row("System", osRelease(m.file("etc/os-release")))
	row("Channel", m.cmd("toren", "channel", "get"))
	row("Toren commit", m.cmd("toren", "version", "--commit"))
	row("Kernel", m.cmd("uname", "-r"))
	shell := strings.Trim(m.cmd("gsettings", "get", "org.toren.shell", "desktop-shell"), "'")
	switch shell {
	case "desktop":
		row("Desktop", "the default desktop (`/usr/share/toren/shell-desktop`)")
	case "toren":
		row("Desktop", "Toren's own shell (`/usr/share/toren/shell`)")
	}
	if v := m.cmd("hyprctl", "version", "-j"); v != "" {
		var hv struct {
			Version string `json:"version"`
			Tag     string `json:"tag"`
		}
		if json.Unmarshal([]byte(v), &hv) == nil {
			row("Hyprland", firstNonEmpty(hv.Version, hv.Tag))
		}
	}
	b.WriteString("\n## Files\n\n")
	b.WriteString("- [`hardware.md`](hardware.md): the model, CPU, memory, graphics, screens, disks, battery\n")
	b.WriteString("- [`software.md`](software.md): installed packages, Flatpak apps, running services\n")
	b.WriteString("- [`changes.md`](changes.md): the Toren files changed on this machine\n")
	return b.String()
}

func (m machineMap) hardware() string {
	var b strings.Builder
	b.WriteString("# Hardware\n\n")
	vendor, product := m.file("sys/class/dmi/id/sys_vendor"), m.file("sys/class/dmi/id/product_name")
	if model := strings.TrimSpace(vendor + " " + product); model != "" {
		fmt.Fprintf(&b, "**Model:** %s\n\n", model)
	}
	if cpu, cores := cpuInfo(m.file("proc/cpuinfo")); cpu != "" {
		fmt.Fprintf(&b, "**CPU:** %s (%d threads)\n\n", cpu, cores)
	}
	if mem := memTotal(m.file("proc/meminfo")); mem != "" {
		fmt.Fprintf(&b, "**Memory:** %s\n\n", mem)
	}
	if gpus := gpuLines(m.cmd("lspci", "-mm")); len(gpus) > 0 {
		b.WriteString("## Graphics\n\n")
		for _, g := range gpus {
			fmt.Fprintf(&b, "- %s\n", g)
		}
		b.WriteString("\n")
	}
	if mons := m.cmd("hyprctl", "monitors", "-j"); mons != "" {
		var ms []struct {
			Name        string  `json:"name"`
			Description string  `json:"description"`
			Width       int     `json:"width"`
			Height      int     `json:"height"`
			RefreshRate float64 `json:"refreshRate"`
			Scale       float64 `json:"scale"`
		}
		if json.Unmarshal([]byte(mons), &ms) == nil && len(ms) > 0 {
			b.WriteString("## Screens\n\n| Output | Screen | Mode | Scale |\n|---|---|---|---|\n")
			for _, s := range ms {
				fmt.Fprintf(&b, "| %s | %s | %dx%d @ %.0f Hz | %g |\n", s.Name, s.Description, s.Width, s.Height, s.RefreshRate, s.Scale)
			}
			b.WriteString("\n")
		}
	}
	if disks := m.cmd("lsblk", "-d", "-n", "-o", "NAME,SIZE,MODEL,TRAN", "-e", "7,11"); disks != "" {
		var real []string
		for _, l := range strings.Split(disks, "\n") {
			if !strings.HasPrefix(strings.TrimSpace(l), "zram") { // swap in RAM, not a disk
				real = append(real, l)
			}
		}
		if len(real) > 0 {
			b.WriteString("## Disks\n\n```\n")
			for i, l := range real {
				if i > 0 {
					b.WriteByte('\n')
				}
				b.WriteString(l)
			}
			b.WriteString("\n```\n\n")
		}
	}
	if bat := m.battery(); bat != "" {
		b.WriteString("## Battery\n\n")
		b.WriteString(bat)
		b.WriteByte('\n')
	}
	if limit := m.file("etc/toren/charge-limit"); limit != "" {
		fmt.Fprintf(&b, "**Configured charge limit:** %s%%\n\n", limit)
	}
	return b.String()
}

func (m machineMap) battery() string {
	paths, _ := filepath.Glob(filepath.Join(m.sys, "sys/class/power_supply/BAT*"))
	var b strings.Builder
	for _, p := range paths {
		rel, _ := filepath.Rel(m.sys, p)
		get := func(f string) string { return m.file(filepath.Join(rel, f)) }
		fmt.Fprintf(&b, "- %s: %s%%, %s", filepath.Base(p), get("capacity"), strings.ToLower(get("status")))
		if limit := firstNonEmpty(get("charge_control_end_threshold"), get("charge_stop_threshold")); limit != "" {
			fmt.Fprintf(&b, ", charge limit %s%%", limit)
		}
		b.WriteString("\n")
	}
	return b.String()
}

func (m machineMap) software() string {
	var b strings.Builder
	b.WriteString("# Software\n\n")
	if out := m.cmd("xbps-query", "-m"); out != "" {
		pkgs := strings.Fields(out)
		sort.Strings(pkgs)
		fmt.Fprintf(&b, "## Packages installed by hand (%d)\n\n", len(pkgs))
		b.WriteString("Void packages (XBPS) chosen explicitly, not pulled in as dependencies. ")
		b.WriteString("Versions are part of each name.\n\n")
		for _, p := range pkgs {
			fmt.Fprintf(&b, "- %s\n", p)
		}
		b.WriteString("\n")
	}
	if out := m.cmd("flatpak", "list", "--app", "--columns=application,version"); out != "" {
		b.WriteString("## Flatpak apps\n\n")
		for _, l := range strings.Split(out, "\n") {
			if l = strings.TrimSpace(l); l != "" {
				fmt.Fprintf(&b, "- %s\n", strings.Join(strings.Fields(l), " "))
			}
		}
		b.WriteString("\n")
	}
	if plugins := m.plugins(); len(plugins) > 0 {
		b.WriteString("## Toren shell plugins\n\n")
		for _, p := range plugins {
			fmt.Fprintf(&b, "- %s\n", p)
		}
		b.WriteString("\n")
	}
	for _, s := range []struct{ title, dir string }{
		{"System services (runit)", filepath.Join(m.sys, "var/service")},
		{"Your session's services (runit)", filepath.Join(m.home, ".config/service")},
	} {
		if lines := m.services(s.dir); len(lines) > 0 {
			fmt.Fprintf(&b, "## %s\n\n", s.title)
			for _, l := range lines {
				fmt.Fprintf(&b, "- %s\n", l)
			}
			b.WriteString("\n")
		}
	}
	return b.String()
}

// services lists the services under dir with their state from `sv status`.
func (m machineMap) services(dir string) []string {
	entries, err := os.ReadDir(dir)
	if err != nil {
		return nil
	}
	var out []string
	for _, e := range entries {
		name := e.Name()
		state := "unknown"
		if s := m.cmd("sv", "status", filepath.Join(dir, name)); s != "" {
			state = strings.SplitN(s, ":", 2)[0]
		}
		out = append(out, fmt.Sprintf("%s: %s", name, state))
	}
	sort.Strings(out)
	return out
}

// plugins lists installed Toren shell plugins by ID and version (never contents).
func (m machineMap) plugins() []string {
	dir := filepath.Join(m.home, ".local/share/toren/plugins")
	entries, err := os.ReadDir(dir)
	if err != nil {
		return nil
	}
	var out []string
	for _, e := range entries {
		if !e.IsDir() || strings.HasPrefix(e.Name(), ".") {
			continue
		}
		label := e.Name()
		if raw, err := os.ReadFile(filepath.Join(dir, e.Name(), "manifest.json")); err == nil {
			var mf struct {
				ID      string `json:"id"`
				Version string `json:"version"`
			}
			if json.Unmarshal(raw, &mf) == nil {
				id := firstNonEmpty(mf.ID, e.Name())
				if mf.Version != "" {
					label = fmt.Sprintf("%s (%s)", id, mf.Version)
				} else {
					label = id
				}
			}
		}
		out = append(out, label)
	}
	sort.Strings(out)
	return out
}

func (m machineMap) changes() string {
	var b strings.Builder
	b.WriteString("# Changes on this machine\n\n")
	b.WriteString("What differs from a fresh Toren install. Only paths are listed, never contents.\n\n")
	edits := listFiles(filepath.Join(m.home, ".config/toren/user_edits"))
	b.WriteString("## Toren files you changed\n\n")
	if len(edits) == 0 {
		b.WriteString("None: every Toren file is as shipped.\n\n")
	} else {
		b.WriteString("Kept in `~/.config/toren/user_edits/`, they win over the shipped files on update. ")
		b.WriteString("`toren reset PATH` drops one.\n\n")
		for _, e := range edits {
			fmt.Fprintf(&b, "- %s\n", e)
		}
		b.WriteString("\n")
	}
	b.WriteString("## Settings files\n\n")
	any := false
	for _, f := range []struct{ path, what string }{
		{".config/toren/desktop/config.json", "the desktop's settings (Settings → Desktop)"},
		{".config/toren/hyprland/user.lua", "your own Hyprland lines"},
		{".config/toren/hyprland/settings.lua", "Window Manager and Input settings (written by Settings)"},
		{".config/toren/hyprland/rebinds.lua", "changed keyboard shortcuts (Settings → Keybinds)"},
		{".config/toren/hyprland/monitors-user.lua", "screen layout (Settings → Displays)"},
		{".config/toren/layouts.json", "per-workspace layouts (`toren layout`)"},
		{".config/toren/performance.json", "Performance settings"},
	} {
		if fi, err := os.Stat(filepath.Join(m.home, f.path)); err == nil && fi.Size() > 0 {
			fmt.Fprintf(&b, "- `~/%s`: %s\n", f.path, f.what)
			any = true
		}
	}
	if !any {
		b.WriteString("None yet.\n")
	}
	return b.String()
}

func listFiles(root string) []string {
	var out []string
	_ = filepath.WalkDir(root, func(p string, d os.DirEntry, err error) error {
		if err == nil && !d.IsDir() {
			rel, _ := filepath.Rel(root, p)
			out = append(out, filepath.ToSlash(rel))
		}
		return nil
	})
	sort.Strings(out)
	return out
}

func osRelease(s string) string {
	for _, l := range strings.Split(s, "\n") {
		if v, ok := strings.CutPrefix(l, "PRETTY_NAME="); ok {
			return strings.Trim(v, `"`)
		}
	}
	return ""
}

func cpuInfo(s string) (string, int) {
	model, n := "", 0
	sc := bufio.NewScanner(strings.NewReader(s))
	for sc.Scan() {
		k, v, ok := strings.Cut(sc.Text(), ":")
		if !ok {
			continue
		}
		switch strings.TrimSpace(k) {
		case "model name":
			if model == "" {
				model = strings.TrimSpace(v)
			}
		case "processor":
			n++
		}
	}
	return model, n
}

func memTotal(s string) string {
	for _, l := range strings.Split(s, "\n") {
		f := strings.Fields(l)
		if len(f) >= 2 && f[0] == "MemTotal:" {
			var kb float64
			if _, err := fmt.Sscan(f[1], &kb); err == nil {
				return fmt.Sprintf("%.1f GiB", kb/1024/1024)
			}
		}
	}
	return ""
}

// gpuLines picks the display controllers out of `lspci -mm`.
func gpuLines(s string) []string {
	var out []string
	for _, l := range strings.Split(s, "\n") {
		if !strings.Contains(l, "VGA") && !strings.Contains(l, "3D controller") && !strings.Contains(l, "Display controller") {
			continue
		}
		f := quotedFields(l)
		// class, vendor, device, then subsystem vendor and device
		if len(f) >= 3 {
			out = append(out, f[1]+" "+f[2])
		}
	}
	return out
}

func quotedFields(l string) []string {
	var out []string
	for {
		i := strings.IndexByte(l, '"')
		if i < 0 {
			return out
		}
		j := strings.IndexByte(l[i+1:], '"')
		if j < 0 {
			return out
		}
		out = append(out, l[i+1:i+1+j])
		l = l[i+j+2:]
	}
}

func firstNonEmpty(vs ...string) string {
	for _, v := range vs {
		if v != "" {
			return v
		}
	}
	return ""
}
