//! A SQL output writes a reading as the row its format draws (context/formats): the edge schema
//! its contract is made from must agree with that row, for every dialect, or the host pauses the
//! output on a contract it signed itself (hole 42). Read from the shipped files only: the cards,
//! each package's `sql.toml` and versions declaration, the row profiles and the edge schema.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};
use toml::Value;

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn read(path: &Path) -> Value {
    let text = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    toml::from_str(&text).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

fn text<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v.get(key).and_then(Value::as_str)
}

/// The type word a database reports for a declared type: `VARCHAR(256) NOT NULL` is `varchar`,
/// `DOUBLE PRECISION` is `double precision`, `LONGTEXT CHARACTER SET utf8mb4` is `longtext`.
fn reported(declared: &str) -> String {
    let lower = declared.to_ascii_lowercase();
    let base = lower.split('(').next().unwrap_or_default();
    let base = base.split(" character set").next().unwrap_or_default();
    base.trim_end_matches(" not null").trim().to_owned()
}

#[test]
fn every_sql_dialect_writes_what_its_edge_schema_says_column_by_column() {
    let mut checked = 0;
    for entry in std::fs::read_dir(repo().join("connectors")).unwrap() {
        let package = entry.unwrap().path();
        let (card, dialect) = (package.join("card.toml"), package.join("sql.toml"));
        if !card.exists() || !dialect.exists() {
            continue;
        }
        let card = read(&card);
        let Some(edge_id) = card
            .get("target")
            .and_then(|t| text(t, "edge_schema"))
            .or_else(|| text(&card, "edge_schema"))
            .map(str::to_owned)
        else {
            continue;
        };
        let edge = read(&repo().join("context/edge").join(format!("{edge_id}.toml")));
        let native = edge.get("native").and_then(Value::as_table).unwrap();
        let target = text(&read(&dialect), "row_target")
            .unwrap_or_else(|| panic!("{}: no row_target", package.display()))
            .to_owned();
        let versions = read(&package.join("versions.toml"));
        for served in versions.get("serves").and_then(Value::as_array).unwrap() {
            let shape = text(served, "shape").unwrap();
            let (id, version) = shape.split_once('@').unwrap();
            let profile = read(&repo().join("context/formats").join(format!("{id}.toml")));
            assert_eq!(
                profile.get("version").and_then(Value::as_integer),
                version.parse().ok(),
                "{} serves {shape}, which is not the shipped version",
                package.display()
            );
            let types = profile
                .get("native")
                .and_then(|n| n.get(&target))
                .unwrap_or_else(|| panic!("{shape} names no {target} types"));
            let fields = profile.get("field").and_then(Value::as_array).unwrap();
            for field in edge.get("field").and_then(Value::as_array).unwrap() {
                let name = text(field, "name").unwrap();
                let Some(column) = name.strip_prefix("reading.") else {
                    continue;
                };
                let kind = text(field, "type").unwrap();
                let described = text(field, "described").unwrap_or(kind);
                let written = fields
                    .iter()
                    .find(|f| text(f, "name") == Some(column))
                    .unwrap_or_else(|| {
                        panic!("{edge_id} {name}: {shape} writes no column {column}")
                    });
                let column_type = text(written, "type").unwrap();
                let declared = text(types, column_type)
                    .unwrap_or_else(|| panic!("{shape} names no {target} type for {column_type}"));
                let word = reported(declared);
                let reads_as = native.get(&word).and_then(Value::as_str).unwrap_or_else(|| {
                    panic!("{edge_id}: {target} reports `{word}` for {name}, a type the edge schema does not know")
                });
                assert_eq!(
                    reads_as, described,
                    "{edge_id} {name}: {target} writes `{column}` as {declared} (reads as {reads_as}); \
                     the edge schema says it describes as {described}"
                );
                checked += 1;
            }
        }
    }
    assert!(checked > 0, "no SQL dialect was checked");
}

#[test]
fn the_reported_type_word_drops_size_nullability_and_character_set() {
    assert_eq!(reported("VARCHAR(256) NOT NULL"), "varchar");
    assert_eq!(reported("LONGTEXT CHARACTER SET utf8mb4"), "longtext");
    assert_eq!(reported("numeric(20,0)"), "numeric");
    assert_eq!(reported("BIGINT UNSIGNED"), "bigint unsigned");
}
