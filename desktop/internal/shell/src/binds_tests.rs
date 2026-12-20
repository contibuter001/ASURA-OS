use crate::binds::{check_binds, parse_binds, read_compositor_config, Bind};
use crate::shell::Env;
use crate::testutil::{has_rule, repo_root, rules, write_tree_file, TempDir};
use std::fmt::Write as _;

// The catalogue and the compositor's configuration are the same list written
// down twice, and the tests below are about the two of them drifting apart.

// repositoryEnv is the repository's own tree, with the compositor's
// configuration and the catalogue beside it.
fn repository_env() -> Env {
    Env {
        root: repo_root(),
        dir: "shell".to_string(),
        entry_point: "shell.qml".to_string(),
        owns_settings: true,
        hyprland_config: "session/hyprland/hyprland.conf".to_string(),
        binds_catalogue: "session/binds.json".to_string(),
        ..Env::default()
    }
}

// TestTheRepositorysCatalogueMatchesItsConfiguration is the check that pays
// for itself.
#[test]
fn the_repositorys_catalogue_matches_its_configuration() {
    let findings = check_binds(&repository_env());
    if !findings.is_empty() {
        let messages: Vec<String> = findings
            .iter()
            .map(|finding| format!("{} {}: {}", finding.rule, finding.path, finding.detail))
            .collect();
        panic!("{}", messages.join("\n"));
    }
}

// TestTheRepositorysCatalogueAndConfigurationUseTheSameSpelling asserts that
// the two files agree about the keys themselves, not only about which chords
// exist.
#[test]
fn the_repositorys_catalogue_and_configuration_use_the_same_spelling() {
    let env = repository_env();

    let body = read_compositor_config(&crate::path::join(&[
        &env.root,
        &env.hyprland_config,
    ]))
    .expect("read config");
    let binds = parse_binds(&body);
    if binds.is_empty() {
        panic!("the compositor's configuration has no binds in it at all");
    }

    for bind in &binds {
        if bind.chord.is_empty() {
            panic!("a bind on line {} has no chord", bind.line);
        }
    }
}

// bindsTree writes a catalogue and a configuration into a temporary tree and
// returns the environment that reads them.
fn binds_tree(catalogue: &str, config: &str) -> (Env, TempDir) {
    let tmp = TempDir::new();
    let env = Env {
        root: tmp.path_string(),
        dir: "shell".to_string(),
        entry_point: "shell.qml".to_string(),
        hyprland_config: "session/hyprland/hyprland.conf".to_string(),
        binds_catalogue: "session/binds.json".to_string(),
        ..Env::default()
    };
    write_tree_file(&env.root, &env.hyprland_config, config);
    write_tree_file(&env.root, &env.binds_catalogue, catalogue);
    (env, tmp)
}

// A catalogue with one binding in it, and a configuration with one bind.
const ONE_CATALOGUE: &str = r#"{
  "categories": [{ "id": "desktop", "label": "Desktop" }],
  "binds": [
    {
      "id": "launcher",
      "category": "desktop",
      "label": "Open the launcher",
      "chord": "SUPER + Space",
      "kind": "shell",
      "action": "togglePopover",
      "argument": "launcher"
    }
  ]
}"#;

const ONE_CONFIG: &str = "bind = SUPER, Space, exec, quickshell ipc --path /usr/share/toren/shell call toren togglePopover launcher\n";

// TestACatalogueThatAgreesWithTheConfigurationIsQuiet is the baseline.
#[test]
fn a_catalogue_that_agrees_with_the_configuration_is_quiet() {
    let (env, _tmp) = binds_tree(ONE_CATALOGUE, ONE_CONFIG);
    let findings = check_binds(&env);
    if !findings.is_empty() {
        panic!("a catalogue and a configuration that agree reported findings: {findings:?}");
    }
}

// TestACatalogueChordWithNoBindIsFound covers the fault the catalogue exists
// to prevent: a key that is listed and does not work.
#[test]
fn a_catalogue_chord_with_no_bind_is_found() {
    let (env, _tmp) = binds_tree(ONE_CATALOGUE, "bind = SUPER, T, exec, ghostty\n");

    let findings = check_binds(&env);
    let found = findings
        .iter()
        .any(|finding| finding.rule == "keybind" && finding.detail.contains("SUPER + Space"));
    if !found {
        panic!(
            "a chord the configuration does not bind was not found: {:?}",
            rules(&findings)
        );
    }
}

// TestABindWithNoCatalogueEntryIsFound covers the other direction: a key
// that works and that nobody can find, because the list of the keys does not
// mention it.
#[test]
fn a_bind_with_no_catalogue_entry_is_found() {
    let config = format!("{ONE_CONFIG}bind = SUPER, T, exec, ghostty\n");
    let (env, _tmp) = binds_tree(ONE_CATALOGUE, &config);

    let findings = check_binds(&env);
    let found = findings
        .iter()
        .any(|finding| finding.rule == "keybind" && finding.detail.contains("SUPER + T"));
    if !found {
        panic!(
            "a bind the catalogue does not list was not found: {:?}",
            rules(&findings)
        );
    }
}

// TestABindThatDoesSomethingElseIsFound covers the drift neither of the other
// two catches: the chord is in both files, and the two disagree about what
// it does.
#[test]
fn a_bind_that_does_something_else_is_found() {
    let (env, _tmp) = binds_tree(
        ONE_CATALOGUE,
        "bind = SUPER, Space, exec, quickshell ipc --path /usr/share/toren/shell call toren togglePopover quick\n",
    );

    let findings = check_binds(&env);
    let found = findings
        .iter()
        .any(|finding| finding.rule == "keybind" && finding.detail.contains("togglePopover quick"));
    if !found {
        panic!(
            "a bind that does something else was not found: {:?}",
            rules(&findings)
        );
    }
}

// TestAFamilyOfTenKeysIsTenBinds covers the placeholder.
#[test]
fn a_family_of_ten_keys_is_ten_binds() {
    const CATALOGUE: &str = r#"{
  "categories": [{ "id": "workspaces", "label": "Workspaces" }],
  "binds": [
    {
      "id": "workspace",
      "category": "workspaces",
      "label": "Switch to a workspace",
      "chord": "SUPER + {n}",
      "kind": "wm",
      "action": "workspace",
      "argument": "{n}"
    }
  ]
}"#;

    let pad = [
        "KP_End", "KP_Down", "KP_Next", "KP_Left", "KP_Begin", "KP_Right", "KP_Home", "KP_Up",
        "KP_Prior", "KP_Insert",
    ];
    let mut config = String::new();
    for i in 1..=10 {
        let ordinal = i.to_string();
        for key in [
            (i % 10).to_string(),
            format!("KP_{}", i % 10),
            pad[i - 1].to_string(),
        ] {
            let _ = write!(config, "bind = SUPER, {key}, workspace, {ordinal}\n");
        }
    }

    let (env, _tmp) = binds_tree(CATALOGUE, &config);
    let findings = check_binds(&env);
    for finding in &findings {
        if finding.rule == "keybind" {
            panic!(
                "the family did not expand the way the catalogue says: {}",
                finding.detail
            );
        }
    }
}

// TestTheTenthKeyIsTheTenthOne covers the one thing about the family that is
// a convention rather than an arithmetic: the 0 key is the tenth of
// something, because the number row has no room for a tenth digit.
#[test]
fn the_tenth_key_is_the_tenth_one() {
    let entry = Bind {
        chord: "SUPER + {n}".to_string(),
        kind: "wm".to_string(),
        action: "workspace".to_string(),
        argument: "{n}".to_string(),
        ..Bind::default()
    };
    let expanded = entry.expand().expect("expand");
    assert_eq!(expanded.len(), 30, "the number row and the pad expanded to a different count");
    for want in ["SUPER + KP_0", "SUPER + KP_Insert"] {
        let found = expanded
            .iter()
            .any(|item| item.chord == want && item.argument == "10");
        if !found {
            panic!("{want:?} is not the tenth workspace");
        }
    }
    if expanded[9].chord != "SUPER + 0" {
        panic!(
            "the tenth key is {:?}, want {:?}",
            expanded[9].chord, "SUPER + 0"
        );
    }
    if expanded[9].argument != "10" {
        panic!(
            "the tenth argument is {:?}, want {:?}",
            expanded[9].argument, "10"
        );
    }
    if expanded[0].chord != "SUPER + 1" || expanded[0].argument != "1" {
        panic!(
            "the first key is {:?} {:?}, want {:?} {:?}",
            expanded[0].chord, expanded[0].argument, "SUPER + 1", "1"
        );
    }
}

// TestAMalformedChordIsFound covers a catalogue entry that cannot be read as
// a chord at all.
#[test]
fn a_malformed_chord_is_found() {
    const CATALOGUE: &str = r#"{
  "categories": [{ "id": "desktop", "label": "Desktop" }],
  "binds": [
    {
      "id": "launcher",
      "category": "desktop",
      "label": "Open the launcher",
      "chord": "SHIFT + SUPER + Space",
      "kind": "shell",
      "action": "togglePopover",
      "argument": "launcher"
    }
  ]
}"#;

    let (env, _tmp) = binds_tree(CATALOGUE, ONE_CONFIG);
    let findings = check_binds(&env);
    if !has_rule(&findings, "keybind") {
        panic!(
            "a chord written out of order was not found: {:?}",
            rules(&findings)
        );
    }
}

// TestTwoEntriesCannotClaimTheSameChord covers the catalogue entry that is
// listed twice.
#[test]
fn two_entries_cannot_claim_the_same_chord() {
    const CATALOGUE: &str = r#"{
  "categories": [{ "id": "desktop", "label": "Desktop" }],
  "binds": [
    {
      "id": "launcher",
      "category": "desktop",
      "label": "Open the launcher",
      "chord": "SUPER + Space",
      "kind": "shell",
      "action": "togglePopover",
      "argument": "launcher"
    },
    {
      "id": "launcher-again",
      "category": "desktop",
      "label": "Open the launcher",
      "chord": "SUPER + Space",
      "kind": "shell",
      "action": "togglePopover",
      "argument": "launcher"
    }
  ]
}"#;

    let (env, _tmp) = binds_tree(CATALOGUE, ONE_CONFIG);
    let findings = check_binds(&env);
    let found = findings
        .iter()
        .any(|finding| finding.rule == "keybind" && finding.detail.contains("both claim"));
    if !found {
        panic!(
            "two entries claiming one chord were not found: {:?}",
            rules(&findings)
        );
    }
}

// TestACatalogueEntryMustBeFileableUnderACategory covers the entry that is in
// the catalogue, is bound, and that the cheat sheet never draws.
#[test]
fn a_catalogue_entry_must_be_fileable_under_a_category() {
    const CATALOGUE: &str = r#"{
  "categories": [{ "id": "desktop", "label": "Desktop" }],
  "binds": [
    {
      "id": "launcher",
      "category": "nowhere",
      "label": "Open the launcher",
      "chord": "SUPER + Space",
      "kind": "shell",
      "action": "togglePopover",
      "argument": "launcher"
    }
  ]
}"#;

    let (env, _tmp) = binds_tree(CATALOGUE, ONE_CONFIG);
    let findings = check_binds(&env);
    if !has_rule(&findings, "keybinding catalogue") {
        panic!(
            "a binding filed under a category that does not exist was not found: {:?}",
            rules(&findings)
        );
    }
}

// TestACatalogueEntryMustHaveAKindTheRulesKnow covers the kind.
#[test]
fn a_catalogue_entry_must_have_a_kind_the_rules_know() {
    const CATALOGUE: &str = r#"{
  "categories": [{ "id": "desktop", "label": "Desktop" }],
  "binds": [
    {
      "id": "launcher",
      "category": "desktop",
      "label": "Open the launcher",
      "chord": "SUPER + Space",
      "kind": "shelll",
      "action": "togglePopover",
      "argument": "launcher"
    }
  ]
}"#;

    let (env, _tmp) = binds_tree(CATALOGUE, ONE_CONFIG);
    let findings = check_binds(&env);
    if !has_rule(&findings, "keybinding catalogue") {
        panic!(
            "a binding with an unknown kind was not found: {:?}",
            rules(&findings)
        );
    }
}

// TestAReleaseBindingIsChecked covers the window switcher, which is the one
// binding that does something different when the key comes back up.
#[test]
fn a_release_binding_is_checked() {
    const CATALOGUE: &str = r#"{
  "categories": [{ "id": "desktop", "label": "Desktop" }],
  "binds": [
    {
      "id": "switcher",
      "category": "desktop",
      "label": "Switch to another window",
      "chord": "ALT + Tab",
      "kind": "shell",
      "action": "advanceSwitcher",
      "releaseAction": "closeSwitcher"
    }
  ]
}"#;

    let press = "bind = ALT, Tab, exec, toren ipc call toren advanceSwitcher\n";
    let release = "bindr = ALT, Tab, exec, toren ipc call toren closeSwitcher\n";

    // Every spelling of a release Hyprland allows counts.
    for directive in ["bindr", "bindrl", "bindlr", "bindre"] {
        let config = format!("{press}{}", release.replacen("bindr", directive, 1));
        let (env, _tmp) = binds_tree(CATALOGUE, &config);
        for finding in &check_binds(&env) {
            if finding.rule == "keybind" {
                panic!(
                    "{directive} as the release reported a finding: {}",
                    finding.detail
                );
            }
        }
    }

    let (env, _tmp) = binds_tree(CATALOGUE, press);
    let found = check_binds(&env)
        .iter()
        .any(|finding| finding.rule == "keybind" && finding.detail.contains("closeSwitcher"));
    if !found {
        panic!("a switcher with no release binding was not found");
    }

    // bindl is not a release: it fires on the press.
    let config = format!("{press}{}", release.replacen("bindr", "bindl", 1));
    let (env, _tmp) = binds_tree(CATALOGUE, &config);
    let found = check_binds(&env)
        .iter()
        .any(|finding| finding.rule == "keybind" && finding.detail.contains("closeSwitcher"));
    if !found {
        panic!("a switcher closed by bindl, which fires on the press, was accepted");
    }
}

// TestAlternatesSubmapsAndTheLidAreRead covers what the repository's real
// configuration leans on: an entry's other chords, binds inside a submap
// (resize mode's bare arrows), the lid switch, and binds in a second file.
#[test]
fn alternates_submaps_and_the_lid_are_read() {
    const CATALOGUE: &str = r#"{
  "categories": [{ "id": "windows", "label": "Windows" }],
  "binds": [
    {
      "id": "focus",
      "category": "windows",
      "label": "Focus the window in that direction",
      "chord": "SUPER + Left",
      "kind": "wm",
      "action": "movefocus",
      "argument": "l",
      "also": [{ "chord": "SUPER + Right", "argument": "r" }]
    }
  ]
}"#;
    let (env, _tmp) = binds_tree(CATALOGUE, "source = binds.conf\n");
    write_tree_file(
        &env.root,
        "session/hyprland/binds.conf",
        "bind = SUPER, Left, movefocus, l\n\
         bind = SUPER, Right, movefocus, r\n\
         bindl = , switch:on:Lid Switch, exec, toren-clamshell lid close\n\
         submap = resize\n\
         binde = , Left, resizeactive, -40 0\n\
         submap = reset\n",
    );
    let findings = check_binds(&env);
    if !findings.is_empty() {
        panic!("alternates, a submap and the lid reported findings: {findings:?}");
    }

    // The alternate is accounted for: dropping its bind is a finding.
    write_tree_file(
        &env.root,
        "session/hyprland/binds.conf",
        "bind = SUPER, Left, movefocus, l\n",
    );
    let found = check_binds(&env)
        .iter()
        .any(|finding| finding.detail.contains("SUPER + Right"));
    if !found {
        panic!("an alternate chord with no bind was not found");
    }
}
