package main

import (
	"archive/tar"
	"bytes"
	"compress/gzip"
	"encoding/json"
	"errors"
	"flag"
	"fmt"
	"image"
	_ "image/gif"
	_ "image/jpeg"
	_ "image/png"
	"io"
	"os"
	"os/exec"
	"path/filepath"
	"regexp"
	"sort"
	"strings"
)

// `toren theme set NAME` switches the desktop to a named look: the
// wallpaper, light or dark, the colour scheme and, for some, a fixed accent.
// The desktop switcher (scripts/colors/switchwall.sh) applies it, and matugen
// recolours the shell, the terminal, btop and GTK apps from it in one step.
// The shipped looks live in shell-desktop/toren/themes.json, merged with
// user looks under ~/.config/toren/themes/*/theme.json (user wins on clash).

type namedTheme struct {
	Name      string `json:"name"`
	Title     string `json:"title"`
	Wallpaper string `json:"wallpaper"`
	Mode      string `json:"mode"`
	Scheme    string `json:"scheme"`
	Accent    string `json:"accent,omitempty"`
	Yours     bool   `json:"yours,omitempty"`
	userDir   string
}

var (
	themeCatalog     = "/usr/share/toren/shell-desktop/toren/themes.json"
	themeWallpapers  = "/usr/share/toren/backgrounds"
	themeSwitcher    = "/usr/share/toren/shell-desktop/scripts/colors/switchwall.sh"
	themeRunSwitcher = func(args ...string) error {
		cmd := exec.Command(themeSwitcher, args...)
		cmd.Stdout, cmd.Stderr = os.Stdout, os.Stderr
		return cmd.Run()
	}
	themeNameRe = regexp.MustCompile(`^[a-z0-9-]+$`)
	accentRe    = regexp.MustCompile(`^#[0-9A-Fa-f]{6}$`)
	schemes     = map[string]bool{
		"scheme-content": true, "scheme-expressive": true, "scheme-fidelity": true,
		"scheme-fruit-salad": true, "scheme-monochrome": true, "scheme-neutral": true,
		"scheme-rainbow": true, "scheme-tonal-spot": true,
	}
)

func userThemesDir() string {
	return filepath.Join(pluginXDG("XDG_CONFIG_HOME", ".config"), "toren", "themes")
}

func loadNamedThemes(path string) ([]namedTheme, error) {
	b, err := os.ReadFile(path)
	if err != nil {
		return nil, err
	}
	var doc struct {
		Themes []namedTheme `json:"themes"`
	}
	if err := json.Unmarshal(b, &doc); err != nil {
		return nil, fmt.Errorf("%s: %w", path, err)
	}
	return doc.Themes, nil
}

func loadUserThemes() ([]namedTheme, error) {
	matches, err := filepath.Glob(filepath.Join(userThemesDir(), "*", "theme.json"))
	if err != nil {
		return nil, err
	}
	sort.Strings(matches)
	out := make([]namedTheme, 0, len(matches))
	for _, p := range matches {
		b, err := os.ReadFile(p)
		if err != nil {
			return nil, fmt.Errorf("%s: %w", p, err)
		}
		var th namedTheme
		if err := json.Unmarshal(b, &th); err != nil {
			return nil, fmt.Errorf("%s: %w", p, err)
		}
		dir := filepath.Dir(p)
		if th.Name == "" {
			th.Name = filepath.Base(dir)
		}
		if th.Title == "" {
			th.Title = appTitleFromID(th.Name)
		}
		th.userDir = dir
		th.Yours = true
		out = append(out, th)
	}
	return out, nil
}

func loadMergedThemes() ([]namedTheme, error) {
	var shipped []namedTheme
	if themeCatalog != "" {
		var err error
		shipped, err = loadNamedThemes(themeCatalog)
		if err != nil && !errors.Is(err, os.ErrNotExist) {
			return nil, err
		}
	}
	user, err := loadUserThemes()
	if err != nil {
		return nil, err
	}
	if len(shipped) == 0 && len(user) == 0 && themeCatalog != "" {
		if _, err := os.Stat(themeCatalog); err != nil {
			return nil, err
		}
	}

	out := make([]namedTheme, 0, len(shipped)+len(user))
	index := make(map[string]int, len(shipped)+len(user))
	for _, t := range shipped {
		index[t.Name] = len(out)
		out = append(out, t)
	}
	for _, u := range user {
		if pos, ok := index[u.Name]; ok {
			out[pos] = u
		} else {
			index[u.Name] = len(out)
			out = append(out, u)
		}
	}
	return out, nil
}

func themeResolveWallpaper(t namedTheme) string {
	if t.userDir != "" {
		return filepath.Join(t.userDir, t.Wallpaper)
	}
	return filepath.Join(themeWallpapers, t.Wallpaper)
}

// validateNamedTheme reports what is wrong with a catalogue entry, or nil.
func validateNamedTheme(t namedTheme) error {
	switch {
	case t.Name == "" || !themeNameRe.MatchString(t.Name):
		return fmt.Errorf("name %q must be lowercase letters, digits and dashes", t.Name)
	case t.Mode != "dark" && t.Mode != "light":
		return fmt.Errorf("%s: mode %q is not dark or light", t.Name, t.Mode)
	case !schemes[t.Scheme]:
		return fmt.Errorf("%s: scheme %q is not one matugen knows", t.Name, t.Scheme)
	case t.Accent != "" && !accentRe.MatchString(t.Accent):
		return fmt.Errorf("%s: accent %q is not #rrggbb", t.Name, t.Accent)
	case t.Wallpaper == "" || t.Wallpaper == "." || t.Wallpaper == ".." || strings.ContainsAny(t.Wallpaper, `/\`):
		return fmt.Errorf("%s: wallpaper %q must be a file name beside theme.json or in backgrounds", t.Name, t.Wallpaper)
	}
	return nil
}

// validateLookPicture checks that the picture at path exists, is non-empty, and
// decodes as a readable PNG, JPEG, GIF, or WebP image.
func validateLookPicture(path string) error {
	fi, err := os.Stat(path)
	if err != nil {
		return fmt.Errorf("picture %s: %w", path, err)
	}
	if fi.IsDir() || !fi.Mode().IsRegular() {
		return fmt.Errorf("picture %s is not a regular file", path)
	}
	if fi.Size() == 0 {
		return fmt.Errorf("picture %s is empty", path)
	}
	f, err := os.Open(path)
	if err != nil {
		return fmt.Errorf("picture %s: %w", path, err)
	}
	defer f.Close()

	var hdr [16]byte
	n, err := io.ReadFull(f, hdr[:12])
	if err != nil && !errors.Is(err, io.ErrUnexpectedEOF) {
		return fmt.Errorf("picture %s: %w", path, err)
	}
	if n == 12 && bytes.Equal(hdr[:4], []byte("RIFF")) && bytes.Equal(hdr[8:12], []byte("WEBP")) {
		return nil
	}
	if _, err := f.Seek(0, io.SeekStart); err != nil {
		return err
	}
	if _, _, err := image.DecodeConfig(f); err != nil {
		return fmt.Errorf("picture %s is not a readable image: %w", path, err)
	}
	return nil
}

// validateNamedLook validates both the look metadata and that its picture in
// wallDir is readable. Shared between TestShippedLooksAreValid and user looks.
func validateNamedLook(t namedTheme, wallDir string) error {
	if err := validateNamedTheme(t); err != nil {
		return err
	}
	return validateLookPicture(filepath.Join(wallDir, t.Wallpaper))
}

func themeStateFile() string {
	base := os.Getenv("XDG_STATE_HOME")
	if base == "" {
		base = filepath.Join(homeDir(), ".local", "state")
	}
	return filepath.Join(base, "toren", "theme")
}

func themeListLooks(w io.Writer) int {
	themes, err := loadMergedThemes()
	if err != nil {
		fmt.Fprintln(os.Stderr, "toren theme list:", err)
		return exitFail
	}
	current := ""
	if b, err := os.ReadFile(themeStateFile()); err == nil {
		current = strings.TrimSpace(string(b))
	}
	fmt.Fprintln(w, "Looks for the desktop (toren theme set NAME):")
	for _, t := range themes {
		mark := " "
		if t.Name == current {
			mark = "*"
		}
		tag := ""
		if t.Yours {
			tag = " (yours)"
		}
		fmt.Fprintf(w, "%s %-14s %-5s %s%s\n", mark, t.Name, t.Mode, t.Wallpaper, tag)
	}
	return exitOK
}

// themeSet is `toren theme set [NAME]`.
func themeSet(args []string) int {
	themes, err := loadMergedThemes()
	if err != nil {
		fmt.Fprintln(os.Stderr, "toren theme set:", err)
		return exitFail
	}
	if len(args) == 0 {
		return themeListLooks(os.Stdout)
	}
	if len(args) > 1 {
		fmt.Fprintln(os.Stderr, "usage: toren theme set [NAME]")
		return exitUsage
	}
	var chosen *namedTheme
	for i := range themes {
		if themes[i].Name == args[0] {
			chosen = &themes[i]
		}
	}
	if chosen == nil {
		var names []string
		for _, t := range themes {
			names = append(names, t.Name)
		}
		fmt.Fprintf(os.Stderr, "toren theme set: no look %q; one of: %s\n", args[0], strings.Join(names, ", "))
		return exitUsage
	}
	if err := validateNamedTheme(*chosen); err != nil {
		fmt.Fprintln(os.Stderr, "toren theme set:", err)
		return exitFail
	}
	wall := themeResolveWallpaper(*chosen)
	if _, err := os.Stat(wall); err != nil {
		fmt.Fprintf(os.Stderr, "toren theme set: the wallpaper %s is not installed\n", wall)
		return exitFail
	}
	if err := themeRunSwitcher("--image", wall, "--mode", chosen.Mode, "--type", chosen.Scheme); err != nil {
		fmt.Fprintln(os.Stderr, "toren theme set: applying the wallpaper and colours:", err)
		return exitFail
	}
	// A fixed accent re-colours from it, keeping the wallpaper just set.
	if chosen.Accent != "" {
		if err := themeRunSwitcher("--noswitch", "--color", chosen.Accent, "--mode", chosen.Mode, "--type", chosen.Scheme); err != nil {
			fmt.Fprintln(os.Stderr, "toren theme set: applying the accent colour:", err)
			return exitFail
		}
	}
	_ = os.MkdirAll(filepath.Dir(themeStateFile()), 0o755)
	_ = os.WriteFile(themeStateFile(), []byte(chosen.Name+"\n"), 0o644)
	fmt.Printf("look: %s (%s, %s). The desktop, terminal, btop and GTK apps follow; open apps may need a restart.\n", chosen.Title, chosen.Mode, chosen.Wallpaper)
	runUserHooks("post-theme", map[string]string{
		"ASURA_THEME_NAME":      chosen.Name,
		"ASURA_THEME_WALLPAPER": chosen.Wallpaper,
		"ASURA_THEME_MODE":      chosen.Mode,
		"ASURA_THEME_SCHEME":    chosen.Scheme,
		"ASURA_THEME_ACCENT":    chosen.Accent,
	})
	return exitOK
}

const themeNewUsage = `Usage: toren theme new <name> --from <image> [flags]

Creates a user look in ~/.config/toren/themes/<name>/theme.json and copies the
image next to it. User looks override shipped looks on a name clash.

  --from PATH      source wallpaper image (PNG, JPEG, GIF, or WebP)
  --mode M         dark (default) or light
  --scheme S       Material scheme (default: scheme-tonal-spot)
  --accent HEX     optional fixed #RRGGBB accent colour
  --title T        display title (default: title-cased <name>)
  --force          overwrite an existing user look with this name
  --dry-run        validate and print what would be written without writing
`

func themeNew(args []string) int {
	set := flag.NewFlagSet("toren theme new", flag.ContinueOnError)
	set.SetOutput(io.Discard)
	from := set.String("from", "", "source image path")
	mode := set.String("mode", "dark", "dark or light")
	scheme := set.String("scheme", "scheme-tonal-spot", "matugen scheme")
	accent := set.String("accent", "", "fixed #RRGGBB accent")
	title := set.String("title", "", "display title")
	force := set.Bool("force", false, "overwrite existing user look")
	dryRun := set.Bool("dry-run", false, "preview without writing")

	if len(args) == 1 && (args[0] == "-h" || args[0] == "--help") {
		fmt.Print(themeNewUsage)
		return exitOK
	}
	positional, code, ok := pluginParse(set, args)
	if !ok {
		if code == exitOK {
			fmt.Print(themeNewUsage)
			return exitOK
		}
		fmt.Fprint(os.Stderr, themeNewUsage)
		return code
	}
	if len(positional) != 1 || strings.TrimSpace(*from) == "" {
		fmt.Fprint(os.Stderr, themeNewUsage)
		return exitUsage
	}

	name := positional[0]
	schemeVal := strings.TrimSpace(*scheme)
	if schemeVal != "" && !strings.HasPrefix(schemeVal, "scheme-") && schemes["scheme-"+schemeVal] {
		schemeVal = "scheme-" + schemeVal
	}
	fromPath := strings.TrimSpace(*from)
	if err := validateLookPicture(fromPath); err != nil {
		fmt.Fprintf(os.Stderr, "toren theme new: %v\n", err)
		return exitFail
	}

	displayTitle := strings.TrimSpace(*title)
	if displayTitle == "" {
		displayTitle = appTitleFromID(name)
	}
	th := namedTheme{
		Name:      name,
		Title:     displayTitle,
		Wallpaper: filepath.Base(fromPath),
		Mode:      strings.TrimSpace(*mode),
		Scheme:    schemeVal,
		Accent:    strings.TrimSpace(*accent),
	}
	if err := validateNamedTheme(th); err != nil {
		fmt.Fprintf(os.Stderr, "toren theme new: %v\n", err)
		return exitUsage
	}

	dir := filepath.Join(userThemesDir(), name)
	metaPath := filepath.Join(dir, "theme.json")
	destImg := filepath.Join(dir, th.Wallpaper)
	if !*force {
		if _, err := os.Stat(metaPath); err == nil {
			fmt.Fprintf(os.Stderr, "toren theme new: %s already exists (pass --force to overwrite)\n", metaPath)
			return exitFail
		}
	}

	rawJSON, err := json.MarshalIndent(th, "", "  ")
	if err != nil {
		fmt.Fprintf(os.Stderr, "toren theme new: %v\n", err)
		return exitFail
	}
	rawJSON = append(rawJSON, '\n')

	if *dryRun {
		fmt.Printf("dry-run: would create look %q (%s)\n", name, th.Title)
		fmt.Printf("  would copy %s -> %s\n", fromPath, destImg)
		fmt.Printf("  would write %s\n", metaPath)
		return exitOK
	}

	if err := os.MkdirAll(dir, 0o755); err != nil {
		fmt.Fprintf(os.Stderr, "toren theme new: %v\n", err)
		return exitFail
	}
	if err := copyThemeFile(fromPath, destImg); err != nil {
		fmt.Fprintf(os.Stderr, "toren theme new: %v\n", err)
		return exitFail
	}
	if err := os.WriteFile(metaPath, rawJSON, 0o644); err != nil {
		fmt.Fprintf(os.Stderr, "toren theme new: %v\n", err)
		return exitFail
	}
	fmt.Printf("created look %s (%s) in %s\n", th.Name, th.Title, dir)
	return exitOK
}

func copyThemeFile(src, dst string) error {
	srcAbs, err1 := filepath.Abs(src)
	dstAbs, err2 := filepath.Abs(dst)
	if err1 == nil && err2 == nil && srcAbs == dstAbs {
		return nil
	}
	in, err := os.Open(src)
	if err != nil {
		return err
	}
	defer in.Close()
	out, err := os.OpenFile(dst, os.O_CREATE|os.O_WRONLY|os.O_TRUNC, 0o644)
	if err != nil {
		return err
	}
	if _, err := io.Copy(out, in); err != nil {
		_ = out.Close()
		return err
	}
	return out.Close()
}

func themeRemove(args []string) int {
	if len(args) != 1 {
		fmt.Fprintln(os.Stderr, "usage: toren theme remove <name>")
		return exitUsage
	}
	name := args[0]
	if !themeNameRe.MatchString(name) {
		fmt.Fprintf(os.Stderr, "toren theme remove: invalid look name %q\n", name)
		return exitUsage
	}
	dir := filepath.Join(userThemesDir(), name)
	if _, err := os.Stat(filepath.Join(dir, "theme.json")); err != nil {
		if shipped, err := loadNamedThemes(themeCatalog); err == nil {
			for _, s := range shipped {
				if s.Name == name {
					fmt.Fprintf(os.Stderr, "toren theme remove: %q is a shipped look and cannot be removed\n", name)
					return exitFail
				}
			}
		}
		fmt.Fprintf(os.Stderr, "toren theme remove: user look %q not found under %s\n", name, userThemesDir())
		return exitFail
	}
	if err := os.RemoveAll(dir); err != nil {
		fmt.Fprintf(os.Stderr, "toren theme remove: %v\n", err)
		return exitFail
	}
	fmt.Printf("removed user look %s\n", name)
	return exitOK
}

func themeExport(args []string) int {
	if len(args) != 2 {
		fmt.Fprintln(os.Stderr, "usage: toren theme export <name> <file.tar.gz>")
		return exitUsage
	}
	name, outPath := args[0], args[1]
	themes, err := loadMergedThemes()
	if err != nil {
		fmt.Fprintln(os.Stderr, "toren theme export:", err)
		return exitFail
	}
	var chosen *namedTheme
	for i := range themes {
		if themes[i].Name == name {
			chosen = &themes[i]
			break
		}
	}
	if chosen == nil {
		fmt.Fprintf(os.Stderr, "toren theme export: no look %q\n", name)
		return exitFail
	}
	wallPath := themeResolveWallpaper(*chosen)
	if err := validateNamedLook(*chosen, filepath.Dir(wallPath)); err != nil {
		fmt.Fprintf(os.Stderr, "toren theme export: %v\n", err)
		return exitFail
	}

	clean := namedTheme{
		Name:      chosen.Name,
		Title:     chosen.Title,
		Wallpaper: chosen.Wallpaper,
		Mode:      chosen.Mode,
		Scheme:    chosen.Scheme,
		Accent:    chosen.Accent,
	}
	metaBytes, err := json.MarshalIndent(clean, "", "  ")
	if err != nil {
		fmt.Fprintln(os.Stderr, "toren theme export:", err)
		return exitFail
	}
	metaBytes = append(metaBytes, '\n')
	imgBytes, err := os.ReadFile(wallPath)
	if err != nil {
		fmt.Fprintln(os.Stderr, "toren theme export:", err)
		return exitFail
	}

	if err := os.MkdirAll(filepath.Dir(outPath), 0o755); err != nil {
		fmt.Fprintln(os.Stderr, "toren theme export:", err)
		return exitFail
	}
	f, err := os.Create(outPath)
	if err != nil {
		fmt.Fprintln(os.Stderr, "toren theme export:", err)
		return exitFail
	}
	gz := gzip.NewWriter(f)
	tw := tar.NewWriter(gz)

	writeEntry := func(rel string, data []byte) error {
		hdr := &tar.Header{
			Name: filepath.ToSlash(filepath.Join(chosen.Name, rel)),
			Mode: 0o644,
			Size: int64(len(data)),
		}
		if err := tw.WriteHeader(hdr); err != nil {
			return err
		}
		_, err := tw.Write(data)
		return err
	}
	if err := writeEntry("theme.json", metaBytes); err != nil {
		_ = tw.Close()
		_ = gz.Close()
		_ = f.Close()
		fmt.Fprintln(os.Stderr, "toren theme export:", err)
		return exitFail
	}
	if err := writeEntry(chosen.Wallpaper, imgBytes); err != nil {
		_ = tw.Close()
		_ = gz.Close()
		_ = f.Close()
		fmt.Fprintln(os.Stderr, "toren theme export:", err)
		return exitFail
	}
	if err := tw.Close(); err != nil {
		_ = gz.Close()
		_ = f.Close()
		fmt.Fprintln(os.Stderr, "toren theme export:", err)
		return exitFail
	}
	if err := gz.Close(); err != nil {
		_ = f.Close()
		fmt.Fprintln(os.Stderr, "toren theme export:", err)
		return exitFail
	}
	if err := f.Close(); err != nil {
		fmt.Fprintln(os.Stderr, "toren theme export:", err)
		return exitFail
	}
	fmt.Printf("exported look %s to %s\n", chosen.Name, outPath)
	return exitOK
}

func themeImport(args []string) int {
	set := flag.NewFlagSet("toren theme import", flag.ContinueOnError)
	set.SetOutput(io.Discard)
	force := set.Bool("force", false, "overwrite existing user look")
	positional, code, ok := pluginParse(set, args)
	if !ok {
		return code
	}
	if len(positional) != 1 {
		fmt.Fprintln(os.Stderr, "usage: toren theme import [--force] <file.tar.gz>")
		return exitUsage
	}

	f, err := os.Open(positional[0])
	if err != nil {
		fmt.Fprintln(os.Stderr, "toren theme import:", err)
		return exitFail
	}
	defer f.Close()
	gz, err := gzip.NewReader(f)
	if err != nil {
		fmt.Fprintf(os.Stderr, "toren theme import: invalid gzip archive: %v\n", err)
		return exitFail
	}
	defer gz.Close()

	tmpDir, err := os.MkdirTemp("", "toren-theme-import-*")
	if err != nil {
		fmt.Fprintln(os.Stderr, "toren theme import:", err)
		return exitFail
	}
	defer os.RemoveAll(tmpDir)

	tr := tar.NewReader(gz)
	const maxArchiveBytes = 64 << 20
	var totalBytes int64
	var metaPath string

	for {
		hdr, err := tr.Next()
		if errors.Is(err, io.EOF) {
			break
		}
		if err != nil {
			fmt.Fprintln(os.Stderr, "toren theme import:", err)
			return exitFail
		}
		if hdr.Typeflag == tar.TypeDir {
			continue
		}
		if hdr.Typeflag != tar.TypeReg {
			fmt.Fprintf(os.Stderr, "toren theme import: refusing non-regular entry %q\n", hdr.Name)
			return exitFail
		}
		cleanName := filepath.ToSlash(filepath.Clean(hdr.Name))
		if strings.HasPrefix(cleanName, "/") || cleanName == ".." || strings.HasPrefix(cleanName, "../") {
			fmt.Fprintf(os.Stderr, "toren theme import: unsafe path %q\n", hdr.Name)
			return exitFail
		}
		base := filepath.Base(cleanName)
		dest := filepath.Join(tmpDir, base)
		if _, exists := os.Stat(dest); exists == nil {
			fmt.Fprintf(os.Stderr, "toren theme import: duplicate archive entry %q\n", base)
			return exitFail
		}
		if totalBytes+hdr.Size > maxArchiveBytes {
			fmt.Fprintln(os.Stderr, "toren theme import: archive exceeds 64 MiB limit")
			return exitFail
		}
		out, err := os.OpenFile(dest, os.O_CREATE|os.O_WRONLY|os.O_TRUNC, 0o644)
		if err != nil {
			fmt.Fprintln(os.Stderr, "toren theme import:", err)
			return exitFail
		}
		n, copyErr := io.CopyN(out, tr, hdr.Size)
		_ = out.Close()
		if copyErr != nil && !errors.Is(copyErr, io.EOF) {
			fmt.Fprintln(os.Stderr, "toren theme import:", copyErr)
			return exitFail
		}
		totalBytes += n
		if base == "theme.json" {
			metaPath = dest
		}
	}

	if metaPath == "" {
		fmt.Fprintln(os.Stderr, "toren theme import: archive does not contain theme.json")
		return exitFail
	}
	rawMeta, err := os.ReadFile(metaPath)
	if err != nil {
		fmt.Fprintln(os.Stderr, "toren theme import:", err)
		return exitFail
	}
	var th namedTheme
	if err := json.Unmarshal(rawMeta, &th); err != nil {
		fmt.Fprintf(os.Stderr, "toren theme import: invalid theme.json: %v\n", err)
		return exitFail
	}
	if err := validateNamedLook(th, tmpDir); err != nil {
		fmt.Fprintf(os.Stderr, "toren theme import: %v\n", err)
		return exitFail
	}

	targetDir := filepath.Join(userThemesDir(), th.Name)
	targetMeta := filepath.Join(targetDir, "theme.json")
	if !*force {
		if _, err := os.Stat(targetMeta); err == nil {
			fmt.Fprintf(os.Stderr, "toren theme import: user look %q already exists (pass --force to overwrite)\n", th.Name)
			return exitFail
		}
	}
	if err := os.MkdirAll(targetDir, 0o755); err != nil {
		fmt.Fprintln(os.Stderr, "toren theme import:", err)
		return exitFail
	}
	cleanBytes, err := json.MarshalIndent(namedTheme{
		Name:      th.Name,
		Title:     th.Title,
		Wallpaper: th.Wallpaper,
		Mode:      th.Mode,
		Scheme:    th.Scheme,
		Accent:    th.Accent,
	}, "", "  ")
	if err != nil {
		fmt.Fprintln(os.Stderr, "toren theme import:", err)
		return exitFail
	}
	cleanBytes = append(cleanBytes, '\n')
	if err := copyThemeFile(filepath.Join(tmpDir, th.Wallpaper), filepath.Join(targetDir, th.Wallpaper)); err != nil {
		fmt.Fprintln(os.Stderr, "toren theme import:", err)
		return exitFail
	}
	if err := os.WriteFile(targetMeta, cleanBytes, 0o644); err != nil {
		fmt.Fprintln(os.Stderr, "toren theme import:", err)
		return exitFail
	}
	fmt.Printf("imported look %s (%s) to %s\n", th.Name, th.Title, targetDir)
	return exitOK
}
