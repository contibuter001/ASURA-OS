package main

import (
	"bytes"
	"encoding/json"
	"fmt"
	"os"
	"os/exec"
	"os/user"
	"path/filepath"
	"strconv"
	"strings"
)

// Passkey (FIDO2 / U2F security key) sign-in for Toren OS:
//   toren passkey [status | list | add | remove <n|all> | enable | disable]
//
// A key is a YubiKey, SoloKey, Nitrokey, Titan or any other FIDO2 security
// key. pam_u2f checks it; pamu2fcfg records it.
//
// Rules & safety invariants, the same as fingerprint sign-in:
//   - Off by default. Nothing in PAM changes until a key is added.
//   - The password always keeps working: the block only adds
//     "auth sufficient pam_u2f.so ... nouserok" above the password line, and
//     nouserok makes the module step aside for users with no key.
//   - Every change is a marked block, backed up first and restored byte for
//     byte when the last key is removed or on disable.
//   - sudo and polkit (admin prompts) by default. The lock screens use their
//     own PAM file and follow the same switch (see passkeyState.Lock). The login screen
//     (greetd) is opt-in with --login, because a key there replaces the
//     password that unlocks the login keyring.
//   - Keys are stored per user in ~/.config/Yubico/u2f_keys (0600), the
//     file pam_u2f reads by default.

var (
	passkeyPamSudo    = "/etc/pam.d/sudo"
	passkeyPamPolkit  = "/etc/pam.d/polkit-1"
	passkeyPamGreetd  = "/etc/pam.d/greetd"
	passkeyModule     = "/usr/lib/security/pam_u2f.so"
	passkeyPrivileged = runPrivileged
	passkeyInstalled  = func() bool {
		if _, err := os.Stat(passkeyModule); err != nil {
			return false
		}
		_, err := exec.LookPath("pamu2fcfg")
		return err == nil
	}
	passkeyInstall = func() error { return passkeyPrivileged("xbps-install", "-Sy", "pam-u2f") }
	// passkeyRegister runs pamu2fcfg, which waits for a touch on the key and
	// prints the new credential. The touch and PIN prompts stay on the terminal.
	passkeyRegister = func(args ...string) (string, error) {
		cmd := exec.Command("pamu2fcfg", args...)
		var out bytes.Buffer
		cmd.Stdin, cmd.Stdout, cmd.Stderr = os.Stdin, &out, os.Stderr
		err := cmd.Run()
		return strings.TrimSpace(out.String()), err
	}
	passkeyHome = os.UserHomeDir
	passkeyUser = func() string {
		if u, err := user.Current(); err == nil && u.Username != "" {
			return u.Username
		}
		if v := os.Getenv("USER"); v != "" {
			return v
		}
		return os.Getenv("LOGNAME")
	}
)

const (
	passkeyBlockBegin = "# BEGIN TOREN PASSKEY"
	passkeyBlockLine  = "auth sufficient pam_u2f.so cue nouserok"
	passkeyBlockEnd   = "# END TOREN PASSKEY"
)

const passkeyUsage = `Usage: toren passkey [status | list | add | remove <n|all> | enable | disable] [--login]

Sign in with a security key (YubiKey, SoloKey, Nitrokey or any FIDO2 key).
Your password always keeps working.

  status     show the keys you have and where they are accepted (--json for scripts)
  list       number the keys you have added
  add        record a new key: plug it in and touch it when it blinks
  remove N   forget key N (from list); "remove all" forgets every key
  enable     accept your keys for sudo and admin prompts (on after the first add)
  disable    stop accepting keys anywhere and restore PAM byte for byte

  --login    with add or enable: also accept the key on the login screen
             with disable: stop accepting it on the login screen only

Once enabled, the lock screen accepts your keys too.
`

func init() {
	register("passkey", "sign in with a FIDO2 security key (sudo, admin prompts, lock and login)", torenPasskey)
}

func passkeyPamBlock() pamBlock {
	return pamBlock{
		begin:        passkeyBlockBegin,
		end:          passkeyBlockEnd,
		lines:        []string{passkeyBlockLine},
		backupSuffix: ".toren-passkey-bak",
		privileged:   passkeyPrivileged,
	}
}

// passkeyTargets are the PAM files a key is accepted in by default.
func passkeyTargets() []string { return []string{passkeyPamSudo, passkeyPamPolkit} }

func torenPasskey(args []string) int {
	login, jsonOut := false, false
	var rest []string
	for _, a := range args {
		switch a {
		case "--login":
			login = true
		case "--json":
			jsonOut = true
		default:
			rest = append(rest, a)
		}
	}
	verb := "status"
	if len(rest) > 0 {
		verb, rest = rest[0], rest[1:]
	}
	switch verb {
	case "status":
		return runPasskeyStatus(jsonOut)
	case "list":
		return runPasskeyList()
	case "add":
		return runPasskeyAdd(login)
	case "remove", "rm":
		return runPasskeyRemove(rest)
	case "enable":
		return runPasskeyEnable(login)
	case "disable":
		return runPasskeyDisable(login)
	case "-h", "--help", "help":
		fmt.Print(passkeyUsage)
		return exitOK
	default:
		fmt.Fprintf(os.Stderr, "toren passkey: unknown verb %q\n\n%s", verb, passkeyUsage)
		return exitUsage
	}
}

// passkeyFile is the key file pam_u2f reads for this user.
func passkeyFile() (string, error) {
	home, err := passkeyHome()
	if err != nil || home == "" {
		return "", fmt.Errorf("cannot find your home directory")
	}
	return filepath.Join(home, ".config", "Yubico", "u2f_keys"), nil
}

// parsePasskeys returns the credentials recorded for name in a u2f_keys file.
// The format is one line per user: "name:cred[:cred...]".
func parsePasskeys(content, name string) []string {
	for _, line := range strings.Split(content, "\n") {
		line = strings.TrimSpace(line)
		if line == "" || strings.HasPrefix(line, "#") {
			continue
		}
		parts := strings.Split(line, ":")
		if parts[0] != name {
			continue
		}
		var creds []string
		for _, c := range parts[1:] {
			if c = strings.TrimSpace(c); c != "" {
				creds = append(creds, c)
			}
		}
		return creds
	}
	return nil
}

// writePasskeys replaces name's line in content with creds (dropping it when
// creds is empty) and keeps every other user's line as it was.
func writePasskeys(content, name string, creds []string) string {
	var out []string
	done := false
	for _, line := range strings.Split(strings.TrimRight(content, "\n"), "\n") {
		trimmed := strings.TrimSpace(line)
		if trimmed == "" {
			continue
		}
		if strings.Split(trimmed, ":")[0] == name && !strings.HasPrefix(trimmed, "#") {
			if !done && len(creds) > 0 {
				out = append(out, name+":"+strings.Join(creds, ":"))
			}
			done = true
			continue
		}
		out = append(out, line)
	}
	if !done && len(creds) > 0 {
		out = append(out, name+":"+strings.Join(creds, ":"))
	}
	if len(out) == 0 {
		return ""
	}
	return strings.Join(out, "\n") + "\n"
}

func readPasskeys() (path string, content string, creds []string, err error) {
	path, err = passkeyFile()
	if err != nil {
		return "", "", nil, err
	}
	data, rerr := os.ReadFile(path)
	if rerr != nil && !os.IsNotExist(rerr) {
		return path, "", nil, rerr
	}
	content = string(data)
	return path, content, parsePasskeys(content, passkeyUser()), nil
}

func savePasskeys(path, content string) error {
	if content == "" {
		if err := os.Remove(path); err != nil && !os.IsNotExist(err) {
			return err
		}
		return nil
	}
	if err := os.MkdirAll(filepath.Dir(path), 0700); err != nil {
		return err
	}
	tmp := path + ".tmp"
	if err := os.WriteFile(tmp, []byte(content), 0600); err != nil {
		return err
	}
	return os.Rename(tmp, path)
}

// passkeyLabel is a short, stable name for a credential: the start of its
// key handle, which is what the key itself uses to recognise it.
func passkeyLabel(cred string) string {
	h := strings.SplitN(cred, ",", 2)[0]
	if len(h) > 12 {
		h = h[:12]
	}
	return h
}

type passkeyState struct {
	Installed bool     `json:"installed"`
	Keys      []string `json:"keys"`
	Sudo      bool     `json:"sudo"`
	Polkit    bool     `json:"polkit"`
	Login     bool     `json:"login"`
	Lock      bool     `json:"lock"`
}

func currentPasskeyState() passkeyState {
	b := passkeyPamBlock()
	_, _, creds, _ := readPasskeys()
	labels := make([]string, 0, len(creds))
	for _, c := range creds {
		labels = append(labels, passkeyLabel(c))
	}
	st := passkeyState{
		Installed: passkeyInstalled(),
		Keys:      labels,
		Sudo:      b.present(passkeyPamSudo),
		Polkit:    b.present(passkeyPamPolkit),
		Login:     b.present(passkeyPamGreetd),
	}
	// The lock screens use their own PAM file. They accept a key when this
	// user has one and passkey sign-in is switched on (the sudo or polkit
	// block is there), so disable turns the lock off too.
	st.Lock = st.Installed && len(creds) > 0 && (st.Sudo || st.Polkit)
	return st
}

func runPasskeyStatus(jsonOut bool) int {
	st := currentPasskeyState()
	if jsonOut {
		enc := json.NewEncoder(os.Stdout)
		_ = enc.Encode(st)
		return exitOK
	}
	yes := func(b bool) string {
		if b {
			return "yes"
		}
		return "no"
	}
	fmt.Println("Passkey sign-in")
	fmt.Println()
	fmt.Printf("  pam-u2f       %s\n", map[bool]string{true: "installed", false: "not installed (toren passkey add installs it)"}[st.Installed])
	fmt.Printf("  keys          %d\n", len(st.Keys))
	fmt.Printf("  lock screen   %s\n", yes(st.Lock))
	fmt.Printf("  sudo          %s\n", yes(st.Sudo))
	fmt.Printf("  admin prompts %s\n", yes(st.Polkit))
	fmt.Printf("  login screen  %s\n", yes(st.Login))
	if len(st.Keys) == 0 {
		fmt.Println()
		fmt.Println("  Plug in a security key and run 'toren passkey add'.")
	} else if (st.Sudo || st.Polkit || st.Login) && !st.Installed {
		fmt.Println()
		fmt.Println("  WARNING: PAM asks for a key but pam_u2f is missing. Run 'toren passkey disable'.")
	}
	return exitOK
}

func runPasskeyList() int {
	_, _, creds, err := readPasskeys()
	if err != nil {
		fmt.Fprintf(os.Stderr, "toren passkey list: %v\n", err)
		return exitFail
	}
	if len(creds) == 0 {
		fmt.Println("No security keys added. Run 'toren passkey add'.")
		return exitOK
	}
	for i, c := range creds {
		fmt.Printf("  %d  key %s\n", i+1, passkeyLabel(c))
	}
	return exitOK
}

func applyPasskeyPam(targets []string) error {
	b := passkeyPamBlock()
	for _, t := range targets {
		if err := b.apply(t); err != nil {
			return fmt.Errorf("configuring %s: %w", t, err)
		}
	}
	return nil
}

func revertPasskeyPam(targets []string) error {
	b := passkeyPamBlock()
	for _, t := range targets {
		if err := b.revert(t); err != nil {
			return fmt.Errorf("restoring %s: %w", t, err)
		}
	}
	return nil
}

func runPasskeyAdd(login bool) int {
	if !passkeyInstalled() {
		fmt.Println("installing pam-u2f...")
		if err := passkeyInstall(); err != nil {
			fmt.Fprintf(os.Stderr, "toren passkey add: installing pam-u2f: %v\n", err)
			return exitFail
		}
	}
	path, content, creds, err := readPasskeys()
	if err != nil {
		fmt.Fprintf(os.Stderr, "toren passkey add: %v\n", err)
		return exitFail
	}

	fmt.Println("Plug in your security key. When it blinks, touch it.")
	// -n prints the credential without the user name, so it can be appended.
	out, err := passkeyRegister("-n")
	if err != nil || out == "" {
		if err == nil {
			err = fmt.Errorf("the key returned nothing")
		}
		fmt.Fprintf(os.Stderr, "toren passkey add: no key was recorded: %v\n", err)
		return exitFail
	}
	var added []string
	for _, c := range strings.Split(strings.Trim(out, ":"), ":") {
		if c = strings.TrimSpace(c); c != "" {
			added = append(added, c)
		}
	}
	for _, c := range added {
		for _, old := range creds {
			if passkeyLabel(old) == passkeyLabel(c) {
				fmt.Println("That key is already added.")
				return exitOK
			}
		}
	}
	creds = append(creds, added...)
	if err := savePasskeys(path, writePasskeys(content, passkeyUser(), creds)); err != nil {
		fmt.Fprintf(os.Stderr, "toren passkey add: saving %s: %v\n", path, err)
		return exitFail
	}
	fmt.Printf("Key %s added (%d in total).\n", passkeyLabel(added[0]), len(creds))
	return runPasskeyEnable(login)
}

func runPasskeyRemove(args []string) int {
	if len(args) != 1 {
		fmt.Fprintf(os.Stderr, "toren passkey remove: name a key number from 'toren passkey list', or all\n")
		return exitUsage
	}
	path, content, creds, err := readPasskeys()
	if err != nil {
		fmt.Fprintf(os.Stderr, "toren passkey remove: %v\n", err)
		return exitFail
	}
	if len(creds) == 0 {
		fmt.Println("No security keys to remove.")
		return exitOK
	}
	if args[0] == "all" {
		creds = nil
	} else {
		n, err := strconv.Atoi(args[0])
		if err != nil || n < 1 || n > len(creds) {
			fmt.Fprintf(os.Stderr, "toren passkey remove: there is no key %q (you have %d)\n", args[0], len(creds))
			return exitUsage
		}
		creds = append(creds[:n-1:n-1], creds[n:]...)
	}
	if err := savePasskeys(path, writePasskeys(content, passkeyUser(), creds)); err != nil {
		fmt.Fprintf(os.Stderr, "toren passkey remove: saving %s: %v\n", path, err)
		return exitFail
	}
	if len(creds) > 0 {
		fmt.Printf("Key removed. %d left.\n", len(creds))
		return exitOK
	}
	fmt.Println("All keys removed.")
	// No key left for this user: other users may still use theirs, so PAM
	// stays as it is unless no one on the machine has a key. nouserok keeps
	// it harmless either way; disable restores it fully.
	fmt.Println("Run 'toren passkey disable' to take the key step out of PAM as well.")
	return exitOK
}

func runPasskeyEnable(login bool) int {
	_, _, creds, err := readPasskeys()
	if err != nil {
		fmt.Fprintf(os.Stderr, "toren passkey enable: %v\n", err)
		return exitFail
	}
	if len(creds) == 0 {
		fmt.Fprintln(os.Stderr, "toren passkey enable: add a key first with 'toren passkey add'")
		return exitFail
	}
	if !passkeyInstalled() {
		fmt.Fprintln(os.Stderr, "toren passkey enable: pam-u2f is not installed; 'toren passkey add' installs it")
		return exitFail
	}
	targets := passkeyTargets()
	if login {
		targets = append(targets, passkeyPamGreetd)
	}
	if err := applyPasskeyPam(targets); err != nil {
		fmt.Fprintf(os.Stderr, "toren passkey enable: %v\n", err)
		return exitFail
	}
	where := "the lock screen, sudo and admin prompts"
	if login {
		where = "the login screen, " + where
	}
	fmt.Printf("Your security key now works on %s. Your password still works too.\n", where)
	return exitOK
}

func runPasskeyDisable(login bool) int {
	targets := append(passkeyTargets(), passkeyPamGreetd)
	if login {
		targets = []string{passkeyPamGreetd}
	}
	if err := revertPasskeyPam(targets); err != nil {
		fmt.Fprintf(os.Stderr, "toren passkey disable: %v\n", err)
		return exitFail
	}
	if login {
		fmt.Println("The login screen no longer accepts a security key.")
	} else {
		fmt.Println("Security keys are no longer accepted anywhere. PAM is restored; your keys stay saved.")
	}
	return exitOK
}
