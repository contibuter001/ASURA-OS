package main

// The look of `toren update` in a terminal: one progress bar for the whole
// update, a spinner on the step that is running with the latest line of its
// output beside it, and a ✓ (or ✗) line for each step that finished. What the
// steps print (xbps, git, apply-repo, flatpak, the refresh) goes to a log file
// instead of the screen; a step that fails shows its last lines and the log's
// path. Anything that is not a terminal (the Hub, CI, a pipe, TERM=dumb, or
// TOREN_UPDATE_PLAIN=1) gets the plain "==> Step" output, as before.

import (
	"bufio"
	"fmt"
	"io"
	"os"
	"path/filepath"
	"regexp"
	"strings"
	"sync"
	"syscall"
	"time"
	"unsafe"
)

const (
	uiReset  = "\033[0m"
	uiBold   = "\033[1m"
	uiDim    = "\033[2m"
	uiRed    = "\033[31m"
	uiGreen  = "\033[32m"
	uiYellow = "\033[33m"
	uiCyan   = "\033[36m"
)

var uiFrames = []string{"⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"}

var ansiEscape = regexp.MustCompile(`\x1b\[[0-9;?]*[ -/]*[@-~]|\x1b\][^\x07]*\x07|\r`)

type updateUI struct {
	fancy bool
	total int

	mu       sync.Mutex
	term     *os.File // the real terminal, while os.Stdout points at the log
	origOut  *os.File
	origErr  *os.File
	pipeW    *os.File
	logFile  *os.File
	logPath  string
	readDone chan struct{}
	stop     chan struct{}
	tickDone chan struct{}

	done      int
	failed    int // steps that ended with an error
	title     string
	started   time.Time
	last      string   // latest output line of the running step
	tail      []string // its last lines, shown when it fails
	frame     int
	drawn     bool
	stepStart time.Time
}

func termWidth(f *os.File) int {
	var ws struct{ Row, Col, X, Y uint16 }
	_, _, errno := syscall.Syscall(syscall.SYS_IOCTL, f.Fd(), uintptr(syscall.TIOCGWINSZ), uintptr(unsafe.Pointer(&ws)))
	if errno != 0 || ws.Col < 20 {
		return 80
	}
	return int(ws.Col)
}

func updateLogPath() string {
	base := os.Getenv("XDG_CACHE_HOME")
	if base == "" {
		base = filepath.Join(os.Getenv("HOME"), ".cache")
	}
	return filepath.Join(base, "toren", "update.log")
}

// newUpdateUI starts the display for an update of total steps. In fancy mode
// it takes over os.Stdout and os.Stderr until finish is called.
func newUpdateUI(total int) *updateUI {
	ui := &updateUI{total: total}
	if !isTerminal(os.Stdout) || os.Getenv("TERM") == "dumb" || os.Getenv("TOREN_UPDATE_PLAIN") != "" {
		return ui
	}
	ui.logPath = updateLogPath()
	_ = os.MkdirAll(filepath.Dir(ui.logPath), 0o700)
	lf, err := os.OpenFile(ui.logPath, os.O_CREATE|os.O_WRONLY|os.O_TRUNC, 0o600)
	if err != nil {
		return ui
	}
	r, w, err := os.Pipe()
	if err != nil {
		lf.Close()
		return ui
	}
	ui.fancy = true
	ui.logFile = lf
	ui.term = os.Stdout
	ui.origOut, ui.origErr = os.Stdout, os.Stderr
	ui.pipeW = w
	os.Stdout, os.Stderr = w, w
	fmt.Fprintf(lf, "toren update, %s\n", time.Now().Format(time.RFC1123))

	ui.readDone = make(chan struct{})
	go ui.read(r)
	ui.stop = make(chan struct{})
	ui.tickDone = make(chan struct{})
	go ui.tick()
	ruleW := termWidth(ui.term) - 4
	if ruleW > 56 {
		ruleW = 56
	}
	if ruleW < 20 {
		ruleW = 20
	}
	fmt.Fprintf(ui.term, "\n  %s◆%s %sToren Update%s\n  %s%s%s\n\n",
		uiCyan+uiBold, uiReset, uiBold, uiReset, uiDim, strings.Repeat("─", ruleW), uiReset)
	ui.started = time.Now()
	return ui
}

func (ui *updateUI) read(r io.Reader) {
	defer close(ui.readDone)
	sc := bufio.NewScanner(r)
	sc.Buffer(make([]byte, 64*1024), 1024*1024)
	for sc.Scan() {
		raw := sc.Text()
		ui.mu.Lock()
		fmt.Fprintln(ui.logFile, raw)
		line := strings.TrimSpace(ansiEscape.ReplaceAllString(raw, ""))
		if line != "" {
			ui.last = line
			ui.tail = append(ui.tail, line)
			if len(ui.tail) > 15 {
				ui.tail = ui.tail[len(ui.tail)-15:]
			}
		}
		ui.mu.Unlock()
	}
}

func (ui *updateUI) tick() {
	defer close(ui.tickDone)
	t := time.NewTicker(90 * time.Millisecond)
	defer t.Stop()
	for {
		select {
		case <-ui.stop:
			return
		case <-t.C:
			ui.mu.Lock()
			ui.frame++
			ui.redraw()
			ui.mu.Unlock()
		}
	}
}

// clear erases the two-line live block (caller holds mu).
func (ui *updateUI) clear() {
	if ui.drawn {
		fmt.Fprint(ui.term, "\r\033[2K\033[1A\r\033[2K")
		ui.drawn = false
	}
}

func fit(s string, n int) string {
	r := []rune(s)
	if n <= 1 {
		return ""
	}
	if len(r) > n {
		return string(r[:n-1]) + "…"
	}
	return s
}

func elapsed(d time.Duration) string {
	if d < time.Minute {
		return fmt.Sprintf("%ds", int(d.Seconds()+0.5))
	}
	return fmt.Sprintf("%dm%02ds", int(d.Minutes()), int(d.Seconds())%60)
}

// redraw paints the progress bar and the running step (caller holds mu).
func (ui *updateUI) redraw() {
	if ui.title == "" {
		return
	}
	w := termWidth(ui.term)
	barW := w - 24
	if barW > 40 {
		barW = 40
	}
	if barW < 10 {
		barW = 10
	}
	filled := barW * ui.done / ui.total
	bar := uiCyan + strings.Repeat("█", filled) + uiReset + uiDim + strings.Repeat("░", barW-filled) + uiReset
	pct := 100 * ui.done / ui.total
	ui.clear()
	fmt.Fprintf(ui.term, "  %s %3d%%  %s(%d/%d)%s\n", bar, pct, uiDim, ui.done, ui.total, uiReset)
	head := fmt.Sprintf("  %s%s%s  %-22s", uiCyan, uiFrames[ui.frame%len(uiFrames)], uiReset, ui.title)
	room := w - 30
	detail := ""
	if ui.last != "" && room > 10 {
		detail = "  " + uiDim + fit(ui.last, room) + uiReset
	}
	fmt.Fprint(ui.term, head+detail)
	ui.drawn = true
}

// begin starts a step.
func (ui *updateUI) begin(title string) {
	if !ui.fancy {
		fmt.Printf("==> %s...\n", title)
		return
	}
	ui.flush()
	ui.mu.Lock()
	defer ui.mu.Unlock()
	ui.title = title
	ui.last = ""
	ui.tail = nil
	ui.stepStart = time.Now()
	fmt.Fprintf(ui.logFile, "\n==> %s\n", title)
	ui.redraw()
}

// flush waits until what the step printed so far has reached the log, so the
// step's last line is its own.
func (ui *updateUI) flush() {
	if !ui.fancy {
		return
	}
	_ = os.Stdout.Sync()
	time.Sleep(60 * time.Millisecond)
}

// end finishes the running step; note, when set, replaces its last line as
// the summary shown beside it.
func (ui *updateUI) end(err error, note string) {
	if !ui.fancy {
		if err != nil {
			fmt.Fprintf(os.Stderr, "toren update: %v\n", err)
		}
		return
	}
	ui.flush()
	ui.mu.Lock()
	defer ui.mu.Unlock()
	ui.clear()
	took := elapsed(time.Since(ui.stepStart))
	w := termWidth(ui.term)
	summary := note
	if summary == "" {
		summary = ui.last
	}
	if err != nil {
		ui.failed++
		fmt.Fprintf(ui.term, "  %s✗%s %s  %s%s%s\n", uiRed, uiReset, ui.title, uiDim, took, uiReset)
		fmt.Fprintf(ui.logFile, "FAILED: %v\n", err)
		fmt.Fprintf(ui.term, "    %s%s%s\n", uiRed, fit(err.Error(), w-6), uiReset)
		for _, l := range ui.tail {
			fmt.Fprintf(ui.term, "    %s%s%s\n", uiDim, fit(l, w-6), uiReset)
		}
	} else {
		const nameCol = 22
		room := w - nameCol - 18
		line := fmt.Sprintf("  %s✓%s  %-*s  %s%4s%s", uiGreen, uiReset, nameCol, ui.title, uiDim, took, uiReset)
		if summary != "" && room > 10 {
			line += "  " + uiDim + "· " + fit(summary, room) + uiReset
		}
		fmt.Fprintln(ui.term, line)
	}
	ui.done++
	ui.title = ""
}

// skip records a step that does not run.
func (ui *updateUI) skip(title, why string) {
	if !ui.fancy {
		fmt.Printf("==> %s: skipped (%s)\n", title, why)
		return
	}
	ui.mu.Lock()
	defer ui.mu.Unlock()
	ui.clear()
	const nameCol = 22
	w := termWidth(ui.term)
	room := w - nameCol - 18
	line := fmt.Sprintf("  %s–%s  %-*s  %s   –%s", uiDim, uiReset, nameCol, title, uiDim, uiReset)
	if why != "" && room > 10 {
		line += "  " + uiDim + "· " + fit(why, room) + uiReset
	}
	fmt.Fprintln(ui.term, line)
	ui.done++
}

// say prints a line straight to the terminal, under the steps.
func (ui *updateUI) say(format string, a ...any) {
	if !ui.fancy {
		fmt.Printf(format+"\n", a...)
		return
	}
	ui.mu.Lock()
	defer ui.mu.Unlock()
	ui.clear()
	fmt.Fprintf(ui.term, format+"\n", a...)
	fmt.Fprintf(ui.logFile, format+"\n", a...)
}

// finish restores the terminal and prints the closing line.
func (ui *updateUI) finish(ok bool, headline string) {
	if !ui.fancy {
		return
	}
	close(ui.stop)
	<-ui.tickDone
	os.Stdout, os.Stderr = ui.origOut, ui.origErr
	ui.pipeW.Close()
	<-ui.readDone
	ui.mu.Lock()
	defer ui.mu.Unlock()
	ui.clear()
	took := elapsed(time.Since(ui.started))
	ruleW := termWidth(ui.term) - 4
	if ruleW > 56 {
		ruleW = 56
	}
	if ruleW < 20 {
		ruleW = 20
	}
	fmt.Fprintf(ui.term, "\n  %s%s%s\n", uiDim, strings.Repeat("─", ruleW), uiReset)
	if ok && ui.failed > 0 {
		steps := "step"
		if ui.failed > 1 {
			steps = "steps"
		}
		fmt.Fprintf(ui.term, "  %s!  %s, but %d %s had a problem (above)%s  %s· %s%s\n",
			uiYellow+uiBold, headline, ui.failed, steps, uiReset, uiDim, took, uiReset)
	} else if ok {
		fmt.Fprintf(ui.term, "  %s✓  %s%s  %s· %s%s\n", uiGreen+uiBold, headline, uiReset, uiDim, took, uiReset)
	} else {
		fmt.Fprintf(ui.term, "  %s✗  %s%s  %s· %s%s\n", uiRed+uiBold, headline, uiReset, uiDim, took, uiReset)
	}
	displayLog := ui.logPath
	if home, err := os.UserHomeDir(); err == nil && strings.HasPrefix(displayLog, home+"/") {
		displayLog = "~" + strings.TrimPrefix(displayLog, home)
	}
	fmt.Fprintf(ui.term, "     %sLog: %s%s\n\n", uiDim, displayLog, uiReset)
	ui.logFile.Close()
}
