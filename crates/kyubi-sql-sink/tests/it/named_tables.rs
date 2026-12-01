//! A signed contract's table names and the history tables' foreign keys, as each SQL profile
//! renders them (no server; the real-server walk is `names_walk`, run by each package).
#![allow(clippy::unwrap_used)]
use kyubi_adapter_contract::adapter_sink::MappedLine;
use kyubi_sql_sink::{context_layout, layout::Layout, names::Names, profile::SqlPlan};

fn plans() -> Vec<(&'static str, SqlPlan)> {
    [
        (
            "postgres",
            include_str!("../../../../connectors/native-postgres/sql.toml"),
        ),
        (
            "mysql",
            include_str!("../../../../connectors/native-mysql/sql.toml"),
        ),
        (
            "sqlserver",
            include_str!("../../../../connectors/native-sqlserver/sql.toml"),
        ),
        (
            "timescaledb",
            include_str!("../../../../connectors/native-timescaledb/profile.toml"),
        ),
        (
            "mariadb",
            include_str!("../../../../connectors/native-mariadb/profile.toml"),
        ),
    ]
    .into_iter()
    .map(|(name, text)| {
        let value: toml::Table = toml::from_str(text).unwrap();
        let plan = match value.get("sql") {
            Some(sql) => sql.clone().try_into().unwrap(),
            None => toml::from_str(text).unwrap(),
        };
        (name, plan)
    })
    .collect()
}

fn line(part: &str, field: &str) -> MappedLine {
    MappedLine {
        part: part.into(),
        field: field.into(),
        layout_column: false,
    }
}

fn names() -> Vec<MappedLine> {
    let mut lines = vec![line("value", "reading.value_f64")];
    for (e, p) in [("asset", "assets"), ("part", "parts"), ("point", "points")] {
        for k in ["current", "history", "ids"] {
            lines.push(line(&format!("table:{e}.{k}"), &format!("{p}_{k}")));
        }
    }
    lines
}

fn projected(names: &Names) -> (Layout, Layout) {
    let layout = Layout::parse(include_str!("../../layouts/context.toml")).unwrap();
    let snapshot = kyubi_context_contract::testing::snapshot("v", 1, "temperature");
    let named = names.apply(&layout, None);
    let own = layout.project(&snapshot.schema).unwrap();
    (
        names.apply(&named.project(&snapshot.schema).unwrap(), Some(&named)),
        own,
    )
}

#[test]
fn every_profile_renames_and_links_history_tables_from_data() {
    for (dialect, plan) in plans() {
        assert!(
            plan.rename_table
                .as_deref()
                .is_some_and(|t| t.contains("{from}") && t.contains("{to}")),
            "{dialect}"
        );
        assert!(!plan.context_history_reference.is_empty(), "{dialect}");
        assert!(
            plan.rename_table
                .iter()
                .all(|t| !t.to_ascii_uppercase().contains("DROP"))
        );
        let (names, columns) = Names::split(&names(), &plan).unwrap();
        assert_eq!(columns, vec![line("value", "reading.value_f64")]);
        let (layout, own) = projected(&names);
        let ddl = context_layout::prepare(&layout, "fixture", &plan)
            .unwrap()
            .join("\n");
        for wanted in [
            "assets_history",
            "parts_history",
            "points_history",
            "assets_ids",
            "assets_current",
            "points_current",
        ] {
            assert!(
                ddl.contains(wanted),
                "{dialect}: {wanted} missing from\n{ddl}"
            );
        }
        assert!(
            !ddl.contains("fixture_assets"),
            "{dialect}: an old name is still created"
        );
        assert!(!ddl.contains("DROP"), "{dialect}");
        // Every table that changes name moves from what it was called (own layout's name).
        let moves = names.moves(&layout, &own, "fixture").unwrap();
        let assets = moves.iter().find(|m| m.0 == "asset.history").unwrap();
        assert_eq!(
            (assets.1.as_str(), assets.2.as_slice()),
            ("assets_history", &["fixture_assets".to_owned()][..])
        );
        let current = moves.iter().find(|m| m.0 == "asset.current").unwrap();
        assert!(
            current.2[0].starts_with("fixture_current_asset_"),
            "{current:?}"
        );
        let links = context_layout::foreign_keys(&layout, "fixture", &plan).unwrap();
        let steps = context_layout::link_plans(&links, &plan).unwrap();
        // Each history table points at its own identity table; the reference links where the
        // database can compare the types (SQL Server keeps NVARCHAR references plain columns).
        for (table, column, target) in [
            ("assets_history", "id", "assets_ids"),
            ("parts_history", "id", "parts_ids"),
            ("points_history", "id", "points_ids"),
        ] {
            let step = steps
                .iter()
                .find(|s| s.table == table && s.column == column)
                .unwrap_or_else(|| panic!("{dialect}: {table}.{column}"));
            assert_eq!(step.target, target);
            assert!(
                step.backfill
                    .as_deref()
                    .is_some_and(|b| b.starts_with(&format!("INSERT INTO {target} ")))
            );
            assert!(
                step.add
                    .iter()
                    .any(|a| a.contains(&format!("REFERENCES {target} "))),
                "{dialect}: {:?}",
                step.add
            );
        }
        if plan.types["short_text"].starts_with("NVARCHAR") {
            assert_eq!(links.left_out.len(), 3, "{dialect}: {:?}", links.left_out);
        } else {
            assert!(links.left_out.is_empty(), "{dialect}: {:?}", links.left_out);
            assert!(steps.iter().any(|s| s.table == "parts_history"
                && s.column == "parent"
                && s.target == "assets_ids"
                && s.backfill.is_none()));
        }
        assert!(
            steps
                .iter()
                .all(|s| s.violations.starts_with("SELECT COUNT(*) FROM "))
        );
    }
}

#[test]
fn without_contract_names_the_layout_keeps_its_own_names_and_no_history_keys() {
    let plan = &plans()[0].1;
    let (names, _) = Names::split(&[line("value", "reading.value_f64")], plan).unwrap();
    let (layout, own) = projected(&names);
    assert_eq!(
        context_layout::prepare(&layout, "fixture", plan).unwrap(),
        context_layout::prepare(&own, "fixture", plan).unwrap()
    );
    assert!(names.moves(&layout, &own, "fixture").unwrap().is_empty());
    assert!(
        context_layout::foreign_keys(&layout, "fixture", plan)
            .unwrap()
            .links
            .is_empty()
    );
}

#[test]
fn hostile_reserved_or_long_names_are_refused_before_any_statement() {
    for (dialect, plan) in plans() {
        let long = "a".repeat(plan.identifier_bytes.unwrap().get() + 1);
        for bad in [
            "x; DROP TABLE y",
            "a\"b",
            "a b",
            "a.b",
            "",
            "1a",
            "ассеты",
            "select",
            "SELECT",
            "table",
            long.as_str(),
        ] {
            let lines = [line("table:asset.current", bad)];
            assert!(
                Names::split(&lines, &plan).is_err(),
                "{dialect}: {bad:?} was not refused"
            );
            let renamed = [
                line("table:asset.current", "assets_current"),
                line("renamed:asset.current", bad),
            ];
            assert!(
                Names::split(&renamed, &plan).is_err(),
                "{dialect}: from {bad:?} was not refused"
            );
        }
        // Two tables of one name, or a role twice.
        assert!(
            Names::split(
                &[
                    line("table:asset.current", "a"),
                    line("table:part.current", "a")
                ],
                &plan
            )
            .is_err()
        );
        assert!(
            Names::split(
                &[
                    line("table:asset.current", "a"),
                    line("table:asset.current", "b")
                ],
                &plan
            )
            .is_err()
        );
    }
}

#[test]
fn a_rename_from_the_previous_contract_is_tried_before_the_layouts_own_name() {
    let plan = &plans()[0].1;
    let mut lines = names();
    lines.push(line("renamed:asset.history", "old_assets"));
    let (names, _) = Names::split(&lines, plan).unwrap();
    let (layout, own) = projected(&names);
    let moves = names.moves(&layout, &own, "fixture").unwrap();
    let assets = moves.iter().find(|m| m.0 == "asset.history").unwrap();
    assert_eq!(
        assets.2,
        vec!["old_assets".to_owned(), "fixture_assets".to_owned()]
    );
}
