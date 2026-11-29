//! The layout is the one drawing of a Kyubi-made table (docs/designs/output-tables.md): the
//! edge schema an SQL output's contract is made from must agree with it, for every dialect, or
//! the host pauses that output on a contract it signed itself (hole 42). Read from the shipped
//! files only: the cards, each dialect's `sql.toml`, the edge schema and the layouts.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::BTreeMap;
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

/// The base type word a database reports for a declared type: `VARCHAR(256) NOT NULL` is
/// `varchar`, `DOUBLE PRECISION` is `double precision`.
fn reported(declared: &str) -> String {
    let lower = declared.to_ascii_lowercase();
    let base = lower.split('(').next().unwrap_or_default();
    base.trim_end_matches(" not null").trim().to_owned()
}

/// The readings layouts the program ships and creates its own table from: the files the layout
/// policy names (`layouts/policy.toml` `[files]`, checked against what the program draws). The
/// others in the folder are a site-owned layout (described as the site's table is, never drawn
/// by Kyubi) and test fixtures.
fn kyubi_made_layouts() -> Vec<(String, Value)> {
    let dir = repo().join("crates/kyubi-sql-sink/layouts");
    let policy = read(&dir.join("policy.toml"));
    let files: Vec<String> = policy
        .get("files")
        .and_then(Value::as_table)
        .expect("the layout policy names its files")
        .values()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect();
    assert!(!files.is_empty(), "the layout policy names no file");
    files
        .into_iter()
        .map(|name| {
            let layout = read(&dir.join(&name));
            assert!(
                !layout
                    .get("existing")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
                "{name} is a shipped layout Kyubi draws"
            );
            (name.clone(), layout)
        })
        .collect()
}

/// The SQL types a package writes: its own `sql.toml`, or, for a profile over another package
/// (`profile.toml` `base`), the base's types with the profile's `[sql.types]` over them. None:
/// the package writes no SQL.
fn dialect(package: &Path) -> Option<(PathBuf, toml::map::Map<String, Value>)> {
    let own = package.join("sql.toml");
    if own.exists() {
        let types = read(&own).get("types").and_then(Value::as_table).cloned()?;
        return Some((own, types));
    }
    let profile = package.join("profile.toml");
    if !profile.exists() {
        return None;
    }
    let profile_value = read(&profile);
    let base = text(&profile_value, "base")?;
    let (_, mut types) = dialect(&repo().join("connectors").join(base))?;
    if let Some(over) = profile_value
        .get("sql")
        .and_then(|s| s.get("types"))
        .and_then(Value::as_table)
    {
        for (k, v) in over {
            types.insert(k.clone(), v.clone());
        }
    }
    Some((profile, types))
}

#[test]
fn every_sql_dialect_writes_what_its_edge_schema_says_column_by_column() {
    let central_fields: BTreeMap<String, Vec<String>> = toml::from_str(
        &std::fs::read_to_string(repo().join("crates/kyubi-sql-sink/central-fields.toml")).unwrap(),
    )
    .unwrap();
    let mut checked = 0;
    let mut packages = Vec::new();
    for entry in std::fs::read_dir(repo().join("connectors")).unwrap() {
        let package = entry.unwrap().path();
        let card = package.join("card.toml");
        if !card.exists() {
            continue;
        }
        let Some(edge_id) = read(&card)
            .get("target")
            .and_then(|t| text(t, "edge_schema"))
            .map(str::to_owned)
            .or_else(|| text(&read(&card), "edge_schema").map(str::to_owned))
        else {
            continue;
        };
        let edge = read(&repo().join("context/edge").join(format!("{edge_id}.toml")));
        if text(&edge, "style") != Some("tables") {
            continue;
        }
        // Every package whose card names a tables edge schema writes SQL: its types are found.
        let (dialect, types) = dialect(&package).unwrap_or_else(|| {
            panic!(
                "{} names {edge_id} but no SQL types are found (sql.toml, or a profile's base)",
                package.display()
            )
        });
        let native = edge.get("native").and_then(Value::as_table).unwrap();
        packages.push(package.display().to_string());
        for (layout_name, layout) in kyubi_made_layouts() {
            let columns = layout.get("column").and_then(Value::as_array).unwrap();
            for field in edge.get("field").and_then(Value::as_array).unwrap() {
                let name = text(field, "name").unwrap();
                let kind = text(field, "type").unwrap();
                let described = text(field, "described").unwrap_or(kind);
                let carried = text(field, "from")
                    .and_then(|p| central_fields.get(p))
                    .cloned()
                    .unwrap_or_default();
                // The layout column that carries this field's part, if the readings table has one.
                let carrier = columns
                    .iter()
                    .find(|c| text(c, "field").is_some_and(|f| carried.iter().any(|x| x == f)));
                let Some(carrier) = carrier else {
                    // No readings column carries it (an entity table's field): it may not claim
                    // the layout's own column it does not have.
                    assert_ne!(
                        field.get("layout_column").and_then(Value::as_bool),
                        Some(true),
                        "{edge_id} {name}: says layout_column, but {layout_name} draws no column for its part"
                    );
                    continue;
                };
                let column = text(carrier, "name").unwrap();
                assert_eq!(
                    field.get("layout_column").and_then(Value::as_bool),
                    Some(true),
                    "{edge_id} {name}: the readings table ({layout_name}) writes its part to \
                     `{column}`; the edge field must say `layout_column = true`, or the contract \
                     renames that column after the field"
                );
                // A column with no SQL type of its own takes its type's (as the writer does).
                let sql_type = text(carrier, "sql_type")
                    .or_else(|| text(carrier, "type"))
                    .unwrap();
                let declared = types
                    .get(sql_type)
                    .and_then(Value::as_str)
                    .unwrap_or_else(|| panic!("{} has no {sql_type}", dialect.display()));
                let word = reported(declared);
                let reads_as = native.get(&word).and_then(Value::as_str).unwrap_or_else(|| {
                    panic!(
                        "{edge_id}: {} reports `{word}` for {name}, a type the edge schema does not know",
                        package.display()
                    )
                });
                assert_eq!(
                    reads_as,
                    described,
                    "{edge_id} {name}: {} writes `{column}` as {declared} (reads as {reads_as}); \
                     the edge schema says it describes as {described}",
                    package.display()
                );
                checked += 1;
            }
        }
    }
    assert!(checked > 0, "no SQL dialect was checked");
    assert!(
        packages.len() > 1,
        "only {packages:?} write SQL from an edge schema"
    );
}
