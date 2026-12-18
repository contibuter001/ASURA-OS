package main

import (
	"bufio"
	"encoding/json"
	"io"
	"net"
	"os"
	"path/filepath"
	"strings"
	"testing"
)

func startFakeShellDaemon(t *testing.T, handler func(method string, args json.RawMessage) (any, error)) string {
	t.Helper()
	dir := t.TempDir()
	sock := filepath.Join(dir, "toren-shell.sock")
	ln, err := net.Listen("unix", sock)
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = ln.Close() })
	go func() {
		for {
			conn, err := ln.Accept()
			if err != nil {
				return
			}
			go func(c net.Conn) {
				defer c.Close()
				line, err := bufio.NewReader(c).ReadString('\n')
				if err != nil {
					return
				}
				line = strings.TrimSpace(line)
				if !strings.HasPrefix(line, "call ") {
					_, _ = io.WriteString(c, "{\"ok\":false,\"error\":\"bad\"}\n")
					return
				}
				rest := strings.TrimPrefix(line, "call ")
				method := rest
				var raw json.RawMessage
				if i := strings.IndexByte(rest, ' '); i >= 0 {
					method = rest[:i]
					raw = json.RawMessage(rest[i+1:])
				}
				res, herr := handler(method, raw)
				if herr != nil {
					b, _ := json.Marshal(map[string]any{"ok": false, "error": herr.Error()})
					_, _ = c.Write(append(b, '\n'))
					return
				}
				b, _ := json.Marshal(map[string]any{"ok": true, "result": res})
				_, _ = c.Write(append(b, '\n'))
			}(conn)
		}
	}()
	return dir
}

func captureOut(t *testing.T, fn func()) string {
	t.Helper()
	old := os.Stdout
	r, w, err := os.Pipe()
	if err != nil {
		t.Fatal(err)
	}
	os.Stdout = w
	fn()
	_ = w.Close()
	os.Stdout = old
	b, _ := io.ReadAll(r)
	_ = r.Close()
	return string(b)
}

func TestTorenClipboardListJSON(t *testing.T) {
	dir := startFakeShellDaemon(t, func(method string, args json.RawMessage) (any, error) {
		if method != "clipboard.list" {
			t.Fatalf("method=%s", method)
		}
		return []map[string]any{{"id": 1, "kind": "text", "mime": "text/plain", "preview": "hello", "starred": false}}, nil
	})
	t.Setenv("XDG_RUNTIME_DIR", dir)
	out := captureOut(t, func() {
		code := torenClipboard([]string{"list", "--json"})
		if code != exitOK {
			t.Fatalf("exit=%d", code)
		}
	})
	if !strings.Contains(out, "\"preview\":\"hello\"") {
		t.Fatalf("out=%s", out)
	}
}

func TestTorenClipboardClearPinDelete(t *testing.T) {
	var calls []string
	dir := startFakeShellDaemon(t, func(method string, args json.RawMessage) (any, error) {
		calls = append(calls, method+" "+string(args))
		return nil, nil
	})
	t.Setenv("XDG_RUNTIME_DIR", dir)
	for _, tc := range []struct {
		args []string
		want string
	}{
		{[]string{"clear"}, "clipboard.clear"},
		{[]string{"pin", "42"}, "clipboard.star"},
		{[]string{"unpin", "42"}, "clipboard.star"},
		{[]string{"delete", "7"}, "clipboard.delete"},
	} {
		calls = calls[:0]
		if code := torenClipboard(tc.args); code != exitOK {
			t.Fatalf("args=%v exit=%d", tc.args, code)
		}
		if len(calls) != 1 || !strings.Contains(calls[0], tc.want) {
			t.Fatalf("args=%v calls=%v", tc.args, calls)
		}
	}
}
