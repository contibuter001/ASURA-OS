package main

import (
	"bufio"
	"encoding/json"
	"net"
	"path/filepath"
	"testing"
)

func TestPowerSubcommand(t *testing.T) {
	orig := powerPrivileged
	defer func() { powerPrivileged = orig }()
	powerPrivileged = func(args ...string) error { return nil }

	if code := torenPower([]string{"--help"}); code != exitOK {
		t.Fatalf("toren power --help returned code %d, want %d", code, exitOK)
	}

	if code := torenPower([]string{"status"}); code != exitOK {
		t.Fatalf("toren power status returned code %d, want %d", code, exitOK)
	}

	if code := torenPower([]string{"profile"}); code != exitOK {
		t.Fatalf("toren power profile returned code %d, want %d", code, exitOK)
	}

	// a set goes to toren-sysd; a fake one answers ok
	sock := filepath.Join(t.TempDir(), "sysd.sock")
	ln, err := net.Listen("unix", sock)
	if err != nil {
		t.Fatal(err)
	}
	defer ln.Close()
	origSock := sysdSocketPath
	sysdSocketPath = sock
	defer func() { sysdSocketPath = origSock }()
	go func() {
		conn, err := ln.Accept()
		if err != nil {
			return
		}
		defer conn.Close()
		_, _ = bufio.NewReader(conn).ReadString('\n')
		_, _ = conn.Write([]byte(`{"status":"ok"}` + "\n"))
	}()
	if code := torenPower([]string{"profile", "balanced"}); code != exitOK {
		t.Fatalf("toren power profile balanced returned code %d, want %d", code, exitOK)
	}

	if code := torenPower([]string{"profile", "invalid"}); code != exitUsage {
		t.Fatalf("toren power profile invalid returned code %d, want %d", code, exitUsage)
	}

	if code := torenPower([]string{"threshold"}); code != exitOK {
		t.Fatalf("toren power threshold returned code %d, want %d", code, exitOK)
	}

	if code := torenPower([]string{"threshold", "80"}); code != exitOK {
		t.Fatalf("toren power threshold 80 returned code %d, want %d", code, exitOK)
	}

	if code := torenPower([]string{"threshold", "invalid"}); code != exitUsage {
		t.Fatalf("toren power threshold invalid returned code %d, want %d", code, exitUsage)
	}

	if code := torenPower([]string{"sleep"}); code != exitOK {
		t.Fatalf("toren power sleep returned code %d, want %d", code, exitOK)
	}

	if code := torenPower([]string{"sleep", "s2idle"}); code != exitOK {
		t.Fatalf("toren power sleep s2idle returned code %d, want %d", code, exitOK)
	}

	if code := torenPower([]string{"sleep", "invalid"}); code != exitUsage {
		t.Fatalf("toren power sleep invalid returned code %d, want %d", code, exitUsage)
	}

	if code := torenPower([]string{"unknown"}); code != exitUsage {
		t.Fatalf("toren power unknown returned code %d, want %d", code, exitUsage)
	}
}

func TestApplyViaSysdSendsSetPowerProfileAndChecksResponse(t *testing.T) {
	sock := filepath.Join(t.TempDir(), "sysd.sock")
	ln, err := net.Listen("unix", sock)
	if err != nil {
		t.Fatal(err)
	}
	defer ln.Close()

	origSock := sysdSocketPath
	sysdSocketPath = sock
	defer func() { sysdSocketPath = origSock }()

	done := make(chan string, 1)
	go func() {
		conn, err := ln.Accept()
		if err != nil {
			return
		}
		defer conn.Close()
		line, _ := bufio.NewReader(conn).ReadString('\n')
		var req struct {
			Action  string `json:"action"`
			Profile string `json:"profile"`
		}
		_ = json.Unmarshal([]byte(line), &req)
		done <- req.Action + ":" + req.Profile
		_, _ = conn.Write([]byte(`{"status":"ok","message":"applied performance"}` + "\n"))
	}()

	if !applyViaSysd("performance", "performance", "performance") {
		t.Fatal("applyViaSysd returned false, want true")
	}
	if got := <-done; got != "set_power_profile:performance" {
		t.Fatalf("request = %q, want set_power_profile:performance", got)
	}
}
