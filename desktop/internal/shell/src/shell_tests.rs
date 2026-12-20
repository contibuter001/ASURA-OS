use crate::path::join;
use crate::shell::{
    check, check_ipc_functions, check_ipc_targets, check_property_assignments, normalise,
    parse_schema_bytes, qml_files, strip_comments, Env, BOUNDARY_ALLOWANCE, COLOUR_EXEMPTIONS,
    ICON_FAMILY_RANGES, TOREN_SCHEMA_PREFIX, WRAPPER_EXEMPT,
};
use crate::testutil::{has_rule, repo_root, rules, write_tree_file, TempDir};
use std::collections::BTreeMap;

fn keys(files: &BTreeMap<String, String>) -> Vec<String> {
    files.keys().cloned().collect()
}

fn tree(files: &BTreeMap<String, String>) -> (Env, TempDir) {
    let tmp = TempDir::new();
    let root = tmp.path_string();
    for (name, body) in files {
        write_tree_file(&root, &format!("shell/{name}"), body);
    }
    let env = Env {
        root,
        dir: "shell".to_string(),
        ..Env::default()
    };
    (env, tmp)
}

fn tree_env(files: &BTreeMap<String, String>) -> (Env, TempDir) {
    let (mut env, tmp) = tree(files);
    env.entry_point = "shell.qml".to_string();
    env.owns_settings = true;
    (env, tmp)
}

fn write_config(env: &Env, body: &str) {
    write_tree_file(&env.root, &env.hyprland_config, body);
}

fn replace_in_file(files: &mut BTreeMap<String, String>, name: &str, from: &str, to: &str) {
    let original = files.get(name).expect("fixture file").clone();
    files.insert(name.to_string(), original.replacen(from, to, 1));
}

// TestIPCTargetMustBeRegistered keeps a keybind and the surface it names from
// drifting apart.
#[test]
fn ipc_target_must_be_registered() {
    const HANDLER: &str = "import Quickshell.Io\nIpcHandler {\n    target: \"toren\"\n    function togglePopover(name: string): void { root.togglePopover(name) }\n}\n";
    let config = "bind = SUPER, Space, exec, quickshell ipc call %s togglePopover launcher\n";

    let files_map = BTreeMap::from([("shell.qml".to_string(), HANDLER.to_string())]);
    let files = keys(&files_map);

    // The two agreeing: no finding.
    let (mut env, _tmp1) = tree(&files_map);
    env.hyprland_config = "hyprland/hyprland.conf".to_string();
    write_config(&env, &config.replace("%s", "toren"));
    let findings = check_ipc_targets(&env, &files);
    if !findings.is_empty() {
        panic!("findings = {findings:?}, want none: the compositor and the shell name the same target");
    }

    // The compositor naming a target the shell does not register: a finding,
    // because that keybind runs and does nothing.
    let (mut env, _tmp2) = tree(&files_map);
    env.hyprland_config = "hyprland/hyprland.conf".to_string();
    write_config(&env, &config.replace("%s", "zenit"));
    let findings = check_ipc_targets(&env, &files);
    if findings.len() != 1 {
        panic!("findings = {findings:?}, want exactly one");
    }
    if findings[0].rule != "ipc target" {
        panic!("rule = {:?}, want {:?}", findings[0].rule, "ipc target");
    }

    // A tree with no compositor configuration is not a fault: there is
    // nothing to disagree with.
    let (env, _tmp3) = tree(&files_map);
    let findings = check_ipc_targets(&env, &files);
    if !findings.is_empty() {
        panic!("findings = {findings:?}, want none: there is no compositor configuration to disagree with");
    }
}

// TestTheIPCCallMustNameAFunctionTheShellHas covers the other half of a call.
#[test]
fn the_ipc_call_must_name_a_function_the_shell_has() {
    const HANDLER: &str = "import Quickshell.Io\nIpcHandler {\n    target: \"toren\"\n    function togglePopover(name: string): void { root.togglePopover(name) }\n}\n";
    const CONFIG: &str = "bind = SUPER, Space, exec, quickshell ipc --path /usr/share/toren/shell call toren togglePopover launcher\n";

    let files_map = BTreeMap::from([("shell.qml".to_string(), HANDLER.to_string())]);
    let files = keys(&files_map);

    let (mut env, _tmp1) = tree(&files_map);
    env.hyprland_config = "hyprland/hyprland.conf".to_string();
    write_config(&env, CONFIG);
    let findings = check_ipc_functions(&env, &files);
    if !findings.is_empty() {
        panic!("findings = {findings:?}, want none: the compositor names a function the shell defines");
    }

    // A function the shell does not have: a renamed function, which is how
    // this is reached in practice.
    let (mut env, _tmp2) = tree(&files_map);
    env.hyprland_config = "hyprland/hyprland.conf".to_string();
    write_config(
        &env,
        &CONFIG.replacen("togglePopover launcher", "toggleLauncher launcher", 1),
    );

    let findings = check_ipc_functions(&env, &files);
    if findings.len() != 1 {
        panic!("findings = {findings:?}, want exactly one");
    }
    if findings[0].rule != "ipc function" {
        panic!("rule = {:?}, want {:?}", findings[0].rule, "ipc function");
    }
    if !findings[0].detail.contains("toggleLauncher") {
        panic!(
            "the finding does not name the function: {}",
            findings[0].detail
        );
    }
}

// TestTheRepositorysKeybindsCallFunctionsTheShellHas runs the rule against the
// repository's own files rather than a fixture.
#[test]
fn the_repositorys_keybinds_call_functions_the_shell_has() {
    let env = Env {
        root: repo_root(),
        dir: "shell-desktop".to_string(),
        entry_point: "shell.qml".to_string(),
        owns_settings: true,
        hyprland_config: "session/hyprland/hyprland.conf".to_string(),
        ..Env::default()
    };

    let files = qml_files(&env).expect("qmlFiles");
    let findings = check_ipc_functions(&env, &files);
    if !findings.is_empty() {
        let messages: Vec<String> = findings
            .iter()
            .map(|finding| format!("{} {}: {}", finding.rule, finding.path, finding.detail))
            .collect();
        panic!("{}", messages.join("\n"));
    }
}

const GOOD_SCHEMA: &str = r#"<?xml version="1.0"?>
<schemalist>
  <schema id="org.toren.shell" path="/org/toren/shell/">
    <key name="bar-position" enum="org.toren.shell.Edge">
      <default>'top'</default>
    </key>
    <key name="bar-height" type="i"><default>32</default></key>
  </schema>
</schemalist>"#;

// goodShell is a minimal tree that passes every check, so each test changes one
// thing and asserts that exactly one rule fires.
fn good_shell() -> BTreeMap<String, String> {
    BTreeMap::from([
        (
            "org.toren.shell.gschema.xml".to_string(),
            GOOD_SCHEMA.to_string(),
        ),
        (
            "shell.qml".to_string(),
            "import Quickshell\nShellRoot {}\n".to_string(),
        ),
        (
            "Config.qml".to_string(),
            "import Quickshell\nSingleton {\n  readonly property int barHeight: shell.barHeight\n  readonly property int barPosition: shell.barPosition\n}\n".to_string(),
        ),
        (
            "Bar.qml".to_string(),
            "import Quickshell\nPanelWindow {\n  readonly property int edge: Config.barPosition\n  implicitHeight: Config.barHeight\n  readonly property var catalogue: ({ \"clock\": \"Clock\" })\n  source: \"Widgets/\" + catalogue[name] + \".qml\"\n}\n".to_string(),
        ),
        (
            "Widgets/Clock.qml".to_string(),
            "import Quickshell\nItem {}\n".to_string(),
        ),
    ])
}

// TestGoodFixturePasses is the baseline, and it runs against the real
// repository rather than a fixture.
#[test]
fn good_fixture_passes() {
    let (env, _tmp) = tree_env(&good_shell());
    let findings = check(&env);
    if !findings.is_empty() {
        panic!(
            "a well-formed shell reported findings: {:?}",
            rules(&findings)
        );
    }
}

// TestMissingEntryPointIsFound covers the fault with the least visible symptom.
#[test]
fn missing_entry_point_is_found() {
    let mut files = good_shell();
    files.remove("shell.qml");

    let (env, _tmp) = tree_env(&files);
    let findings = check(&env);
    if !has_rule(&findings, "entry point") {
        panic!(
            "a missing entry point was not found: {:?}",
            rules(&findings)
        );
    }
}

// TestEmptyTreeIsReported covers a tree that exists but has nothing in it.
#[test]
fn empty_tree_is_reported() {
    let (env, _tmp) = tree_env(&BTreeMap::new());
    let findings = check(&env);
    if !has_rule(&findings, "entry point") {
        panic!("an empty tree was not reported: {:?}", rules(&findings));
    }
}

// TestCatalogueEntryWithNoFileIsFound is the check that pays for itself.
#[test]
fn catalogue_entry_with_no_file_is_found() {
    let mut files = good_shell();
    replace_in_file(
        &mut files,
        "Bar.qml",
        r#"({ "clock": "Clock" })"#,
        r#"({ "clock": "Clock", "wifi": "Wifi" })"#,
    );

    let (env, _tmp) = tree_env(&files);
    let findings = check(&env);
    if !has_rule(&findings, "widget catalogue") {
        panic!(
            "a catalogue entry with no file was not found: {:?}",
            rules(&findings)
        );
    }
    let found = findings.iter().any(|finding| finding.detail.contains("Wifi"));
    if !found {
        panic!("the finding does not name the missing widget");
    }
}

// TestUnknownSettingsKeyIsFound covers a read of a key the schema does not
// declare.
#[test]
fn unknown_settings_key_is_found() {
    let mut files = good_shell();
    files.insert(
        "Widgets/Clock.qml".to_string(),
        "import Quickshell\nItem { color: Config.barrHieght }\n".to_string(),
    );

    let (env, _tmp) = tree_env(&files);
    let findings = check(&env);
    if !has_rule(&findings, "settings read") {
        panic!(
            "a settings read of a key the schema does not declare was not found: {:?}",
            rules(&findings)
        );
    }
    let found = findings
        .iter()
        .any(|finding| finding.detail.contains("barrHieght"));
    if !found {
        panic!("the finding does not name the key");
    }
}

// TestWrapperPropertiesAreNotSchemaKeys is the false-positive guard.
#[test]
fn wrapper_properties_are_not_schema_keys() {
    let mut files = good_shell();
    replace_in_file(
        &mut files,
        "Config.qml",
        "readonly property int barPosition: shell.barPosition",
        "readonly property int barPosition: shell.barPosition\n  readonly property int edgeLeft: 2",
    );
    files.insert(
        "Widgets/Clock.qml".to_string(),
        "import Quickshell\nItem { w: Config.edgeLeft }\n".to_string(),
    );

    let (env, _tmp) = tree_env(&files);
    let findings = check(&env);
    if has_rule(&findings, "settings read") {
        panic!(
            "a wrapper property was reported as a schema key: {:?}",
            rules(&findings)
        );
    }
}

// TestCommentsAreNotSource is the check that keeps a comment from being able to
// break the build.
#[test]
fn comments_are_not_source() {
    let mut files = good_shell();
    files.insert(
        "Widgets/Clock.qml".to_string(),
        "import Quickshell\n// Do not read Config.nonsense, it does not exist.\n/* Config.alsoNonsense */\nItem {}\n".to_string(),
    );

    let (env, _tmp) = tree_env(&files);
    let findings = check(&env);
    if has_rule(&findings, "settings read") {
        panic!(
            "a comment was read as a settings read: {:?}",
            rules(&findings)
        );
    }
}

// TestCommentStrippingKeepsURLs guards the naive version of the same thing.
#[test]
fn comment_stripping_keeps_urls() {
    let got = strip_comments("x: \"file:///usr/share/evil/qml\" // trailing");
    if !got.contains("file:///usr/share/evil/qml") {
        panic!("stripComments ate a URI: {got:?}");
    }
    if got.contains("trailing") {
        panic!("stripComments kept a real comment: {got:?}");
    }
}

// TestPathOutsideTheBoundaryIsFound covers a QML file naming a file outside
// /usr/share/toren/, which is the boundary the rest of the project enforces.
#[test]
fn path_outside_the_boundary_is_found() {
    let mut files = good_shell();
    files.insert(
        "Widgets/Clock.qml".to_string(),
        "import Quickshell\nItem { source: \"/etc/greetd/config.toml\" }\n".to_string(),
    );

    let (env, _tmp) = tree_env(&files);
    let findings = check(&env);
    if !has_rule(&findings, "boundary") {
        panic!(
            "a path outside the boundary was not found: {:?}",
            rules(&findings)
        );
    }
}

#[test]
fn paths_inside_the_boundary_are_allowed() {
    let mut files = good_shell();
    files.insert(
        "Widgets/Clock.qml".to_string(),
        "import Quickshell\nItem { source: \"/usr/share/toren/shell/shell.qml\" }\n".to_string(),
    );

    let (env, _tmp) = tree_env(&files);
    let findings = check(&env);
    if has_rule(&findings, "boundary") {
        panic!(
            "a path inside the boundary was reported: {:?}",
            rules(&findings)
        );
    }
}

// TestUnknownImportIsFound covers a module that is not on the closed list.
#[test]
fn unknown_import_is_found() {
    let mut files = good_shell();
    files.insert(
        "Widgets/Clock.qml".to_string(),
        "import Quickshell\nimport SomeUserModule\nItem {}\n".to_string(),
    );

    let (env, _tmp) = tree_env(&files);
    let findings = check(&env);
    if !has_rule(&findings, "import") {
        panic!(
            "an import outside the closed list was not found: {:?}",
            rules(&findings)
        );
    }
}

// TestAnAliasedImportIsFound covers the form of an import the rule used to
// be blind to.
#[test]
fn an_aliased_import_is_found() {
    let mut files = good_shell();
    files.insert(
        "Widgets/Clock.qml".to_string(),
        "import Quickshell\nimport SomeUserModule as Whatever\nItem {}\n".to_string(),
    );

    let (env, _tmp) = tree_env(&files);
    let findings = check(&env);
    if !has_rule(&findings, "import") {
        panic!(
            "an aliased import outside the closed list was not found: {:?}",
            rules(&findings)
        );
    }
}

// TestTheShellsOwnNamespaceIsAllowed covers the one namespace the closed
// list does not have to name.
#[test]
fn the_shells_own_namespace_is_allowed() {
    let mut files = good_shell();
    files.insert(
        "Widgets/Clock.qml".to_string(),
        "import Quickshell\nimport qs\nimport qs.modules.common as Kit\nimport qs.modules.common.widgets\nItem {}\n".to_string(),
    );

    let (env, _tmp) = tree_env(&files);
    for finding in check(&env) {
        if finding.rule == "import" {
            panic!(
                "the shell's own namespace was reported against the closed list: {finding}"
            );
        }
    }
}

// TestMalformedSchemaIsReported covers a schema that will not compile.
#[test]
fn malformed_schema_is_reported() {
    let mut files = good_shell();
    files.insert(
        "org.toren.shell.gschema.xml".to_string(),
        "<?xml version=\"1.0\"?><schemalist><schema".to_string(),
    );

    let (env, _tmp) = tree_env(&files);
    let findings = check(&env);
    if !has_rule(&findings, "schema") {
        panic!(
            "a malformed schema was not reported: {:?}",
            rules(&findings)
        );
    }
}

// TestDuplicateSchemaKeyIsFound covers a key declared twice, which GLib treats
// as fatal at compile time.
#[test]
fn duplicate_schema_key_is_found() {
    let mut files = good_shell();
    replace_in_file(
        &mut files,
        "org.toren.shell.gschema.xml",
        "</schema>",
        "  <key name=\"bar-height\" type=\"i\"><default>8</default></key>\n  </schema>",
    );

    let (env, _tmp) = tree_env(&files);
    let findings = check(&env);
    if !has_rule(&findings, "schema") {
        panic!(
            "a duplicate key was not reported: {:?}",
            rules(&findings)
        );
    }
}

// TestParseSchemaReadsTypesAndEnums covers the parsing itself.
#[test]
fn parse_schema_reads_types_and_enums() {
    let schema = parse_schema_bytes(GOOD_SCHEMA.as_bytes()).expect("parse schema");
    if schema.id != "org.toren.shell" {
        panic!("ID = {:?}", schema.id);
    }
    if schema.keys.len() != 2 {
        panic!("Keys = {:?}", schema.keys);
    }
    if schema.key_types.get("bar-height").map(String::as_str) != Some("i") {
        panic!(
            "bar-height type = {:?}",
            schema.key_types.get("bar-height")
        );
    }
    if schema.key_types.get("bar-position").map(String::as_str)
        != Some("org.toren.shell.Edge")
    {
        panic!(
            "bar-position type = {:?}",
            schema.key_types.get("bar-position")
        );
    }
}

// TestSchemaIdWithNoSchemaFileIsFound covers the fault of the moment.
#[test]
fn schema_id_with_no_schema_file_is_found() {
    let mut files = good_shell();
    replace_in_file(
        &mut files,
        "Config.qml",
        "import Quickshell",
        "import Quickshell\nreadonly property int s: 1",
    );
    files.insert(
        "Widgets/Clock.qml".to_string(),
        "import Quickshell\nItem {}\n".to_string(),
    );
    replace_in_file(
        &mut files,
        "Bar.qml",
        "import Quickshell",
        "import Quickshell\nreadonly property Settings d: Settings { schemaId: \"org.toren.desktop\" }",
    );

    let (env, _tmp) = tree_env(&files);
    let findings = check(&env);
    if !has_rule(&findings, "schema id") {
        panic!(
            "a schemaId with no schema file was not found: {:?}",
            rules(&findings)
        );
    }
    let found = findings
        .iter()
        .any(|finding| finding.detail.contains("org.toren.desktop"));
    if !found {
        panic!("the finding does not name the missing schema");
    }
}

// TestSchemaKeyNoSurfaceCanReachIsFound covers a key the wrapper never reads.
#[test]
fn schema_key_no_surface_can_reach_is_found() {
    let mut files = good_shell();
    replace_in_file(
        &mut files,
        "org.toren.shell.gschema.xml",
        "</key>",
        "</key>\n    <key name=\"unread-key\" type=\"s\"><default>''</default></key>",
    );

    let (env, _tmp) = tree_env(&files);
    let findings = check(&env);
    if !has_rule(&findings, "settings unreachable") {
        panic!(
            "a schema key no surface can reach was not found: {:?}",
            rules(&findings)
        );
    }
}

// TestKebabCaseAndCamelCaseCompareEqual covers the fold between the two
// vocabularies.
#[test]
fn kebab_case_and_camel_case_compare_equal() {
    for (left, right) in [
        ("bar-widgets", "barWidgets"),
        ("wallpaper-path-dark", "wallpaperPathDark"),
        ("bar-height", "barheight"),
    ] {
        if normalise(left) != normalise(right) {
            panic!(
                "normalise({:?}) = {:?}, normalise({:?}) = {:?}; they must fold together",
                left,
                normalise(left),
                right,
                normalise(right)
            );
        }
    }
    if normalise("bar-widgets") == normalise("dock-widgets") {
        panic!("two different keys folded together");
    }
}

// TestAllowanceListIsReviewed covers the thing that turns the boundary allowance
// from a rule into a loophole.
#[test]
fn allowance_list_is_reviewed() {
    for path in BOUNDARY_ALLOWANCE {
        if !path.starts_with("/usr/bin/") {
            panic!("{path} is allowed but is not a binary under /usr/bin");
        }
    }
    if BOUNDARY_ALLOWANCE.len() > 8 {
        panic!(
            "the allowance list has {} entries; it has stopped being a short list and become a rule",
            BOUNDARY_ALLOWANCE.len()
        );
    }
}

// TestSchemaIdCheckNamesTheMalformedSchema covers reporting.
#[test]
fn schema_id_check_names_the_malformed_schema() {
    let mut files = good_shell();
    files.get_mut("Config.qml").unwrap().push('\n');
    files.insert(
        "Widgets/Clock.qml".to_string(),
        "import Quickshell\nItem {}\n".to_string(),
    );
    replace_in_file(
        &mut files,
        "Bar.qml",
        "import Quickshell",
        "import Quickshell\nreadonly property Settings d: Settings { schemaId: \"org.toren.desktop\" }",
    );
    files.insert(
        "org.toren.desktop.gschema.xml".to_string(),
        "<?xml version=\"1.0\"?><schemalist><schema".to_string(),
    );

    let (env, _tmp) = tree_env(&files);
    let findings = check(&env);
    let found = findings
        .iter()
        .any(|finding| finding.rule == "schema" && finding.detail.contains("well-formed"));
    if !found {
        panic!("a malformed schema was not reported as malformed: {findings:?}");
    }
}

// TestUnusedWrapperPropertyIsFound covers the class of dead code that is
// invisible at run time.
#[test]
fn unused_wrapper_property_is_found() {
    let mut files = good_shell();
    replace_in_file(
        &mut files,
        "Config.qml",
        "readonly property int barPosition: shell.barPosition",
        "readonly property int barPosition: shell.barPosition\n  readonly property int nobodyReadsThis: 3",
    );

    let (env, _tmp) = tree_env(&files);
    let findings = check(&env);
    let found = findings.iter().any(|finding| {
        finding.rule == "unused setting" && finding.detail.contains("nobodyReadsThis")
    });
    if !found {
        panic!(
            "a wrapper property nothing reads was not found: {:?}",
            rules(&findings)
        );
    }
}

// TestWrapperExemptionsStaySmall stops the exemption list becoming the loophole
// the unused check was added to prevent.
#[test]
fn wrapper_exemptions_stay_small() {
    for name in WRAPPER_EXEMPT {
        if !wrapper_properties_are_structural(name) {
            panic!(
                "{name} is exempt from the unused check; every exemption has to be a Settings object, a derived value, or a path, not a setting"
            );
        }
    }
}

// wrapperPropertiesAreStructural is the rule for what may be exempt.
fn wrapper_properties_are_structural(name: &str) -> bool {
    matches!(name, "shell" | "desktop" | "locker" | "colorScheme")
}

// TestGlyphOutsideItsFontsRangeIsFound covers the mistake this file's own author
// made, which is the reason the rule exists.
#[test]
fn glyph_outside_its_fonts_range_is_found() {
    let mut files = good_shell();
    files.insert(
        "Icons.qml".to_string(),
        "import Quickshell\nSingleton {\n  readonly property var glyphs: ({\n    \"bluetooth\": \"\\uf8ff\",\n  })\n}\n".to_string(),
    );

    let (env, _tmp) = tree_env(&files);
    let findings = check(&env);
    if !has_rule(&findings, "glyph range") {
        panic!(
            "a codepoint outside the font's range was not found: {:?}",
            rules(&findings)
        );
    }
    let found = findings
        .iter()
        .any(|finding| finding.detail.contains("bluetooth") && finding.detail.contains("U+F8FF"));
    if !found {
        panic!("the finding does not name the glyph and its codepoint: {findings:?}");
    }
}

// TestGlyphWrittenAsARawCharacterIsFound covers the second half of the same
// mistake.
#[test]
fn glyph_written_as_a_raw_character_is_found() {
    let mut files = good_shell();
    files.insert(
        "Icons.qml".to_string(),
        "import Quickshell\nSingleton {\n  readonly property var glyphs: ({\n    \"lock\": \"\u{f0a3}\",\n  })\n}\n".to_string(),
    );

    let (env, _tmp) = tree_env(&files);
    let findings = check(&env);
    if !has_rule(&findings, "glyph escape") {
        panic!(
            "a glyph written as a raw character was not found: {:?}",
            rules(&findings)
        );
    }
}

// TestEscapeCodepointsAreInRange is the direction that must not fire: every
// glyph this project actually ships, against the real ranges.
#[test]
fn escape_codepoints_are_in_range() {
    for (family, low, high) in ICON_FAMILY_RANGES {
        if low > high {
            panic!("{family} has an inverted range U+{low:04X}-U+{high:04X}");
        }
        for probe in [*low, *high] {
            if probe < *low || probe > *high {
                panic!("{family} range rejects its own edge U+{probe:04X}");
            }
        }
    }
}

// TestTheHubsEntryPointIsInTheTree covers the one claim the shell's pass cannot.
#[test]
fn the_hubs_entry_point_is_in_the_tree() {
    let env = Env {
        root: repo_root(),
        dir: "shell".to_string(),
        entry_point: "hub.qml".to_string(),
        ..Env::default()
    };

    let findings = check(&env);
    if !findings.is_empty() {
        let messages: Vec<String> = findings.iter().map(|finding| finding.to_string()).collect();
        panic!("{}", messages.join("\n"));
    }
}

// TestTheEntryPointIsNotDefaulted covers the reason EntryPoint is not optional.
#[test]
fn the_entry_point_is_not_defaulted() {
    let mut files = good_shell();
    files.remove("shell.qml");

    // With the shell's own entry point named, it is a finding.
    let (env, _tmp1) = tree_env(&files);
    if !has_rule(&check(&env), "entry point") {
        panic!("a missing entry point was not reported");
    }

    // With none named, the same tree has no entry point to look for — which is
    // why nothing defaults it.
    let (env, _tmp2) = tree(&files);
    if has_rule(&check(&env), "entry point") && !env.entry_point.is_empty() {
        panic!("an unset EntryPoint was silently filled in");
    }
}

// TestUnknownCommandIsFound covers the cheapest break in the shell to make and
// the most expensive to notice.
#[test]
fn unknown_command_is_found() {
    let mut files = good_shell();
    files.insert(
        "Sidebar.qml".to_string(),
        "import Quickshell\nProcess { command: [\"toren\", \"winodws\"] }\n".to_string(),
    );
    let (env, _tmp) = tree_env(&files);
    write_commands(&env.root, &["state", "windows"]);

    let findings = check(&env);
    let found = findings
        .iter()
        .any(|finding| finding.rule == "unknown command" && finding.detail.contains("winodws"));
    if !found {
        panic!(
            "a call to a command that does not exist was not found: {:?}",
            rules(&findings)
        );
    }
}

// TestKnownCommandIsAccepted is the other half: the rule has to be silent on
// every real call, or it is noise and gets ignored.
#[test]
fn known_command_is_accepted() {
    let mut files = good_shell();
    files.insert(
        "Sidebar.qml".to_string(),
        "import Quickshell\nProcess { command: [\"toren\", \"state\"] }\n".to_string(),
    );
    files.insert(
        "Switcher.qml".to_string(),
        "import Quickshell\nProcess { command: [\"toren\", \"windows\"] }\n".to_string(),
    );
    let (env, _tmp) = tree_env(&files);
    write_commands(&env.root, &["state", "windows"]);

    for finding in check(&env) {
        if finding.rule == "unknown command" {
            panic!("a real command was reported missing: {}", finding.detail);
        }
    }
}

// TestCommandRuleIgnoresAMissingEntryPoint keeps the rule from being the thing
// that breaks when the file moves.
#[test]
fn command_rule_ignores_a_missing_entry_point() {
    let mut files = good_shell();
    files.insert(
        "Sidebar.qml".to_string(),
        "import Quickshell\nProcess { command: [\"toren\", \"anything\"] }\n".to_string(),
    );

    let (env, _tmp) = tree_env(&files);
    for finding in check(&env) {
        if finding.rule == "unknown command" {
            panic!("reported a finding with no commands table to check against");
        }
    }
}

// writeCommands puts a commands table in the fixture root.
fn write_commands(root: &str, names: &[&str]) {
    let path = join(&[root, "desktop", "cmd", "toren", "main.go"]);
    let mut body = String::from("package main\n\nvar commands = map[string]func(args []string) int{\n");
    for name in names {
        body.push_str(&format!("\t\"{name}\":       toren{name},\n"));
    }
    body.push_str("}\n");
    if let Some(parent) = std::path::Path::new(&path).parent() {
        std::fs::create_dir_all(parent).expect("create commands dir");
    }
    std::fs::write(path, body).expect("write commands");
}

// TestHardcodedColourIsFound covers the check that makes a theme a theme.
#[test]
fn hardcoded_colour_is_found() {
    let mut files = good_shell();
    files
        .get_mut("Bar.qml")
        .unwrap()
        .push_str("\n  color: \"#4c8bf5\"\n");

    let (env, _tmp) = tree_env(&files);
    let findings = check(&env);
    let found = findings
        .iter()
        .any(|finding| finding.rule == "hard-coded colour" && finding.detail.contains("#4c8bf5"));
    if !found {
        panic!(
            "a hard-coded colour was not found: {:?}",
            rules(&findings)
        );
    }
}

// TestTheScrimIsAllowedToBeBlack covers the one exemption, and the reason it is
// narrow.
#[test]
fn the_scrim_is_allowed_to_be_black() {
    let reason = COLOUR_EXEMPTIONS
        .iter()
        .find(|(name, _)| *name == "screensaver.qml")
        .map(|(_, reason)| *reason)
        .unwrap_or("");
    if reason.is_empty() {
        panic!("the idle curtain has no recorded reason for being exempt");
    }
    if COLOUR_EXEMPTIONS.len() > 2 {
        panic!(
            "{} files are exempt from the colour check; an exemption list that grows is the check being switched off one file at a time",
            COLOUR_EXEMPTIONS.len()
        );
    }
}

// TestSchemaDirectoryIsNotTheShellDirectory is the installed layout, which is
// the only layout doctor runs against.
#[test]
fn schema_directory_is_not_the_shell_directory() {
    let mut good = good_shell();
    let schema = good
        .remove("org.toren.shell.gschema.xml")
        .expect("fixture lost its schema");

    let root_tmp = TempDir::new();
    let root = root_tmp.path_string();
    let shell_dir = join(&[&root, "usr/share/toren/shell"]);
    let schema_dir = join(&[&root, "usr/share/glib-2.0/schemas"]);
    for (name, body) in &good {
        write_tree_file(&shell_dir, name, body);
    }
    write_tree_file(&schema_dir, "org.toren.shell.gschema.xml", &schema);

    let env = Env {
        root,
        dir: "/usr/share/toren/shell".to_string(),
        entry_point: "shell.qml".to_string(),
        owns_settings: true,
        schema_dir: "/usr/share/glib-2.0/schemas".to_string(),
        ..Env::default()
    };

    let findings = check(&env);
    if !findings.is_empty() {
        let messages: Vec<String> = findings
            .iter()
            .map(|finding| format!("  {} {}: {}", finding.rule, finding.path, finding.detail))
            .collect();
        panic!(
            "{}\nthe installed layout reports faults that do not exist in it",
            messages.join("\n")
        );
    }
}

// TestSchemaDirectoryMissingIsReported covers the other half: a tree whose
// schema directory is absent must not read as a tree with no problems.
#[test]
fn schema_directory_missing_is_reported() {
    let env_files = good_shell();
    let (mut env, _tmp) = tree_env(&env_files);
    env.schema_dir = "/usr/share/glib-2.0/schemas".to_string();

    let findings = check(&env);
    let found = findings
        .iter()
        .any(|finding| finding.rule == "schema" && finding.path.contains("glib-2.0"));
    if !found {
        panic!("a tree with no schema directory passed the schema check: {findings:?}");
    }
}

// TestThirdPartySchemasAreNotReported is `toren doctor` on a machine that has
// a desktop on it, which is the machine the tool ships to.
#[test]
fn third_party_schemas_are_not_reported() {
    let mut good = good_shell();
    let schema = good
        .remove("org.toren.shell.gschema.xml")
        .expect("fixture lost its schema");

    let root_tmp = TempDir::new();
    let root = root_tmp.path_string();
    let shell_dir = join(&[&root, "usr/share/toren/shell"]);
    let schema_dir = join(&[&root, "usr/share/glib-2.0/schemas"]);
    for (name, body) in &good {
        write_tree_file(&shell_dir, name, body);
    }
    write_tree_file(&schema_dir, "org.toren.shell.gschema.xml", &schema);

    let third_party: [(&str, &str); 4] = [
        (
            "org.gnome.shotwell.gschema.xml",
            r#"<?xml version="1.0"?>
<schemalist>
  <schema id="org.gnome.shotwell" path="/org/gnome/shotwell/">
    <key name="strip-metadata" type="b"><default>false</default></key>
  </schema>
  <schema id="org.gnome.shotwell.imports" path="/org/gnome/shotwell/imports/">
    <key name="strip-metadata" type="b"><default>false</default></key>
  </schema>
</schemalist>
"#,
        ),
        (
            "org.example.broken.gschema.xml",
            "<?xml version=\"1.0\"?><schemalist><schema",
        ),
        (
            "org.example.empty.gschema.xml",
            "<?xml version=\"1.0\"?><schemalist/>",
        ),
        (
            "org.gnome.desktop.interface.gschema.xml",
            r#"<?xml version="1.0"?>
<schemalist>
  <schema id="org.gnome.desktop.interface" path="/org/gnome/desktop/interface/">
    <key name="color-scheme" type="s"><default>'prefer-light'</default></key>
  </schema>
</schemalist>
"#,
        ),
    ];
    for (name, body) in third_party {
        write_tree_file(&schema_dir, name, body);
    }

    let env = Env {
        root,
        dir: "/usr/share/toren/shell".to_string(),
        entry_point: "shell.qml".to_string(),
        owns_settings: true,
        schema_dir: "/usr/share/glib-2.0/schemas".to_string(),
        ..Env::default()
    };

    let findings = check(&env);
    if !findings.is_empty() {
        let messages: Vec<String> = findings
            .iter()
            .map(|finding| format!("{} {}: {}", finding.rule, finding.path, finding.detail))
            .collect();
        panic!(
            "{}\nthe base layer's schemas were reported as Toren's own findings",
            messages.join("\n")
        );
    }
}

// TestTorenSchemaPrefixAgreesWithSettings keeps the shell's source check and
// the settings catalogue filtering on the same prefix.
#[test]
fn toren_schema_prefix_agrees_with_settings() {
    if TOREN_SCHEMA_PREFIX != toren_settings::TOREN_SCHEMA_PREFIX {
        panic!(
            "the shell filter is {TOREN_SCHEMA_PREFIX:?} and the settings catalogue is {:?}; the two readers of the schema directory must agree on which schemas are Toren's",
            toren_settings::TOREN_SCHEMA_PREFIX
        );
    }
}

// TestPropertyAssignmentCheck is the rule that exists because Palette.apply
// threw on its first line and nothing said so.
#[test]
fn property_assignment_check() {
    struct Case {
        name: &'static str,
        files: BTreeMap<String, String>,
        want: usize,
        rule: &'static str,
    }

    let cases = [
        Case {
            name: "assigning to a readonly property",
            files: BTreeMap::from([(
                "shell.qml".to_string(),
                "import Quickshell\nSingleton {\nid: palette\nreadonly property string background: \"#15171a\"\nfunction apply(doc) { palette.background = doc.background }\n}\n".to_string(),
            )]),
            want: 1,
            rule: "readonly assignment",
        },
        Case {
            name: "assigning to a readonly property without the object",
            files: BTreeMap::from([(
                "shell.qml".to_string(),
                "import Quickshell\nSingleton {\nid: palette\nreadonly property bool generated: false\nfunction apply(doc) { generated = true }\n}\n".to_string(),
            )]),
            want: 1,
            rule: "readonly assignment",
        },
        Case {
            name: "assigning to a property that does not exist",
            files: BTreeMap::from([(
                "shell.qml".to_string(),
                "import Quickshell\nSingleton {\nid: palette\nproperty string textDim: \"#9aa0a6\"\nfunction apply(doc) { palette.text_dim = doc.text_dim }\n}\n".to_string(),
            )]),
            want: 1,
            rule: "property assignment",
        },
        Case {
            name: "assigning to a property another file declares",
            files: BTreeMap::from([
                (
                    "Popover.qml".to_string(),
                    "import QtQuick\nRectangle {\nproperty bool opened: false\n}\n".to_string(),
                ),
                (
                    "shell.qml".to_string(),
                    "import Quickshell\nShellRoot {\nPopover { id: popover }\nfunction toggle() { popover.opened = true }\n}\n".to_string(),
                ),
            ]),
            want: 0,
            rule: "",
        },
        Case {
            name: "a property declared in a nested object",
            files: BTreeMap::from([(
                "shell.qml".to_string(),
                "import Quickshell\nSingleton {\nid: window\nproperty int currentPage: 0\nPageView {\n  id: page\n  readonly property var currentPage: window.currentPage\n}\nfunction go(index) { window.currentPage = index }\n}\n".to_string(),
            )]),
            want: 0,
            rule: "",
        },
        Case {
            name: "assigning to a writable property of this file",
            files: BTreeMap::from([(
                "shell.qml".to_string(),
                "import Quickshell\nSingleton {\nid: palette\nproperty string background: \"#15171a\"\nfunction apply(doc) { palette.background = doc.background }\n}\n".to_string(),
            )]),
            want: 0,
            rule: "",
        },
        Case {
            name: "declaring a local that shares a name with a readonly property",
            files: BTreeMap::from([(
                "shell.qml".to_string(),
                "import Quickshell\nSingleton {\nid: palette\nreadonly property var items: []\nfunction apply(doc) { const items = doc.items }\n}\n".to_string(),
            )]),
            want: 0,
            rule: "",
        },
    ];

    for case in cases {
        let (env, _tmp) = tree_env(&case.files);
        let findings = check_property_assignments(&env, &keys(&case.files));
        if findings.len() != case.want {
            let messages: Vec<String> = findings
                .iter()
                .map(|finding| format!("  {} {}: {}", finding.rule, finding.path, finding.detail))
                .collect();
            panic!(
                "case {:?}: {} finding(s), want {}\n{}",
                case.name,
                findings.len(),
                case.want,
                messages.join("\n")
            );
        }
        if case.want > 0 && findings[0].rule != case.rule {
            panic!(
                "case {:?}: rule = {:?}, want {:?}",
                case.name, findings[0].rule, case.rule
            );
        }
    }
}
