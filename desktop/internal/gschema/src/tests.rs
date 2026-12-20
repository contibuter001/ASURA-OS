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
            "toren-gschema-test-{}-{}",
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

const SAMPLE: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<!-- a comment -->
<schemalist>
  <enum id="org.toren.test.Edge">
    <value nick="top" value="0"/>
    <value nick="left" value="2"/>
  </enum>
  <schema id="org.toren.test" path="/org/toren/test/">
    <key name="name" type="s">
      <default>'x'</default>
      <summary>  A name &amp; title  </summary>
      <description>
        First line
        second line	with a tab.
      </description>
    </key>
    <key name="count" type="i">
      <default>3</default>
      <range min="1" max="10"/>
    </key>
    <key name="edge" enum="org.toren.test.Edge">
      <default>'top'</default>
    </key>
    <key name="bare" type="s"/>
  </schema>
</schemalist>
"#;

#[test]
fn parses_schemas_keys_ranges_enums_and_prose() {
    let schema = parse(SAMPLE.as_bytes()).unwrap();
    assert_eq!(schema.id, "org.toren.test");
    assert_eq!(schema.path, "/org/toren/test/");
    assert_eq!(schema.keys.len(), 4);

    let name = schema.key("name").unwrap();
    assert_eq!(name.r#type, "s");
    assert_eq!(name.default, "'x'");
    assert_eq!(name.summary, "A name & title");
    assert_eq!(name.description, "First line second line with a tab.");
    assert!(!name.has_range);

    let count = schema.key("count").unwrap();
    assert_eq!(count.default, "3");
    assert!(count.has_range);
    assert_eq!(count.min, 1);
    assert_eq!(count.max, 10);

    let edge = schema.key("edge").unwrap();
    assert_eq!(edge.r#enum, "org.toren.test.Edge");
    assert_eq!(edge.r#type, "org.toren.test.Edge");
    assert_eq!(schema.nicks("org.toren.test.Edge"), vec!["top", "left"]);
    assert!(schema.nicks("org.toren.test.Missing").is_empty());

    let values = &schema.enums["org.toren.test.Edge"];
    assert_eq!(values[0].nick, "top");
    assert_eq!(values[0].value, 0);
    assert_eq!(values[1].nick, "left");
    assert_eq!(values[1].value, 2);

    assert!(schema.key("bare").is_some());
    assert!(schema.key("missing").is_none());
}

#[test]
fn rejects_malformed_xml() {
    let error = parse(b"<schemalist><schema id='x'></schemalist>").unwrap_err();
    assert!(
        error.to_string().starts_with("not well-formed XML: "),
        "unexpected error: {error}"
    );
}

#[test]
fn rejects_missing_enum_value() {
    let xml = r#"<schemalist>
  <enum id="org.toren.test.Bad">
    <value nick="oops" value="nope"/>
  </enum>
</schemalist>"#;
    let error = parse(xml.as_bytes()).unwrap_err();
    assert!(
        error
            .to_string()
            .starts_with("enum org.toren.test.Bad value oops: "),
        "unexpected error: {error}"
    );
}

#[test]
fn parse_file_prefixes_errors_with_the_file_name() {
    let dir = TempDir::new();
    let path = dir.path.join("org.toren.bad.gschema.xml");
    fs::write(&path, "<schemalist><schema></schemalist>").unwrap();
    let error = parse_file(&path).unwrap_err();
    assert!(
        error
            .to_string()
            .starts_with("org.toren.bad.gschema.xml: not well-formed XML: "),
        "unexpected error: {error}"
    );
}

#[test]
fn parse_file_reports_missing_files() {
    let dir = TempDir::new();
    let path = dir.path.join("nope.gschema.xml");
    let error = parse_file(&path).unwrap_err();
    assert!(matches!(error, Error::Open { .. }), "unexpected error: {error}");
    assert!(
        error.to_string().starts_with("open "),
        "unexpected error: {error}"
    );
}

#[test]
fn load_dir_reads_only_gschema_files_sorted_by_id() {
    let dir = TempDir::new();
    fs::write(
        dir.path.join("z.gschema.xml"),
        r#"<schemalist><schema id="org.toren.z" path="/z/">
          <key name="k" type="s"><default>''</default></key>
        </schema></schemalist>"#,
    )
    .unwrap();
    fs::write(
        dir.path.join("a.gschema.xml"),
        r#"<schemalist><schema id="org.toren.a" path="/a/">
          <key name="k" type="s"><default>''</default></key>
        </schema></schemalist>"#,
    )
    .unwrap();
    fs::write(dir.path.join("notes.txt"), "ignored").unwrap();
    fs::create_dir(dir.path.join("dir.gschema.xml")).unwrap();

    let schemas = load_dir(&dir.path).unwrap();
    let ids: Vec<&str> = schemas.iter().map(|schema| schema.id.as_str()).collect();
    assert_eq!(ids, vec!["org.toren.a", "org.toren.z"]);
}

#[test]
fn later_schema_elements_replace_id_and_path_but_keep_keys() {
    let xml = r#"<schemalist>
  <schema id="org.toren.first" path="/first/">
    <key name="one" type="i"><range min="0" max="2"/></key>
  </schema>
  <schema id="org.toren.second" path="/second/">
    <key name="two" type="b"><default>true</default></key>
  </schema>
</schemalist>"#;
    let schema = parse(xml.as_bytes()).unwrap();
    assert_eq!(schema.id, "org.toren.second");
    assert_eq!(schema.path, "/second/");
    let names: Vec<&str> = schema.keys.iter().map(|key| key.name.as_str()).collect();
    assert_eq!(names, vec!["one", "two"]);
    assert_eq!(schema.keys[0].min, 0);
    assert_eq!(schema.keys[0].max, 2);
    assert_eq!(schema.keys[1].default, "true");
}

#[test]
fn cdata_is_captured_as_text() {
    let xml = r#"<schemalist>
  <schema id="org.toren.test" path="/t/">
    <key name="k" type="s">
      <default><![CDATA['a > b']]></default>
    </key>
  </schema>
</schemalist>"#;
    let schema = parse(xml.as_bytes()).unwrap();
    assert_eq!(schema.keys[0].default, "'a > b'");
}
