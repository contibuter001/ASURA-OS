package main

import (
	"bytes"
	"fmt"
	"os"
	"path/filepath"
	"regexp"
	"strings"
)

// pamBlock is one marked, reversible block of PAM lines that Toren adds to a
// system PAM file above its password line. Fingerprint and passkey sign-in each
// own one. The rules are the same for both:
//   - the block only ever adds a "sufficient" line, so the password keeps working;
//   - the file is backed up before the first change, and removing the block
//     restores the backup byte for byte when nothing else changed;
//   - applying twice changes nothing.
type pamBlock struct {
	begin, end string
	lines      []string
	// backupSuffix names the backup next to the PAM file (file + suffix).
	backupSuffix string
	// privileged copies and removes files as root.
	privileged func(args ...string) error
}

func (b pamBlock) text() string {
	return b.begin + "\n" + strings.Join(b.lines, "\n") + "\n" + b.end + "\n"
}

// inject inserts the block immediately above the first password line, or at
// the top of the file when there is none.
func (b pamBlock) inject(content string) string {
	if strings.Contains(content, b.begin) {
		return content
	}
	loc := pamPasswordLineRe.FindStringIndex(content)
	if loc == nil {
		return b.text() + content
	}
	return content[:loc[0]] + b.text() + content[loc[0]:]
}

// remove takes the block out of content.
func (b pamBlock) remove(content string) string {
	if !strings.Contains(content, b.begin) {
		return content
	}
	re := regexp.MustCompile(`(?s)` + regexp.QuoteMeta(b.begin) + `\r?\n.*?` + regexp.QuoteMeta(b.end) + `\r?\n?`)
	return re.ReplaceAllString(content, "")
}

// present reports whether the file at path holds the block.
func (b pamBlock) present(path string) bool {
	data, err := os.ReadFile(path)
	return err == nil && strings.Contains(string(data), b.begin)
}

// apply adds the block to the PAM file at path. A missing file is skipped:
// not every machine has every service.
func (b pamBlock) apply(path string) error {
	data, err := os.ReadFile(path)
	if err != nil {
		if os.IsNotExist(err) {
			return nil
		}
		return err
	}
	orig := string(data)
	if strings.Contains(orig, b.begin) {
		return nil
	}

	tmpDir, err := os.MkdirTemp("", "toren-pam-*")
	if err != nil {
		return fmt.Errorf("creating staging dir: %w", err)
	}
	defer os.RemoveAll(tmpDir)

	backup := path + b.backupSuffix
	if _, err := os.Stat(backup); os.IsNotExist(err) {
		if err := os.WriteFile(backup, data, 0644); err != nil {
			tmpBak := filepath.Join(tmpDir, filepath.Base(backup))
			if errWrite := os.WriteFile(tmpBak, data, 0600); errWrite == nil {
				_ = b.privileged("cp", tmpBak, backup)
			}
		}
	}

	tmp := filepath.Join(tmpDir, filepath.Base(path))
	if err := os.WriteFile(tmp, []byte(b.inject(orig)), 0600); err != nil {
		return fmt.Errorf("writing temp PAM file: %w", err)
	}
	if err := b.privileged("cp", tmp, path); err != nil {
		return fmt.Errorf("updating %s: %w", path, err)
	}
	return nil
}

// revert removes the block from the PAM file at path, restoring the backup
// when the cleaned file matches it exactly.
func (b pamBlock) revert(path string) error {
	data, err := os.ReadFile(path)
	if err != nil {
		if os.IsNotExist(err) {
			return nil
		}
		return err
	}
	orig := string(data)
	if !strings.Contains(orig, b.begin) {
		return nil
	}
	cleaned := b.remove(orig)

	backup := path + b.backupSuffix
	backupData, bakErr := os.ReadFile(backup)
	if bakErr == nil && bytes.Equal([]byte(cleaned), backupData) {
		if err := b.privileged("cp", backup, path); err != nil {
			return fmt.Errorf("restoring %s from backup: %w", path, err)
		}
		_ = b.privileged("rm", "-f", backup)
		return nil
	}

	tmpDir, err := os.MkdirTemp("", "toren-pam-*")
	if err != nil {
		return fmt.Errorf("creating staging dir: %w", err)
	}
	defer os.RemoveAll(tmpDir)

	tmp := filepath.Join(tmpDir, filepath.Base(path))
	if err := os.WriteFile(tmp, []byte(cleaned), 0600); err != nil {
		return err
	}
	if err := b.privileged("cp", tmp, path); err != nil {
		return fmt.Errorf("updating %s: %w", path, err)
	}
	if bakErr == nil {
		_ = b.privileged("rm", "-f", backup)
	}
	return nil
}
