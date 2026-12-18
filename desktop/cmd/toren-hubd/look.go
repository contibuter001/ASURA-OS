package main

import (
	"encoding/json"
	"fmt"
	"os"
	"os/exec"
	"path/filepath"
	"sort"
	"strings"
)

type namedLook struct {
	Name          string `json:"name"`
	Title         string `json:"title"`
	Wallpaper     string `json:"wallpaper"`
	WallpaperPath string `json:"wallpaperPath,omitempty"`
	Mode          string `json:"mode"`
	Scheme        string `json:"scheme"`
	Accent        string `json:"accent,omitempty"`
	Yours         bool   `json:"yours,omitempty"`
}

func runLook(args []string) error {
	if len(args) == 0 || args[0] == "list" {
		return listLooks()
	}
	switch args[0] {
	case "set":
		if len(args) < 2 {
			return fmt.Errorf("look set needs <name>")
		}
		return setLook(args[1])
	case "remove":
		if len(args) < 2 {
			return fmt.Errorf("look remove needs <name>")
		}
		return removeLook(args[1])
	case "mode":
		if len(args) < 2 {
			return getMode()
		}
		return setMode(args[1])
	case "wallpapers":
		return listWallpapers()
	default:
		return fmt.Errorf("unknown look subcommand %q", args[0])
	}
}

func userLooksDir() string {
	cfg := os.Getenv("XDG_CONFIG_HOME")
	if cfg == "" {
		cfg = filepath.Join(os.Getenv("HOME"), ".config")
	}
	return filepath.Join(cfg, "toren", "themes")
}

func listLooks() error {
	candidates := []string{
		"/usr/share/toren/shell-desktop/toren/themes.json",
		filepath.Join(os.Getenv("HOME"), "code/toren/Toren-Linux/shell-desktop/toren/themes.json"),
	}
	var catPath string
	for _, c := range candidates {
		if _, err := os.Stat(c); err == nil {
			catPath = c
			break
		}
	}
	var looks []namedLook
	index := map[string]int{}
	if catPath != "" {
		if b, err := os.ReadFile(catPath); err == nil {
			var doc struct {
				Themes []namedLook `json:"themes"`
			}
			_ = json.Unmarshal(b, &doc)
			for _, l := range doc.Themes {
				if l.Wallpaper != "" {
					l.WallpaperPath = filepath.Join("/usr/share/toren/backgrounds", l.Wallpaper)
				}
				index[l.Name] = len(looks)
				looks = append(looks, l)
			}
		}
	}
	matches, _ := filepath.Glob(filepath.Join(userLooksDir(), "*", "theme.json"))
	sort.Strings(matches)
	for _, p := range matches {
		b, err := os.ReadFile(p)
		if err != nil {
			continue
		}
		var l namedLook
		if json.Unmarshal(b, &l) != nil {
			continue
		}
		dir := filepath.Dir(p)
		if l.Name == "" {
			l.Name = filepath.Base(dir)
		}
		if l.Title == "" {
			l.Title = l.Name
		}
		l.Yours = true
		if l.Wallpaper != "" {
			l.WallpaperPath = filepath.Join(dir, l.Wallpaper)
		}
		if pos, ok := index[l.Name]; ok {
			looks[pos] = l
		} else {
			index[l.Name] = len(looks)
			looks = append(looks, l)
		}
	}
	if looks == nil {
		looks = []namedLook{}
	}
	current := currentThemeName()
	mode := currentMode()
	return printJSON(map[string]any{
		"looks":   looks,
		"current": current,
		"mode":    mode,
	})
}

func currentThemeName() string {
	stateBase := os.Getenv("XDG_STATE_HOME")
	if stateBase == "" {
		stateBase = filepath.Join(os.Getenv("HOME"), ".local", "state")
	}
	stateFile := filepath.Join(stateBase, "toren", "theme")
	if b, err := os.ReadFile(stateFile); err == nil {
		return strings.TrimSpace(string(b))
	}
	return "default"
}

func currentMode() string {
	stateBase := os.Getenv("XDG_STATE_HOME")
	if stateBase == "" {
		stateBase = filepath.Join(os.Getenv("HOME"), ".local", "state")
	}
	stateFile := filepath.Join(stateBase, "toren", "theme-mode")
	if b, err := os.ReadFile(stateFile); err == nil {
		return strings.TrimSpace(string(b))
	}
	return "dark"
}

func setLook(name string) error {
	cmd := exec.Command("toren", "theme", "set", name)
	out, err := cmd.CombinedOutput()
	if err != nil {
		return fmt.Errorf("toren theme set %s failed: %v: %s", name, err, strings.TrimSpace(string(out)))
	}
	return printJSON(map[string]any{
		"status": "applied",
		"theme":  name,
	})
}

func removeLook(name string) error {
	cmd := exec.Command("toren", "theme", "remove", name)
	out, err := cmd.CombinedOutput()
	if err != nil {
		return fmt.Errorf("toren theme remove %s failed: %v: %s", name, err, strings.TrimSpace(string(out)))
	}
	return printJSON(map[string]any{
		"status": "removed",
		"theme":  name,
	})
}

func getMode() error {
	return printJSON(map[string]string{
		"mode": currentMode(),
	})
}

func setMode(mode string) error {
	mode = strings.ToLower(strings.TrimSpace(mode))
	if mode != "dark" && mode != "light" {
		return fmt.Errorf("mode must be 'dark' or 'light'")
	}
	stateDir := filepath.Join(os.Getenv("HOME"), ".local", "state", "toren")
	_ = os.MkdirAll(stateDir, 0o755)
	if err := os.WriteFile(filepath.Join(stateDir, "theme-mode"), []byte(mode+"\n"), 0o644); err != nil {
		return err
	}
	return printJSON(map[string]any{
		"status": "applied",
		"mode":   mode,
	})
}

func listWallpapers() error {
	var walls []string
	searchDirs := []string{
		"/usr/share/toren/backgrounds",
		filepath.Join(os.Getenv("HOME"), "Pictures", "Wallpapers"),
	}
	for _, dir := range searchDirs {
		entries, err := os.ReadDir(dir)
		if err != nil {
			continue
		}
		for _, e := range entries {
			if e.IsDir() {
				continue
			}
			ext := strings.ToLower(filepath.Ext(e.Name()))
			if ext == ".png" || ext == ".jpg" || ext == ".jpeg" || ext == ".webp" {
				walls = append(walls, filepath.Join(dir, e.Name()))
			}
		}
	}
	if walls == nil {
		walls = []string{}
	}
	return printJSON(walls)
}
