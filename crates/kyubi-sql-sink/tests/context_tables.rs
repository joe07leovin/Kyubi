//! Execute shared SQL statements in an independent database, including custom identifiers.
#![allow(clippy::unwrap_used)]
use kyubi_sql_sink::{Row, context_layout, layout::Layout, profile::SqlPlan};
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
        sql.push((
            format!(
                "CREATE TABLE {} ({})",
                layout.table("fixture").unwrap(),
                layout.definitions(&plan.types).unwrap()
            ),
            vec![],
        ));
        if let Some(mode) = mode {
            for table in &mut layout.context {
                table.existing = true;
                table.history = mode;
            }
        }
        for _ in 0..2 {
            for envelope in &evidence {
                let row = Row::from_envelope(&log, envelope).unwrap();
                sql.extend(
                    context_layout::statements(&layout, "fixture", &plan, &row)
                        .unwrap()
                        .into_iter()
                        .map(|(q, p)| (q, json(p))),
                );
                if row.context.is_none() {
                    let mut params = layout.sql_params(&row, &plan).unwrap();
                    let marks = vec!["?"; params.len()].join(",");
                    params.push(kyubi_sql_sink::Param::Text(row.log.clone()));
                    params.push(kyubi_sql_sink::Param::Text(row.position.clone()));
                    sql.push((format!("INSERT INTO {} ({}) SELECT {marks} WHERE NOT EXISTS (SELECT 1 FROM {} WHERE {}=? AND {}=?)",layout.table("fixture").unwrap(),layout.names(),layout.table("fixture").unwrap(),layout.key(kyubi_sql_sink::layout::Field::EvidenceLog).unwrap(),layout.key(kyubi_sql_sink::layout::Field::EvidencePosition).unwrap()), json(params)));
                }
            }
        }
        let points = &layout.context.iter().find(|t| t.entity == "point").unwrap();
        let p = |key: &str| &points.columns[key];
        let read = |field| layout.key(field).unwrap();
        let clock = format!(
            "COALESCE(r.{},r.{})",
            read(kyubi_sql_sink::layout::Field::SourceTime),
            read(kyubi_sql_sink::layout::Field::ObservedTime)
        );
        use kyubi_sql_sink::layout::Field;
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
            read(Field::SignedValue),
            layout.table("fixture").unwrap(),
            points.table.replace("{table}", "fixture"),
            read(Field::PointIdentity),
            p("id"),
            read(Field::EvidenceLog),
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
        let last = Row::from_envelope(&log, &evidence[3]).unwrap();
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
        let row = Row::from_envelope(&log, &evidence[3]).unwrap();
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
    let row = Row::from_envelope(&log, &evidence[0]).unwrap();
    let object = layout.object(&row, "", true).unwrap();
    assert_eq!(object["points"][0]["equipment_tag"], "tank");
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

/// The context tables' references are real FOREIGN KEY constraints: rendered for every SQL
/// profile, and, with `KYUBI_TEST_POSTGRES_PSQL` set to a psql command (for example
/// `podman exec -i pg psql -U fixture -d kyubi`), created on a real Postgres, filled from the
/// fixture's sealed context, read back from information_schema and joined.
#[test]
fn context_references_are_real_foreign_keys() {
    let layout = Layout::parse(include_str!("../layouts/context.toml")).unwrap();
    for profile in [
        include_str!("../../../connectors/native-postgres/sql.toml"),
        include_str!("../../../connectors/native-mysql/sql.toml"),
        include_str!("../../../connectors/native-sqlserver/sql.toml"),
        include_str!("../../../connectors/native-timescaledb/profile.toml"),
        include_str!("../../../connectors/native-mariadb/profile.toml"),
    ] {
        // A profile file holds its plan under [sql]; sql.toml is the plan itself.
        let value: toml::Table = toml::from_str(profile).unwrap();
        let plan: SqlPlan = match value.get("sql") {
            Some(sql) => sql.clone().try_into().unwrap(),
            None => toml::from_str(profile).unwrap(),
        };
        let links = context_layout::foreign_keys(&layout, "fixture", &plan).unwrap();
        // SQL Server references are NVARCHAR text, its ids VARCHAR: those links are left
        // out with their reason; each table still points at its own identity table.
        if plan.types["short_text"].starts_with("NVARCHAR") {
            assert_eq!(links.left_out.len(), 3, "{:?}", links.left_out);
            let ddl = context_layout::prepare(&layout, "fixture", &plan)
                .unwrap()
                .join("\n");
            assert!(ddl.contains("FOREIGN KEY (log,id) REFERENCES fixture_parts_ids (log,id)"));
            assert!(!ddl.contains("FOREIGN KEY (log,parent)"));
            continue;
        }
        assert_eq!(links.left_out, Vec::<String>::new());
        let ddl = context_layout::prepare(&layout, "fixture", &plan)
            .unwrap()
            .join("\n");
        for wanted in [
            "fixture_assets_ids",
            "FOREIGN KEY (log,parent) REFERENCES fixture_assets_ids (log,id)",
            "FOREIGN KEY (log,asset) REFERENCES fixture_assets_ids (log,id)",
        ] {
            assert!(ddl.contains(wanted), "{wanted} missing from\n{ddl}");
        }
    }
    // Off when the layout turns it off: the same DDL as before.
    let mut off = layout.clone();
    off.foreign_keys = false;
    let plan: SqlPlan =
        toml::from_str(include_str!("../../../connectors/native-postgres/sql.toml")).unwrap();
    assert!(
        !context_layout::prepare(&off, "fixture", &plan)
            .unwrap()
            .join("")
            .contains("FOREIGN KEY")
    );

    let Some(psql) = std::env::var_os("KYUBI_TEST_POSTGRES_PSQL") else {
        eprintln!("SKIP real Postgres: KYUBI_TEST_POSTGRES_PSQL is not set");
        return;
    };
    let mut plan = plan;
    plan.values = kyubi_sql_sink::values::ValuePlan::Bound {
        placeholder: "?".into(),
    };
    let literal = |p: &kyubi_sql_sink::Param| match p {
        kyubi_sql_sink::Param::Null => "NULL".to_owned(),
        kyubi_sql_sink::Param::Text(s) => format!("'{}'", s.replace('\'', "''")),
        kyubi_sql_sink::Param::Integer(i) => i.to_string(),
        kyubi_sql_sink::Param::Unsigned(u) => u.to_string(),
        kyubi_sql_sink::Param::Float(f) => f.to_string(),
        kyubi_sql_sink::Param::Bool(b) => b.to_string(),
    };
    let bound = |q: &str, params: &[kyubi_sql_sink::Param]| {
        let mut out = String::new();
        let mut it = params.iter();
        for c in q.chars() {
            if c == '?' {
                out.push_str(&literal(it.next().unwrap()));
            } else {
                out.push(c);
            }
        }
        out
    };
    let mut script = vec!["\\set ON_ERROR_STOP on".to_owned(), "BEGIN;".to_owned()];
    script.extend(
        context_layout::prepare(&layout, "fixture", &plan)
            .unwrap()
            .into_iter()
            .map(|q| format!("{q};")),
    );
    let log = kyubi_core::testing::sample_log();
    for envelope in kyubi_context_contract::testing::evidence() {
        let row = Row::from_envelope(&log, &envelope).unwrap();
        for (q, p) in context_layout::statements(&layout, "fixture", &plan, &row).unwrap() {
            script.push(format!("{};", bound(&q, &p)));
        }
    }
    script.push("COMMIT;".into());
    // The constraints as Postgres holds them, and the model back through them.
    script.push("SELECT DISTINCT 'FK|' || tc.table_name || '|' || kcu.column_name || '|' || ccu.table_name FROM information_schema.table_constraints tc JOIN information_schema.key_column_usage kcu ON kcu.constraint_name=tc.constraint_name JOIN information_schema.constraint_column_usage ccu ON ccu.constraint_name=tc.constraint_name WHERE tc.constraint_type='FOREIGN KEY' AND kcu.column_name<>'log' ORDER BY 1;".into());
    script
        .push("SELECT 'REF|' || COUNT(*) FROM information_schema.referential_constraints;".into());
    script.push("SELECT 'JOIN|' || COUNT(*) FROM fixture_points p JOIN fixture_assets_ids i ON i.log=p.log AND i.id=p.asset;".into());
    let words: Vec<_> = psql.to_str().unwrap().split_whitespace().collect();
    let mut child = std::process::Command::new(words[0])
        .args(&words[1..])
        .args(["-At", "-v", "ON_ERROR_STOP=1"])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    use std::io::Write;
    child
        .stdin
        .take()
        .unwrap()
        .write_all(script.join("\n").as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success(),
        "{}\n{}",
        text,
        String::from_utf8_lossy(&out.stderr)
    );
    eprintln!("{text}");
    for wanted in [
        "FK|fixture_assets|id|fixture_assets_ids",
        "FK|fixture_parts|id|fixture_parts_ids",
        "FK|fixture_parts|parent|fixture_assets_ids",
        "FK|fixture_parts|child|fixture_assets_ids",
        "FK|fixture_points|id|fixture_points_ids",
        "FK|fixture_points|asset|fixture_assets_ids",
    ] {
        assert!(
            text.lines().any(|l| l == wanted),
            "{wanted} not in information_schema:\n{text}"
        );
    }
    let joined: u64 = text
        .lines()
        .find_map(|l| l.strip_prefix("JOIN|"))
        .unwrap()
        .parse()
        .unwrap();
    assert!(
        joined > 0,
        "no point joined its asset through the identity table"
    );
    // A row naming an asset no row ever had is refused by the database itself.
    let refused = std::process::Command::new(words[0])
        .args(&words[1..])
        .args(["-At", "-v", "ON_ERROR_STOP=1", "-c", "INSERT INTO fixture_points_ids (log,id) VALUES ('x','dangling'); INSERT INTO fixture_points (log,id,version,edition,valid_from,signature,asset) VALUES ('x','dangling','1','1',0,'s','nobody')"])
        .output()
        .unwrap();
    let why = String::from_utf8_lossy(&refused.stderr);
    assert!(
        !refused.status.success() && why.contains("foreign key"),
        "a dangling reference was kept: {why}"
    );
}
