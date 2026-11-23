//! The strict loader (rules.md 14: each failure case named).
#![allow(clippy::unwrap_used, reason = "a test fails loudly")]
use kyubi_strict::{Format, Limits, Node, load, parse, to_toml, to_yaml};
use serde::Deserialize;

#[derive(Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct Pack {
    name: String,
    country: String,
    code: String,
    version: String,
    port: u16,
    ratio: f64,
    enabled: bool,
    #[serde(default)]
    note: Option<String>,
    tags: Vec<String>,
    kind: Kind,
    #[serde(default)]
    table: std::collections::BTreeMap<String, String>,
}

#[derive(Debug, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
enum Kind {
    Tag,
    Sentence,
}

const YAML: &str = "\
name: Norway pack
country: no
code: 08
version: 1e3
port: 08
ratio: 0.75
enabled: true
tags: [a, 'b', \"c\"]
kind: tag
table:
  yes: on
  null: ~x
";

#[test]
fn plain_values_stay_text_until_the_type_asks_and_both_forms_give_one_model() {
    let limits = Limits::shipped();
    let pack: Pack = load(YAML, Format::Yaml, limits).unwrap();
    assert_eq!(
        (
            pack.country.as_str(),
            pack.code.as_str(),
            pack.version.as_str()
        ),
        ("no", "08", "1e3")
    );
    assert_eq!(pack.port, 8, "a number field reads 08 as 8");
    assert_eq!(pack.table["yes"], "on");
    assert_eq!(pack.table["null"], "~x");
    let toml = "name = \"Norway pack\"\ncountry = \"no\"\ncode = \"08\"\nversion = \"1e3\"\nport = 8\nratio = 0.75\nenabled = true\ntags = [\"a\", \"b\", \"c\"]\nkind = \"tag\"\n[table]\nyes = \"on\"\nnull = \"~x\"\n";
    let from_toml: Pack = load(toml, Format::Toml, limits).unwrap();
    assert_eq!(
        pack,
        Pack {
            port: 8,
            ..from_toml
        }
    );
    // Written back either way, it reads the same.
    let node = parse(YAML, Format::Yaml, limits).unwrap();
    let again: Node = parse(&to_yaml(&node), Format::Yaml, limits).unwrap();
    assert_eq!(node, again);
    let through_toml: Pack = load(&to_toml(&node).unwrap(), Format::Toml, limits).unwrap();
    assert_eq!(pack, through_toml);
}

#[test]
fn wrong_types_are_said_in_plain_words_at_their_line_and_column() {
    let limits = Limits::shipped();
    let bad = YAML.replace("enabled: true", "enabled: yes");
    let error = load::<Pack>(&bad, Format::Yaml, limits).unwrap_err();
    assert_eq!(error.message, "expected true or false, found \"yes\"");
    assert_eq!((error.at.unwrap().line, error.at.unwrap().column), (7, 10));
    assert_eq!(
        error.to_string(),
        "line 7, column 10: expected true or false, found \"yes\""
    );
    let error = load::<Pack>(
        &YAML.replace("port: 08", "port: eight"),
        Format::Yaml,
        limits,
    )
    .unwrap_err();
    assert!(error.message.contains("a whole number"), "{error}");
    assert_eq!(error.at.unwrap().line, 5);
    let error = load::<Pack>(
        &YAML.replace("kind: tag", "kind: planet"),
        Format::Yaml,
        limits,
    )
    .unwrap_err();
    assert!(
        error.message.contains("planet") && error.at.is_some(),
        "{error}"
    );
    let error = load::<Pack>(&format!("{YAML}extra: 1\n"), Format::Yaml, limits).unwrap_err();
    assert!(error.message.contains("extra"), "{error}");
    let error = load::<Pack>("name = 1\n[[x", Format::Toml, limits).unwrap_err();
    assert!(
        error.message.starts_with("not TOML") && error.at.is_some(),
        "{error}"
    );
}

#[test]
fn yaml_features_beyond_the_subset_are_refused_by_name() {
    let limits = Limits::shipped();
    for (text, why) in [
        ("a: &x 1\nb: *x\n", "anchor"),
        ("a: *x\n", "alias"),
        ("a: !!int 1\n", "tag"),
        ("a: !custom x\n", "tag"),
        ("base: &b {x: 1}\nother:\n  <<: *b\n", "anchor"),
        ("a: 1\na: 2\n", "written twice"),
        ("a: 1\n---\nb: 2\n", "one document"),
        ("a: [1, 2\n", "not YAML"),
    ] {
        let error = parse(text, Format::Yaml, limits).unwrap_err();
        assert!(error.message.contains(why), "{text:?}: {error}");
        assert!(error.at.is_some(), "{text:?}: where");
    }
}

#[test]
fn hostile_yaml_is_refused_within_the_limits() {
    let limits =
        Limits::parse("bytes = 100000\ndepth = 16\nscalar_bytes = 1000\nnodes = 500\n").unwrap();
    // Billion laughs: anchors are refused before anything is expanded.
    let laughs =
        "a: &a [\"lol\",\"lol\",\"lol\"]\nb: &b [*a,*a,*a]\nc: &c [*b,*b,*b]\nd: [*c,*c,*c]\n";
    assert!(
        parse(laughs, Format::Yaml, limits)
            .unwrap_err()
            .message
            .contains("anchor")
    );
    let deep = format!("{}1{}", "[".repeat(100), "]".repeat(100));
    assert!(
        parse(&deep, Format::Yaml, limits)
            .unwrap_err()
            .message
            .contains("nested more than 16")
    );
    let deep_toml = format!("a = {}1{}", "[".repeat(100), "]".repeat(100));
    assert!(parse(&deep_toml, Format::Toml, limits).is_err());
    let huge = format!("a: {}\n", "x".repeat(2000));
    assert!(
        parse(&huge, Format::Yaml, limits)
            .unwrap_err()
            .message
            .contains("value of 2000 bytes")
    );
    let many = (0..600).map(|i| format!("k{i}: v\n")).collect::<String>();
    assert!(
        parse(&many, Format::Yaml, limits)
            .unwrap_err()
            .message
            .contains("more than 500 values")
    );
    let big = "a: b\n".repeat(30_000);
    assert!(
        parse(&big, Format::Yaml, limits)
            .unwrap_err()
            .message
            .contains("bytes, more than")
    );
    assert!(Limits::parse("bytes = 0\ndepth = 1\nscalar_bytes = 1\nnodes = 1\n").is_err());
}
