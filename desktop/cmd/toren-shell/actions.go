package main

import (
	"fmt"
	"os"
	"os/exec"
	"path/filepath"
	"strconv"
	"strings"
	"sync"
	"syscall"
	"time"
)

// shellDir (ASURA_SHELL_DIR): the shell tree of a repo checkout, for a daemon
// talking to a Quickshell started from it. Empty on an installed box, where the
// tree is /usr/share/toren/shell.
var shellDir = os.Getenv("ASURA_SHELL_DIR")

// shellRoot is the tree the running shell was started on; its path is what
// `quickshell ipc -p` identifies the instance by.
func shellRoot() string {
	if shellDir != "" {
		return shellDir
	}
	return "/usr/share/toren/shell"
}

// desktopShellRoot is the shell-desktop tree: ASURA_DESKTOP_SHELL_DIR names a
// repo checkout, and an installed box uses the packaged tree. Like shellRoot,
// the path is what `quickshell ipc -p` identifies the instance by.
func desktopShellRoot() string {
	if dir := os.Getenv("ASURA_DESKTOP_SHELL_DIR"); dir != "" {
		return dir
	}
	return "/usr/share/toren/shell-desktop"
}

var frameBarMenuIDs = map[string]bool{
	"quick-settings": true,
	"theme":          true,
	"wallpaper":      true,
	"weather":        true,
	"notifications":  true,
}

func menuID(cmd string) (string, bool) {
	fields := strings.Fields(cmd)
	if len(fields) != 2 || fields[0] != "menu" {
		return "", false
	}
	id := fields[1]
	// Strip any "#page" suffix before checking the catalog; the full id
	// (including the suffix) is returned so QML receives the deep-link page.
	baseID := id
	if h := strings.IndexByte(id, '#'); h >= 0 {
		baseID = id[:h]
	}
	if !frameBarMenuIDs[baseID] {
		return "", false
	}
	return id, true
}

func validSessionID(id string) bool {
	if id == "" {
		return false
	}
	for _, r := range id {
		if (r < 'a' || r > 'z') &&
			(r < 'A' || r > 'Z') &&
			(r < '0' || r > '9') &&
			r != '_' && r != '.' && r != '-' {
			return false
		}
	}
	return true
}

// voxtypeRecord starts or stops dictation on the running Voxtype daemon (the
// Super+` tap). Voxtype is an optional AUR app (voxtype-bin); absent, this is a
// no-op and the voice surface stays a plain mic meter. `voxtype record` drives
// the user service in place (Voxtype's own hotkey is disabled so the shell owns
// Super+`). verb is "start" or "stop".
func voxtypeRecord(verb string) {
	if _, err := exec.LookPath("voxtype"); err != nil {
		return
	}
	// reap the short-lived record client in the background so it does not linger
	// as a zombie; voxtypeRecord fires once per tap (start on show, stop on hide).
	cmd := exec.Command("voxtype", "record", verb)
	if err := cmd.Start(); err != nil {
		return
	}
	go func() { _ = cmd.Wait() }()
}

// dictationReady reports whether a Super+` tap can actually dictate: Voxtype
// installed and its user service running. When it can't, the pill shows an
// "off" note instead of a listening wave that would capture nothing.
func dictationReady() bool {
	if _, err := exec.LookPath("voxtype"); err != nil {
		return false
	}
	return exec.Command("systemctl", "--user", "is-active", "--quiet", "voxtype.service").Run() == nil
}

func stateDir() string {
	if d := os.Getenv("XDG_STATE_HOME"); d != "" {
		return d
	}
	return filepath.Join(os.Getenv("HOME"), ".local", "state")
}

// ipcCallN invokes an IpcHandler function on the Quickshell instance started on
// path, which may have just been (re)started, so it retries briefly until the
// instance answers. Empty trailing args still go positionally.
func ipcCallN(path, target, fn string, args ...string) string {
	argv := append([]string{"ipc", "-p", path, "call", target, fn}, args...)
	var out []byte
	var err error
	for i := 0; i < 10; i++ {
		cmd := exec.Command("quickshell", argv...)
		cmd.Env = withWaylandDisplay(os.Environ())
		out, err = cmd.CombinedOutput()
		if err == nil {
			return "ok"
		}
		time.Sleep(150 * time.Millisecond)
	}
	msg := strings.TrimSpace(string(out))
	if msg == "" {
		msg = err.Error()
	}
	return "err quickshell ipc " + target + "." + fn + ": " + msg
}

// withWaylandDisplay names the compositor's display when the environment lacks
// it: Quickshell finds the instance an IPC call is for by the display it runs
// on, and the daemon can start before the session imported that variable.
func withWaylandDisplay(env []string) []string {
	for _, kv := range env {
		if strings.HasPrefix(kv, "WAYLAND_DISPLAY=") {
			return env
		}
	}
	socks, _ := filepath.Glob(filepath.Join(os.Getenv("XDG_RUNTIME_DIR"), "wayland-*"))
	for _, sock := range socks {
		if !strings.HasSuffix(sock, ".lock") {
			return append(env, "WAYLAND_DISPLAY="+filepath.Base(sock))
		}
	}
	return env
}

// shellIpc invokes a "shell" IpcHandler function on the running shell. A package
// var so tests can capture the emitted call in place of a live Quickshell.
var shellIpc = func(fn string, args ...string) string {
	return ipcCallN(shellRoot(), "shell", fn, args...)
}

// lockShellCall asks the desktop shell's lock IpcHandler for one verb ("activate"
// to lock, "locked" to read the state). A package var so tests can stand in for
// a live Quickshell; stdout is returned trimmed because the shell prints a
// boolean return as "true"/"false".
var lockShellCall = func(verb string) (string, error) {
	cmd := exec.Command("quickshell", "ipc", "-p", desktopShellRoot(), "call", "lock", verb)
	cmd.Env = withWaylandDisplay(os.Environ())
	out, err := cmd.Output()
	return strings.TrimSpace(string(out)), err
}

// lockShellAsk runs one lockShellCall under a timeout, so a wedged Quickshell
// cannot hang the lock verbs; ok is false on error or timeout.
func lockShellAsk(verb string, timeout time.Duration) (out string, ok bool) {
	type reply struct {
		out string
		err error
	}
	replies := make(chan reply, 1)
	go func() {
		o, err := lockShellCall(verb)
		replies <- reply{o, err}
	}()
	select {
	case r := <-replies:
		return r.out, r.err == nil
	case <-time.After(timeout):
		return "", false
	}
}

// shellLock asks the desktop shell to lock and confirms it took. The shell's
// WlSessionLock draws the lock itself; when Config.options.lock.useHyprlock is
// set, its activate spawns hyprlock instead, so a live hyprlock counts as
// locked too. False means the shell is not running (IPC failed) or the deadline
// passed with no lock, and the caller falls back to spawning hyprlock.
func shellLock(deadline time.Time) bool {
	if _, ok := lockShellAsk("activate", lockShellTimeout); !ok {
		return false
	}
	for {
		if lockProcessRunning() || torenLockRunning() {
			return true
		}
		if out, ok := lockShellAsk("locked", lockShellTimeout); ok && out == "true" {
			return true
		}
		remaining := time.Until(deadline)
		if remaining <= 0 {
			return false
		}
		time.Sleep(min(lockPoll, remaining))
	}
}

var (
	// lockSettle is how long a freshly started hyprlock gets to put its surface
	// up before the session counts as locked: hyprlock gives no readiness signal
	// and the compositor only holds the lock once the surface is mapped.
	lockSettle = 400 * time.Millisecond
	lockWait   = 3 * time.Second
	lockPoll   = 50 * time.Millisecond

	// lockShellTimeout bounds one shell IPC call: enough for a healthy instance
	// to answer, short enough that a dead one falls back promptly.
	lockShellTimeout = 500 * time.Millisecond

	lockRequestMu      sync.Mutex
	lockProcessRunning = hyprlockRunning
	lockStarter        = spawnLocker
	// torenLockRunning/torenLockStarter are the default locker: Toren Lock
	// (Toren-Linux/toren-lock, installed as /usr/bin/toren-lock). Package vars
	// so tests can stand in for them; unstubbed, a developer machine with
	// toren-lock installed would lock the real screen during tests.
	torenLockRunning = torenLockProcessRunning
	torenLockStarter = spawnTorenLock
)

// hyprlockRunning reports whether this user has a hyprlock process. hyprlock
// holds the compositor's session lock for exactly as long as it lives, so its
// presence is the lock state; there is no marker to trust or to go stale.
func hyprlockRunning() bool {
	ents, err := os.ReadDir("/proc")
	if err != nil {
		return false
	}
	for _, e := range ents {
		if _, err := strconv.Atoi(e.Name()); err != nil {
			continue
		}
		if procCommIs(e.Name(), "hyprlock") {
			if st, err := os.Stat("/proc/" + e.Name()); err == nil && ownedBy(st, os.Getuid()) {
				return true
			}
		}
	}
	return false
}

func ownedBy(info os.FileInfo, uid int) bool {
	st, ok := info.Sys().(*syscall.Stat_t)
	return ok && int(st.Uid) == uid
}

// torenLockProcessRunning reports whether this user has a Toren Lock process
// holding the session lock. Toren Lock runs Quickshell on its surface, so the
// marker is the surface path in the cmdline, not the process name.
func torenLockProcessRunning() bool {
	ents, err := os.ReadDir("/proc")
	if err != nil {
		return false
	}
	for _, e := range ents {
		if _, err := strconv.Atoi(e.Name()); err != nil {
			continue
		}
		b, err := os.ReadFile("/proc/" + e.Name() + "/cmdline")
		if err != nil || !strings.Contains(string(b), "toren-lock/shell.qml") {
			continue
		}
		if st, err := os.Stat("/proc/" + e.Name()); err == nil && ownedBy(st, os.Getuid()) {
			return true
		}
	}
	return false
}

// spawnTorenLock starts Toren Lock detached, so it survives a daemon restart
// (the lock must outlive whatever asked for it).
func spawnTorenLock() error {
	bin := os.Getenv("TOREN_LOCK_BIN")
	if bin == "" {
		found, err := exec.LookPath("toren-lock")
		if err != nil {
			return fmt.Errorf("toren-lock is not installed")
		}
		bin = found
	}
	cmd := exec.Command(bin)
	cmd.Env = withWaylandDisplay(os.Environ())
	cmd.SysProcAttr = &syscall.SysProcAttr{Setsid: true}
	if err := cmd.Start(); err != nil {
		return err
	}
	go func() { _ = cmd.Wait() }()
	return nil
}

// waitLocked polls running until the locker either holds the lock past the
// settle or the attempt's own deadline passes. Each locker in the chain gets
// a fresh lockWait budget: the deadline that bounds the whole request is the
// caller's, but a locker that crashed instantly must not starve the next one.
func waitLocked(running func() bool, name string) error {
	deadline := time.Now().Add(lockWait)
	for {
		if running() {
			time.Sleep(lockSettle)
			if running() {
				return nil
			}
			return fmt.Errorf("%s exited right after starting", name)
		}
		remaining := time.Until(deadline)
		if remaining <= 0 {
			return fmt.Errorf("%s did not start before the deadline", name)
		}
		time.Sleep(min(lockPoll, remaining))
	}
}

// lockSession locks the screen with Toren Lock, the default locker.
func lockSession() string {
	if err := ensureSessionLocked(time.Now().Add(lockWait)); err != nil {
		return "err lock: " + err.Error()
	}
	return "ok"
}

// ensureSessionLocked serializes launch-to-locked. The process-local mutex keeps
// two requests (a keybind and logind's Lock signal, say) from starting two
// lockers; a second locker would be refused by the compositor anyway.
//
// Toren Lock is the default locker and is tried first. When it is not
// installed, crashes instantly, or never takes the lock, the desktop shell's
// own WlSessionLock is asked next; hyprlock is the last resort for a machine
// with neither. A failed attempt never fails the request while a later locker
// is still untried. The deadline bounds the first attempt's start; each
// attempt then gets its own lockWait budget in waitLocked/shellLock.
func ensureSessionLocked(deadline time.Time) error {
	lockRequestMu.Lock()
	defer lockRequestMu.Unlock()

	if lockProcessRunning() || torenLockRunning() {
		return nil
	}
	if !deadline.After(time.Now()) {
		return fmt.Errorf("lock deadline already expired")
	}
	if err := torenLockStarter(); err == nil {
		if err := waitLocked(torenLockRunning, "toren-lock"); err == nil {
			return nil
		}
	}
	if shellLock(time.Now().Add(lockWait)) {
		return nil
	}
	if err := lockStarter(); err != nil {
		return err
	}
	return waitLocked(lockProcessRunning, "hyprlock")
}

// spawnLocker starts hyprlock detached, so it survives a daemon restart (the
// lock must outlive whatever asked for it), on the materialised config when
// there is one and the packaged one otherwise.
func spawnLocker() error {
	bin, err := exec.LookPath("hyprlock")
	if err != nil {
		return fmt.Errorf("hyprlock is not installed")
	}
	argv := []string{}
	home, _ := os.UserHomeDir()
	for _, conf := range []string{
		filepath.Join(home, ".config", "toren", "hyprland", "hyprlock.conf"),
		"/usr/share/toren/hyprland/hyprlock.conf",
	} {
		if _, err := os.Stat(conf); err == nil {
			argv = []string{"-c", conf}
			break
		}
	}
	cmd := exec.Command(bin, argv...)
	cmd.SysProcAttr = &syscall.SysProcAttr{Setsid: true}
	if err := cmd.Start(); err != nil {
		return err
	}
	go func() { _ = cmd.Wait() }()
	return nil
}
