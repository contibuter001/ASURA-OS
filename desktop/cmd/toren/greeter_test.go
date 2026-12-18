package main

import (
	"bytes"
	"encoding/binary"
	"encoding/json"
	"io"
	"net"
	"os"
	"os/user"
	"path/filepath"
	"strconv"
	"strings"
	"sync"
	"testing"
	"time"
)

// greeterMachine lays out a root with everything the login screen needs and
// returns it, with the command's output captured.
func greeterMachine(t *testing.T) (root string, out, errOut *bytes.Buffer) {
	t.Helper()
	root = t.TempDir()
	write := func(path, body string, mode os.FileMode) {
		full := filepath.Join(root, path)
		if err := os.MkdirAll(filepath.Dir(full), 0o755); err != nil {
			t.Fatal(err)
		}
		if err := os.WriteFile(full, []byte(body), mode); err != nil {
			t.Fatal(err)
		}
	}
	write(greeterDaemon, "#!/bin/sh\n", 0o755)
	write(greeterService+"/run", "#!/bin/sh\nexec greetd\n", 0o755)
	write(greeterQuickshell, "#!/bin/sh\n", 0o755)
	write(greeterWeston, "#!/bin/sh\n", 0o755)
	write(greeterEntry, "", 0o644)
	write(greeterWrapper, "#!/bin/sh\n", 0o755)
	write(greeterConfig, "[terminal]\nvt = 7\n", 0o644)
	write(greeterSudoers, "_greeter ALL=(root) NOPASSWD: /usr/bin/loginctl poweroff\n", 0o440)
	write(greeterFallback, "[terminal]\nvt = 7\n\n[default_session]\ncommand = \"agreety --cmd /bin/sh\"\nuser = \"_greeter\"\n", 0o644)

	out, errOut = &bytes.Buffer{}, &bytes.Buffer{}
	oldRoot, oldOut, oldErr := greeterRoot, greeterOut, greeterErr
	greeterRoot, greeterOut, greeterErr = root, out, errOut
	t.Cleanup(func() { greeterRoot, greeterOut, greeterErr = oldRoot, oldOut, oldErr })
	return root, out, errOut
}

// TestGreeterEnableChecksThenOnlyPrints pins the safety property of the
// command: it refuses while anything the login screen needs is missing, and
// when it is satisfied it still writes nothing, only prints the command.
func TestGreeterEnableChecksThenOnlyPrints(t *testing.T) {
	root, out, errOut := greeterMachine(t)

	if err := os.Remove(filepath.Join(root, greeterWeston)); err != nil {
		t.Fatal(err)
	}
	if code := torenGreeter([]string{"enable"}); code != exitFail {
		t.Fatalf("enable without weston exited %d, want %d", code, exitFail)
	}
	if !strings.Contains(errOut.String(), "sudo xbps-install -S weston") || out.Len() != 0 {
		t.Errorf("a missing weston must be named with its fix and no command printed: %q %q", errOut, out)
	}

	if err := os.WriteFile(filepath.Join(root, greeterWeston), nil, 0o755); err != nil {
		t.Fatal(err)
	}
	// greetd without its runit service is a daemon nothing starts; the check
	// must refuse rather than print a link to a directory that does not exist.
	if err := os.Remove(filepath.Join(root, greeterService+"/run")); err != nil {
		t.Fatal(err)
	}
	errOut.Reset()
	if code := torenGreeter([]string{"enable"}); code != exitFail {
		t.Fatalf("enable without the greetd service exited %d, want %d", code, exitFail)
	}
	if !strings.Contains(errOut.String(), greeterService+"/run") {
		t.Errorf("a missing greetd service must be named: %q", errOut)
	}
	if err := os.MkdirAll(filepath.Join(root, greeterService), 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(root, greeterService+"/run"), nil, 0o755); err != nil {
		t.Fatal(err)
	}

	out.Reset()
	errOut.Reset()
	if code := torenGreeter([]string{"enable"}); code != exitOK {
		t.Fatalf("enable on a ready machine exited %d, want %d: %s", code, exitOK, errOut)
	}
	for _, want := range []string{
		"sudo install -D -m 0644 " + greeterConfig + " " + greeterInstalledConfig,
		"sudo install -D -m 0440 " + greeterSudoers + " " + greeterInstalledSudoers,
		"sudo ln -sf " + greeterService + " " + greeterServiceLink,
		"sudo sv restart greetd",
	} {
		if !strings.Contains(out.String(), want) {
			t.Errorf("the printed command is missing %q:\n%s", want, out)
		}
	}
	for _, path := range []string{greeterInstalledConfig, greeterServiceLink} {
		if _, err := os.Stat(filepath.Join(root, path)); err == nil {
			t.Errorf("enable wrote %s itself; only the user may do that", path)
		}
	}
}

func TestGreeterEnableWarnsAboutTheOldSDDMLink(t *testing.T) {
	root, out, _ := greeterMachine(t)

	if err := os.MkdirAll(filepath.Join(root, greeterOldServiceLink), 0o755); err != nil {
		t.Fatal(err)
	}
	if code := torenGreeter([]string{"enable"}); code != exitOK {
		t.Fatalf("enable with an old sddm link exited %d, want %d", code, exitOK)
	}
	if !strings.Contains(out.String(), "sudo rm -f "+greeterOldServiceLink) {
		t.Errorf("enable did not name the old sddm link to remove:\n%s", out)
	}
}

// greetd exits when /etc/greetd/config.toml is missing, so "disable" restores
// the package's text greeter instead of removing the file. A machine with no
// login screen is not a machine anyone can repair from the screen itself.
func TestGreeterDisablePrintsTheTextGreeterOnlyWhenEnabled(t *testing.T) {
	root, out, _ := greeterMachine(t)

	torenGreeter([]string{"disable"})
	if strings.Contains(out.String(), "sudo install") {
		t.Errorf("nothing is enabled, yet disable printed a command:\n%s", out)
	}

	installed := filepath.Join(root, greeterInstalledConfig)
	if err := os.MkdirAll(filepath.Dir(installed), 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(installed, nil, 0o644); err != nil {
		t.Fatal(err)
	}
	out.Reset()
	torenGreeter([]string{"disable"})
	for _, want := range []string{
		"sudo install -D -m 0644 " + greeterFallback + " " + greeterInstalledConfig,
		"sudo sv restart greetd",
	} {
		if !strings.Contains(out.String(), want) {
			t.Errorf("disable did not print %q:\n%s", want, out)
		}
	}
}

// TestGreeterTestRunsTheSurface checks the arguments and the environment,
// because a surface started without TOREN_GREETER_TEST would try to log in
// against greetd and a bridge that is not there.
func TestGreeterTestRunsTheSurface(t *testing.T) {
	root, _, _ := greeterMachine(t)
	t.Setenv("WAYLAND_DISPLAY", "wayland-test")
	args := filepath.Join(root, "args")
	script := "#!/bin/sh\nprintf '%s\\n' \"$TOREN_GREETER_TEST\" \"$TOREN_BIN\" \"$@\" > " + args + "\n"
	if err := os.WriteFile(filepath.Join(root, greeterQuickshell), []byte(script), 0o755); err != nil {
		t.Fatal(err)
	}
	old := greeterTestTime
	greeterTestTime = 10 * time.Second
	t.Cleanup(func() { greeterTestTime = old })

	if code := torenGreeter([]string{"test"}); code != exitOK {
		t.Fatalf("test exited %d, want %d", code, exitOK)
	}
	got, err := os.ReadFile(args)
	if err != nil {
		t.Fatal(err)
	}
	lines := strings.Split(strings.TrimSpace(string(got)), "\n")
	if len(lines) != 4 {
		t.Fatalf("the surface was started with %q", got)
	}
	if lines[0] != "1" || lines[1] == "" {
		t.Errorf("test mode or TOREN_BIN was not passed: %q", lines[:2])
	}
	if want := "-p " + root + greeterEntry; lines[2]+" "+lines[3] != want {
		t.Errorf("the surface ran with %q, want %q", lines[2:], want)
	}
}

// ── accounts and sessions ───────────────────────────────────────────────────

func TestGreeterUsersFiltersAccountsAndNamesTheLastOne(t *testing.T) {
	root, out, errOut := greeterMachine(t)
	passwd := strings.Join([]string{
		"root:x:0:0:root:/root:/bin/bash",
		"daemon:x:2:2:daemon:/:/sbin/nologin",
		"alice:x:1000:1000:Alice Doe,,,:/home/alice:/bin/zsh",
		"bob:x:1001:1001::/home/bob:/bin/bash",
		"carol:x:1002:1002:Carol:/home/carol:/sbin/nologin",
		"nobody:x:65534:65534:nobody:/:/sbin/nologin",
	}, "\n") + "\n"
	if err := os.MkdirAll(filepath.Join(root, "etc"), 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(root, "etc/passwd"), []byte(passwd), 0o644); err != nil {
		t.Fatal(err)
	}
	icon := filepath.Join(root, "var/lib/AccountsService/icons/alice")
	if err := os.MkdirAll(filepath.Dir(icon), 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(icon, []byte("png"), 0o644); err != nil {
		t.Fatal(err)
	}
	last := filepath.Join(root, "last-user")
	if err := os.WriteFile(last, []byte("bob\n"), 0o600); err != nil {
		t.Fatal(err)
	}
	t.Setenv("TOREN_GREETER_LAST_USER_FILE", last)

	if code := torenGreeter([]string{"users"}); code != exitOK {
		t.Fatalf("users exited %d: %s", code, errOut)
	}
	var got struct {
		Last  string        `json:"last"`
		Users []greeterUser `json:"users"`
	}
	if err := json.Unmarshal(out.Bytes(), &got); err != nil {
		t.Fatalf("users did not print JSON: %v\n%s", err, out)
	}
	if got.Last != "bob" {
		t.Errorf("last = %q, want bob", got.Last)
	}
	if len(got.Users) != 2 {
		t.Fatalf("users = %+v, want alice and bob only", got.Users)
	}
	if got.Users[0].Name != "alice" || got.Users[1].Name != "bob" {
		t.Errorf("users are not sorted by name: %+v", got.Users)
	}
	if got.Users[0].Label != "Alice Doe" {
		t.Errorf("alice's label = %q, want the GECOS name", got.Users[0].Label)
	}
	if got.Users[1].Label != "bob" {
		t.Errorf("bob has no GECOS name, so his label should be his name: %q", got.Users[1].Label)
	}
	if want := "file:///var/lib/AccountsService/icons/alice"; got.Users[0].Face != want {
		t.Errorf("alice's face = %q, want %q", got.Users[0].Face, want)
	}

	// A remembered account that no longer exists must not pin the choice.
	if err := os.WriteFile(last, []byte("ghost\n"), 0o600); err != nil {
		t.Fatal(err)
	}
	out.Reset()
	torenGreeter([]string{"users"})
	if err := json.Unmarshal(out.Bytes(), &got); err != nil {
		t.Fatal(err)
	}
	if got.Last != "" {
		t.Errorf("last = %q for an account that does not exist, want empty", got.Last)
	}
}

func TestGreeterRememberWritesTheLastAccount(t *testing.T) {
	root, _, errOut := greeterMachine(t)
	if err := os.MkdirAll(filepath.Join(root, "etc"), 0o755); err != nil {
		t.Fatal(err)
	}
	passwd := "alice:x:1000:1000::/home/alice:/bin/bash\n"
	if err := os.WriteFile(filepath.Join(root, "etc/passwd"), []byte(passwd), 0o644); err != nil {
		t.Fatal(err)
	}
	path := filepath.Join(root, "last")
	t.Setenv("TOREN_GREETER_LAST_USER_FILE", path)

	if code := torenGreeter([]string{"remember", "alice"}); code != exitOK {
		t.Fatalf("remember exited %d: %s", code, errOut)
	}
	data, err := os.ReadFile(path)
	if err != nil {
		t.Fatal(err)
	}
	if strings.TrimSpace(string(data)) != "alice" {
		t.Errorf("remember wrote %q", data)
	}

	errOut.Reset()
	if code := torenGreeter([]string{"remember", "ghost"}); code != exitFail {
		t.Errorf("remembering an account that does not exist exited %d, want %d", code, exitFail)
	}
	if !strings.Contains(errOut.String(), "not an account") {
		t.Errorf("the refusal did not say why: %s", errOut)
	}
}

func TestGreeterSessionsParseDesktopFiles(t *testing.T) {
	root, out, errOut := greeterMachine(t)
	files := map[string]string{
		"/usr/share/wayland-sessions/hyprland.desktop":    "[Desktop Entry]\nName=Hyprland\nName[de]=Hyprland DE\nExec=/usr/bin/Hyprland --verbose %U\nType=Application\n",
		"/usr/share/wayland-sessions/toren.desktop":       "[Desktop Entry]\nName=Toren\nExec=/usr/share/toren/session/toren-session %f\nType=Application\n",
		"/usr/local/share/wayland-sessions/other.desktop": "[Desktop Entry]\nName=Other\nExec=\"/opt/other session/bin\" --flag='a b' %%U\nType=Application\n",
		"/usr/share/wayland-sessions/broken.desktop":      "[Desktop Entry]\nName=Broken\n",
	}
	for path, body := range files {
		full := filepath.Join(root, path)
		if err := os.MkdirAll(filepath.Dir(full), 0o755); err != nil {
			t.Fatal(err)
		}
		if err := os.WriteFile(full, []byte(body), 0o644); err != nil {
			t.Fatal(err)
		}
	}

	if code := torenGreeter([]string{"sessions"}); code != exitOK {
		t.Fatalf("sessions exited %d: %s", code, errOut)
	}
	var got []greeterSession
	if err := json.Unmarshal(out.Bytes(), &got); err != nil {
		t.Fatalf("sessions did not print JSON: %v\n%s", err, out)
	}
	if len(got) != 3 {
		t.Fatalf("sessions = %+v, want three (the entry without Exec is not one)", got)
	}
	if got[0].Name != "Toren" {
		t.Errorf("Toren is not first: %+v", got)
	}
	if want := []string{"/usr/share/toren/session/toren-session"}; strings.Join(got[0].Argv, "|") != strings.Join(want, "|") {
		t.Errorf("Toren argv = %q, want %q", got[0].Argv, want)
	}
	byName := map[string]greeterSession{}
	for _, s := range got {
		byName[s.Name] = s
	}
	if want := []string{"/usr/bin/Hyprland", "--verbose"}; strings.Join(byName["Hyprland"].Argv, "|") != strings.Join(want, "|") {
		t.Errorf("Hyprland argv = %q, want %q", byName["Hyprland"].Argv, want)
	}
	if want := []string{"/opt/other session/bin", "--flag=a b", "%U"}; strings.Join(byName["Other"].Argv, "|") != strings.Join(want, "|") {
		t.Errorf("Other argv = %q, want %q", byName["Other"].Argv, want)
	}
	if byName["Other"].File != "/usr/local/share/wayland-sessions/other.desktop" {
		t.Errorf("Other file = %q", byName["Other"].File)
	}
}

// ── greetd's framed protocol ────────────────────────────────────────────────

func frame(payload string) []byte {
	out := make([]byte, 4+len(payload))
	binary.NativeEndian.PutUint32(out, uint32(len(payload)))
	copy(out[4:], payload)
	return out
}

type lockedBuffer struct {
	mu sync.Mutex
	b  bytes.Buffer
}

func (l *lockedBuffer) Write(p []byte) (int, error) {
	l.mu.Lock()
	defer l.mu.Unlock()
	return l.b.Write(p)
}

func (l *lockedBuffer) String() string {
	l.mu.Lock()
	defer l.mu.Unlock()
	return l.b.String()
}

func waitFor(t *testing.T, what string, cond func() bool) {
	t.Helper()
	deadline := time.Now().Add(2 * time.Second)
	for time.Now().Before(deadline) {
		if cond() {
			return
		}
		time.Sleep(5 * time.Millisecond)
	}
	t.Fatalf("timed out waiting for %s", what)
}

// TestGreeterProxyFramesBothDirections runs the bridge between a line-JSON
// greeter and a connection that speaks greetd's length-prefixed frames.
func TestGreeterProxyFramesBothDirections(t *testing.T) {
	greeterSide, daemonSide := net.Pipe()
	inReader, inWriter := io.Pipe()
	out := &lockedBuffer{}
	done := make(chan error, 1)
	go func() { done <- greeterProxy(greeterSide, inReader, out) }()
	defer func() {
		daemonSide.Close()
		inWriter.Close()
	}()

	request := `{"type":"create_session","username":"alice"}`
	if _, err := io.WriteString(inWriter, request+"\n"); err != nil {
		t.Fatal(err)
	}
	var header [4]byte
	if _, err := io.ReadFull(daemonSide, header[:]); err != nil {
		t.Fatal(err)
	}
	payload := make([]byte, binary.NativeEndian.Uint32(header[:]))
	if _, err := io.ReadFull(daemonSide, payload); err != nil {
		t.Fatal(err)
	}
	if string(payload) != request {
		t.Fatalf("the bridge sent %q, want %q", payload, request)
	}

	response := `{"type":"success"}`
	if _, err := daemonSide.Write(frame(response)); err != nil {
		t.Fatal(err)
	}
	waitFor(t, "the response line", func() bool {
		return strings.Contains(out.String(), response+"\n")
	})

	daemonSide.Close()
	inWriter.Close()
	if err := <-done; err != nil {
		t.Fatalf("greeterProxy returned %v", err)
	}
}

func TestGreeterProxyRejectsInvalidJSONWithoutSendingIt(t *testing.T) {
	greeterSide, daemonSide := net.Pipe()
	inReader, inWriter := io.Pipe()
	out := &lockedBuffer{}
	done := make(chan error, 1)
	go func() { done <- greeterProxy(greeterSide, inReader, out) }()
	defer func() {
		daemonSide.Close()
		inWriter.Close()
	}()

	if _, err := io.WriteString(inWriter, "this is not json\n"); err != nil {
		t.Fatal(err)
	}
	waitFor(t, "the error line", func() bool {
		return strings.Contains(out.String(), "invalid JSON")
	})

	// The daemon side must not have received a frame for it.
	if err := daemonSide.SetReadDeadline(time.Now().Add(50 * time.Millisecond)); err != nil {
		t.Fatal(err)
	}
	var header [4]byte
	if _, err := io.ReadFull(daemonSide, header[:]); err == nil {
		t.Error("the bridge forwarded a malformed message")
	}
	daemonSide.Close()
	inWriter.Close()
	<-done
}

func TestGreeterProxyRefusesAnOversizedFrame(t *testing.T) {
	greeterSide, daemonSide := net.Pipe()
	inReader, inWriter := io.Pipe()
	defer inWriter.Close()
	out := &lockedBuffer{}
	done := make(chan error, 1)
	go func() { done <- greeterProxy(greeterSide, inReader, out) }()

	oversized := make([]byte, 4)
	binary.NativeEndian.PutUint32(oversized, 2<<20)
	if _, err := daemonSide.Write(oversized); err != nil {
		t.Fatal(err)
	}
	select {
	case err := <-done:
		if err == nil || !strings.Contains(err.Error(), "message") {
			t.Fatalf("greeterProxy returned %v for an oversized frame", err)
		}
	case <-time.After(2 * time.Second):
		t.Fatal("greeterProxy kept waiting after an oversized frame")
	}
	daemonSide.Close()
}

// TestGreeterIPCWithoutSocketExplainsItself covers the one case a user can hit
// from `toren greeter ipc` by hand: no greetd, so no GREETD_SOCK.
func TestGreeterIPCWithoutSocketExplainsItself(t *testing.T) {
	out, errOut := &bytes.Buffer{}, &bytes.Buffer{}
	oldOut, oldErr := greeterOut, greeterErr
	greeterOut, greeterErr = out, errOut
	t.Cleanup(func() { greeterOut, greeterErr = oldOut, oldErr })
	t.Setenv("GREETD_SOCK", "")

	if code := torenGreeter([]string{"ipc"}); code != exitFail {
		t.Fatalf("ipc without a socket exited %d, want %d", code, exitFail)
	}
	var msg map[string]string
	if err := json.Unmarshal(bytes.TrimSpace(out.Bytes()), &msg); err != nil {
		t.Fatalf("ipc did not print an error message: %v\n%s", err, out)
	}
	if msg["type"] != "error" || !strings.Contains(msg["description"], "GREETD_SOCK") {
		t.Errorf("ipc's error was %+v", msg)
	}
}

// ── the login wallpaper ─────────────────────────────────────────────────────

// greeterImage writes a file that starts like a JPEG, which is all the
// wallpaper commands sniff. The tests never decode it.
func greeterImage(t *testing.T, path string) {
	t.Helper()
	if err := os.MkdirAll(filepath.Dir(path), 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(path, []byte("\xff\xd8\xff\xe0Toren test image"), 0o644); err != nil {
		t.Fatal(err)
	}
}

func TestGreeterWallpaperDefaultsToFollowingTheDesktop(t *testing.T) {
	_, out, _ := greeterMachine(t)

	if code := torenGreeter([]string{"wallpaper"}); code != exitOK {
		t.Fatalf("wallpaper on a fresh machine exited %d, want %d", code, exitOK)
	}
	for _, want := range []string{"Login wallpaper: default", greeterDefaultWallpaper, "follows the desktop wallpaper"} {
		if !strings.Contains(out.String(), want) {
			t.Errorf("show is missing %q:\n%s", want, out)
		}
	}
}

func TestGreeterWallpaperSetCopiesTheImage(t *testing.T) {
	root, out, errOut := greeterMachine(t)
	src := filepath.Join(t.TempDir(), "picture.jpg")
	greeterImage(t, src)

	if code := torenGreeter([]string{"wallpaper", "set", src}); code != exitOK {
		t.Fatalf("wallpaper set exited %d, want %d: %s", code, exitOK, errOut)
	}
	copied := filepath.Join(root, greeterWallpaperFile)
	info, err := os.Stat(copied)
	if err != nil {
		t.Fatalf("the image was not copied: %v", err)
	}
	if info.Mode().Perm() != 0o644 {
		t.Errorf("the copy is %o; greetd's _greeter must be able to read it", info.Mode().Perm())
	}
	state, err := os.ReadFile(filepath.Join(root, greeterWallpaperState))
	if err != nil {
		t.Fatal(err)
	}
	if strings.TrimSpace(string(state)) != greeterWallpaperFile {
		t.Errorf("state names %q, want %q", state, greeterWallpaperFile)
	}
	mode, _ := os.ReadFile(filepath.Join(root, greeterWallpaperMode))
	if strings.TrimSpace(string(mode)) != "custom" {
		t.Errorf("mode is %q, want custom", mode)
	}
	out.Reset()
	if code := torenGreeter([]string{"wallpaper", "show"}); code != exitOK {
		t.Fatalf("show after set exited %d", code)
	}
	if !strings.Contains(out.String(), "Login wallpaper: custom") || !strings.Contains(out.String(), src) {
		t.Errorf("show after set is wrong:\n%s", out)
	}
}

func TestGreeterWallpaperSetRefusesANonImage(t *testing.T) {
	root, _, errOut := greeterMachine(t)
	src := filepath.Join(t.TempDir(), "notes.txt")
	if err := os.WriteFile(src, []byte("not a picture"), 0o644); err != nil {
		t.Fatal(err)
	}

	if code := torenGreeter([]string{"wallpaper", "set", src}); code != exitFail {
		t.Fatalf("set of a non-image exited %d, want %d", code, exitFail)
	}
	if !strings.Contains(errOut.String(), "not a PNG") {
		t.Errorf("the refusal does not say what is accepted: %q", errOut)
	}
	if _, err := os.Stat(filepath.Join(root, greeterWallpaperState)); err == nil {
		t.Error("a refused image still changed the login wallpaper")
	}
}

func TestGreeterWallpaperSyncCopiesTheDesktopWallpaper(t *testing.T) {
	root, out, errOut := greeterMachine(t)
	home := t.TempDir()
	src := filepath.Join(home, "Pictures", "desktop.jpg")
	greeterImage(t, src)
	link := filepath.Join(home, ".config", "toren", "current", "background")
	if err := os.MkdirAll(filepath.Dir(link), 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.Symlink(src, link); err != nil {
		t.Fatal(err)
	}
	t.Setenv("TOREN_GREETER_SYNC_HOME", home)

	if code := torenGreeter([]string{"wallpaper", "sync"}); code != exitOK {
		t.Fatalf("sync exited %d, want %d: %s", code, exitOK, errOut)
	}
	if !strings.Contains(out.String(), "Login wallpaper: sync") || !strings.Contains(out.String(), src) {
		t.Errorf("sync output is wrong:\n%s", out)
	}
	mode, _ := os.ReadFile(filepath.Join(root, greeterWallpaperMode))
	if strings.TrimSpace(string(mode)) != "sync" {
		t.Errorf("mode is %q, want sync", mode)
	}
	if !greeterImageFile(filepath.Join(root, greeterWallpaperFile)) {
		t.Error("the desktop wallpaper was not copied into place")
	}
}

func TestGreeterSyncHomeUsesThePkexecCaller(t *testing.T) {
	t.Setenv("TOREN_GREETER_SYNC_HOME", "")
	t.Setenv("SUDO_USER", "")
	uid := strconv.Itoa(os.Getuid())
	t.Setenv("PKEXEC_UID", uid)
	account, err := user.LookupId(uid)
	if err != nil {
		t.Skipf("current uid %s has no passwd entry: %v", uid, err)
	}
	home, err := greeterSyncHome()
	if err != nil {
		t.Fatal(err)
	}
	if home != account.HomeDir {
		t.Errorf("sync home under pkexec is %q, want %q", home, account.HomeDir)
	}

	t.Setenv("PKEXEC_UID", "999999999")
	if _, err := greeterSyncHome(); err == nil || !strings.Contains(err.Error(), "pkexec caller") {
		t.Errorf("an unknown pkexec caller must be refused, got %v", err)
	}
}

func TestGreeterWallpaperSyncUsesAStillForAVideo(t *testing.T) {
	root, _, errOut := greeterMachine(t)
	home := t.TempDir()
	thumb := filepath.Join(home, ".cache", "frame.jpg")
	greeterImage(t, thumb)
	config := filepath.Join(home, ".config", "toren", "desktop", "config.json")
	if err := os.MkdirAll(filepath.Dir(config), 0o755); err != nil {
		t.Fatal(err)
	}
	body := `{"background":{"wallpaperPath":"` + filepath.Join(home, "clip.mp4") + `","thumbnailPath":"` + thumb + `"}}`
	if err := os.WriteFile(config, []byte(body), 0o644); err != nil {
		t.Fatal(err)
	}
	t.Setenv("TOREN_GREETER_SYNC_HOME", home)

	if code := torenGreeter([]string{"wallpaper", "sync"}); code != exitOK {
		t.Fatalf("sync of a video exited %d, want %d: %s", code, exitOK, errOut)
	}
	if !greeterImageFile(filepath.Join(root, greeterWallpaperFile)) {
		t.Error("the recorded still was not copied into place")
	}
}

func TestGreeterWallpaperDefaultPinsTheShippedPicture(t *testing.T) {
	root, out, _ := greeterMachine(t)
	src := filepath.Join(t.TempDir(), "picture.png")
	greeterImage(t, src)
	if code := torenGreeter([]string{"wallpaper", "set", src}); code != exitOK {
		t.Fatalf("set exited %d", code)
	}

	if code := torenGreeter([]string{"wallpaper", "default"}); code != exitOK {
		t.Fatalf("default exited %d", code)
	}
	state, err := os.ReadFile(filepath.Join(root, greeterWallpaperState))
	if err != nil {
		t.Fatalf("default must write the state file: %v", err)
	}
	if strings.TrimSpace(string(state)) != greeterDefaultWallpaper {
		t.Errorf("state names %q, want %q", state, greeterDefaultWallpaper)
	}
	mode, err := os.ReadFile(filepath.Join(root, greeterWallpaperMode))
	if err != nil {
		t.Fatalf("default must write the mode file: %v", err)
	}
	if strings.TrimSpace(string(mode)) != "default" {
		t.Errorf("mode is %q, want default", mode)
	}
	out.Reset()
	if code := torenGreeter([]string{"wallpaper", "show"}); code != exitOK {
		t.Fatalf("show after default exited %d", code)
	}
	if !strings.Contains(out.String(), "Login wallpaper: default") || !strings.Contains(out.String(), greeterDefaultWallpaper) {
		t.Errorf("show after default is wrong:\n%s", out)
	}
}

func greeterWritePasswd(t *testing.T, root, body string) {
	t.Helper()
	if err := os.MkdirAll(filepath.Join(root, "etc"), 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(root, "etc/passwd"), []byte(body), 0o644); err != nil {
		t.Fatal(err)
	}
}

func greeterSetDesktopWallpaper(t *testing.T, home, image string) {
	t.Helper()
	config := filepath.Join(home, ".config", "toren", "desktop", "config.json")
	if err := os.MkdirAll(filepath.Dir(config), 0o755); err != nil {
		t.Fatal(err)
	}
	body := `{"background":{"wallpaperPath":"` + image + `"}}`
	if err := os.WriteFile(config, []byte(body), 0o644); err != nil {
		t.Fatal(err)
	}
}

func greeterRememberForTest(t *testing.T, root, name string) {
	t.Helper()
	path := filepath.Join(root, "var/lib/_greeter/.toren-greeter-last-user")
	if err := os.MkdirAll(filepath.Dir(path), 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(path, []byte(name+"\n"), 0o600); err != nil {
		t.Fatal(err)
	}
}

func TestGreeterWallpaperFollowCopiesTheLastUsersDesktop(t *testing.T) {
	root, out, errOut := greeterMachine(t)
	aliceHome, bobHome := t.TempDir(), t.TempDir()
	alicePic := filepath.Join(aliceHome, "Pictures", "alice.jpg")
	bobPic := filepath.Join(bobHome, "Pictures", "bob.jpg")
	greeterImage(t, alicePic)
	greeterImage(t, bobPic)
	greeterSetDesktopWallpaper(t, aliceHome, alicePic)
	greeterSetDesktopWallpaper(t, bobHome, bobPic)
	greeterWritePasswd(t, root, "alice:x:1000:1000::"+aliceHome+":/bin/bash\nbob:x:1001:1001::"+bobHome+":/bin/zsh\n")
	greeterRememberForTest(t, root, "bob")

	if code := torenGreeter([]string{"wallpaper", "follow"}); code != exitOK {
		t.Fatalf("follow exited %d: %s", code, errOut)
	}
	if !greeterImageFile(filepath.Join(root, greeterWallpaperFile)) {
		t.Fatal("follow did not copy the desktop wallpaper into place")
	}
	mode, _ := os.ReadFile(filepath.Join(root, greeterWallpaperMode))
	if strings.TrimSpace(string(mode)) != "sync" {
		t.Errorf("mode is %q, want sync", mode)
	}
	src, _ := os.ReadFile(filepath.Join(root, greeterWallpaperSource))
	if strings.TrimSpace(string(src)) != bobPic {
		t.Errorf("source is %q, want bob's %q", src, bobPic)
	}
	if !strings.Contains(out.String(), "Login wallpaper: sync") || !strings.Contains(out.String(), bobPic) {
		t.Errorf("follow output is wrong:\n%s", out)
	}
}

func TestGreeterWallpaperFollowFallsBackToAnAccountWithWallpaper(t *testing.T) {
	root, _, errOut := greeterMachine(t)
	aliceHome, bobHome := t.TempDir(), t.TempDir()
	bobPic := filepath.Join(bobHome, "Pictures", "bob.jpg")
	greeterImage(t, bobPic)
	greeterSetDesktopWallpaper(t, bobHome, bobPic)
	greeterWritePasswd(t, root, "alice:x:1000:1000::"+aliceHome+":/bin/bash\nbob:x:1001:1001::"+bobHome+":/bin/zsh\n")
	greeterRememberForTest(t, root, "ghost")

	if code := torenGreeter([]string{"wallpaper", "follow"}); code != exitOK {
		t.Fatalf("follow exited %d: %s", code, errOut)
	}
	src, _ := os.ReadFile(filepath.Join(root, greeterWallpaperSource))
	if strings.TrimSpace(string(src)) != bobPic {
		t.Errorf("source is %q, want %q", src, bobPic)
	}
}

func TestGreeterWallpaperFollowRefreshesSyncAndKeepsPinnedChoices(t *testing.T) {
	root, _, errOut := greeterMachine(t)
	home := t.TempDir()
	firstPic := filepath.Join(home, "Pictures", "first.jpg")
	secondPic := filepath.Join(home, "Pictures", "second.jpg")
	greeterImage(t, firstPic)
	greeterImage(t, secondPic)
	greeterSetDesktopWallpaper(t, home, firstPic)
	greeterWritePasswd(t, root, "alice:x:1000:1000::"+home+":/bin/zsh\n")
	greeterRememberForTest(t, root, "alice")

	if code := torenGreeter([]string{"wallpaper", "follow"}); code != exitOK {
		t.Fatalf("first follow exited %d: %s", code, errOut)
	}
	greeterSetDesktopWallpaper(t, home, secondPic)
	if code := torenGreeter([]string{"wallpaper", "follow"}); code != exitOK {
		t.Fatalf("second follow exited %d: %s", code, errOut)
	}
	src, _ := os.ReadFile(filepath.Join(root, greeterWallpaperSource))
	if strings.TrimSpace(string(src)) != secondPic {
		t.Errorf("sync did not refresh: source is %q, want %q", src, secondPic)
	}

	custom := filepath.Join(t.TempDir(), "custom.jpg")
	greeterImage(t, custom)
	if code := torenGreeter([]string{"wallpaper", "set", custom}); code != exitOK {
		t.Fatalf("set exited %d: %s", code, errOut)
	}
	if code := torenGreeter([]string{"wallpaper", "follow"}); code != exitOK {
		t.Fatalf("follow after custom exited %d: %s", code, errOut)
	}
	mode, _ := os.ReadFile(filepath.Join(root, greeterWallpaperMode))
	src, _ = os.ReadFile(filepath.Join(root, greeterWallpaperSource))
	if strings.TrimSpace(string(mode)) != "custom" || strings.TrimSpace(string(src)) != custom {
		t.Errorf("follow overwrote a pinned custom choice: mode %q source %q", mode, src)
	}

	if code := torenGreeter([]string{"wallpaper", "default"}); code != exitOK {
		t.Fatalf("default exited %d: %s", code, errOut)
	}
	if code := torenGreeter([]string{"wallpaper", "follow"}); code != exitOK {
		t.Fatalf("follow after default exited %d: %s", code, errOut)
	}
	mode, _ = os.ReadFile(filepath.Join(root, greeterWallpaperMode))
	state, _ := os.ReadFile(filepath.Join(root, greeterWallpaperState))
	if strings.TrimSpace(string(mode)) != "default" || strings.TrimSpace(string(state)) != greeterDefaultWallpaper {
		t.Errorf("follow overwrote the pinned shipped picture: mode %q state %q", mode, state)
	}
}

func TestGreeterWallpaperFollowRefusesAFileTheAccountCannotRead(t *testing.T) {
	root, _, errOut := greeterMachine(t)
	home := t.TempDir()
	secret := filepath.Join(home, "Pictures", "private.jpg")
	greeterImage(t, secret)
	if err := os.Chmod(secret, 0o600); err != nil {
		t.Fatal(err)
	}
	greeterSetDesktopWallpaper(t, home, secret)
	uid := 4242
	if os.Geteuid() == uid {
		uid = 4243
	}
	greeterWritePasswd(t, root, "alice:x:"+strconv.Itoa(uid)+":"+strconv.Itoa(uid)+"::"+home+":/bin/zsh\n")
	greeterRememberForTest(t, root, "alice")

	if code := torenGreeter([]string{"wallpaper", "follow"}); code != exitOK {
		t.Fatalf("follow exited %d: %s", code, errOut)
	}
	if _, err := os.Stat(filepath.Join(root, greeterWallpaperState)); err == nil {
		t.Error("follow copied a root-only file into the world-readable greeter directory")
	}
}

func TestGreeterWallpaperFollowWithoutAnAccountLeavesTheShippedFallback(t *testing.T) {
	root, _, errOut := greeterMachine(t)
	if code := torenGreeter([]string{"wallpaper", "follow"}); code != exitOK {
		t.Fatalf("follow with no account exited %d: %s", code, errOut)
	}
	if _, err := os.Stat(filepath.Join(root, greeterWallpaperState)); err == nil {
		t.Error("follow without an account created a state file")
	}
}

func TestGreeterWallpaperSyncResolvesARelativeThumbnail(t *testing.T) {
	root, _, errOut := greeterMachine(t)
	home := t.TempDir()
	thumb := filepath.Join(home, ".cache", "frame.jpg")
	greeterImage(t, thumb)
	config := filepath.Join(home, ".config", "toren", "desktop", "config.json")
	if err := os.MkdirAll(filepath.Dir(config), 0o755); err != nil {
		t.Fatal(err)
	}
	body := `{"background":{"wallpaperPath":"clip.webm","thumbnailPath":".cache/frame.jpg"}}`
	if err := os.WriteFile(config, []byte(body), 0o644); err != nil {
		t.Fatal(err)
	}
	t.Setenv("TOREN_GREETER_SYNC_HOME", home)

	if code := torenGreeter([]string{"wallpaper", "sync"}); code != exitOK {
		t.Fatalf("sync of a relative thumbnail exited %d, want %d: %s", code, exitOK, errOut)
	}
	if !greeterImageFile(filepath.Join(root, greeterWallpaperFile)) {
		t.Error("the home-relative still was not copied into place")
	}
}
