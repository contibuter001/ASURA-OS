package main

import (
	"bytes"
	"image"
	"image/color"
	"image/png"
	"os"
	"path/filepath"
	"strings"
	"testing"
)

// TestShippedLooksAreValid checks every look in the catalogue ASURA ships and
// that its wallpaper is a valid readable image in public/wallpapers.
func TestShippedLooksAreValid(t *testing.T) {
	themes, err := loadNamedThemes("../../../shell-desktop/toren/themes.json")
	if err != nil {
		t.Fatal(err)
	}
	if len(themes) < 8 {
		t.Fatalf("only %d looks", len(themes))
	}
	seen := map[string]bool{}
	for _, th := range themes {
		if err := validateNamedLook(th, "../../../public/wallpapers"); err != nil {
			t.Error(err)
		}
		if seen[th.Name] {
			t.Errorf("%s is listed twice", th.Name)
		}
		seen[th.Name] = true
	}
}

func themeSandbox(t *testing.T) *[]string {
	t.Helper()
	dir := t.TempDir()
	t.Setenv("HOME", dir)
	t.Setenv("XDG_CONFIG_HOME", filepath.Join(dir, "config"))
	t.Setenv("XDG_STATE_HOME", filepath.Join(dir, "state"))
	walls := filepath.Join(dir, "backgrounds")
	if err := os.MkdirAll(walls, 0o755); err != nil {
		t.Fatal(err)
	}
	for _, w := range []string{"sakura-gate.jpg", "forest.png"} {
		if err := os.WriteFile(filepath.Join(walls, w), nil, 0o644); err != nil {
			t.Fatal(err)
		}
	}
	oldCat, oldWall, oldRun := themeCatalog, themeWallpapers, themeRunSwitcher
	t.Cleanup(func() {
		themeCatalog, themeWallpapers, themeRunSwitcher = oldCat, oldWall, oldRun
	})
	themeCatalog, themeWallpapers = "../../../shell-desktop/toren/themes.json", walls
	var calls []string
	themeRunSwitcher = func(args ...string) error { calls = append(calls, strings.Join(args, " ")); return nil }
	return &calls
}

func writeTestPNG(t *testing.T, path string) {
	t.Helper()
	img := image.NewRGBA(image.Rect(0, 0, 4, 4))
	img.Set(0, 0, color.RGBA{R: 40, G: 120, B: 200, A: 255})
	if err := os.MkdirAll(filepath.Dir(path), 0o755); err != nil {
		t.Fatal(err)
	}
	f, err := os.Create(path)
	if err != nil {
		t.Fatal(err)
	}
	if err := png.Encode(f, img); err != nil {
		_ = f.Close()
		t.Fatal(err)
	}
	if err := f.Close(); err != nil {
		t.Fatal(err)
	}
}

func TestThemeSetRunsTheSwitcherAndRemembersTheLook(t *testing.T) {
	calls := themeSandbox(t)
	if code := themeSet([]string{"forest"}); code != exitOK {
		t.Fatalf("code %d", code)
	}
	if len(*calls) != 1 || !strings.Contains((*calls)[0], "forest.png --mode dark --type scheme-content") {
		t.Fatalf("calls %v", *calls)
	}
	*calls = nil
	if code := themeSet([]string{"sakura"}); code != exitOK || len(*calls) != 2 || !strings.HasPrefix((*calls)[1], "--noswitch --color #f2a7c3") {
		t.Fatalf("accent look: %d %v", code, *calls)
	}
	if b, _ := os.ReadFile(themeStateFile()); strings.TrimSpace(string(b)) != "sakura" {
		t.Fatalf("remembered %q", b)
	}
}

func TestThemeSetRefusesUnknownLooks(t *testing.T) {
	themeSandbox(t)
	if code := themeSet([]string{"neon"}); code != exitUsage {
		t.Fatalf("unknown: %d", code)
	}
	if code := themeSet([]string{"ink"}); code != exitFail {
		t.Fatalf("a missing wallpaper must fail: %d", code)
	}
}

func TestUserThemeNewMergeListRemoveAndRoundTrip(t *testing.T) {
	calls := themeSandbox(t)
	srcDir := t.TempDir()
	goodImg := filepath.Join(srcDir, "sunset.png")
	writeTestPNG(t, goodImg)
	badImg := filepath.Join(srcDir, "broken.png")
	_ = os.WriteFile(badImg, []byte("not-a-png"), 0o644)

	// Validation refusals on bad picture, bad scheme, bad accent, bad mode.
	if c := themeNew([]string{"badpic", "--from", badImg}); c != exitFail {
		t.Errorf("unreadable picture must fail, got %d", c)
	}
	if c := themeNew([]string{"badscheme", "--from", goodImg, "--scheme", "neon"}); c != exitUsage {
		t.Errorf("bad scheme must fail, got %d", c)
	}
	if c := themeNew([]string{"badaccent", "--from", goodImg, "--accent", "red"}); c != exitUsage {
		t.Errorf("bad accent must fail, got %d", c)
	}
	if c := themeNew([]string{"badmode", "--from", goodImg, "--mode", "sepia"}); c != exitUsage {
		t.Errorf("bad mode must fail, got %d", c)
	}

	// --dry-run writes nothing.
	if c := themeNew([]string{"dusk", "--from", goodImg, "--mode", "light", "--scheme", "tonal-spot", "--accent", "#112233", "--title", "Dusk", "--dry-run"}); c != exitOK {
		t.Fatalf("dry-run failed: %d", c)
	}
	if _, err := os.Stat(filepath.Join(userThemesDir(), "dusk")); !os.IsNotExist(err) {
		t.Fatalf("dry-run wrote %s", filepath.Join(userThemesDir(), "dusk"))
	}

	// Real user look creation.
	if c := themeNew([]string{"dusk", "--from", goodImg, "--mode", "light", "--scheme", "scheme-tonal-spot", "--accent", "#112233", "--title", "Dusk Look"}); c != exitOK {
		t.Fatalf("theme new dusk failed: %d", c)
	}
	// Duplicate without --force refused.
	if c := themeNew([]string{"dusk", "--from", goodImg}); c != exitFail {
		t.Errorf("duplicate user look without --force must fail, got %d", c)
	}

	// User look overriding shipped look "ink" (even though backgrounds/ink's image is absent).
	inkOverrideImg := filepath.Join(srcDir, "my-ink.png")
	writeTestPNG(t, inkOverrideImg)
	if c := themeNew([]string{"ink", "--from", inkOverrideImg, "--mode", "dark", "--scheme", "scheme-monochrome"}); c != exitOK {
		t.Fatalf("user look override ink failed: %d", c)
	}

	// Setting overridden "ink" must resolve wallpaper from userThemesDir/ink, NOT themeWallpapers!
	*calls = nil
	if c := themeSet([]string{"ink"}); c != exitOK {
		t.Fatalf("theme set overridden ink failed: %d", c)
	}
	wantImg := filepath.Join(userThemesDir(), "ink", "my-ink.png")
	if len(*calls) != 1 || !strings.Contains((*calls)[0], wantImg) {
		t.Fatalf("user look wallpaper not read from own folder: %v (want %s)", *calls, wantImg)
	}

	// themeList marks user looks (and overridden clash) with "(yours)".
	var listOut bytes.Buffer
	if c := themeListLooks(&listOut); c != exitOK {
		t.Fatalf("themeListLooks failed: %d", c)
	}
	out := listOut.String()
	if !strings.Contains(out, "ink") || !strings.Contains(out, "(yours)") || !strings.Contains(out, "dusk") {
		t.Fatalf("unexpected theme list output:\n%s", out)
	}
	for _, line := range strings.Split(out, "\n") {
		if strings.Contains(line, " ink ") && !strings.Contains(line, "(yours)") {
			t.Errorf("overridden shipped look ink must be marked (yours): %q", line)
		}
		if strings.Contains(line, " sakura ") && strings.Contains(line, "(yours)") {
			t.Errorf("shipped look sakura must not be marked (yours): %q", line)
		}
	}

	// Export dusk, remove dusk, verify shipped "sakura" cannot be removed, import archive back.
	archive := filepath.Join(t.TempDir(), "dusk.tar.gz")
	if c := themeExport([]string{"dusk", archive}); c != exitOK {
		t.Fatalf("theme export failed: %d", c)
	}
	if c := themeRemove([]string{"sakura"}); c != exitFail {
		t.Errorf("shipped look remove must be refused, got %d", c)
	}
	if c := themeRemove([]string{"dusk"}); c != exitOK {
		t.Fatalf("theme remove dusk failed: %d", c)
	}
	if _, err := os.Stat(filepath.Join(userThemesDir(), "dusk")); !os.IsNotExist(err) {
		t.Errorf("dusk dir still present after remove")
	}

	if c := themeImport([]string{archive}); c != exitOK {
		t.Fatalf("theme import failed: %d", c)
	}
	importedTheme, err := loadUserThemes()
	if err != nil {
		t.Fatal(err)
	}
	var foundDusk bool
	for _, th := range importedTheme {
		if th.Name == "dusk" {
			foundDusk = true
			if err := validateNamedLook(th, th.userDir); err != nil {
				t.Errorf("re-imported look failed validation: %v", err)
			}
		}
	}
	if !foundDusk {
		t.Errorf("imported look dusk missing from loadUserThemes")
	}
}
