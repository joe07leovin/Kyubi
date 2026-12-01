//! Execute shared SQL statements in an independent database, including custom identifiers.
#![allow(clippy::unwrap_used)]
use kyubi_sql_sink::{Row, context_layout, layout::Layout, profile::SqlPlan, rows::RowTables};

/// The plant model's rows of each context set among `evidence`, as the shipped format writes
/// them, by position.
fn models(
    evidence: &[kyubi_core::Envelope],
) -> std::collections::BTreeMap<kyubi_core::SeqId, kyubi_clr::output::ModelSet> {
    let mut writer = kyubi_clr::writer::Writer::shipped("readable-row@6").unwrap();
    writer.open(kyubi_core::testing::sample_log());
    writer.model(evidence).unwrap().items.into_iter().collect()
}

/// The row of the record at `at`, carrying the model rows the format writes of it.
fn row_at(log: &kyubi_core::LogId, evidence: &[kyubi_core::Envelope], at: usize) -> Row {
    kyubi_clr::record::Identity::of(log, &evidence[at])
        .map(Row::new)
        .unwrap()
        .with_model(models(evidence).remove(&evidence[at].id()))
}
#[test]
fn context_remap_replay_and_point_time_join_are_layout_independent() {
    let mut plan: SqlPlan =
        toml::from_str(include_str!("../../../connectors/native-postgres/sql.toml")).unwrap();
    // The independent database binds `?`; the shipped profile's own placeholders differ.
    plan.values = kyubi_sql_sink::values::ValuePlan::Bound {
        placeholder: "?".into(),
    };
    let json = |params: Vec<kyubi_sql_sink::Param>| -> Vec<serde_json::Value> {
        use kyubi_sql_sink::Param;
        params
            .into_iter()
            .map(|p| match p {
                Param::Null => serde_json::Value::Null,
                Param::Text(s) => s.into(),
                Param::Integer(i) => i.into(),
                Param::Unsigned(u) => u.into(),
                Param::Float(f) => f.into(),
                Param::Bool(b) => i64::from(b).into(),
                Param::Bytes(b) => b.into(),
            })
            .collect()
    };
    for (text, mode) in [
        (include_str!("../layouts/context.toml"), None),
        (include_str!("../layouts/context-renamed.toml"), None),
        (
            include_str!("../layouts/context-renamed.toml"),
            Some(context_layout::History::AppendOnly),
        ),
        (
            include_str!("../layouts/context-renamed.toml"),
            Some(context_layout::History::CloseByUpdate),
        ),
        (
            include_str!("../layouts/context-renamed.toml"),
            Some(context_layout::History::CurrentState),
        ),
    ] {
        let mut layout = Layout::parse(text).unwrap();
        let log = kyubi_core::testing::sample_log();
        let mut evidence = kyubi_context_contract::testing::evidence();
        let mut late = kyubi_context_contract::testing::reading(3500, 23, true);
        if let kyubi_core::Record::RawPayload(r) = &mut late {
            r.t_origin = Some(kyubi_core::TimestampMs::new(1500));
        }
        evidence.push(kyubi_core::Envelope::seal(
            kyubi_core::SeqId::new(6).unwrap(),
            *evidence.last().unwrap().hash(),
            late,
        ));
        let mut sql: Vec<(String, Vec<serde_json::Value>)> =
            context_layout::prepare(&layout, "fixture", &plan)
                .unwrap()
                .into_iter()
                .map(|q| (q, vec![]))
                .collect();
        // The readings are the rows the shipped format writes, in the table drawn from it.
        let mut writer = kyubi_clr::writer::Writer::shipped("readable-row@6").unwrap();
        writer.open(log.clone());
        let batch = writer.rows(&evidence).unwrap();
        let tables = RowTables::new(writer.profile(), "postgresql", &plan, "fixture").unwrap();
        let readings = tables.readings().unwrap();
        let bindings = tables.bindings(readings).unwrap();
        sql.push((
            format!(
                "CREATE TABLE {} ({}, PRIMARY KEY({}))",
                readings.name, bindings["definitions"], bindings["keys"]
            ),
            vec![],
        ));
        if let Some(mode) = mode {
            for table in &mut layout.context {
                table.existing = true;
                table.history = mode;
            }
        }
        let written = models(&evidence);
        for _ in 0..2 {
            for envelope in &evidence {
                let row = kyubi_clr::record::Identity::of(&log, envelope)
                    .map(Row::new)
                    .unwrap()
                    .with_model(written.get(&envelope.id()).cloned());
                sql.extend(
                    context_layout::statements(&layout, "fixture", &plan, &row)
                        .unwrap()
                        .into_iter()
                        .map(|(q, p)| (q, json(p))),
                );
                for (at, typed) in &batch.items {
                    if *at != envelope.id() || typed.shape() != kyubi_clr::output::Shape::Reading {
                        continue;
                    }
                    let params = tables.values(typed).unwrap();
                    let marks = vec!["?"; params.len()].join(",");
                    sql.push((
                        format!(
                            "INSERT OR IGNORE INTO {} ({}) VALUES ({marks})",
                            readings.name, bindings["columns"]
                        ),
                        json(params),
                    ));
                }
            }
        }
        let points = &layout.context.iter().find(|t| t.entity == "point").unwrap();
        let p = |key: &str| &points.columns[key];
        // The format's own column names (audit set first, then its cells).
        let log_column = tables.log_column().unwrap().to_owned();
        let point_column = readings.point.clone().unwrap();
        let clock = format!("COALESCE(r.{},r.{})", "source_time_ms", "observed_time_ms");
        let effective_end = if mode == Some(context_layout::History::AppendOnly) {
            format!(
                "(SELECT MIN(next.{}) FROM {} next WHERE next.{}=p.{} AND next.{}=p.{} AND next.{}>p.{})",
                p("valid_from"),
                points.table.replace("{table}", "fixture"),
                p("id"),
                p("id"),
                p("log"),
                p("log"),
                p("valid_from"),
                p("valid_from")
            )
        } else {
            format!("p.{}", p("valid_to"))
        };
        let query = format!(
            "SELECT r.{} FROM {} r JOIN {} p ON r.{}=p.{} AND r.{}=p.{} AND {}>=p.{} AND ({effective_end} IS NULL OR {}<{effective_end}) WHERE p.{}='temperature'",
            "value_i64",
            readings.name,
            points.table.replace("{table}", "fixture"),
            point_column,
            p("id"),
            log_column,
            p("log"),
            clock,
            p("valid_from"),
            clock,
            p("measure")
        );
        let mut child=std::process::Command::new(std::env::var_os("KYUBI_TEST_PLUGIN_PYTHON").unwrap()).args(["-c","import sys,json,sqlite3; s=json.load(sys.stdin); c=sqlite3.connect(':memory:'); [c.execute(q,p) for q,p in s['sql']]; assert [list(r) for r in c.execute(s['query']).fetchall()]==s['expected']; print('PASS temporal join and replay')"]).stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped()).spawn().unwrap();
        use std::io::Write;
        child
            .stdin
            .take()
            .unwrap()
            .write_all(
                serde_json::to_vec(&serde_json::json!({"sql":sql,"query":query,"expected":if mode == Some(context_layout::History::CurrentState) { vec![] } else { vec![vec![21], vec![23]] }}))
                    .unwrap()
                    .as_slice(),
            )
            .unwrap();
        let result = child.wait_with_output().unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        // The set at position 4 closed the point's first meaning at 2000, as the format wrote it.
        let last = row_at(&log, &evidence, 3);
        assert!(
            last.model
                .as_ref()
                .unwrap()
                .closed()
                .iter()
                .any(|r| r.entity() == "point" && r.valid_to() == Some(2000))
        );
    }
}
#[test]
fn missing_point_ownership_is_refused_before_any_connection() {
    let mut layout: toml::Value = toml::from_str(include_str!("../layouts/context.toml")).unwrap();
    let tables = layout["context"].as_array_mut().unwrap();
    let points = tables
        .iter_mut()
        .find(|t| t["entity"].as_str() == Some("point"))
        .unwrap();
    points["columns"].as_table_mut().unwrap().remove("asset");
    assert!(Layout::parse(&toml::to_string(&layout).unwrap()).is_err());
}

#[test]
fn site_owned_history_modes_never_create_or_delete_tables() {
    use context_layout::History;
    let plan: SqlPlan =
        toml::from_str(include_str!("../../../connectors/native-postgres/sql.toml")).unwrap();
    let log = kyubi_core::testing::sample_log();
    let evidence = kyubi_context_contract::testing::evidence();
    for mode in [
        History::AppendOnly,
        History::CloseByUpdate,
        History::CurrentState,
    ] {
        let mut layout = Layout::parse(include_str!("../layouts/context.toml")).unwrap();
        for table in &mut layout.context {
            table.existing = true;
            table.history = mode;
        }
        assert!(
            context_layout::prepare(&layout, "fixture", &plan)
                .unwrap()
                .is_empty()
        );
        let row = row_at(&log, &evidence, 3);
        let statements = context_layout::statements(&layout, "fixture", &plan, &row).unwrap();
        assert!(statements.iter().all(|(sql, _)| !sql.starts_with("DELETE")
            && !sql.starts_with("CREATE")
            && !sql.starts_with("ALTER")));
        assert_eq!(
            statements.iter().any(|(sql, _)| sql.starts_with("UPDATE")),
            mode != History::AppendOnly
        );
        assert!(statements.iter().all(|(_, params)| !params.is_empty()));
    }
}

#[test]
fn catalog_types_refuse_narrowing_and_allow_declared_widening() {
    let plan: SqlPlan =
        toml::from_str(include_str!("../../../connectors/native-postgres/sql.toml")).unwrap();
    use kyubi_sql_sink::existing::fits;
    assert!(fits(
        "VARCHAR(128) NOT NULL",
        "character varying(256)",
        &plan
    ));
    assert!(!fits("VARCHAR(128)", "character varying(64)", &plan));
    assert!(fits("VARCHAR(128)", "text", &plan));
    assert!(!fits("TEXT", "character varying(256)", &plan));
    assert!(!fits("BIGINT", "integer", &plan));
    assert!(fits("DECIMAL(20,0)", "numeric(22,2)", &plan));
    assert!(!fits("DECIMAL(20,0)", "numeric(20,2)", &plan));
    assert!(!fits("VARCHAR(128)", "character varying(bad)", &plan));
    let profile: toml::Value = toml::from_str(include_str!(
        "../../../connectors/native-mariadb/profile.toml"
    ))
    .unwrap();
    let compatible: SqlPlan = profile["sql"].clone().try_into().unwrap();
    assert!(fits("BOOLEAN", "tinyint", &compatible));
}

#[test]
fn wide_site_selection_requires_named_denormalization_and_uses_declared_reference() {
    let mut layout = Layout::parse(include_str!("../layouts/context.toml")).unwrap();
    layout.derive = None;
    let point = layout
        .context
        .iter_mut()
        .find(|t| t.entity == "point")
        .unwrap();
    point
        .columns
        .insert("asset.label".into(), "equipment_tag".into());
    point.types.insert("asset.label".into(), "text".into());
    assert!(
        context_layout::validate(&layout)
            .unwrap_err()
            .to_string()
            .contains("named denormalization")
    );
    layout
        .context
        .iter_mut()
        .find(|t| t.entity == "point")
        .unwrap()
        .denormalization = Some("site's existing wide report".into());
    context_layout::validate(&layout).unwrap();
    let log = kyubi_core::testing::sample_log();
    let evidence = kyubi_context_contract::testing::evidence();
    let row = row_at(&log, &evidence, 0);
    // The reference's attribute reaches the member as a cell the format resolved.
    let reached = row
        .model
        .as_ref()
        .unwrap()
        .current()
        .iter()
        .find(|m| m.entity() == "point")
        .and_then(|m| m.reached("asset.label"));
    assert_eq!(reached, Some(&kyubi_clr::output::Cell::Text("tank".into())));
    let plan: SqlPlan =
        toml::from_str(include_str!("../../../connectors/native-postgres/sql.toml")).unwrap();
    let sql = context_layout::statements(&layout, "fixture", &plan, &row).unwrap();
    assert!(sql.iter().any(|(sql, params)| {
        sql.contains("equipment_tag")
            && params
                .iter()
                .any(|p| matches!(p,kyubi_sql_sink::Param::Text(value) if value=="tank"))
    }));
}
