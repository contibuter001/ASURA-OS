package overlay

import (
	"os"
	"path/filepath"
	"syscall"
	"testing"
)

// `sudo toren update` writes revisions into the user's state directory; they
// must end up the user's, or the user's own update cannot remove them.
func TestRevisionsMadeAsRootGoToTheStateOwner(t *testing.T) {
	if os.Geteuid() != 0 {
		t.Skip("needs root to chown")
	}
	const uid, gid = 1000, 1000
	base := t.TempDir()
	state := filepath.Join(t.TempDir(), "state")
	if err := os.MkdirAll(filepath.Join(base, "hyprland"), 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(base, "hyprland", "misc.conf"), []byte("x"), 0o644); err != nil {
		t.Fatal(err)
	}
	if err := os.MkdirAll(state, 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.Chown(state, uid, gid); err != nil {
		t.Fatal(err)
	}
	revision, err := recordRevision(Paths{Base: base, State: state})
	if err != nil {
		t.Fatal(err)
	}
	for _, p := range []string{
		filepath.Join(state, revisionsDir),
		revision.Preserved,
		filepath.Join(revision.Preserved, "hyprland", "misc.conf"),
		filepath.Join(state, revisionFile),
	} {
		info, err := os.Lstat(p)
		if err != nil {
			t.Fatal(err)
		}
		if st := info.Sys().(*syscall.Stat_t); st.Uid != uid {
			t.Errorf("%s is owned by %d, want the state owner %d", p, st.Uid, uid)
		}
	}
}

// A root update materializes ~/.config/toren as root. The session writes its
// compositor files there at login, so the tree has to be the user's again by
// the time the update finishes — the whole tree, not only the state directory.
func TestConfigMaterializedAsRootGoesToTheHomeOwner(t *testing.T) {
	if os.Geteuid() != 0 {
		t.Skip("needs root to chown")
	}
	const uid, gid = 1000, 1000
	home := t.TempDir()
	if err := os.Chown(home, uid, gid); err != nil {
		t.Fatal(err)
	}
	base := t.TempDir()
	if err := os.MkdirAll(filepath.Join(base, "hyprland"), 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(base, "hyprland", "misc.lua"), []byte("x"), 0o644); err != nil {
		t.Fatal(err)
	}
	paths := Paths{
		Home:   home,
		Base:   base,
		Config: filepath.Join(home, ".config", "toren"),
		State:  filepath.Join(home, ".local", "state", "toren"),
	}
	if err := os.MkdirAll(paths.Config, 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.MkdirAll(paths.State, 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(paths.Config, "old.conf"), []byte("old"), 0o644); err != nil {
		t.Fatal(err)
	}
	if err := Materialize(paths); err != nil {
		t.Fatal(err)
	}
	if err := HandToOwner(paths); err != nil {
		t.Fatal(err)
	}
	for _, p := range []string{
		paths.Config,
		filepath.Join(paths.Config, "old.conf"),
		filepath.Join(paths.Config, "hyprland", "misc.lua"),
		paths.State,
	} {
		info, err := os.Lstat(p)
		if err != nil {
			t.Fatal(err)
		}
		if st := info.Sys().(*syscall.Stat_t); st.Uid != uid {
			t.Errorf("%s is owned by %d, want the home owner %d", p, st.Uid, uid)
		}
	}
}

// The owner is read from the home directory, so a root update does not need
// SUDO_UID in its environment to know whose overlay it just wrote.
func TestHomeOwnerIsTheHomeDirectoryOwner(t *testing.T) {
	home := t.TempDir()
	uid, gid, ok := homeOwner(Paths{Home: home})
	if !ok {
		t.Fatal("no owner found for an existing home directory")
	}
	if uid != os.Getuid() || gid != os.Getgid() {
		t.Errorf("owner %d:%d, want %d:%d", uid, gid, os.Getuid(), os.Getgid())
	}
	if _, _, ok := homeOwner(Paths{}); ok && os.Getenv("SUDO_UID") == "" {
		t.Error("found an owner with no home, no state and no SUDO_UID")
	}
}

// The walk has to reach every file, not just the roots: a single root-owned
// file inside a directory the user can write is enough to break the session's
// login-time writes. This checks the set without being root, by recording the
// chown calls the walk makes.
func TestHandToOwnerWalksTheWholeOverlay(t *testing.T) {
	home := t.TempDir()
	paths := Paths{
		Home:   home,
		Config: filepath.Join(home, ".config", "toren"),
		State:  filepath.Join(home, ".local", "state", "toren"),
	}
	inside := []string{
		"hyprland/shell.conf",
		"hyprland/user.conf",
		"desktop/theme.json",
		"user_edits/hyprland/misc.conf",
	}
	mkfile := func(p string) {
		t.Helper()
		if err := os.MkdirAll(filepath.Dir(p), 0o755); err != nil {
			t.Fatal(err)
		}
		if err := os.WriteFile(p, []byte("x"), 0o644); err != nil {
			t.Fatal(err)
		}
	}
	for _, rel := range inside {
		mkfile(filepath.Join(paths.Config, rel))
	}
	mkfile(filepath.Join(paths.State, "revisions/one/preserved.tar.gz"))

	info, err := os.Stat(home)
	if err != nil {
		t.Fatal(err)
	}
	st := info.Sys().(*syscall.Stat_t)
	wantUID, wantGID := int(st.Uid), int(st.Gid)

	got := map[string]bool{}
	chown := func(p string, uid, gid int) error {
		if uid != wantUID || gid != wantGID {
			t.Errorf("%s handed to %d:%d, want the home owner %d:%d", p, uid, gid, wantUID, wantGID)
		}
		got[p] = true
		return nil
	}
	if err := handToOwner(paths, true, chown); err != nil {
		t.Fatal(err)
	}
	for _, root := range []string{paths.Config, paths.State, filepath.Join(paths.Config, "hyprland")} {
		if !got[root] {
			t.Errorf("%s was not handed over", root)
		}
	}
	for _, rel := range inside {
		if p := filepath.Join(paths.Config, rel); !got[p] {
			t.Errorf("%s was not handed over", p)
		}
	}
	if p := filepath.Join(paths.State, "revisions/one/preserved.tar.gz"); !got[p] {
		t.Errorf("%s was not handed over", p)
	}
}

// A state handoff also covers the revision being written, which lives outside
// the state directory until it is put in place.
func TestStateHandoffCoversThePreservedRevision(t *testing.T) {
	state := filepath.Join(t.TempDir(), "state")
	preserved := filepath.Join(t.TempDir(), "preserved.tar.gz")
	for _, d := range []string{state, preserved} {
		if err := os.MkdirAll(d, 0o755); err != nil {
			t.Fatal(err)
		}
	}
	got := map[string]bool{}
	chown := func(p string, _, _ int) error { got[p] = true; return nil }
	if err := giveToStateOwnerWith(Paths{State: state}, true, chown, preserved); err != nil {
		t.Fatal(err)
	}
	for _, p := range []string{state, preserved} {
		if !got[p] {
			t.Errorf("%s was not handed over", p)
		}
	}
}

// Nothing is chowned when the update is not running as root: the files are
// already the user's, and chown would fail.
func TestHandToOwnerDoesNothingWithoutRoot(t *testing.T) {
	paths := Paths{Home: t.TempDir(), Config: t.TempDir(), State: t.TempDir()}
	called := false
	chown := func(string, int, int) error { called = true; return nil }
	if err := handToOwner(paths, false, chown); err != nil {
		t.Fatal(err)
	}
	if called {
		t.Error("a non-root update tried to chown")
	}
}

// A root update that finds no state directory creates one as root. It must
// hand the directory itself to the invoking user: the user's services write
// their logs under it, and a root-owned directory made the desktop fail to
// start until it was chowned by hand.
func TestStateCreatedByRootGoesToTheSudoUser(t *testing.T) {
	if os.Geteuid() != 0 {
		t.Skip("needs root to chown")
	}
	const uid, gid = 1000, 1000
	t.Setenv("SUDO_UID", "1000")
	t.Setenv("SUDO_GID", "1000")
	base := t.TempDir()
	state := filepath.Join(t.TempDir(), "state")
	if err := os.MkdirAll(filepath.Join(base, "hyprland"), 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(base, "hyprland", "misc.conf"), []byte("x"), 0o644); err != nil {
		t.Fatal(err)
	}
	revision, err := recordRevision(Paths{Base: base, State: state})
	if err != nil {
		t.Fatal(err)
	}
	for _, p := range []string{
		state,
		filepath.Join(state, revisionsDir),
		revision.Preserved,
		filepath.Join(state, revisionFile),
	} {
		info, err := os.Lstat(p)
		if err != nil {
			t.Fatal(err)
		}
		if st := info.Sys().(*syscall.Stat_t); st.Uid != uid {
			t.Errorf("%s is owned by %d, want the sudo user %d", p, st.Uid, uid)
		}
	}
}
