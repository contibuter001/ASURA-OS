package main

import (
	"bufio"
	"bytes"
	"context"
	"encoding/binary"
	"encoding/json"
	"fmt"
	"io"
	"net"
	"os"
	"os/exec"
	"os/user"
	"path/filepath"
	"sort"
	"strconv"
	"strings"
	"sync"
	"syscall"
	"time"
	"unicode"
)

const greeterUsage = `Usage: toren greeter enable|disable|test|users|sessions|wallpaper

Toren's login screen is greetd plus Quickshell: greetd owns the VT and
authenticates through PAM, and session/toren-greeter starts a kiosk Weston with
the Quickshell surface in /usr/share/toren/greeter on it. Nothing installs the
greetd configuration for you: a login screen that does not come up leaves
nobody able to log in, so the one file that turns it on is copied by you, with
sudo, after this command has checked that everything the screen needs is
installed.

  enable    check what is installed and print the command that turns it on
  disable   print the command that turns it off
  test      show the screen on this desktop for a minute (Esc leaves sooner);
            logging in is switched off
  users     print the accounts the login screen may offer, as JSON
  sessions  print installed Wayland sessions, Toren first, as JSON
  ipc       internal: bridge line JSON on stdin to greetd's length-prefixed
            socket in GREETD_SOCK
  wallpaper the still picture behind the login form:
              show        print the current choice
              default     pin the picture Toren ships instead of following
                          the desktop wallpaper
              set PATH    copy PATH into place and use it
              sync        copy the desktop wallpaper of the user running
                          sudo, so the login screen matches the desktop
              follow      internal: copy the last used account's desktop
                          wallpaper at login when nothing is pinned
            set, sync, default and follow need sudo: greetd reads the
            picture as _greeter, not as you.
`

const (
	greeterConfig           = "/usr/share/toren/session/greetd/config.toml"
	greeterInstalledConfig  = "/etc/greetd/config.toml"
	greeterSudoers          = "/usr/share/toren/session/greetd/sudoers"
	greeterInstalledSudoers = "/etc/sudoers.d/zz-toren-greeter"
	// greetd exits when its configuration is missing, so turning Toren's
	// screen off installs the package's text greeter rather than removing the
	// file and leaving the machine with no login screen at all.
	greeterFallback       = "/usr/share/toren/session/greetd/agreety.toml"
	greeterEntry          = "/usr/share/toren/greeter/shell.qml"
	greeterWrapper        = "/usr/share/toren/session/toren-greeter"
	greeterQuickshell     = "/usr/bin/quickshell"
	greeterWeston         = "/usr/bin/weston"
	greeterDaemon         = "/usr/bin/greetd"
	greeterService        = "/etc/sv/greetd"
	greeterServiceLink    = "/etc/runit/runsvdir/default/greetd"
	greeterOldServiceLink = "/etc/runit/runsvdir/default/sddm"

	// The login wallpaper is read before any account is authenticated, so it
	// cannot live in a user's home: greetd's _greeter account may not be able
	// to read one. The chosen picture is copied into a root-owned, world-
	// readable directory and /etc names the copy.
	greeterDefaultWallpaper = "/usr/share/toren/backgrounds/eva-berserk.jpg"
	greeterWallpaperState   = "/etc/toren/greeter-wallpaper"
	greeterWallpaperMode    = "/etc/toren/greeter-wallpaper.mode"
	greeterWallpaperSource  = "/etc/toren/greeter-wallpaper.source"
	greeterWallpaperDir     = "/var/lib/toren/greeter"
	greeterWallpaperFile    = "/var/lib/toren/greeter/wallpaper"
)

var (
	// greeterRoot prefixes every path, so a test can lay out a machine.
	greeterRoot = ""
	// greeterTestTime is how long `test` shows the screen. Without a limit a
	// surface that ignored Esc would hold every screen until a reboot.
	greeterTestTime                  = 60 * time.Second
	greeterOut, greeterErr io.Writer = os.Stdout, os.Stderr
)

func init() {
	register("greeter", "turn the Toren login screen on or off, or try it", torenGreeter)
}

func torenGreeter(args []string) int {
	if len(args) == 1 {
		switch args[0] {
		case "enable":
			return greeterEnable()
		case "disable":
			return greeterDisable()
		case "test":
			return greeterTest()
		case "users":
			return greeterPrintUsers()
		case "sessions":
			return greeterPrintSessions()
		case "ipc":
			return greeterIPC()
		case "wallpaper":
			return greeterWallpaper(nil)
		case "remember":
			fmt.Fprintln(greeterErr, "Usage: toren greeter remember USER")
			return exitUsage
		case "-h", "--help":
			fmt.Fprint(greeterOut, greeterUsage)
			return exitOK
		}
	}
	if len(args) == 2 && args[0] == "remember" {
		return greeterRemember(args[1])
	}
	if len(args) >= 2 && args[0] == "wallpaper" {
		return greeterWallpaper(args[1:])
	}
	fmt.Fprint(greeterErr, greeterUsage)
	return exitUsage
}

// greeterMissing lists what the login screen needs that this machine lacks.
//
// Each item is fatal on its own: without greetd there is no daemon to ask;
// without Quickshell or Weston the surface has nothing to draw in; and a
// missing config or wrapper leaves greetd on its packaged text greeter.
func greeterMissing() []string {
	return greeterMissingIn(greeterRoot)
}

// greeterMissingIn is greeterMissing against a tree, so doctor can check a
// --root fixture without touching the running machine's paths.
func greeterMissingIn(root string) []string {
	var missing []string
	need := func(path, fix string, executable bool) {
		info, err := os.Stat(root + path)
		if err != nil || info.IsDir() || (executable && info.Mode()&0o111 == 0) {
			missing = append(missing, path+" ("+fix+")")
		}
	}
	need(greeterDaemon, "sudo xbps-install -S greetd", true)
	need(greeterService+"/run", "sudo xbps-install -S greetd", false)
	need(greeterQuickshell, "sudo xbps-install -S quickshell", true)
	need(greeterWeston, "sudo xbps-install -S weston", true)
	need(greeterEntry, "reinstall the toren package", false)
	need(greeterWrapper, "reinstall the toren package", true)
	need(greeterConfig, "reinstall the toren package", false)
	need(greeterSudoers, "reinstall the toren package", false)
	need(greeterFallback, "reinstall the toren package", false)
	return missing
}

func greeterEnable() int {
	if missing := greeterMissing(); len(missing) > 0 {
		fmt.Fprintln(greeterErr, "toren greeter: not ready, so there is nothing to enable yet. Missing:")
		for _, m := range missing {
			fmt.Fprintln(greeterErr, "  "+m)
		}
		return exitFail
	}

	if _, err := os.Stat(greeterRoot + greeterOldServiceLink); err == nil {
		fmt.Fprintln(greeterOut, "Note: the old sddm service is still linked. Remove its link after greetd works:")
		fmt.Fprintln(greeterOut, "  sudo rm -f "+greeterOldServiceLink)
		fmt.Fprintln(greeterOut)
	}

	fmt.Fprintf(greeterOut, "Ready. To turn the Toren login screen on, run:\n\n")
	fmt.Fprintf(greeterOut, "  sudo install -D -m 0644 %s %s\n", greeterConfig, greeterInstalledConfig)
	fmt.Fprintf(greeterOut, "  sudo install -D -m 0440 %s %s\n", greeterSudoers, greeterInstalledSudoers)
	fmt.Fprintf(greeterOut, "  sudo ln -sf %s %s\n", greeterService, greeterServiceLink)
	fmt.Fprintf(greeterOut, "  sudo sv restart greetd\n\n")
	fmt.Fprintf(greeterOut, "If the login screen ever fails, switch to a text console with Ctrl+Alt+F3,\nlog in, and run:\n\n")
	fmt.Fprintf(greeterOut, "  sudo install -D -m 0644 %s %s\n  sudo sv restart greetd\n", greeterFallback, greeterInstalledConfig)
	return exitOK
}

func greeterDisable() int {
	if _, err := os.Stat(greeterRoot + greeterInstalledConfig); err != nil {
		fmt.Fprintln(greeterOut, "The Toren login screen is not enabled; there is nothing to change.")
		return exitOK
	}
	// greetd will not start without a configuration, so this puts the
	// package's text greeter back instead of leaving /etc empty.
	fmt.Fprintf(greeterOut, "To turn the Toren login screen off, run:\n\n")
	fmt.Fprintf(greeterOut, "  sudo install -D -m 0644 %s %s\n", greeterFallback, greeterInstalledConfig)
	fmt.Fprintf(greeterOut, "  sudo sv restart greetd\n")
	return exitOK
}

func greeterTest() int {
	if _, err := os.Stat(greeterRoot + greeterQuickshell); err != nil {
		fmt.Fprintln(greeterErr, "toren greeter: not available: quickshell is not installed (sudo xbps-install -S quickshell)")
		return exitFail
	}
	if _, err := os.Stat(greeterRoot + greeterEntry); err != nil {
		fmt.Fprintln(greeterErr, "toren greeter: not available: "+greeterEntry+" is missing (reinstall the toren package)")
		return exitFail
	}
	if os.Getenv("WAYLAND_DISPLAY") == "" && os.Getenv("DISPLAY") == "" {
		fmt.Fprintln(greeterErr, "toren greeter: test needs a graphical session to draw in")
		return exitFail
	}

	ctx, cancel := context.WithTimeout(context.Background(), greeterTestTime)
	defer cancel()
	self, err := os.Executable()
	if err != nil {
		self = "toren"
	}
	cmd := exec.CommandContext(ctx, greeterRoot+greeterQuickshell, "-p", greeterRoot+greeterEntry)
	cmd.Stdout, cmd.Stderr = greeterOut, greeterErr
	cmd.Env = append(os.Environ(),
		"TOREN_GREETER_TEST=1",
		"TOREN_BIN="+self,
		"TOREN_GREETER_WALLPAPER="+greeterWallpaperPath(),
	)
	fmt.Fprintf(greeterOut, "Showing the login screen for %s. Esc leaves sooner; logging in is switched off.\n", greeterTestTime)

	err = cmd.Run()
	if ctx.Err() != nil {
		return exitOK
	}
	if err != nil {
		fmt.Fprintln(greeterErr, "toren greeter:", err)
		return exitFail
	}
	return exitOK
}

// ── the login wallpaper ─────────────────────────────────────────────────────
//
// greetd runs the login surface as _greeter, before anyone has authenticated,
// so the picture cannot come from a user's home. The chosen file is copied to
// /var/lib/toren/greeter/wallpaper (world-readable) and /etc/toren/greeter-
// wallpaper names the copy. The wrapper reads that file and exports the path;
// the surface only ever opens a world-readable path.

func greeterWallpaper(args []string) int {
	if len(args) == 0 {
		return greeterWallpaperShow()
	}
	switch args[0] {
	case "show":
		return greeterWallpaperShow()
	case "default":
		return greeterWallpaperDefault()
	case "set":
		if len(args) != 2 {
			fmt.Fprintln(greeterErr, "Usage: toren greeter wallpaper set PATH")
			return exitUsage
		}
		return greeterWallpaperSet(args[1])
	case "sync":
		return greeterWallpaperSync()
	case "follow":
		return greeterWallpaperFollow()
	case "-h", "--help":
		fmt.Fprint(greeterOut, greeterUsage)
		return exitOK
	}
	fmt.Fprintln(greeterErr, "Usage: toren greeter wallpaper [show|default|set PATH|sync|follow]")
	return exitUsage
}

func greeterWallpaperStateExists() bool {
	_, err := os.Stat(greeterRoot + greeterWallpaperState)
	return err == nil
}

func greeterWallpaperShow() int {
	mode := greeterWallpaperModeValue()
	image := greeterWallpaperPath()
	stateExists := greeterWallpaperStateExists()
	fmt.Fprintf(greeterOut, "Login wallpaper: %s\n  image: %s\n", mode, image)
	if mode == "default" && !stateExists {
		fmt.Fprintf(greeterOut, "  note: follows the desktop wallpaper; the shipped picture is used until one is available\n")
	}
	if stateExists && mode != "default" && image == greeterDefaultWallpaper {
		fmt.Fprintf(greeterOut, "  note: the chosen copy is missing or unreadable, so the shipped picture is used\n")
	}
	if stateExists && mode != "default" {
		if b, err := os.ReadFile(greeterRoot + greeterWallpaperSource); err == nil {
			if src := strings.TrimSpace(string(b)); src != "" {
				fmt.Fprintf(greeterOut, "  source: %s\n", src)
			}
		}
	}
	return exitOK
}

func greeterWallpaperDefault() int {
	if !greeterWallpaperWritable() {
		return exitFail
	}
	// An explicit default pins the shipped picture. A machine with no state
	// file keeps the automatic follow of the last account's desktop wallpaper.
	if err := greeterWriteFile(greeterWallpaperState, greeterDefaultWallpaper+"\n"); err != nil {
		fmt.Fprintf(greeterErr, "toren greeter wallpaper: %v\n", err)
		return exitFail
	}
	if err := greeterWriteFile(greeterWallpaperMode, "default\n"); err != nil {
		fmt.Fprintf(greeterErr, "toren greeter wallpaper: %v\n", err)
		return exitFail
	}
	fmt.Fprintf(greeterOut, "Login wallpaper: default\n  image: %s\n", greeterDefaultWallpaper)
	return exitOK
}

func greeterWallpaperSet(path string) int {
	if !greeterWallpaperWritable() {
		return exitFail
	}
	abs, err := filepath.Abs(path)
	if err != nil {
		fmt.Fprintf(greeterErr, "toren greeter wallpaper: %v\n", err)
		return exitFail
	}
	info, err := os.Stat(abs)
	if err != nil {
		fmt.Fprintf(greeterErr, "toren greeter wallpaper: %v\n", err)
		return exitFail
	}
	if !info.Mode().IsRegular() {
		fmt.Fprintf(greeterErr, "toren greeter wallpaper: %s is not a regular file\n", abs)
		return exitFail
	}
	if !greeterImageFile(abs) {
		fmt.Fprintf(greeterErr, "toren greeter wallpaper: %s is not a PNG, JPEG, WebP, GIF or BMP image\n", abs)
		return exitFail
	}
	if err := greeterInstallWallpaper(abs, "custom"); err != nil {
		fmt.Fprintf(greeterErr, "toren greeter wallpaper: %v\n", err)
		return exitFail
	}
	fmt.Fprintf(greeterOut, "Login wallpaper: custom\n  image: %s\n  source: %s\n", greeterWallpaperFile, abs)
	return exitOK
}

func greeterWallpaperSync() int {
	if !greeterWallpaperWritable() {
		return exitFail
	}
	home, err := greeterSyncHome()
	if err != nil {
		fmt.Fprintf(greeterErr, "toren greeter wallpaper: %v\n", err)
		return exitFail
	}
	src, err := greeterDesktopWallpaper(home)
	if err != nil {
		fmt.Fprintf(greeterErr, "toren greeter wallpaper: %v\n", err)
		return exitFail
	}
	if err := greeterInstallWallpaper(src, "sync"); err != nil {
		fmt.Fprintf(greeterErr, "toren greeter wallpaper: %v\n", err)
		return exitFail
	}
	fmt.Fprintf(greeterOut, "Login wallpaper: sync\n  image: %s\n  source: %s\n", greeterWallpaperFile, src)
	return exitOK
}

// greeterWallpaperFollow is run by session/toren-greeter as _greeter through
// sudo before the login form is drawn. With no state file the login wallpaper
// follows the last used account's desktop wallpaper; an explicit sync is
// refreshed the same way. A pinned custom picture or the shipped picture is
// left alone. Nothing to follow (no account or no wallpaper yet) is not an
// error: the shipped picture remains behind the form.
func greeterWallpaperFollow() int {
	if !greeterWallpaperWritable() {
		return exitFail
	}
	if greeterWallpaperStateExists() {
		switch greeterWallpaperModeValue() {
		case "custom", "default":
			return exitOK
		}
	}
	src, err := greeterFollowWallpaper()
	if err != nil {
		return exitOK
	}
	if err := greeterInstallWallpaper(src, "sync"); err != nil {
		fmt.Fprintf(greeterErr, "toren greeter wallpaper: %v\n", err)
		return exitFail
	}
	fmt.Fprintf(greeterOut, "Login wallpaper: sync\n  image: %s\n  source: %s\n", greeterWallpaperFile, src)
	return exitOK
}

// greeterFollowWallpaper chooses whose desktop wallpaper to follow: the last
// account the greeter signed in, or the first normal account that has a
// resolvable desktop wallpaper.
func greeterFollowWallpaper() (string, error) {
	accounts, err := greeterAccounts()
	if err != nil {
		return "", err
	}
	byName := make(map[string]greeterAccount, len(accounts))
	for _, account := range accounts {
		byName[account.Name] = account
	}
	var candidates []greeterAccount
	seen := map[string]bool{}
	add := func(account greeterAccount) {
		if first, ok := byName[account.Name]; ok && !seen[first.Name] {
			seen[first.Name] = true
			candidates = append(candidates, first)
		}
	}
	if data, err := os.ReadFile(greeterLastUserPath()); err == nil {
		if name := strings.TrimSpace(string(data)); name != "" {
			if account, ok := byName[name]; ok {
				add(account)
			}
		}
	}
	for _, account := range accounts {
		add(account)
	}
	for _, account := range candidates {
		if account.Home == "" {
			continue
		}
		src, err := greeterDesktopWallpaper(account.Home)
		if err != nil {
			continue
		}
		if greeterSafeWallpaperSource(src, account) {
			return src, nil
		}
	}
	return "", fmt.Errorf("no desktop wallpaper found for an account")
}

// greeterSafeWallpaperSource only lets automatic follow copy a file the
// account could read itself. follow runs as root at login; without this an
// account could point its config at a root-only file and have it copied into
// the world-readable greeter directory.
func greeterSafeWallpaperSource(path string, account greeterAccount) bool {
	info, err := os.Stat(path)
	if err != nil || !info.Mode().IsRegular() {
		return false
	}
	perm := info.Mode().Perm()
	if perm&0o004 != 0 {
		return true
	}
	if st, ok := info.Sys().(*syscall.Stat_t); ok {
		if int(st.Uid) == account.UID && perm&0o400 != 0 {
			return true
		}
		if int(st.Gid) == account.GID && perm&0o040 != 0 {
			return true
		}
	}
	return false
}

// greeterWallpaperPath is what the login surface should open: the installed
// copy when it is a readable image, else the picture Toren ships. It never
// fails, because the greeter must always have something behind the form.
func greeterWallpaperPath() string {
	if b, err := os.ReadFile(greeterRoot + greeterWallpaperState); err == nil {
		if p := strings.TrimSpace(string(b)); p != "" && greeterImageFile(greeterRoot+p) {
			return p
		}
	}
	return greeterDefaultWallpaper
}

func greeterWallpaperModeValue() string {
	if _, err := os.Stat(greeterRoot + greeterWallpaperState); err != nil {
		return "default"
	}
	if b, err := os.ReadFile(greeterRoot + greeterWallpaperMode); err == nil {
		if mode := strings.TrimSpace(string(b)); mode != "" {
			return mode
		}
	}
	return "custom"
}

func greeterWallpaperWritable() bool {
	if greeterRoot != "" || os.Geteuid() == 0 {
		return true
	}
	fmt.Fprintln(greeterErr, "toren greeter wallpaper: run this with sudo; it writes /etc and /var/lib")
	return false
}

// greeterSyncHome is whose desktop wallpaper `sync` copies. Under sudo that is
// the invoking account, not root; SUDO_USER carries it. Under pkexec, which
// the Hub uses, SUDO_USER is scrubbed and PKEXEC_UID names the account.
func greeterSyncHome() (string, error) {
	if home := os.Getenv("TOREN_GREETER_SYNC_HOME"); home != "" {
		return home, nil
	}
	if name := os.Getenv("SUDO_USER"); name != "" {
		account, err := user.Lookup(name)
		if err != nil {
			return "", fmt.Errorf("finding %s's home: %w", name, err)
		}
		return account.HomeDir, nil
	}
	// The Hub runs the command through pkexec, which scrubs SUDO_USER but
	// sets PKEXEC_UID to the account that asked for it.
	if uid := os.Getenv("PKEXEC_UID"); uid != "" {
		account, err := user.LookupId(uid)
		if err != nil {
			return "", fmt.Errorf("finding pkexec caller %s's home: %w", uid, err)
		}
		return account.HomeDir, nil
	}
	current, err := user.Current()
	if err != nil {
		return "", fmt.Errorf("finding the account to copy from: %w", err)
	}
	return current.HomeDir, nil
}

type greeterDesktopSettings struct {
	Background struct {
		WallpaperPath string `json:"wallpaperPath"`
		ThumbnailPath string `json:"thumbnailPath"`
	} `json:"background"`
}

// greeterDesktopWallpaper resolves the still picture the desktop is showing.
// A video wallpaper is a valid desktop choice but not a still picture, so its
// recorded thumbnail is the frame the login screen uses.
func greeterDesktopWallpaper(home string) (string, error) {
	var settings greeterDesktopSettings
	if b, err := os.ReadFile(filepath.Join(home, ".config", "toren", "desktop", "config.json")); err == nil {
		_ = json.Unmarshal(b, &settings)
	}
	accept := func(path string) (string, bool) {
		if path == "" {
			return "", false
		}
		// The desktop config records plain paths, but a file:// URL or a
		// home-relative path must not be joined onto the home directory.
		path = strings.TrimPrefix(path, "file://")
		if path == "~" {
			path = home
		} else if strings.HasPrefix(path, "~/") {
			path = filepath.Join(home, path[2:])
		}
		if !filepath.IsAbs(path) {
			path = filepath.Join(home, path)
		}
		return path, greeterImageFile(path)
	}
	still := func(path string) (string, error) {
		if path == "" {
			return "", fmt.Errorf("the desktop wallpaper is not set")
		}
		if greeterVideoFile(path) {
			if settings.Background.ThumbnailPath == "" {
				return "", fmt.Errorf("the desktop wallpaper is a video and no still frame was recorded; pick a still, or use `toren greeter wallpaper set PATH`")
			}
			return settings.Background.ThumbnailPath, nil
		}
		return path, nil
	}

	// The symlink the desktop keeps at its current wallpaper.
	link := filepath.Join(home, ".config", "toren", "current", "background")
	if target, err := filepath.EvalSymlinks(link); err == nil {
		if path, err := still(target); err == nil {
			if path, ok := accept(path); ok {
				return path, nil
			}
		}
	}
	// The wallpaper daemon's state is one absolute path.
	if b, err := os.ReadFile(filepath.Join(home, ".local", "state", "toren-wallpaper")); err == nil {
		line := strings.TrimSpace(strings.SplitN(string(b), "\n", 2)[0])
		if path, err := still(line); err == nil {
			if path, ok := accept(path); ok {
				return path, nil
			}
		}
	}
	// The desktop's own config is the last record of the choice.
	if path, err := still(settings.Background.WallpaperPath); err == nil {
		if path, ok := accept(path); ok {
			return path, nil
		}
	}
	return "", fmt.Errorf("no still desktop wallpaper found for %s; set one in the wallpaper picker, or use `toren greeter wallpaper set PATH`", home)
}

func greeterInstallWallpaper(src, mode string) error {
	dir := greeterRoot + greeterWallpaperDir
	if err := os.MkdirAll(dir, 0o755); err != nil {
		return err
	}
	tmp, err := os.CreateTemp(dir, ".wallpaper-*")
	if err != nil {
		return err
	}
	tmpName := tmp.Name()
	defer os.Remove(tmpName)

	in, err := os.Open(src)
	if err != nil {
		tmp.Close()
		return err
	}
	_, copyErr := io.Copy(tmp, in)
	in.Close()
	if copyErr != nil {
		tmp.Close()
		return copyErr
	}
	if err := tmp.Chmod(0o644); err != nil {
		tmp.Close()
		return err
	}
	if err := tmp.Close(); err != nil {
		return err
	}
	if err := os.Rename(tmpName, greeterRoot+greeterWallpaperFile); err != nil {
		return err
	}
	if err := greeterWriteFile(greeterWallpaperState, greeterWallpaperFile+"\n"); err != nil {
		return err
	}
	if err := greeterWriteFile(greeterWallpaperMode, mode+"\n"); err != nil {
		return err
	}
	return greeterWriteFile(greeterWallpaperSource, src+"\n")
}

func greeterWriteFile(path, body string) error {
	full := greeterRoot + path
	if err := os.MkdirAll(filepath.Dir(full), 0o755); err != nil {
		return err
	}
	return os.WriteFile(full, []byte(body), 0o644)
}

// greeterImageFile sniffs the image header instead of trusting an extension:
// a video renamed .jpg would otherwise reach Image and draw nothing.
func greeterImageFile(path string) bool {
	f, err := os.Open(path)
	if err != nil {
		return false
	}
	defer f.Close()
	var head [12]byte
	n, _ := io.ReadFull(f, head[:])
	switch {
	case n >= 3 && head[0] == 0xff && head[1] == 0xd8 && head[2] == 0xff:
		return true // JPEG
	case n >= 8 && string(head[:8]) == "\x89PNG\r\n\x1a\n":
		return true // PNG
	case n >= 6 && (string(head[:6]) == "GIF87a" || string(head[:6]) == "GIF89a"):
		return true // GIF
	case n >= 2 && string(head[:2]) == "BM":
		return true // BMP
	case n >= 12 && string(head[:4]) == "RIFF" && string(head[8:12]) == "WEBP":
		return true // WebP
	}
	return false
}

func greeterVideoFile(path string) bool {
	switch strings.ToLower(filepath.Ext(path)) {
	case ".mp4", ".webm", ".mkv", ".avi", ".mov", ".m4v":
		return true
	}
	return false
}

// ── greetd's IPC, behind a line-oriented bridge ─────────────────────────────
//
// greetd frames each JSON message with a native-endian uint32 length. QML's
// socket types are text-only, so this bridge does the framing and gives
// Quickshell one JSON object per line in each direction. It is deliberately
// transparent: it does not interpret the messages, so the greeter speaks the
// documented greetd protocol and this code has nothing to keep in step with it.

func greeterIPC() int {
	out := &syncWriter{w: greeterOut}
	sock := os.Getenv("GREETD_SOCK")
	if sock == "" {
		greeterEmitError(out, "GREETD_SOCK is not set; this process is not running under greetd")
		return exitFail
	}
	conn, err := net.Dial("unix", sock)
	if err != nil {
		greeterEmitError(out, "connecting to %s: %v", sock, err)
		return exitFail
	}
	defer conn.Close()

	fmt.Fprintln(out, `{"type":"ready"}`)
	if err := greeterProxy(conn, os.Stdin, out); err != nil {
		greeterEmitError(out, "%v", err)
		return exitFail
	}
	return exitOK
}

// syncWriter serializes the bridge's two writers: the frame reader and the
// synthetic error lines from the stdin side.
type syncWriter struct {
	mu sync.Mutex
	w  io.Writer
}

func (s *syncWriter) Write(p []byte) (int, error) {
	s.mu.Lock()
	defer s.mu.Unlock()
	return s.w.Write(p)
}

func greeterEmitError(out io.Writer, format string, args ...any) {
	body, _ := json.Marshal(map[string]string{
		"type":        "error",
		"error_type":  "error",
		"description": fmt.Sprintf(format, args...),
	})
	fmt.Fprintln(out, string(body))
}

// greeterProxy copies framed JSON from conn to out and line JSON from in to
// framed JSON on conn. It returns when either side closes.
func greeterProxy(conn io.ReadWriter, in io.Reader, out io.Writer) error {
	frames := &frameWriter{w: conn}
	errc := make(chan error, 2)

	go func() {
		scanner := bufio.NewScanner(in)
		scanner.Buffer(make([]byte, 0, 64*1024), 1<<20)
		for scanner.Scan() {
			line := bytes.TrimSpace(scanner.Bytes())
			if len(line) == 0 {
				continue
			}
			if !json.Valid(line) {
				greeterEmitError(out, "the greeter sent invalid JSON")
				continue
			}
			if err := frames.write(line); err != nil {
				errc <- err
				return
			}
		}
		if err := scanner.Err(); err != nil {
			errc <- err
			return
		}
		errc <- io.EOF
	}()

	go func() {
		reader := bufio.NewReader(conn)
		for {
			var header [4]byte
			if _, err := io.ReadFull(reader, header[:]); err != nil {
				errc <- err
				return
			}
			size := binary.NativeEndian.Uint32(header[:])
			if size > 1<<20 {
				errc <- fmt.Errorf("greetd sent a %d-byte message", size)
				return
			}
			payload := make([]byte, size)
			if _, err := io.ReadFull(reader, payload); err != nil {
				errc <- err
				return
			}
			if _, err := out.Write(append(payload, '\n')); err != nil {
				errc <- err
				return
			}
		}
	}()

	err := <-errc
	if err == io.EOF || err == io.ErrClosedPipe {
		return nil
	}
	return err
}

type frameWriter struct {
	mu sync.Mutex
	w  io.Writer
}

func (f *frameWriter) write(payload []byte) error {
	f.mu.Lock()
	defer f.mu.Unlock()
	if uint64(len(payload)) > 1<<32-1 {
		return fmt.Errorf("greeter message is larger than 4 GiB")
	}
	var header [4]byte
	binary.NativeEndian.PutUint32(header[:], uint32(len(payload)))
	if _, err := f.w.Write(header[:]); err != nil {
		return err
	}
	_, err := f.w.Write(payload)
	return err
}

// ── accounts and sessions ───────────────────────────────────────────────────

type greeterUser struct {
	Name  string `json:"name"`
	Label string `json:"label"`
	Face  string `json:"face"`
}

func greeterPrintUsers() int {
	last := ""
	if data, err := os.ReadFile(greeterLastUserPath()); err == nil {
		last = strings.TrimSpace(string(data))
	}
	users, err := greeterUsers()
	if err != nil {
		greeterEmitError(greeterOut, "reading accounts: %v", err)
		return exitFail
	}
	found := false
	for _, u := range users {
		if u.Name == last {
			found = true
			break
		}
	}
	if !found {
		last = ""
	}
	body, _ := json.Marshal(struct {
		Last  string        `json:"last"`
		Users []greeterUser `json:"users"`
	}{Last: last, Users: users})
	fmt.Fprintln(greeterOut, string(body))
	return exitOK
}

type greeterAccount struct {
	Name  string
	Label string
	Home  string
	UID   int
	GID   int
}

// greeterAccounts reads /etc/passwd rather than calling getent: the greeter
// runs before a user session exists, and this is the file every account is in.
func greeterAccounts() ([]greeterAccount, error) {
	data, err := os.ReadFile(greeterRoot + "/etc/passwd")
	if err != nil {
		return nil, err
	}
	var accounts []greeterAccount
	for _, line := range strings.Split(string(data), "\n") {
		fields := strings.Split(line, ":")
		if len(fields) < 7 || fields[0] == "" {
			continue
		}
		uid, err := strconv.Atoi(fields[2])
		if err != nil || uid < 1000 || uid >= 65534 {
			continue
		}
		gid, _ := strconv.Atoi(fields[3])
		shell := filepath.Base(fields[6])
		switch shell {
		case "nologin", "false", "sync", "halt", "shutdown":
			continue
		}
		label := fields[4]
		if i := strings.IndexByte(label, ','); i >= 0 {
			label = label[:i]
		}
		label = strings.TrimSpace(label)
		if label == "" {
			label = fields[0]
		}
		home := fields[5]
		if !filepath.IsAbs(home) {
			home = ""
		}
		accounts = append(accounts, greeterAccount{
			Name:  fields[0],
			Label: label,
			Home:  home,
			UID:   uid,
			GID:   gid,
		})
	}
	sort.Slice(accounts, func(i, j int) bool {
		return strings.ToLower(accounts[i].Name) < strings.ToLower(accounts[j].Name)
	})
	return accounts, nil
}

func greeterUsers() ([]greeterUser, error) {
	accounts, err := greeterAccounts()
	if err != nil {
		return nil, err
	}
	users := make([]greeterUser, 0, len(accounts))
	for _, account := range accounts {
		users = append(users, greeterUser{
			Name:  account.Name,
			Label: account.Label,
			Face:  greeterFace(account.Name),
		})
	}
	return users, nil
}

// greeterFace names the account icon the greeter may draw, as a file URL
// because QML resolves a bare path against the directory of the QML file. An
// unreadable file is not an error: the surface falls back to the initial. The
// greeter runs as _greeter, so a private icon in a user's home usually cannot
// be read; AccountsService's copy is the one that can.
func greeterFace(name string) string {
	for _, path := range []string{
		"/var/lib/AccountsService/icons/" + name,
		"/home/" + name + "/.face",
		"/home/" + name + "/.face.icon",
	} {
		if info, err := os.Stat(greeterRoot + path); err == nil && !info.IsDir() {
			return "file://" + path
		}
	}
	return ""
}

func greeterLastUserPath() string {
	if path := os.Getenv("TOREN_GREETER_LAST_USER_FILE"); path != "" {
		return path
	}
	if greeterRoot != "" {
		return filepath.Join(greeterRoot, "var/lib/_greeter/.toren-greeter-last-user")
	}
	// The greeter writes this as _greeter. When `follow` is run from the
	// wrapper through sudo, HOME is root's rather than _greeter's, so ask the
	// passwd entry for the account's home instead of trusting root's HOME.
	if os.Geteuid() == 0 && os.Getenv("SUDO_USER") != "" {
		if account, err := user.Lookup("_greeter"); err == nil && account.HomeDir != "" {
			return filepath.Join(account.HomeDir, ".toren-greeter-last-user")
		}
	}
	home, err := os.UserHomeDir()
	if err != nil || home == "" {
		// greetd sets HOME through PAM, but a hand-started greeter or a PAM
		// stack without pam_elogind may not; the account's passwd entry is the
		// next best answer, and _greeter's home is /var/lib/_greeter.
		if current, uerr := user.Current(); uerr == nil {
			home = current.HomeDir
		}
	}
	if home == "" {
		return os.TempDir() + "/toren-greeter-last-user"
	}
	return filepath.Join(home, ".toren-greeter-last-user")
}

func greeterRemember(name string) int {
	name = strings.TrimSpace(name)
	if name == "" || strings.ContainsAny(name, "\r\n") {
		fmt.Fprintln(greeterErr, "toren greeter: remember needs a user name")
		return exitUsage
	}
	users, err := greeterUsers()
	if err != nil {
		fmt.Fprintln(greeterErr, "toren greeter: reading accounts:", err)
		return exitFail
	}
	found := false
	for _, user := range users {
		if user.Name == name {
			found = true
			break
		}
	}
	if !found {
		fmt.Fprintf(greeterErr, "toren greeter: %q is not an account the greeter offers\n", name)
		return exitFail
	}
	path := greeterLastUserPath()
	if err := os.MkdirAll(filepath.Dir(path), 0o755); err != nil {
		fmt.Fprintln(greeterErr, "toren greeter: remembering the account:", err)
		return exitFail
	}
	if err := os.WriteFile(path, []byte(name+"\n"), 0o600); err != nil {
		fmt.Fprintln(greeterErr, "toren greeter: remembering the account:", err)
		return exitFail
	}
	return exitOK
}

type greeterSession struct {
	Name string   `json:"name"`
	File string   `json:"file"`
	Exec string   `json:"exec"`
	Argv []string `json:"argv"`
}

func greeterPrintSessions() int {
	sessions, err := greeterSessions()
	if err != nil {
		greeterEmitError(greeterOut, "reading sessions: %v", err)
		return exitFail
	}
	body, _ := json.Marshal(sessions)
	fmt.Fprintln(greeterOut, string(body))
	return exitOK
}

func greeterSessions() ([]greeterSession, error) {
	dirs := []string{
		greeterRoot + "/usr/share/wayland-sessions",
		greeterRoot + "/usr/local/share/wayland-sessions",
	}
	var sessions []greeterSession
	seen := map[string]bool{}
	for _, dir := range dirs {
		entries, err := os.ReadDir(dir)
		if err != nil {
			if os.IsNotExist(err) {
				continue
			}
			return nil, err
		}
		for _, entry := range entries {
			if entry.IsDir() || !strings.HasSuffix(entry.Name(), ".desktop") {
				continue
			}
			path := filepath.Join(dir, entry.Name())
			if seen[path] {
				continue
			}
			seen[path] = true
			data, err := os.ReadFile(path)
			if err != nil {
				continue
			}
			entryValues := greeterDesktopEntry(string(data))
			name := strings.TrimSpace(entryValues["Name"])
			execLine := strings.TrimSpace(entryValues["Exec"])
			if name == "" || execLine == "" {
				continue
			}
			argv := greeterDesktopArgv(execLine)
			if len(argv) == 0 {
				continue
			}
			sessions = append(sessions, greeterSession{
				Name: name,
				File: strings.TrimPrefix(path, greeterRoot),
				Exec: execLine,
				Argv: argv,
			})
		}
	}
	sort.SliceStable(sessions, func(i, j int) bool {
		iToren := strings.HasSuffix(sessions[i].File, "/toren.desktop")
		jToren := strings.HasSuffix(sessions[j].File, "/toren.desktop")
		if iToren != jToren {
			return iToren
		}
		return strings.ToLower(sessions[i].Name) < strings.ToLower(sessions[j].Name)
	})
	return sessions, nil
}

// greeterDesktopEntry reads the keys of [Desktop Entry] only. Session files have
// localized Name[xx] keys and other sections, and neither belongs to the
// session list the greeter draws.
func greeterDesktopEntry(text string) map[string]string {
	values := map[string]string{}
	section := ""
	for _, line := range strings.Split(text, "\n") {
		line = strings.TrimSpace(line)
		if line == "" || strings.HasPrefix(line, "#") {
			continue
		}
		if strings.HasPrefix(line, "[") && strings.HasSuffix(line, "]") {
			section = line[1 : len(line)-1]
			continue
		}
		if section != "Desktop Entry" {
			continue
		}
		key, value, ok := strings.Cut(line, "=")
		if !ok {
			continue
		}
		key = strings.TrimSpace(key)
		if strings.Contains(key, "[") {
			continue // Name[de] and friends: the untranslated Name is enough.
		}
		if _, exists := values[key]; !exists {
			values[key] = strings.TrimSpace(value)
		}
	}
	return values
}

// greeterDesktopArgv parses the Exec= line's quoting and then drops the field
// codes (%f, %U, %i, ...). greetd's StartSession takes argv, not a string.
func greeterDesktopArgv(line string) []string {
	var args []string
	var current strings.Builder
	inSingle, inDouble, escaped, started := false, false, false, false

	flush := func() {
		if started {
			token := greeterStripFieldCodes(current.String())
			if token != "" {
				args = append(args, token)
			}
			current.Reset()
			started = false
		}
	}

	for _, r := range line {
		if escaped {
			current.WriteRune(r)
			started = true
			escaped = false
			continue
		}
		switch {
		case r == '\\' && !inSingle:
			escaped = true
		case r == '\'' && !inDouble:
			inSingle = !inSingle
			started = true
		case r == '"' && !inSingle:
			inDouble = !inDouble
			started = true
		case unicode.IsSpace(r) && !inSingle && !inDouble:
			flush()
		default:
			current.WriteRune(r)
			started = true
		}
	}
	flush()
	return args
}

func greeterStripFieldCodes(token string) string {
	var out strings.Builder
	for i := 0; i < len(token); i++ {
		if token[i] == '%' && i+1 < len(token) {
			if token[i+1] == '%' {
				out.WriteByte('%')
				i++
				continue
			}
			i++ // one-letter field code: drop it and its argument slot
			continue
		}
		out.WriteByte(token[i])
	}
	return out.String()
}
