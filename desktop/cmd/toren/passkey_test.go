package main

import (
	"os"
	"path/filepath"
	"strings"
	"testing"
)

// passkeyFixture points every passkey seam at a temp directory: a home with
// no keys, PAM files for sudo, polkit and greetd, an installed pam_u2f, and a
// privileged runner that copies and removes files without sudo.
func passkeyFixture(t *testing.T) (home, etc string) {
	t.Helper()
	dir := t.TempDir()
	home = filepath.Join(dir, "home")
	etc = filepath.Join(dir, "pam.d")
	if err := os.MkdirAll(home, 0755); err != nil {
		t.Fatal(err)
	}
	if err := os.MkdirAll(etc, 0755); err != nil {
		t.Fatal(err)
	}
	pam := "#%PAM-1.0\nauth include system-auth\naccount include system-auth\n"
	for _, n := range []string{"sudo", "polkit-1", "greetd"} {
		if err := os.WriteFile(filepath.Join(etc, n), []byte(pam), 0644); err != nil {
			t.Fatal(err)
		}
	}

	saved := []any{passkeyPamSudo, passkeyPamPolkit, passkeyPamGreetd, passkeyPrivileged, passkeyInstalled, passkeyInstall, passkeyRegister, passkeyHome, passkeyUser}
	t.Cleanup(func() {
		passkeyPamSudo = saved[0].(string)
		passkeyPamPolkit = saved[1].(string)
		passkeyPamGreetd = saved[2].(string)
		passkeyPrivileged = saved[3].(func(...string) error)
		passkeyInstalled = saved[4].(func() bool)
		passkeyInstall = saved[5].(func() error)
		passkeyRegister = saved[6].(func(...string) (string, error))
		passkeyHome = saved[7].(func() (string, error))
		passkeyUser = saved[8].(func() string)
	})
	passkeyPamSudo = filepath.Join(etc, "sudo")
	passkeyPamPolkit = filepath.Join(etc, "polkit-1")
	passkeyPamGreetd = filepath.Join(etc, "greetd")
	passkeyPrivileged = func(args ...string) error {
		switch args[0] {
		case "cp":
			data, err := os.ReadFile(args[1])
			if err != nil {
				return err
			}
			return os.WriteFile(args[2], data, 0644)
		case "rm":
			for _, a := range args[1:] {
				if a != "-f" {
					_ = os.Remove(a)
				}
			}
		}
		return nil
	}
	passkeyInstalled = func() bool { return true }
	passkeyInstall = func() error { return nil }
	passkeyHome = func() (string, error) { return home, nil }
	passkeyUser = func() string { return "alice" }
	return home, etc
}

func TestParseAndWritePasskeysKeepOtherUsers(t *testing.T) {
	content := "bob:BOBKEY,pub,es256,+presence\nalice:AAA,p,es256,+presence:BBB,p,es256,+presence\n"
	if got := parsePasskeys(content, "alice"); len(got) != 2 || !strings.HasPrefix(got[1], "BBB") {
		t.Fatalf("parsePasskeys(alice) = %v", got)
	}
	if got := parsePasskeys(content, "carol"); got != nil {
		t.Fatalf("parsePasskeys(carol) = %v, want none", got)
	}
	out := writePasskeys(content, "alice", []string{"AAA,p,es256,+presence"})
	if !strings.Contains(out, "bob:BOBKEY") || strings.Contains(out, "BBB") {
		t.Fatalf("writePasskeys kept the wrong lines:\n%s", out)
	}
	if out := writePasskeys(content, "alice", nil); strings.Contains(out, "alice") || !strings.Contains(out, "bob:") {
		t.Fatalf("removing alice's last key dropped the wrong line:\n%s", out)
	}
	if out := writePasskeys("", "alice", []string{"K"}); out != "alice:K\n" {
		t.Fatalf("first key = %q", out)
	}
}

func TestPasskeyAddRecordsKeyAndEnablesSudoAndPolkitOnly(t *testing.T) {
	home, etc := passkeyFixture(t)
	passkeyRegister = func(args ...string) (string, error) {
		if len(args) != 1 || args[0] != "-n" {
			t.Fatalf("pamu2fcfg args = %v, want -n", args)
		}
		return ":HANDLE1234567890,pubkey,es256,+presence", nil
	}
	if code := torenPasskey([]string{"add"}); code != exitOK {
		t.Fatalf("add exit = %d", code)
	}
	keys := filepath.Join(home, ".config", "Yubico", "u2f_keys")
	data, err := os.ReadFile(keys)
	if err != nil {
		t.Fatal(err)
	}
	if string(data) != "alice:HANDLE1234567890,pubkey,es256,+presence\n" {
		t.Fatalf("u2f_keys = %q", data)
	}
	if fi, _ := os.Stat(keys); fi.Mode().Perm() != 0600 {
		t.Fatalf("u2f_keys mode = %v, want 0600", fi.Mode().Perm())
	}
	for _, n := range []string{"sudo", "polkit-1"} {
		b, _ := os.ReadFile(filepath.Join(etc, n))
		s := string(b)
		if !strings.Contains(s, passkeyBlockLine) {
			t.Fatalf("%s has no pam_u2f line:\n%s", n, s)
		}
		if strings.Index(s, passkeyBlockLine) > strings.Index(s, "auth include system-auth") {
			t.Fatalf("%s: the key line must come before the password line:\n%s", n, s)
		}
	}
	if b, _ := os.ReadFile(filepath.Join(etc, "greetd")); strings.Contains(string(b), "pam_u2f") {
		t.Fatal("the login screen must stay password-only unless --login is given")
	}
	st := currentPasskeyState()
	if !st.Lock || !st.Sudo || !st.Polkit || st.Login || len(st.Keys) != 1 {
		t.Fatalf("state = %+v", st)
	}

	// The same key again is not added twice.
	if code := torenPasskey([]string{"add"}); code != exitOK {
		t.Fatalf("second add exit = %d", code)
	}
	if b, _ := os.ReadFile(keys); strings.Count(string(b), "HANDLE") != 1 {
		t.Fatalf("duplicate key recorded: %q", b)
	}
}

func TestPasskeyLoginIsOptInAndDisableRestoresBytes(t *testing.T) {
	home, etc := passkeyFixture(t)
	orig, _ := os.ReadFile(filepath.Join(etc, "greetd"))
	keys := filepath.Join(home, ".config", "Yubico", "u2f_keys")
	if err := savePasskeys(keys, "alice:K1,p,es256,+presence\n"); err != nil {
		t.Fatal(err)
	}
	if code := torenPasskey([]string{"enable", "--login"}); code != exitOK {
		t.Fatalf("enable --login exit = %d", code)
	}
	if !currentPasskeyState().Login {
		t.Fatal("enable --login did not add the key to the login screen")
	}
	if code := torenPasskey([]string{"disable", "--login"}); code != exitOK {
		t.Fatalf("disable --login exit = %d", code)
	}
	st := currentPasskeyState()
	if st.Login || !st.Sudo {
		t.Fatalf("disable --login must only touch the login screen: %+v", st)
	}
	if code := torenPasskey([]string{"disable"}); code != exitOK {
		t.Fatalf("disable exit = %d", code)
	}
	for _, n := range []string{"sudo", "polkit-1", "greetd"} {
		b, _ := os.ReadFile(filepath.Join(etc, n))
		if string(b) != string(orig) {
			t.Fatalf("%s not restored byte for byte:\n%s", n, b)
		}
		if _, err := os.Stat(filepath.Join(etc, n) + ".toren-passkey-bak"); !os.IsNotExist(err) {
			t.Fatalf("%s backup left behind", n)
		}
	}
	if currentPasskeyState().Lock {
		t.Fatal("disable must switch the lock screen off too")
	}
}

func TestPasskeyEnableRefusesWithoutAKey(t *testing.T) {
	_, etc := passkeyFixture(t)
	if code := torenPasskey([]string{"enable"}); code != exitFail {
		t.Fatalf("enable with no key exit = %d, want exitFail", code)
	}
	if b, _ := os.ReadFile(filepath.Join(etc, "sudo")); strings.Contains(string(b), "pam_u2f") {
		t.Fatal("PAM changed with no key enrolled")
	}
}

func TestPasskeyRemove(t *testing.T) {
	home, _ := passkeyFixture(t)
	keys := filepath.Join(home, ".config", "Yubico", "u2f_keys")
	if err := savePasskeys(keys, "bob:B\nalice:K1:K2:K3\n"); err != nil {
		t.Fatal(err)
	}
	if code := torenPasskey([]string{"remove", "2"}); code != exitOK {
		t.Fatalf("remove 2 exit = %d", code)
	}
	if b, _ := os.ReadFile(keys); string(b) != "bob:B\nalice:K1:K3\n" {
		t.Fatalf("after remove 2: %q", b)
	}
	if code := torenPasskey([]string{"remove", "9"}); code != exitUsage {
		t.Fatalf("remove 9 exit = %d, want exitUsage", code)
	}
	if code := torenPasskey([]string{"remove", "all"}); code != exitOK {
		t.Fatalf("remove all exit = %d", code)
	}
	if b, _ := os.ReadFile(keys); string(b) != "bob:B\n" {
		t.Fatalf("remove all must keep other users' keys: %q", b)
	}
}

func TestFingerprintAndPasskeyBlocksCoexist(t *testing.T) {
	orig := "#%PAM-1.0\nauth include system-auth\n"
	both := passkeyPamBlock().inject(injectPamBlock(orig))
	if !strings.Contains(both, fprintBlockLine) || !strings.Contains(both, passkeyBlockLine) {
		t.Fatalf("missing a block:\n%s", both)
	}
	if got := removePamBlock(passkeyPamBlock().remove(both)); got != orig {
		t.Fatalf("removing both blocks = %q, want %q", got, orig)
	}
}
