package main

import (
	"bufio"
	"encoding/json"
	"fmt"
	"io"
	"net"
	"os"
	"path/filepath"
	"strconv"
	"strings"
	"time"
)

func init() {
	register("clipboard", "clipboard history: list, clear, pin, unpin, delete", torenClipboard)
	helpText["clipboard"] = clipboardUsage
}

const clipboardUsage = `Usage: toren clipboard <command> [args] [--json]

  list [--json]         show clipboard history (newest first)
  clear                 clear history (keeps pinned entries)
  pin <id>              pin an entry (keeps it at top/past cap)
  unpin <id>            unpin an entry
  delete <id>           remove an entry

The shell daemon owns the clipboard history; this command talks to it.
`

func torenClipboard(args []string) int {
	jsonOut := false
	var pos []string
	for _, a := range args {
		if a == "--json" {
			jsonOut = true
			continue
		}
		if a == "-h" || a == "--help" || a == "help" {
			fmt.Print(clipboardUsage)
			return exitOK
		}
		pos = append(pos, a)
	}
	if len(pos) == 0 {
		fmt.Fprint(os.Stderr, clipboardUsage)
		return exitUsage
	}
	switch pos[0] {
	case "list":
		var entries []map[string]any
		if err := shellDaemonCall("clipboard.list", nil, &entries); err != nil {
			fmt.Fprintln(os.Stderr, "toren clipboard:", err)
			return exitFail
		}
		if jsonOut {
			return printJSON(entries)
		}
		if len(entries) == 0 {
			fmt.Println("Clipboard history is empty.")
			return exitOK
		}
		for _, e := range entries {
			id := fmt.Sprintf("%v", e["id"])
			kind := fmt.Sprintf("%v", e["kind"])
			star := ""
			if b, _ := e["starred"].(bool); b {
				star = " *"
			}
			preview := strings.TrimSpace(fmt.Sprintf("%v", e["preview"]))
			if kind == "image" {
				preview = fmt.Sprintf("[image %v]", e["mime"])
			} else if preview == "" {
				preview = fmt.Sprintf("[%s]", kind)
			}
			preview = strings.ReplaceAll(preview, "\n", " ")
			runes := []rune(preview)
			if len(runes) > 80 {
				preview = string(runes[:80]) + "…"
			}
			fmt.Printf("%s%s\t%s\n", id, star, preview)
		}
		return exitOK
	case "clear":
		if err := shellDaemonCall("clipboard.clear", nil, nil); err != nil {
			fmt.Fprintln(os.Stderr, "toren clipboard:", err)
			return exitFail
		}
		if jsonOut {
			return printJSON(map[string]any{"ok": true})
		}
		fmt.Println("Clipboard history cleared (pinned entries kept).")
		return exitOK
	case "pin", "unpin":
		if len(pos) < 2 {
			fmt.Fprintf(os.Stderr, "toren clipboard %s: needs an entry id\n", pos[0])
			return exitUsage
		}
		id, err := strconv.ParseUint(pos[1], 10, 64)
		if err != nil {
			fmt.Fprintf(os.Stderr, "toren clipboard %s: bad id %q\n", pos[0], pos[1])
			return exitUsage
		}
		starred := pos[0] == "pin"
		if err := shellDaemonCall("clipboard.star", map[string]any{"entry": id, "starred": starred}, nil); err != nil {
			fmt.Fprintln(os.Stderr, "toren clipboard:", err)
			return exitFail
		}
		if jsonOut {
			return printJSON(map[string]any{"ok": true, "id": id, "starred": starred})
		}
		if starred {
			fmt.Println("Pinned.")
		} else {
			fmt.Println("Unpinned.")
		}
		return exitOK
	case "delete":
		if len(pos) < 2 {
			fmt.Fprintln(os.Stderr, "toren clipboard delete: needs an entry id")
			return exitUsage
		}
		id, err := strconv.ParseUint(pos[1], 10, 64)
		if err != nil {
			fmt.Fprintf(os.Stderr, "toren clipboard delete: bad id %q\n", pos[1])
			return exitUsage
		}
		if err := shellDaemonCall("clipboard.delete", map[string]any{"entry": id}, nil); err != nil {
			fmt.Fprintln(os.Stderr, "toren clipboard:", err)
			return exitFail
		}
		if jsonOut {
			return printJSON(map[string]any{"ok": true, "id": id})
		}
		fmt.Println("Deleted.")
		return exitOK
	default:
		fmt.Fprintf(os.Stderr, "toren clipboard: unknown command %q\n\n", pos[0])
		fmt.Fprint(os.Stderr, clipboardUsage)
		return exitUsage
	}
}

func printJSON(v any) int {
	b, err := json.Marshal(v)
	if err != nil {
		fmt.Fprintln(os.Stderr, "toren clipboard:", err)
		return exitFail
	}
	fmt.Println(string(b))
	return exitOK
}

// shellDaemonCall calls a method on the toren-shell daemon control socket.
func shellDaemonCall(method string, args any, out any) error {
	base := os.Getenv("XDG_RUNTIME_DIR")
	if base == "" {
		base = os.TempDir()
	}
	conn, err := net.DialTimeout("unix", filepath.Join(base, "toren-shell.sock"), 3*time.Second)
	if err != nil {
		return fmt.Errorf("the shell daemon is not answering; is the Toren session running?")
	}
	defer conn.Close()
	_ = conn.SetDeadline(time.Now().Add(3 * time.Second))
	line := "call " + method
	if args != nil {
		b, err := json.Marshal(args)
		if err != nil {
			return err
		}
		line += " " + string(b)
	}
	if _, err := io.WriteString(conn, line+"\n"); err != nil {
		return err
	}
	reply, err := bufio.NewReader(conn).ReadString('\n')
	if err != nil {
		return err
	}
	var resp struct {
		OK     bool            `json:"ok"`
		Result json.RawMessage `json:"result"`
		Error  string          `json:"error"`
	}
	if err := json.Unmarshal([]byte(strings.TrimSpace(reply)), &resp); err != nil {
		return fmt.Errorf("unreadable daemon reply")
	}
	if !resp.OK {
		if resp.Error == "" {
			resp.Error = "the daemon refused the request"
		}
		return fmt.Errorf("%s", resp.Error)
	}
	if out != nil && len(resp.Result) > 0 {
		if err := json.Unmarshal(resp.Result, out); err != nil {
			return err
		}
	}
	return nil
}
