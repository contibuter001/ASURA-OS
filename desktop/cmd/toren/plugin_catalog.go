package main

import (
	"encoding/json"
	"fmt"
	"os"
	"os/exec"
	"path/filepath"
	"sort"
	"strings"
)

// pluginCatalogEntry is one row of `toren plugin catalog`. Source says where
// the plugin came from: builtin, installed, dev or store.
type pluginCatalogEntry struct {
	ID       string         `json:"id"`
	Name     string         `json:"name"`
	Version  string         `json:"version"`
	Source   string         `json:"source"`
	Hosts    []string       `json:"hosts"`
	Slot     string         `json:"slot,omitempty"`
	Kind     string         `json:"kind,omitempty"`
	Enabled  bool           `json:"enabled"`
	Path     string         `json:"path,omitempty"`
	Manifest map[string]any `json:"manifest,omitempty"`
	Upstream string         `json:"upstream,omitempty"`
}

func pluginCatalogEntries() []pluginCatalogEntry {
	byID := map[string]pluginCatalogEntry{}
	order := []string{}
	add := func(e pluginCatalogEntry) {
		if _, ok := byID[e.ID]; ok {
			return
		}
		byID[e.ID] = e
		order = append(order, e.ID)
	}
	for _, b := range pluginBuiltinList {
		add(pluginCatalogEntry{
			ID: b.ID, Name: b.Name, Version: b.Version, Source: "builtin",
			Hosts: b.Hosts, Slot: pluginSlotOfHosts(b.Hosts),
			Enabled: pluginStateEnabled(b.ID),
			Path:    filepath.Join(pluginBuiltinRoot(), b.ID),
		})
	}
	for _, row := range pluginListRows() {
		e := pluginCatalogEntry{
			ID: row.ID, Name: row.Name, Version: row.Version, Source: row.Source,
			Hosts: row.Hosts, Slot: pluginSlotOfHosts(row.Hosts), Enabled: row.Enabled,
			Path: row.Dir,
		}
		if row.Capabilities != nil {
			e.Manifest = row.Capabilities
		}
		add(e)
	}
	for _, e := range pluginStoreCatalogEntries() {
		add(e)
	}
	sort.Slice(order, func(i, j int) bool { return order[i] < order[j] })
	out := make([]pluginCatalogEntry, 0, len(order))
	for _, id := range order {
		out = append(out, byID[id])
	}
	return out
}

func pluginSlotOfHosts(hosts []string) string {
	for _, h := range hosts {
		if strings.HasPrefix(h, "slot:") {
			return h
		}
	}
	return ""
}

// pluginStateEnabled reports whether the placement state has the plugin on.
func pluginStateEnabled(id string) bool {
	state, ok := pluginReadState()[id]
	return ok && state.enabled
}

func pluginStoreCatalogEntries() []pluginCatalogEntry {
	var out []pluginCatalogEntry
	for _, dir := range pluginStoreCatalogDirs() {
		entries, err := os.ReadDir(dir)
		if err != nil {
			continue
		}
		for _, entry := range entries {
			if entry.IsDir() || filepath.Ext(entry.Name()) != ".json" {
				continue
			}
			body, err := os.ReadFile(filepath.Join(dir, entry.Name()))
			if err != nil {
				continue
			}
			var raw struct {
				ID       string         `json:"id"`
				Name     string         `json:"name"`
				Version  string         `json:"version"`
				Upstream string         `json:"upstream"`
				Hosts    []string       `json:"hosts"`
				Manifest map[string]any `json:"manifest"`
				Metadata map[string]any `json:"metadata"`
			}
			if json.Unmarshal(body, &raw) != nil || raw.ID == "" {
				continue
			}
			hosts := raw.Hosts
			if len(hosts) == 0 && raw.Metadata != nil {
				if metadataHosts, ok := raw.Metadata["hosts"].([]any); ok {
					hosts = pluginStringSlice(metadataHosts)
				}
			}
			e := pluginCatalogEntry{
				ID: raw.ID, Name: raw.Name, Version: raw.Version, Source: "store",
				Hosts: hosts, Slot: pluginSlotOfHosts(hosts), Upstream: raw.Upstream,
			}
			if raw.Manifest != nil {
				e.Manifest = raw.Manifest
			}
			out = append(out, e)
		}
	}
	return out
}

func pluginStoreCatalogDirs() []string {
	var dirs []string
	roots := []string{"/usr/share/toren/store/catalog/plugins"}
	if dir, err := os.Getwd(); err == nil {
		for depth := 0; depth < 6; depth++ {
			candidate := filepath.Join(dir, "desktop", "catalog", "plugins")
			if _, err := os.Stat(candidate); err == nil {
				dirs = append(dirs, candidate)
				break
			}
			dir = filepath.Dir(dir)
		}
	}
	return append(dirs, roots...)
}

func pluginStringSlice(list []any) []string {
	out := []string{}
	for _, item := range list {
		if s, ok := item.(string); ok {
			out = append(out, s)
		}
	}
	return out
}

// pluginFindPluginRow finds an installed or dev plugin, or a built-in.
func pluginFindPlugin(id string) (pluginRow, pluginBuiltin, bool) {
	if row, ok := pluginFindRow(id); ok {
		return row, pluginBuiltin{}, true
	}
	if b, ok := pluginBuiltinByID(id); ok {
		return pluginRow{ID: b.ID, Name: b.Name, Version: b.Version, Hosts: b.Hosts, Dir: filepath.Join(pluginBuiltinRoot(), b.ID), Source: "builtin"}, b, true
	}
	return pluginRow{}, pluginBuiltin{}, false
}

func pluginSwapSlot(id, host string) error {
	state := pluginReadState()
	for existing, st := range state {
		if existing != id && st.enabled && st.host == host {
			if err := pluginPlace(existing, "enabled", "false"); err != nil {
				return err
			}
		}
	}
	if err := pluginTurnOn(id, host); err != nil {
		return err
	}
	return nil
}

// pluginCmdCatalog lists built-ins and the available third-party plugins.
func pluginCmdCatalog(args []string, pio pluginIO) int {
	set := pluginFlags("plugin catalog", pluginCatalogUsage, pio)
	asJSON := set.Bool("json", false, "machine-readable output")
	slot := set.String("slot", "", "only list plugins for this slot")
	positional, code, ok := pluginParse(set, args)
	if !ok {
		return code
	}
	if len(positional) != 0 {
		fmt.Fprint(pio.err, pluginCatalogUsage)
		return exitUsage
	}
	entries := pluginCatalogEntries()
	if *slot != "" {
		filtered := make([]pluginCatalogEntry, 0, len(entries))
		for _, e := range entries {
			if strings.Contains(strings.Join(e.Hosts, ","), *slot) {
				filtered = append(filtered, e)
			}
		}
		entries = filtered
	}
	if *asJSON {
		body, _ := json.MarshalIndent(entries, "", "  ")
		fmt.Fprintln(pio.out, string(body))
		return exitOK
	}
	if len(entries) == 0 {
		fmt.Fprintln(pio.out, "no plugins")
		return exitOK
	}
	for _, e := range entries {
		state := "off"
		if e.Enabled {
			state = "on"
		}
		fmt.Fprintf(pio.out, "%-24s %-28s %-8s %-14s %s\n", e.ID, e.Name, e.Source, e.Slot, state)
	}
	return exitOK
}

const pluginCatalogUsage = `Usage: toren plugin catalog. [--json] [--slot S]

Lists the built-in desktop-piece plugins and the installed, dev and store
catalogue plugins. --slot S narrows the list to one slot host.

  --json   machine-readable, one JSON array
`

// pluginCmdClone copies a plugin (a built-in or git URL) to the user's
// toren-plugins folder under a new id.
func pluginCmdClone(args []string, pio pluginIO) int {
	set := pluginFlags("plugin clone", pluginCloneUsage, pio)
	to := set.String("to", "", "copy into this directory")
	id := set.String("id", "", "new id (default: <source>-copy)")
	allow := set.Bool("allow-findings", false, "install despite blocking audit findings")
	positional, code, ok := pluginParse(set, args)
	if !ok {
		return code
	}
	if len(positional) != 1 {
		fmt.Fprint(pio.err, pluginCloneUsage)
		return exitUsage
	}
	if err := pluginClone(pio, positional[0], *to, *id, *allow); err != nil {
		return pluginFail(pio, "clone", err)
	}
	return exitOK
}

const pluginCloneUsage = `Usage: toren plugin clone <id|git-url> [--to DIR] [--id NEW] [--allow-findings]

Copies a plugin (a built-in included) into the user's toren-plugins folder
under a new id. A git URL is cloned first. A built-in is copied from
shell-desktop/plugins.

  --to DIR       copy into DIR instead of the user plugin root
  --id NEW      the new id (default: <source>-copy)
  --allow-findings  allow blocking audit findings
`

func pluginClone(pio pluginIO, source, to, newID string, allowFindings bool) error {
	// Resolve the source first. A built-in id is its checkout folder.
	sourcePath := ""
	if _, ok := pluginBuiltinByID(source); ok {
		sourcePath = filepath.Join(pluginBuiltinRoot(), source)
	} else if pluginExists(filepath.Join(source, "manifest.json")) {
		sourcePath = source
	} else if pluginHas("git") {
		// A git URL; clone into a temp dir.
		if _, err := os.Stat(filepath.Join(source, "manifest.json")); err == nil {
			return fmt.Errorf("%s is not a directory or git URL", source)
		}
		temp, err := os.MkdirTemp("", "toren-plugin-clone-")
		if err != nil {
			return err
		}
		defer os.RemoveAll(temp)
		src := filepath.Join(temp, "src")
		clone := exec.Command("git", "clone", "--depth", "1", "--", source, src)
		clone.Env = append(os.Environ(), "GIT_TERMINAL_PROMPT=0")
		if output, err := clone.CombinedOutput(); err != nil {
			return fmt.Errorf("clone failed: %s", pluginTail(string(output), err))
		}
		if !pluginExists(filepath.Join(src, "manifest.json")) {
			return fmt.Errorf("the cloned git URL has no manifest.json")
		}
		sourcePath = src
	} else {
		return fmt.Errorf("%s is not a plugin id, folder or git URL", source)
	}

	manifestPath := filepath.Join(sourcePath, "manifest.json")
	if !pluginExists(manifestPath) {
		return fmt.Errorf("no manifest.json in %s", sourcePath)
	}
	if newID == "" {
		man := pluginReadManifestMap(manifestPath)
		if id, _ := man["id"].(string); id != "" {
			newID = id + "-copy"
		} else {
			newID = "plugin-copy"
		}
	}
	if !pluginIDRe.MatchString(newID) || pluginReservedIDs()[newID] {
		return fmt.Errorf("new id %q is invalid or reserved", newID)
	}
	validateReserved := pluginReservedIDs()
	if _, isBuiltin := pluginBuiltinByID(source); isBuiltin {
		validateReserved = map[string]bool{}
	}
	if _, err := pluginValidateManifest(sourcePath, validateReserved); err != nil {
		return err
	}

	root := to
	if root == "" {
		root = pluginAuthorRoot()
	}
	dest := filepath.Join(root, newID)
	if pluginExists(dest) {
		return fmt.Errorf("plugin %q already exists", newID)
	}
	if err := pluginCopyTree(sourcePath, dest); err != nil {
		return err
	}

	// A clone is the user's own copy, so it is not official.
	man := pluginReadManifestMap(manifestPath)
	if man != nil {
		man["id"] = newID
		if name, _ := man["name"].(string); name != "" && name != newID {
			man["name"] = name + " (copy)"
		} else {
			man["name"] = newID
		}
		man["official"] = false
		body, err := json.MarshalIndent(man, "", "  ")
		if err != nil {
			return err
		}
		if err := os.WriteFile(filepath.Join(dest, "manifest.json"), body, 0o644); err != nil {
			return err
		}
	}
	if _, err := pluginValidateManifest(dest, pluginReservedIDs()); err != nil {
		os.RemoveAll(dest)
		return err
	}
	result := pluginAudit(dest, nil)
	if len(result.Blocking) > 0 && !allowFindings {
		os.RemoveAll(dest)
		return fmt.Errorf("%d blocking audit finding(s)", len(result.Blocking))
	}
	if len(result.Blocking) > 0 {
		pluginPrintAudit(pio.out, result, false)
	}
	fmt.Fprintf(pio.out, "%s %s -> %s\n", pio.green("cloned"), newID, dest)
	return nil
}

func pluginCmdUpdate(args []string, pio pluginIO) int {
	set := pluginFlags("plugin update", pluginUpdateUsage, pio)
	all := set.Bool("all", false, "update every installed plugin")
	positional, code, ok := pluginParse(set, args)
	if !ok {
		return code
	}
	target := ""
	if len(positional) > 1 {
		fmt.Fprint(pio.err, pluginUpdateUsage)
		return exitUsage
	}
	if len(positional) == 1 {
		target = positional[0]
	}
	ids := []string{}
	if *all {
		ids = pluginInstalledPluginIDs()
	} else if target != "" {
		row, found := pluginFindRow(target)
		if !found {
			return pluginFail(pio, "update", fmt.Errorf("plugin %q is not installed", target))
		}
		ids = []string{row.ID}
	} else {
		ids = pluginInstalledPluginIDs()
	}
	for _, id := range ids {
		if err := pluginUpdatePlugin(pio, id); err != nil {
			return pluginFail(pio, "update", err)
		}
	}
	return exitOK
}

const pluginUpdateUsage = `Usage: toren plugin update [<id>] | --all

Updates installed plugins by git pulling their checkout, then re-validates
their manifest and re-audits them. If the audit fails, the previous files are
restored.

  --all   update every installed plugin with a git checkout
`

func pluginInstalledPluginIDs() []string {
	var ids []string
	entries, err := os.ReadDir(pluginDataRoot())
	if err != nil {
		return ids
	}
	for _, entry := range entries {
		if entry.IsDir() && pluginHas(filepath.Join(entry.Name(), ".git")) {
			ids = append(ids, entry.Name())
		}
	}
	return ids
}

func pluginUpdatePlugin(pio pluginIO, id string) error {
	dir := filepath.Join(pluginDataRoot(), id)
	if _, err := os.Stat(filepath.Join(dir, ".git")); err != nil {
		return fmt.Errorf("plugin %q has no git checkout", id)
	}
	backup, err := os.MkdirTemp("", "toren-plugin-update-")
	if err != nil {
		return err
	}
	defer os.RemoveAll(backup)
	snapshot := filepath.Join(backup, "snapshot")
	if err := pluginCopyTree(dir, snapshot); err != nil {
		return err
	}
	out, err := pluginGit(dir, "pull", "--ff-only")
	if err != nil {
		// Restore the snapshot even if the pull failed.
		if errRestore := restorePluginTree(snapshot, dir); errRestore != nil {
			return fmt.Errorf("pull failed: %v; rollback failed: %v", err, errRestore)
		}
		return fmt.Errorf("git pull failed: %s", pluginTail(out, err))
	}
	if _, err := pluginValidateManifest(dir, pluginReservedIDs()); err != nil {
		_ = restorePluginTree(snapshot, dir)
		return err
	}
	result := pluginAudit(dir, nil)
	if len(result.Blocking) > 0 {
		_ = restorePluginTree(snapshot, dir)
		return fmt.Errorf("%d blocking audit finding(s); rolled back", len(result.Blocking))
	}
	if len(result.Blocking) > 0 {
		pluginPrintAudit(pio.out, result, false)
	}
	fmt.Fprintf(pio.out, "%s %s\n", pio.green("updated"), id)
	return nil
}

func restorePluginTree(snapshot, dir string) error {
	if err := os.RemoveAll(dir); err != nil {
		return err
	}
	return pluginCopyTree(snapshot, dir)
}
