use super::*;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

static COUNTER: AtomicU64 = AtomicU64::new(0);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "toren-hub-test-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&path).unwrap();
        TempDir { path }
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn write(dir: &TempDir, name: &str, body: &str) {
    fs::write(dir.path.join(name), body).unwrap();
}

/// The settings this project actually ships.
///
/// The invariant is checked against the real schemas rather than a fixture,
/// because a registry and a schema that agree in a fixture can still disagree in
/// the repository, and the whole point is that they are two lists.
fn real_catalogue() -> Catalogue {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../shell");
    toren_settings::load(&dir)
        .unwrap_or_else(|error| panic!("loading {}: {error}", dir.display()))
}

fn temp_catalogue(dir: &TempDir) -> Catalogue {
    toren_settings::load(&dir.path).unwrap()
}

/// The invariant, stated as the architecture record states it.
#[test]
fn every_setting_has_a_page_and_every_page_has_commands() {
    let findings = check(&real_catalogue());
    for finding in &findings {
        panic!("{finding}");
    }
    assert!(findings.is_empty());
}

/// Covers the registry itself rather than its agreement with the schemas.
///
/// A page with no slug cannot be addressed from a command line, and a page with
/// no keys is an entry in the navigation that goes nowhere — which is a control
/// the user can see and use that does nothing.
#[test]
fn pages_are_well_formed() {
    let hub = Hub::default();
    let mut seen = BTreeSet::new();

    for page in &hub.pages {
        assert!(
            !page.slug.is_empty(),
            "page {:?} has no slug, so it cannot be addressed",
            page.title
        );
        assert!(
            seen.insert(page.slug.clone()),
            "slug {:?} is used twice",
            page.slug
        );

        assert!(
            !page.title.is_empty(),
            "page {:?} has no title",
            page.slug
        );
        assert!(
            !page.keys.is_empty(),
            "page {:?} has no settings; it is a navigation entry that goes nowhere",
            page.slug
        );
    }
}

/// Covers the first direction.
///
/// A key with no page is a setting the user can change only by remembering a
/// command line: it exists, it works, and it is undiscoverable.
#[test]
fn setting_with_no_page_is_found() {
    let dir = TempDir::new();
    write(
        &dir,
        "org.toren.test.gschema.xml",
        r#"<?xml version="1.0"?>
<schemalist>
  <schema id="org.toren.test" path="/org/toren/test/">
    <key name="orphan" type="b"><default>false</default></key>
  </schema>
</schemalist>"#,
    );
    let catalogue = temp_catalogue(&dir);

    let findings = check(&catalogue);
    let found = findings
        .iter()
        .any(|finding| finding.r#ref == "org.toren.test.orphan");
    assert!(
        found,
        "a setting with no page was not found: {findings:?}"
    );
}

/// Covers the second direction, and it is the one that matters.
///
/// A page showing a setting no schema declares is a control the user can see
/// and use, and it either writes dconf behind the control tool's back or does
/// nothing at all.
#[test]
fn page_showing_a_setting_that_does_not_exist() {
    let dir = TempDir::new();
    // Every setting the pages name, except one.
    write(
        &dir,
        "org.toren.test.gschema.xml",
        r#"<?xml version="1.0"?>
<schemalist>
  <schema id="org.toren.desktop" path="/org/toren/desktop/">
    <key name="color-scheme" type="s"><default>''</default></key>
  </schema>
</schemalist>"#,
    );
    let catalogue = temp_catalogue(&dir);

    let findings = check(&catalogue);
    let found = findings
        .iter()
        .any(|finding| finding.reason.contains("inert"));
    assert!(
        found,
        "a page showing a setting that does not exist was not reported: {findings:?}"
    );
}

/// Covers the third shape.
///
/// Two pages editing one setting is not a duplicate — it is two places for them
/// to disagree about what the value is, and neither one is wrong.
#[test]
fn two_pages_owning_one_setting_is_found() {
    let mut hub = Hub::default();
    hub.pages = vec![
        Page {
            slug: "one".to_string(),
            title: "One".to_string(),
            summary: String::new(),
            keys: vec!["org.toren.desktop.color-scheme".to_string()],
        },
        Page {
            slug: "two".to_string(),
            title: "Two".to_string(),
            summary: String::new(),
            keys: vec!["org.toren.desktop.color-scheme".to_string()],
        },
    ];

    let findings = hub.check(&real_catalogue());
    let found = findings
        .iter()
        .any(|finding| finding.reason.contains("also owned by"));
    assert!(
        found,
        "two pages owning one setting was not reported: {findings:?}"
    );
}

/// Keeps the exception to the invariant honest.
///
/// A setting on the Unread list has no page on purpose. If it is also on a page
/// the list is wrong, and if no schema declares it the entry is a leftover; either
/// way the list would go on excusing settings it no longer describes.
#[test]
fn unread_list_stays_true() {
    let mut hub = Hub::default();
    hub.pages = vec![Page {
        slug: "one".to_string(),
        title: "One".to_string(),
        summary: String::new(),
        keys: vec!["org.toren.desktop.idle-dim-seconds".to_string()],
    }];
    hub.unread = [
        (
            "org.toren.desktop.idle-dim-seconds",
            "on a page as well",
        ),
        ("org.toren.shell.no-such-key", "declared by no schema"),
    ]
    .into_iter()
    .map(|(key, reason)| (key.to_string(), reason.to_string()))
    .collect();

    let mut on_both = false;
    let mut leftover = false;
    for finding in hub.check(&real_catalogue()) {
        on_both = on_both || finding.reason.contains("on the Unread list; a setting");
        leftover = leftover || finding.reason.contains("no schema declares it; delete");
    }
    assert!(
        on_both,
        "a setting on a page and on the Unread list was not reported"
    );
    assert!(
        leftover,
        "an Unread entry that no schema declares was not reported"
    );
}

/// Covers the parse.
///
/// Schema ids contain dots and key names cannot, so the last dot is the separator.
/// Splitting on the first produces schema "org" and key "toren.shell.bar-height",
/// and the resulting error is about a schema that does not exist rather than about
/// the typo that caused it.
#[test]
fn qualified_ref_splits_on_the_last_dot() {
    let reference = qualified_ref("org.toren.shell.bar-height");
    assert_eq!(reference.schema, "org.toren.shell");
    assert_eq!(reference.key, "bar-height");

    let reference = qualified_ref("no-dots-here");
    assert_eq!(reference.schema, "");
    assert_eq!(reference.key, "no-dots-here");
}

/// Covers two ways of asking the same question, which is two ways of getting
/// different answers.
#[test]
fn page_for_agrees_with_the_slug_lookup() {
    let hub = Hub::default();
    for page in &hub.pages {
        for key in &page.keys {
            let reference = qualified_ref(key);

            let by_ref = hub.page_for(&reference);
            assert!(
                by_ref.is_some() && by_ref.unwrap().slug == page.slug,
                "PageFor({key}) = {by_ref:?}; want {:?}",
                page.slug
            );

            let by_slug = hub.slug(key);
            assert_eq!(
                by_slug,
                Some(page.slug.as_str()),
                "Slug({key}) = {by_slug:?}"
            );
        }
    }
}

/// Covers the third invariant, and it is the one a user meets first.
///
/// A type with no control is a page that renders the row and leaves the value
/// unchangeable. It looks like a broken Hub rather than a missing widget, so
/// nothing reports it — the row is there, which is exactly the problem.
#[test]
fn every_setting_type_has_a_control() {
    let findings = check_controls(&real_catalogue());
    for finding in &findings {
        panic!("{finding}");
    }
    assert!(findings.is_empty());
}

/// Covers the same direction from the other side: a new schema key of a type
/// nothing maps.
#[test]
fn type_with_no_control_is_found() {
    let dir = TempDir::new();
    write(
        &dir,
        "org.toren.test.gschema.xml",
        r#"<?xml version="1.0"?>
<schemalist>
  <schema id="org.toren.test" path="/org/toren/test/">
    <key name="opacity" type="d"><default>1.0</default></key>
  </schema>
</schemalist>"#,
    );
    let catalogue = temp_catalogue(&dir);

    let findings = check_controls(&catalogue);
    let found = findings
        .iter()
        .any(|finding| finding.reason.contains("no control is mapped"));
    assert!(
        found,
        "a setting type with no control was not found: {findings:?}"
    );
}

/// Covers the other direction.
///
/// A control no setting uses is a widget written, styled and shipped for
/// nothing, which is how a UI ends up with settings nobody uses and controls
/// nobody can reach.
#[test]
fn control_no_setting_uses_is_found() {
    let mut hub = Hub::default();
    hub.controls
        .insert("choice".to_string(), "carousel".to_string());

    let findings = hub.check_controls(&real_catalogue());
    let found = findings
        .iter()
        .any(|finding| finding.reason.contains("no setting uses"));
    assert!(
        found,
        "a control no setting uses was not found: {findings:?}"
    );
}

/// Covers why "enum" is its own kind.
///
/// An enum key is an integer with named values, and the control it wants is a
/// list of those names. Treating it as a number gives the user a spin box that
/// counts through colours they cannot see.
#[test]
fn enum_is_a_control_choice_not_a_number() {
    let control = control_for("i", "org.toren.shell.Edge");
    assert_eq!(control, Some("choice"));

    let control = control_for("i", "");
    assert_eq!(control, Some("spin"));
}

#[test]
fn document_key_json_omits_empty_optional_fields() {
    let key = DocumentKey {
        schema: "org.toren.test".to_string(),
        name: "edge".to_string(),
        r#type: "org.toren.test.Edge".to_string(),
        control: "choice".to_string(),
        value: "'top'".to_string(),
        default: "'top'".to_string(),
        summary: "An edge".to_string(),
        minimum: 0,
        maximum: 0,
        has_range: false,
        choices: Vec::new(),
    };
    let json = serde_json::to_string(&key).unwrap();
    assert_eq!(
        json,
        r#"{"schema":"org.toren.test","name":"edge","type":"org.toren.test.Edge","control":"choice","value":"'top'","default":"'top'","summary":"An edge"}"#
    );

    let ranged = DocumentKey {
        minimum: 1,
        maximum: 10,
        has_range: true,
        choices: vec!["top".to_string(), "left".to_string()],
        ..key
    };
    let value: serde_json::Value = serde_json::to_value(&ranged).unwrap();
    assert_eq!(value["minimum"], 1);
    assert_eq!(value["maximum"], 10);
    assert_eq!(value["hasRange"], true);
    assert_eq!(value["choices"], serde_json::json!(["top", "left"]));
}
