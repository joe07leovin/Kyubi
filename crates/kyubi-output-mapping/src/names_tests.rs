//! Readable SQL table names in the contract: proposed, suffixed only on a clash (with the
//! reason), renamed as a reviewed change, hostile names refused.
#![allow(clippy::unwrap_used, clippy::expect_used)]
use crate::*;
use std::collections::BTreeMap;
use std::path::Path;

fn setup() -> (Central, Settings, Library) {
    let central = Central::shipped().unwrap();
    let settings = Settings::shipped().unwrap();
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../context/edge");
    let library = Library::load(&folder, &central, &settings).unwrap();
    (central, settings, library)
}

fn name<'a>(c: &'a Contract, role: &str) -> &'a TableLine {
    c.table.iter().find(|t| t.role == role).unwrap()
}

#[test]
fn sql_contracts_propose_readable_names_and_a_clash_alone_gets_a_suffix_with_its_reason() {
    let (central, settings, library) = setup();
    for id in ["sql-context"] {
        let schema = library.get(id).unwrap();
        let first = Contract::propose("plant-db", schema, &central, None);
        for (role, want) in [
            ("asset.current", "assets_current"),
            ("part.current", "parts_current"),
            ("point.current", "points_current"),
            ("flow.current", "flows_current"),
            ("asset.history", "assets_history"),
            ("flow.history", "flows_history"),
        ] {
            assert_eq!(name(&first, role).name, want);
            assert_eq!(name(&first, role).by, "proposed");
        }
        // Nothing else in the database: no suffix, no reason.
        let alone = first.clone().clear_of(&BTreeMap::new(), &settings);
        assert!(alone.table.iter().all(|t| t.why.is_none()));
        // A second contract in the same database: every clashing name gets its suffix and why.
        let taken = taken([&alone]);
        let second =
            Contract::propose("archive-db", schema, &central, None).clear_of(&taken, &settings);
        let assets = name(&second, "asset.current");
        assert!(
            assets.name.starts_with("assets_current_"),
            "{}",
            assets.name
        );
        assert_eq!(
            assets.name.len(),
            "assets_current_".len() + settings.names.suffix_chars
        );
        assert_eq!(
            assets.why.as_deref(),
            Some("assets_current is already used by plant-db in the same database")
        );
        // The same output never clashes with itself.
        let again = alone.clone().clear_of(&taken, &settings);
        assert_eq!(again, alone);
        assert!(second.clash(&taken).is_ok());
        assert!(alone.clash(&taken).is_ok());
        let mut stolen = second.clone();
        stolen.table[0].name = alone.table[0].name.clone();
        assert!(stolen.clash(&taken).unwrap_err().0.contains("plant-db"));
        second.check(schema, &central, &settings).unwrap();
    }
}

#[test]
fn only_outputs_of_one_package_with_the_same_database_settings_share_a_database() {
    let (_, settings, _) = setup();
    let s = |db: &str, table: &str| {
        BTreeMap::from([
            ("host".to_owned(), "db.example".to_owned()),
            ("database".to_owned(), db.to_owned()),
            ("table".to_owned(), table.to_owned()),
        ])
    };
    let rules = &settings.names;
    assert!(same_database(
        ("pg", &s("plant", "a")),
        ("pg", &s("plant", "b")),
        rules
    ));
    assert!(!same_database(
        ("pg", &s("plant", "a")),
        ("pg", &s("other", "a")),
        rules
    ));
    assert!(!same_database(
        ("pg", &s("plant", "a")),
        ("my", &s("plant", "a")),
        rules
    ));
    // What an output writes (its format, whether the model's tables are kept) never picks the
    // database: two outputs that differ only there share one, and their names must not clash.
    let mut other = s("plant", "b");
    other.insert("format".into(), "sql-row@5".into());
    other.insert("model".into(), "tables".into());
    assert!(same_database(
        ("pg", &s("plant", "a")),
        ("pg", &other),
        rules
    ));
}

#[test]
fn a_rename_is_a_reviewed_change_that_names_what_the_table_was_called() {
    let (central, settings, library) = setup();
    let schema = library.get("sql-context").unwrap();
    // An output signed before names existed: no table lines, it keeps its own names.
    let mut old = Contract::propose("plant-db", schema, &central, None);
    old.table.clear();
    old.version = 3;
    let digest = old.digest();
    let reviewed = Contract::review(
        Some(&old),
        with_table(&old, "asset.current", "assets_current", "Ana"),
        schema,
        &central,
        &settings,
    )
    .unwrap();
    assert_eq!(reviewed.contract.version, 4);
    assert_eq!(reviewed.renamed.len(), 1);
    // The output's own name: `from` is none, the output renames from its layout's name.
    assert_eq!(reviewed.renamed[0].from, None);
    let (signed, change) = Contract::apply(Some(&old), reviewed, "Ana").unwrap();
    assert_eq!(change.before.as_deref(), Some(digest.as_str()));
    assert_ne!(change.after, digest);
    // A second rename carries the name it had, so the output renames that table.
    let next = with_table(&signed, "asset.current", "plant_assets", "Ana");
    assert_eq!(
        name(&next, "asset.current").from.as_deref(),
        Some("assets_current")
    );
    let reviewed = Contract::review(Some(&signed), next, schema, &central, &settings).unwrap();
    assert_eq!(reviewed.renamed.len(), 1);
    // A stale review is refused, nothing applied.
    let (_, _) = Contract::apply(Some(&signed), reviewed.clone(), "Ana").unwrap();
    let mut moved = signed.clone();
    moved.version += 1;
    assert!(Contract::apply(Some(&moved), reviewed, "Ana").is_err());
    // A contract without tables reads and digests as it did before names.
    let text = serde_json::to_string(&old).unwrap();
    assert!(!text.contains("table"));
    let back: Contract = serde_json::from_str(&text).unwrap();
    assert_eq!(back.digest(), digest);
}

#[test]
fn hostile_or_unfit_table_names_are_refused_at_review() {
    let (central, settings, library) = setup();
    let schema = library.get("sql-context").unwrap();
    let base = Contract::propose("plant-db", schema, &central, None);
    let long = "a".repeat(settings.names.max_chars + 1);
    for bad in [
        "",
        "x; DROP TABLE y",
        "assets\"current",
        "Assets",
        "1assets",
        "assets.current",
        "assets current",
        "assets--",
        "ассеты",
        "select",
        "table",
        long.as_str(),
    ] {
        let named = with_table(&base, "asset.current", bad, "Ana");
        assert!(
            Contract::review(Some(&base), named, schema, &central, &settings).is_err(),
            "{bad:?} was not refused"
        );
    }
    // Two tables of one name, or a role the schema has no table for.
    let twice = with_table(&base, "asset.current", "parts_current", "Ana");
    assert!(twice.check(schema, &central, &settings).is_err());
    let unknown = with_table(&base, "machine.current", "machines", "Ana");
    assert!(unknown.check(schema, &central, &settings).is_err());
    // A hostile `from` (a hand-edited contract file) is refused too.
    let mut from = base.clone();
    from.table[0].from = Some("x;drop".into());
    assert!(from.check(schema, &central, &settings).is_err());
}
