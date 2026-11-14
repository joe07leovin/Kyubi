//! Execute shared SQL statements in an independent database, including custom identifiers.
#![allow(clippy::unwrap_used)]
use kyubi_sql_sink::{Row, context_layout, layout::Layout, profile::SqlPlan};
#[test]
fn context_remap_replay_and_point_time_join_are_layout_independent() {
    let plan: SqlPlan =
        toml::from_str(include_str!("../../../connectors/native-postgres/sql.toml")).unwrap();
    for text in [
        include_str!("../layouts/context.toml"),
        include_str!("../layouts/context-renamed.toml"),
    ] {
        let layout = Layout::parse(text).unwrap();
        let log = kyubi_core::testing::sample_log();
        let mut evidence = kyubi_core::testing::context::evidence();
        let mut late = kyubi_core::testing::context::reading(3500, 23, true);
        if let kyubi_core::Record::RawPayload(r) = &mut late {
            r.t_origin = Some(kyubi_core::TimestampMs::new(1500));
        }
        evidence.push(kyubi_core::Envelope::seal(
            kyubi_core::SeqId::new(6).unwrap(),
            *evidence.last().unwrap().hash(),
            late,
        ));
        let mut sql = context_layout::prepare(&layout, "fixture", &plan).unwrap();
        sql.push(format!(
            "CREATE TABLE {} ({})",
            layout.table("fixture").unwrap(),
            layout.definitions(&plan.types).unwrap()
        ));
        for _ in 0..2 {
            for envelope in &evidence {
                let row = Row::from_envelope(&log, envelope);
                sql.extend(context_layout::statements(&layout, "fixture", &plan, &row).unwrap());
                if row.context.is_none() {
                    sql.push(format!("INSERT INTO {} ({}) SELECT {} WHERE NOT EXISTS (SELECT 1 FROM {} WHERE {}='{}' AND {}='{}')",layout.table("fixture").unwrap(),layout.names(),layout.sql_values(&row,&plan).unwrap(),layout.table("fixture").unwrap(),layout.key(kyubi_sql_sink::layout::Field::EvidenceLog).unwrap(),row.log,layout.key(kyubi_sql_sink::layout::Field::EvidencePosition).unwrap(),row.position));
                }
            }
        }
        let points = &layout
            .context
            .iter()
            .find(|t| t.entity == kyubi_core::context_rows::Entity::Point)
            .unwrap();
        let p = |key: &str| &points.columns[key];
        let read = |field| layout.key(field).unwrap();
        let clock = format!(
            "COALESCE(r.{},r.{})",
            read(kyubi_sql_sink::layout::Field::SourceTime),
            read(kyubi_sql_sink::layout::Field::ObservedTime)
        );
        use kyubi_sql_sink::layout::Field;
        let query = format!(
            "SELECT r.{} FROM {} r JOIN {} p ON r.{}=p.{} AND r.{}=p.{} AND {}>=p.{} AND (p.{} IS NULL OR {}<p.{}) WHERE p.{}='temperature'",
            read(Field::SignedValue),
            layout.table("fixture").unwrap(),
            points.table.replace("{table}", "fixture"),
            read(Field::PointIdentity),
            p("id"),
            read(Field::EvidenceLog),
            p("log"),
            clock,
            p("valid_from"),
            p("valid_to"),
            clock,
            p("valid_to"),
            p("measure")
        );
        let mut child=std::process::Command::new(std::env::var_os("KYUBI_TEST_PLUGIN_PYTHON").unwrap()).args(["-c","import sys,json,sqlite3; s=json.load(sys.stdin); c=sqlite3.connect(':memory:'); [c.execute(q) for q in s['sql']]; assert c.execute(s['query']).fetchall()==[(21,),(23,)]; print('PASS temporal join and replay')"]).stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped()).spawn().unwrap();
        use std::io::Write;
        child
            .stdin
            .take()
            .unwrap()
            .write_all(
                serde_json::to_vec(&serde_json::json!({"sql":sql,"query":query}))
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
        let last = Row::from_envelope(&log, &evidence[3]);
        let documents = layout.object(&last, "", true).unwrap();
        assert!(
            documents[&points.document]
                .as_array()
                .unwrap()
                .iter()
                .any(|r| r[p("valid_to")] == 2000)
        );
        let lines = layout.influx_lines(&last).unwrap();
        assert!(lines.contains(&format!("{}=2000i", p("valid_to"))));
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
