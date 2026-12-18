package main

import (
	"encoding/json"
	"flag"
	"fmt"
	"io"
	"os"
	"path/filepath"
	"regexp"
	"sort"
	"strings"
)

func init() {
	register("page", "scaffold and manage user Settings pages", torenPage)
}

const pageUsageText = `Usage: toren page <subcommand> [flags]

Create and manage personal Settings pages under
~/.local/share/toren/hub/pages/<id>. Updates never touch /usr/share/toren/.

Subcommands:
  new <id>       scaffold Page.qml, schema.js, and manifest.json
  list           list installed user Settings pages
  remove <id>    remove a user Settings page
  audit <id|dir> audit a Settings page for imports, privilege, and commands
`

const pageNewUsage = `Usage: toren page new <id> [flags]

Scaffolds ~/.local/share/toren/hub/pages/<id>/ (Page.qml, schema.js,
manifest.json). Page ids may not shadow built-in Settings sections.

  --title T              page title shown in the Yours rail group (default: title-cased <id>)
  --icon I               material icon name in the rail (default: tune or extension)
  --for-plugin PLUGIN    bind page controls to a plugin via pluginApi.saveSetting
  --force                overwrite an existing user page with this id
  --dry-run              print what would be created without writing anything
`

var pageBuiltinSections = map[string]bool{
	"desktop-shell": true, "desktop": true,
	"global": true, "updates": true,
	"displays": true, "connections": true, "input": true, "cursor": true, "gpu": true,
	"lockscreen": true, "toren": true,
	"windowmanager": true, "windows": true, "windowrules": true, "appoverrides": true, "keybinds": true,
	"performance": true, "session": true, "autostart": true, "environment": true, "fastfetch": true,
	"addons": true, "agent": true, "ai": true, "about": true,
	"bar": true, "frame": true, "bar-studio": true, "widgets": true, "launcher": true, "profile": true, "recording": true,
}

type pageManifest struct {
	ID           string                `json:"id"`
	Title        string                `json:"title"`
	Icon         string                `json:"icon"`
	Group        string                `json:"group"`
	Keywords     []string              `json:"keywords"`
	ForPlugin    string                `json:"forPlugin,omitempty"`
	Dependencies *pageDependenciesSpec `json:"dependencies,omitempty"`
}

type pageDependenciesSpec struct {
	Commands []string `json:"commands,omitempty"`
}

type pageSchemaRow struct {
	Tab   string   `json:"tab"`
	Group string   `json:"group"`
	Key   string   `json:"key"`
	Ctl   string   `json:"ctl"`
	Label string   `json:"label"`
	Desc  string   `json:"desc"`
	Def   any      `json:"def"`
	Opts  []string `json:"opts,omitempty"`
	Lo    *float64 `json:"lo,omitempty"`
	Hi    *float64 `json:"hi,omitempty"`
}

type pageListEntry struct {
	ID        string           `json:"id"`
	Title     string           `json:"title"`
	Icon      string           `json:"icon"`
	Group     string           `json:"group"`
	Keywords  []string         `json:"keywords"`
	ForPlugin string           `json:"forPlugin,omitempty"`
	Dir       string           `json:"dir"`
	PageFile  string           `json:"pageFile"`
	PageURL   string           `json:"pageUrl"`
	Rows      []map[string]any `json:"rows"`
	AuditOK   bool             `json:"auditOk"`
	AuditErr  string           `json:"auditError,omitempty"`
}

func userHubPagesRoot() string {
	return filepath.Join(pluginXDG("XDG_DATA_HOME", ".local/share"), "toren", "hub", "pages")
}

func torenPage(args []string) int {
	return pageDispatch(args, pluginStdIO())
}

func pageDispatch(args []string, pio pluginIO) int {
	if len(args) == 0 {
		fmt.Fprint(pio.err, pageUsageText)
		return exitUsage
	}
	switch args[0] {
	case "-h", "--help", "help":
		fmt.Fprint(pio.out, pageUsageText)
		return exitOK
	case "new":
		return pageCmdNew(args[1:], pio)
	case "list":
		return pageCmdList(args[1:], pio)
	case "remove":
		return pageCmdRemove(args[1:], pio)
	case "audit":
		return pageCmdAudit(args[1:], pio)
	default:
		fmt.Fprintf(pio.err, "toren page: unknown subcommand %q\n\n%s", args[0], pageUsageText)
		return exitUsage
	}
}

func pageCmdNew(args []string, pio pluginIO) int {
	set := flag.NewFlagSet("toren page new", flag.ContinueOnError)
	set.SetOutput(io.Discard)
	title := set.String("title", "", "page title")
	icon := set.String("icon", "", "icon name")
	forPlugin := set.String("for-plugin", "", "bind to plugin settings")
	force := set.Bool("force", false, "overwrite existing user page")
	dryRun := set.Bool("dry-run", false, "preview without writing")

	if len(args) == 1 && (args[0] == "-h" || args[0] == "--help") {
		fmt.Fprint(pio.out, pageNewUsage)
		return exitOK
	}
	positional, code, ok := pluginParse(set, args)
	if !ok {
		if code == exitOK {
			fmt.Fprint(pio.out, pageNewUsage)
			return exitOK
		}
		fmt.Fprint(pio.err, pageNewUsage)
		return code
	}
	if len(positional) != 1 {
		fmt.Fprint(pio.err, pageNewUsage)
		return exitUsage
	}

	id := positional[0]
	if !pluginIDRe.MatchString(id) {
		fmt.Fprintf(pio.err, "toren page new: invalid id %q (lowercase letters, digits and dashes, starting with letter or digit)\n", id)
		return exitUsage
	}
	if pageBuiltinSections[id] {
		fmt.Fprintf(pio.err, "toren page new: %q is a built-in Settings section and cannot be shadowed\n", id)
		return exitFail
	}
	pluginID := strings.TrimSpace(*forPlugin)
	if pluginID != "" && !pluginIDRe.MatchString(pluginID) {
		fmt.Fprintf(pio.err, "toren page new: invalid --for-plugin id %q\n", pluginID)
		return exitUsage
	}

	pageTitle := strings.TrimSpace(*title)
	if pageTitle == "" {
		pageTitle = appTitleFromID(id)
	}
	pageIcon := strings.TrimSpace(*icon)
	if pageIcon == "" {
		if pluginID != "" {
			pageIcon = "extension"
		} else {
			pageIcon = "tune"
		}
	}

	var schemaRows []pageSchemaRow
	if pluginID != "" {
		schemaRows = pageRowsFromPlugin(pluginID, pageTitle)
	}
	files, err := pageScaffoldFiles(id, pageTitle, pageIcon, pluginID, schemaRows)
	if err != nil {
		fmt.Fprintf(pio.err, "toren page new: %v\n", err)
		return exitFail
	}

	destDir := filepath.Join(userHubPagesRoot(), id)
	if !*force {
		if entries, err := os.ReadDir(destDir); err == nil && len(entries) > 0 {
			fmt.Fprintf(pio.err, "toren page new: %s already exists (pass --force to overwrite)\n", destDir)
			return exitFail
		}
	}

	if *dryRun {
		fmt.Fprintf(pio.out, "dry-run: would scaffold Settings page %q (%s) at %s\n", id, pageTitle, destDir)
		for _, rel := range pluginSortedFiles(files) {
			fmt.Fprintf(pio.out, "  would write %s (%d bytes)\n", filepath.Join(destDir, rel), len(files[rel]))
		}
		return exitOK
	}

	for _, rel := range pluginSortedFiles(files) {
		p := filepath.Join(destDir, rel)
		if err := os.MkdirAll(filepath.Dir(p), 0o755); err != nil {
			fmt.Fprintf(pio.err, "toren page new: %v\n", err)
			return exitFail
		}
		if err := os.WriteFile(p, files[rel], 0o644); err != nil {
			fmt.Fprintf(pio.err, "toren page new: %v\n", err)
			return exitFail
		}
	}
	fmt.Fprintf(pio.out, "created page %s (%s) in %s\n", id, pageTitle, destDir)
	return exitOK
}

type pluginRawSetting struct {
	Key     string   `json:"key"`
	Type    string   `json:"type"`
	Label   string   `json:"label"`
	Desc    string   `json:"desc"`
	Group   string   `json:"group"`
	Default any      `json:"default"`
	Min     *float64 `json:"min"`
	Max     *float64 `json:"max"`
	Options []any    `json:"options"`
}

func pageRowsFromPlugin(pluginID, fallbackGroup string) []pageSchemaRow {
	row, found := pluginFindRow(pluginID)
	if !found || row.Dir == "" {
		return nil
	}
	raw, err := os.ReadFile(filepath.Join(row.Dir, "manifest.json"))
	if err != nil {
		return nil
	}
	var doc struct {
		Metadata struct {
			Settings []pluginRawSetting `json:"settings"`
		} `json:"metadata"`
	}
	if json.Unmarshal(raw, &doc) != nil || len(doc.Metadata.Settings) == 0 {
		return nil
	}
	out := make([]pageSchemaRow, 0, len(doc.Metadata.Settings))
	for _, s := range doc.Metadata.Settings {
		if s.Key == "" {
			continue
		}
		grp := s.Group
		if grp == "" {
			grp = fallbackGroup
		}
		lbl := s.Label
		if lbl == "" {
			lbl = s.Key
		}
		ctl := "text"
		switch s.Type {
		case "toggle":
			ctl = "sw"
		case "choice":
			ctl = "seg"
		case "multi":
			ctl = "multi"
		case "int":
			ctl = "step"
		}
		var opts []string
		for _, o := range s.Options {
			switch v := o.(type) {
			case string:
				opts = append(opts, v)
			case map[string]any:
				if lv, ok := v["value"].(string); ok && lv != "" {
					opts = append(opts, lv)
				} else if ll, ok := v["label"].(string); ok && ll != "" {
					opts = append(opts, ll)
				}
			}
		}
		out = append(out, pageSchemaRow{
			Tab:   "General",
			Group: strings.ToUpper(grp),
			Key:   s.Key,
			Ctl:   ctl,
			Label: lbl,
			Desc:  s.Desc,
			Def:   s.Default,
			Opts:  opts,
			Lo:    s.Min,
			Hi:    s.Max,
		})
	}
	return out
}

func pageScaffoldFiles(id, title, icon, forPlugin string, rows []pageSchemaRow) (map[string][]byte, error) {
	if len(rows) == 0 {
		if forPlugin != "" {
			rows = []pageSchemaRow{
				{
					Tab:   "General",
					Group: strings.ToUpper(title),
					Key:   "showCount",
					Ctl:   "sw",
					Label: "Show counter",
					Desc:  fmt.Sprintf("Persist plugin setting for %s via pluginApi.saveSetting", forPlugin),
					Def:   true,
				},
			}
		} else {
			rows = []pageSchemaRow{
				{
					Tab:   "General",
					Group: strings.ToUpper(title),
					Key:   "enabled",
					Ctl:   "sw",
					Label: "Enable feature",
					Desc:  fmt.Sprintf("Toggle sample setting on %s", title),
					Def:   true,
				},
				{
					Tab:   "General",
					Group: strings.ToUpper(title),
					Key:   "mode",
					Ctl:   "seg",
					Label: "Preset",
					Desc:  "Pick an option using the Settings segmented control",
					Def:   "Balanced",
					Opts:  []string{"Minimal", "Balanced", "Full"},
				},
			}
		}
	}

	keywords := []string{id, strings.ToLower(title), "yours"}
	if forPlugin != "" {
		keywords = append(keywords, forPlugin, "plugin")
	}
	manifest := pageManifest{
		ID:        id,
		Title:     title,
		Icon:      icon,
		Group:     "Yours",
		Keywords:  keywords,
		ForPlugin: forPlugin,
	}
	manifestBytes, err := pluginMarshalIndent(manifest)
	if err != nil {
		return nil, err
	}

	rowsJSON, err := json.MarshalIndent(rows, "", "  ")
	if err != nil {
		return nil, err
	}
	schemaBody := fmt.Sprintf(".pragma library\n\nvar rows = %s;\n", string(rowsJSON))

	var pageQML string
	if forPlugin != "" {
		pageQML = pagePluginQMLTemplate(id, title, forPlugin)
	} else {
		pageQML = pageStandaloneQMLTemplate(id, title)
	}

	return map[string][]byte{
		"manifest.json": manifestBytes,
		"schema.js":     []byte(schemaBody),
		"Page.qml":      []byte(pageQML),
	}, nil
}

func pageStandaloneQMLTemplate(id, title string) string {
	escTitle := pluginQMLEscape(title)
	escID := pluginQMLEscape(id)
	return fmt.Sprintf(`import QtQuick
import Quickshell
import qs.Ui
import qs.Ui.Singletons
import "schema.js" as Schema

// User Settings page (%s): receives only qs.Ui controls + Tokens via ui.
Item {
    id: pg

    property var ui
    property var controls
    property string query: ""

    property var draft: {
        var init = {};
        for (var i = 0; i < Schema.rows.length; i++)
            init[Schema.rows[i].key] = Schema.rows[i].def;
        return init;
    }

    function valueFor(r) {
        return pg.draft[r.key] !== undefined ? pg.draft[r.key] : r.def;
    }

    function updateKey(key, value) {
        var next = Object.assign({}, pg.draft);
        next[key] = value;
        pg.draft = next;
    }

    Flickable {
        anchors.fill: parent
        contentWidth: width
        contentHeight: bodyCol.implicitHeight + Tokens.s6
        clip: true

        Column {
            id: bodyCol
            anchors.horizontalCenter: parent.horizontalCenter
            width: Math.min(parent.width, Tokens.px(860))
            spacing: Tokens.s4

            Text {
                text: "%s"
                color: Tokens.ink
                font.family: Tokens.display
                font.pixelSize: Tokens.px(22)
                font.weight: Font.Bold
            }

            SettingCard {
                width: parent.width
                title: "%s"
                collapsible: false

                Repeater {
                    model: Schema.rows
                    SettingRow {
                        required property var modelData
                        required property int index
                        width: parent.width
                        divider: index > 0
                        label: modelData.label
                        desc: modelData.desc || ""
                        visible: pg.query === "" || (modelData.label + " " + (modelData.desc || "") + " " + modelData.key).toLowerCase().indexOf(pg.query.toLowerCase()) >= 0

                        Sw {
                            visible: modelData.ctl === "sw"
                            anchors.verticalCenter: parent.verticalCenter
                            checked: pg.valueFor(modelData) === true
                            onToggled: v => pg.updateKey(modelData.key, v)
                        }

                        Seg {
                            visible: modelData.ctl === "seg"
                            anchors.verticalCenter: parent.verticalCenter
                            options: modelData.opts || []
                            current: String(pg.valueFor(modelData) || "")
                            onChose: v => pg.updateKey(modelData.key, v)
                        }
                    }
                }
            }
        }
    }
}
`, escID, escTitle, strings.ToUpper(escTitle))
}

func pagePluginQMLTemplate(id, title, pluginID string) string {
	escTitle := pluginQMLEscape(title)
	escID := pluginQMLEscape(id)
	escPlugin := pluginQMLEscape(pluginID)
	return fmt.Sprintf(`import QtQuick
import Quickshell
import qs.Ui
import qs.Ui.Singletons
import "schema.js" as Schema

// Settings page (%s) bound to plugin %q via pluginApi.
Item {
    id: pg

    property var ui
    property var controls
    property var pluginApi
    property string query: ""

    readonly property var settings: pg.pluginApi ? (pg.pluginApi.pluginSettings || ({})) : ({})

    function valueFor(r) {
        if (pg.settings && pg.settings[r.key] !== undefined)
            return pg.settings[r.key];
        return r.def;
    }

    function saveValue(key, value) {
        if (pg.pluginApi && typeof pg.pluginApi.saveSetting === "function")
            pg.pluginApi.saveSetting(key, value);
    }

    Flickable {
        anchors.fill: parent
        contentWidth: width
        contentHeight: bodyCol.implicitHeight + Tokens.s6
        clip: true

        Column {
            id: bodyCol
            anchors.horizontalCenter: parent.horizontalCenter
            width: Math.min(parent.width, Tokens.px(860))
            spacing: Tokens.s4

            Text {
                text: "%s"
                color: Tokens.ink
                font.family: Tokens.display
                font.pixelSize: Tokens.px(22)
                font.weight: Font.Bold
            }

            SettingCard {
                width: parent.width
                title: "%s"
                collapsible: false

                Repeater {
                    model: Schema.rows
                    SettingRow {
                        required property var modelData
                        required property int index
                        width: parent.width
                        divider: index > 0
                        label: modelData.label
                        desc: modelData.desc || ""
                        visible: pg.query === "" || (modelData.label + " " + (modelData.desc || "") + " " + modelData.key).toLowerCase().indexOf(pg.query.toLowerCase()) >= 0

                        Sw {
                            visible: modelData.ctl === "sw"
                            anchors.verticalCenter: parent.verticalCenter
                            checked: pg.valueFor(modelData) === true
                            onToggled: v => pg.saveValue(modelData.key, v)
                        }

                        Seg {
                            visible: modelData.ctl === "seg"
                            anchors.verticalCenter: parent.verticalCenter
                            options: modelData.opts || []
                            current: String(pg.valueFor(modelData) || "")
                            onChose: v => pg.saveValue(modelData.key, v)
                        }

                        Step {
                            visible: modelData.ctl === "step"
                            anchors.verticalCenter: parent.verticalCenter
                            value: Number(pg.valueFor(modelData) || 0)
                            from: modelData.lo !== undefined ? Number(modelData.lo) : 0
                            to: modelData.hi !== undefined ? Number(modelData.hi) : 100
                            onModified: v => pg.saveValue(modelData.key, v)
                        }

                        Field {
                            visible: modelData.ctl !== "sw" && modelData.ctl !== "seg" && modelData.ctl !== "step"
                            width: Tokens.px(200)
                            anchors.verticalCenter: parent.verticalCenter
                            text: String(pg.valueFor(modelData) !== undefined ? pg.valueFor(modelData) : "")
                            onCommitted: v => pg.saveValue(modelData.key, v)
                        }
                    }
                }
            }
        }
    }
}
`, escID, escPlugin, escTitle, strings.ToUpper(escTitle))
}

var pageSchemaRowsRe = regexp.MustCompile(`(?s)var\s+rows\s*=\s*(\[.*\])`)

func pageReadSchemaRows(dir string) []map[string]any {
	raw, err := os.ReadFile(filepath.Join(dir, "schema.js"))
	if err != nil {
		return []map[string]any{}
	}
	m := pageSchemaRowsRe.FindSubmatch(raw)
	if len(m) < 2 {
		return []map[string]any{}
	}
	var rows []map[string]any
	if json.Unmarshal(m[1], &rows) != nil || rows == nil {
		return []map[string]any{}
	}
	return rows
}

func pageCollectEntries() ([]pageListEntry, error) {
	root := userHubPagesRoot()
	matches, err := filepath.Glob(filepath.Join(root, "*", "manifest.json"))
	if err != nil {
		return nil, err
	}
	sort.Strings(matches)
	entries := make([]pageListEntry, 0, len(matches))
	for _, mPath := range matches {
		dir := filepath.Dir(mPath)
		dirID := filepath.Base(dir)
		raw, err := os.ReadFile(mPath)
		if err != nil {
			continue
		}
		var m pageManifest
		if json.Unmarshal(raw, &m) != nil {
			entries = append(entries, pageListEntry{
				ID:       dirID,
				Title:    appTitleFromID(dirID),
				Icon:     "error",
				Group:    "Yours",
				Dir:      dir,
				PageFile: filepath.Join(dir, "Page.qml"),
				PageURL:  "file://" + filepath.Join(dir, "Page.qml"),
				Rows:     []map[string]any{},
				AuditOK:  false,
				AuditErr: "invalid manifest.json",
			})
			continue
		}
		if m.ID == "" {
			m.ID = dirID
		}
		if pageBuiltinSections[m.ID] {
			continue
		}
		if m.Title == "" {
			m.Title = appTitleFromID(m.ID)
		}
		if m.Icon == "" {
			m.Icon = "tune"
		}
		if m.Group == "" {
			m.Group = "Yours"
		}
		if m.Keywords == nil {
			m.Keywords = []string{}
		}
		pageFile := filepath.Join(dir, "Page.qml")
		auditRes := pageAudit(dir, nil)
		auditOK := len(auditRes.Blocking) == 0
		auditErr := ""
		if !auditOK {
			auditErr = auditRes.Blocking[0].Message
		} else if _, statErr := os.Stat(pageFile); statErr != nil {
			auditOK = false
			auditErr = "missing Page.qml"
		}
		entries = append(entries, pageListEntry{
			ID:        m.ID,
			Title:     m.Title,
			Icon:      m.Icon,
			Group:     "Yours",
			Keywords:  m.Keywords,
			ForPlugin: m.ForPlugin,
			Dir:       dir,
			PageFile:  pageFile,
			PageURL:   "file://" + pageFile,
			Rows:      pageReadSchemaRows(dir),
			AuditOK:   auditOK,
			AuditErr:  auditErr,
		})
	}
	return entries, nil
}

func pageCmdList(args []string, pio pluginIO) int {
	set := pluginFlags("page list", "Usage: toren page list [--json]\n", pio)
	asJSON := set.Bool("json", false, "machine-readable JSON")
	if _, code, ok := pluginParse(set, args); !ok {
		return code
	}
	entries, err := pageCollectEntries()
	if err != nil {
		fmt.Fprintf(pio.err, "toren page list: %v\n", err)
		return exitFail
	}
	if *asJSON {
		body, _ := json.Marshal(entries)
		fmt.Fprintln(pio.out, string(body))
		return exitOK
	}
	if len(entries) == 0 {
		fmt.Fprintln(pio.out, "no user Settings pages installed")
		return exitOK
	}
	for _, e := range entries {
		status := "ok"
		if !e.AuditOK {
			status = "blocked: " + e.AuditErr
		}
		pluginNote := ""
		if e.ForPlugin != "" {
			pluginNote = "  plugin:" + e.ForPlugin
		}
		fmt.Fprintf(pio.out, "%-20s %-22s %-8s%s  %s\n", e.ID, e.Title, status, pluginNote, e.Dir)
	}
	return exitOK
}

func pageCmdRemove(args []string, pio pluginIO) int {
	set := pluginFlags("page remove", "Usage: toren page remove <id>\n", pio)
	positional, code, ok := pluginParse(set, args)
	if !ok {
		return code
	}
	if len(positional) != 1 {
		fmt.Fprintln(pio.err, "usage: toren page remove <id>")
		return exitUsage
	}
	id := positional[0]
	if !pluginIDRe.MatchString(id) {
		fmt.Fprintf(pio.err, "toren page remove: invalid id %q\n", id)
		return exitUsage
	}
	dir := filepath.Join(userHubPagesRoot(), id)
	if _, err := os.Stat(filepath.Join(dir, "manifest.json")); err != nil {
		fmt.Fprintf(pio.err, "toren page remove: user page %q not found under %s\n", id, userHubPagesRoot())
		return exitFail
	}
	if err := os.RemoveAll(dir); err != nil {
		fmt.Fprintf(pio.err, "toren page remove: %v\n", err)
		return exitFail
	}
	fmt.Fprintf(pio.out, "removed page %s\n", id)
	return exitOK
}

func pageCmdAudit(args []string, pio pluginIO) int {
	set := pluginFlags("page audit", "Usage: toren page audit <dir-or-id> [--json] [--allow RULE,...]\n", pio)
	asJSON := set.Bool("json", false, "findings as JSON")
	allowList := set.String("allow", "", "blocking rules to downgrade")
	positional, code, ok := pluginParse(set, args)
	if !ok {
		return code
	}
	if len(positional) != 1 {
		fmt.Fprintln(pio.err, "usage: toren page audit <dir-or-id> [--json] [--allow RULE,...]")
		return exitUsage
	}
	target := positional[0]
	dir := target
	if info, err := os.Stat(dir); err != nil || !info.IsDir() {
		cand := filepath.Join(userHubPagesRoot(), target)
		if info2, err2 := os.Stat(cand); err2 == nil && info2.IsDir() {
			dir = cand
		}
	}
	allow := map[string]bool{}
	for _, r := range strings.Split(*allowList, ",") {
		if r = strings.TrimSpace(r); r != "" {
			allow[r] = true
		}
	}
	res := pageAudit(dir, allow)
	pluginPrintAudit(pio.out, res, *asJSON)
	if len(res.Blocking) > 0 {
		return pluginFail(pio, "page audit", fmt.Errorf("%d blocking finding(s)", len(res.Blocking)))
	}
	return exitOK
}

// pluginSyncBundledPage copies a plugin's hub/ Settings page (if shipped with
// --with-page) into ~/.local/share/toren/hub/pages/<id> after auditing it.
func pluginSyncBundledPage(pluginDir, pluginID string, allowFindings bool) error {
	hubDir := filepath.Join(pluginDir, "hub")
	mPath := filepath.Join(hubDir, "manifest.json")
	raw, err := os.ReadFile(mPath)
	if err != nil {
		return nil // no bundled Settings page
	}
	var m pageManifest
	if err := json.Unmarshal(raw, &m); err != nil {
		return fmt.Errorf("invalid hub/manifest.json: %w", err)
	}
	if m.ID == "" {
		m.ID = pluginID
	}
	if !pluginIDRe.MatchString(m.ID) || pageBuiltinSections[m.ID] {
		return fmt.Errorf("page id %q is invalid or shadows a built-in section", m.ID)
	}
	res := pageAudit(hubDir, nil)
	if len(res.Blocking) > 0 && !allowFindings {
		return fmt.Errorf("%d blocking audit finding(s) in hub/", len(res.Blocking))
	}
	if m.ForPlugin == "" {
		m.ForPlugin = pluginID
	}
	destDir := filepath.Join(userHubPagesRoot(), m.ID)
	if err := os.MkdirAll(destDir, 0o755); err != nil {
		return err
	}
	if err := pluginCopyTree(hubDir, destDir); err != nil {
		_ = os.RemoveAll(destDir)
		return err
	}
	return nil
}

// pluginRemoveBundledPages deletes user Hub pages whose manifest declares forPlugin == pluginID.
func pluginRemoveBundledPages(pluginID string) {
	matches, _ := filepath.Glob(filepath.Join(userHubPagesRoot(), "*", "manifest.json"))
	for _, mPath := range matches {
		raw, err := os.ReadFile(mPath)
		if err != nil {
			continue
		}
		var m pageManifest
		if json.Unmarshal(raw, &m) == nil && m.ForPlugin == pluginID {
			_ = os.RemoveAll(filepath.Dir(mPath))
		}
	}
}
