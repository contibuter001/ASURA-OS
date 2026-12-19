use super::*;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

static COUNTER: AtomicU64 = AtomicU64::new(0);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "toren-settings-test-{}-{}",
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

const TEST_SCHEMA: &str = r#"<?xml version="1.0"?>
<schemalist>
  <enum id="org.toren.test.Edge">
    <value nick="top" value="0"/>
    <value nick="left" value="2"/>
  </enum>
  <schema id="org.toren.test" path="/org/toren/test/">
    <key name="name" type="s"><default>'x'</default></key>
    <key name="count" type="i"><default>3</default><range min="1" max="10"/></key>
    <key name="enabled" type="b"><default>false</default></key>
    <key name="items" type="as"><default>[]</default></key>
    <key name="edge" enum="org.toren.test.Edge"><default>'top'</default></key>
  </schema>
</schemalist>"#;

fn test_catalogue() -> Catalogue {
    let dir = TempDir::new();
    fs::write(
        dir.path.join("org.toren.test.gschema.xml"),
        TEST_SCHEMA,
    )
    .unwrap();
    load(&dir.path).unwrap()
}

/// Covers the filter, which is not a convenience.
///
/// /usr/share/glib-2.0/schemas on a real machine holds every schema the desktop
/// has. Reading all of it gives a catalogue of several hundred GNOME settings,
/// and `toren config list` then lists GNOME's preferences — and the Hub's page
/// registry gets checked against them, which says nothing about Toren.
#[test]
fn only_toren_schemas_are_loaded() {
    let dir = TempDir::new();
    let write = |name: &str, id: &str| {
        let body = format!(
            r#"<?xml version="1.0"?><schemalist><schema id="{id}" path="/x/"><key name="k" type="s"><default>''</default></key></schema></schemalist>"#
        );
        fs::write(dir.path.join(name), body).unwrap();
    };
    write("org.toren.test.gschema.xml", "org.toren.test");
    write(
        "org.gnome.desktop.interface.gschema.xml",
        "org.gnome.desktop.interface",
    );
    write(
        "org.gtk.Settings.gschema.xml",
        "org.gtk.Settings.FileChooser",
    );

    let catalogue = load(&dir.path).unwrap();

    assert_eq!(
        catalogue.schemas().len(),
        1,
        "loaded schemas: {:?}",
        catalogue.schemas()
    );
    assert_eq!(catalogue.refs().len(), 1);
}

/// Covers the case that would otherwise be an empty list, which reads as "Toren
/// has no settings".
#[test]
fn load_fails_when_nothing_is_ours() {
    let dir = TempDir::new();
    let body = r#"<?xml version="1.0"?><schemalist><schema id="org.gnome.desktop.interface" path="/x/">
		<key name="k" type="s"><default>''</default></key></schema></schemalist>"#;
    fs::write(dir.path.join("gnome.gschema.xml"), body).unwrap();
    assert!(load(&dir.path).is_err());
}

/// Covers the reason validation exists here.
///
/// A value that is well-formed GVariant and outside a declared range is accepted
/// by GSettings, committed to dconf, and then read by the shell, which does
/// something nobody asked for. Nothing complains at any of those steps.
#[test]
fn range_is_enforced_before_the_write() {
    let catalogue = test_catalogue();
    let reference = Ref::new("org.toren.test", "count");

    if let Err(error) = catalogue.validate_value(&reference, "5") {
        panic!("a value inside the range was rejected: {error}");
    }
    assert!(
        catalogue.validate_value(&reference, "0").is_err(),
        "a value below the range was accepted"
    );
    assert!(
        catalogue.validate_value(&reference, "11").is_err(),
        "a value above the range was accepted"
    );
    assert!(
        catalogue.validate_value(&reference, "five").is_err(),
        "a non-integer was accepted for an integer key"
    );
}

/// Covers the other type with a domain.
#[test]
fn enum_accepts_only_its_nicks() {
    let catalogue = test_catalogue();
    let reference = Ref::new("org.toren.test", "edge");

    if let Err(error) = catalogue.validate_value(&reference, "left") {
        panic!("a valid nick was rejected: {error}");
    }
    assert!(
        catalogue.validate_value(&reference, "diagonal").is_err(),
        "a value outside the enum was accepted"
    );

    // A message that lists the options is the difference between a user who
    // fixes it and a user who goes looking it up.
    let error = catalogue
        .validate_value(&reference, "diagonal")
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("top, left"),
        "error = {error}; it should list the permitted values"
    );
}

/// Covers `as`.
///
/// Accepted by GSettings as anything that parses as a GVariant tuple, so a bare
/// word is a different setting than a list and means nothing to the shell.
#[test]
fn string_list_must_look_like_a_list() {
    let catalogue = test_catalogue();
    let reference = Ref::new("org.toren.test", "items");

    if let Err(error) = catalogue.validate_value(&reference, "[]") {
        panic!("an empty list was rejected: {error}");
    }
    if let Err(error) = catalogue.validate_value(&reference, "['a', 'b']") {
        panic!("a list was rejected: {error}");
    }
    assert!(
        catalogue.validate_value(&reference, "a").is_err(),
        "a bare word was accepted for a string-list key"
    );
}

/// Covers the last type.
#[test]
fn boolean_must_be_true_or_false() {
    let catalogue = test_catalogue();
    let reference = Ref::new("org.toren.test", "enabled");

    if let Err(error) = catalogue.validate_value(&reference, "true") {
        panic!("true was rejected: {error}");
    }
    assert!(
        catalogue.validate_value(&reference, "1").is_err(),
        "1 was accepted for a boolean key"
    );
}

/// Covers the error a user can act on.
///
/// "no schema org.toren.shl" is not a message anyone can do anything with.
#[test]
fn unknown_schema_names_the_ones_we_ship() {
    let catalogue = test_catalogue();

    let error = catalogue
        .lookup(&Ref::new("org.toren.shl", "bar-height"))
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("org.toren.test"),
        "error = {error:?}; it should list the schemas Toren ships"
    );
}
