//! Current tables with real foreign keys: one row per identity beside the history tables, the
//! references enforced by the database (SQLite with foreign_keys on, checked per statement, the
//! strictest case: nothing deferred). A first context with two machines and a "feeds" link, then
//! a later one that drops the tank and the link: every statement passes the constraints, the
//! current tables follow, and a per-kind view lists the machines of one kind.
#![allow(clippy::unwrap_used)]
use kyubi_context::RawMappingRow;
use kyubi_context::context_mapping::{ConfirmedLink, snapshot_with_links};
use kyubi_context::schema_pack::{Catalog, Selection};
use kyubi_context_contract::context_rows::{Definition, Snapshot};
use kyubi_core::{ChannelAddress, DeviceId, PayloadEncoding, SourceChannel};
use kyubi_sql_sink::layout::Layout;
use kyubi_sql_sink::profile::SqlPlan;
use std::collections::BTreeMap;
use std::num::NonZeroUsize;
use std::path::Path;

/// A snapshot of the isa95 pack with these machines (name, kind) and their feeds links.
fn context(
    machines: &[(&str, &str)],
    feeds: &[(usize, usize)],
    version: &str,
    at: i64,
) -> Snapshot {
    let catalog = Catalog::load(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../context/schema"),
        NonZeroUsize::new(1_000_000).unwrap(),
    )
    .unwrap();
    let dictionary = kyubi_context::dictionary_pack::Dictionary::load(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../context/dictionary"),
        &["ONT-001".into()],
        NonZeroUsize::new(1_000_000).unwrap(),
    )
    .unwrap();
    // The dictionary knows the kinds (ONT-001: pump, tank).
    let engine = catalog
        .select(&Selection {
            packs: vec!["isa95".into()],
            ..Default::default()
        })
        .unwrap()
        .with_dictionary(dictionary)
        .unwrap();
    let owner = engine.pack.owner_level.clone().unwrap();
    let levels: Vec<String> = engine
        .pack
        .levels
        .as_deref()
        .unwrap()
        .iter()
        .map(|l| l.id.clone())
        .collect();
    let (mut rows, mut channels, mut paths) = (Vec::new(), Vec::new(), Vec::new());
    for (at, (machine, kind)) in machines.iter().enumerate() {
        let address = format!("a{at}");
        let mut row = RawMappingRow {
            device: "d".into(),
            address: address.clone(),
            status: "confirmed".into(),
            equipment_class: (*kind).into(),
            ..Default::default()
        };
        let mut path: Vec<(String, String)> = Vec::new();
        for level in &levels {
            let value = if *level == owner { *machine } else { "x" };
            row.set_cell(level, value.into());
            if path.last().is_none_or(|(l, _)| *l != owner) {
                path.push((level.clone(), value.to_owned()));
            }
        }
        rows.push(row);
        paths.push(path);
        channels.push(SourceChannel {
            device: DeviceId::new("d").unwrap(),
            adapter: "fixture".into(),
            address: ChannelAddress::new(&address).unwrap(),
            encoding: PayloadEncoding::Bytes,
        });
    }
    let links: Vec<ConfirmedLink> = feeds
        .iter()
        .map(|(a, b)| ConfirmedLink {
            relation: "feeds".into(),
            from: paths[*a].clone(),
            to: paths[*b].clone(),
        })
        .collect();
    snapshot_with_links(&engine, &channels, &rows, &links, version.into(), at).unwrap()
}

fn plan() -> SqlPlan {
    let mut plan: SqlPlan =
        toml::from_str(include_str!("../../../connectors/native-postgres/sql.toml")).unwrap();
    plan.values = kyubi_sql_sink::values::ValuePlan::Bound {
        placeholder: "?".into(),
    };
    plan
}

/// The log the format writes its model rows under: the fixture log's genesis.
fn log_id() -> String {
    kyubi_core::testing::sample_log().genesis().to_string()
}

fn row(context: Snapshot, position: &str) -> kyubi_sql_sink::Row {
    let model = kyubi_clr::writer::matrix::model_of("readable-row@6", &context).unwrap();
    kyubi_sql_sink::Row {
        folded: false,
        site: "fixture".into(),
        site_name: None,
        log_name: "fixture".into(),
        log: log_id(),
        position: position.into(),
        evidence: "fixture".into(),
        model: Some(model),
        typed: Vec::new(),
    }
}

fn json(params: Vec<kyubi_sql_sink::Param>) -> Vec<serde_json::Value> {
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
}

#[test]
fn current_tables_follow_each_context_under_enforced_foreign_keys_with_one_view_per_kind() {
    let plan = plan();
    let first = context(&[("p-1", "pump"), ("tk-2", "tank")], &[(0, 1)], "v1", 1000);
    let mut second = context(&[("p-1", "pump")], &[], "v2", 2000);
    second.transition(Some(&first)).unwrap();
    let layout = Layout::parse(include_str!("../layouts/context.toml"))
        .unwrap()
        .project(&first.schema)
        .unwrap();
    // Referenced first: assets before the parts, points and flows that refer to them.
    let order: Vec<&str> = layout.current.iter().map(|t| t.entity.as_str()).collect();
    assert_eq!(order[0], "asset", "{order:?}");
    assert_eq!(order.len(), first.schema.len());
    let flow = layout.current.iter().find(|t| t.entity == "flow").unwrap();
    assert_eq!(flow.references["upstream"], "asset");
    let named = |entity: &str| {
        layout
            .current
            .iter()
            .find(|t| t.entity == entity)
            .unwrap()
            .table
            .replace("{table}", "fixture")
    };
    let (flow_table, asset_table) = (named("flow"), named("asset"));
    let ddl = kyubi_sql_sink::context_layout::prepare(&layout, "fixture", &plan).unwrap();
    let created = ddl
        .iter()
        .find(|s| s.contains(&format!("{flow_table} (")))
        .unwrap();
    assert!(
        created.contains(&format!(
            "FOREIGN KEY (log,upstream) REFERENCES {asset_table} (log,id)"
        )) && created.contains("PRIMARY KEY(log,id)"),
        "{created}"
    );
    let views = kyubi_sql_sink::current::views(
        &layout,
        "fixture",
        &plan,
        &kyubi_clr::writer::matrix::model_of("readable-row@6", &first).unwrap(),
    )
    .unwrap();
    assert_eq!(views.len(), 2, "one view per kind: {views:?}");
    assert!(
        views
            .iter()
            .any(|v| v.contains("VIEW fixture_kind_pump AS") && v.contains("kind='pump'"))
    );
    let mut steps: Vec<serde_json::Value> = Vec::new();
    // SQLite has no CREATE OR REPLACE VIEW; the same view, its way.
    let sqlite = |s: &str| s.replace("CREATE OR REPLACE VIEW", "CREATE VIEW IF NOT EXISTS");
    for sql in &ddl {
        steps.push(serde_json::json!([sqlite(sql), []]));
    }
    for sql in &views {
        steps.push(serde_json::json!([sqlite(sql), []]));
    }
    let queries = serde_json::json!([
        format!("SELECT COUNT(*) FROM {flow_table}"),
        format!("SELECT COUNT(*) FROM {asset_table} WHERE kind IS NOT NULL"),
        "SELECT COUNT(*) FROM fixture_kind_pump",
        "SELECT COUNT(*) FROM fixture_kind_tank",
    ]);
    let mut counts = Vec::new();
    for (context, position) in [
        (first.clone(), "5"),
        (second.clone(), "6"),
        (first, "5"),
        (second, "6"),
    ] {
        let checkpoint = steps.len();
        for (sql, params) in
            kyubi_sql_sink::current::statements(&layout, "fixture", &plan, &row(context, position))
                .unwrap()
        {
            steps.push(serde_json::json!([sql, json(params)]));
        }
        counts.push(checkpoint);
    }

    // For a run against a real database: the same statements, as the dialect writes them.
    if let Some(path) = std::env::var_os("KYUBI_CURRENT_TABLES_DUMP") {
        let native: Vec<_> = steps
            .iter()
            .map(|step| {
                let sql = step[0].as_str().unwrap_or_default();
                serde_json::json!([
                    sql.replace("CREATE VIEW IF NOT EXISTS", "CREATE OR REPLACE VIEW"),
                    step[1]
                ])
            })
            .collect();
        std::fs::write(
            path,
            serde_json::to_vec(
                &serde_json::json!({"steps": native, "queries": queries, "marks": counts}),
            )
            .unwrap(),
        )
        .unwrap();
    }
    let mut child =
        std::process::Command::new(std::env::var_os("KYUBI_TEST_PLUGIN_PYTHON").unwrap())
            .args([
                "-c",
                r#"
import sys, json, sqlite3
s = json.load(sys.stdin)
c = sqlite3.connect(':memory:')
c.execute('PRAGMA foreign_keys=ON')
marks = s['marks'][1:] + [len(s['steps'])]
seen = []
for i, (q, p) in enumerate(s['steps']):
    c.execute(q, p)
    if i + 1 in marks:
        seen.append([c.execute(x).fetchone()[0] for x in s['queries']])
print(json.dumps(seen))
"#,
            ])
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
        .write_all(
            &serde_json::to_vec(
                &serde_json::json!({"steps": steps, "queries": queries, "marks": counts}),
            )
            .unwrap(),
        )
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let seen: Vec<Vec<i64>> = serde_json::from_slice(&out.stdout).unwrap();
    // First: the link and both machines. Then the tank and the link are gone (removed in
    // reference order, the flow before the asset). A replay from an earlier position (the
    // destination re-sends in log order) ends where the log ends.
    assert_eq!(seen[0], [1, 2, 1, 1], "{seen:?}");
    assert_eq!(seen[1], [0, 1, 1, 0], "{seen:?}");
    assert_eq!(seen[3], seen[1], "{seen:?}");
}

#[test]
fn a_reference_cycle_between_entities_is_refused_and_a_self_reference_stays_logical() {
    let shape = |references: &[(&str, &str)]| Definition {
        attributes: references
            .iter()
            .map(|(a, _)| ((*a).to_owned(), "short_text".to_owned()))
            .collect(),
        references: references
            .iter()
            .map(|(a, t)| ((*a).to_owned(), (*t).to_owned()))
            .collect(),
        ..Default::default()
    };
    let layout = Layout::parse(include_str!("../layouts/context.toml")).unwrap();
    // Readings join on points: every schema here has one, referring to `a`.
    let point = ("point".to_owned(), shape(&[("asset", "a")]));
    let cycle = BTreeMap::from([
        ("a".to_owned(), shape(&[("b_ref", "b")])),
        ("b".to_owned(), shape(&[("a_ref", "a")])),
        point.clone(),
    ]);
    assert!(
        layout
            .project(&cycle)
            .err()
            .is_some_and(|e| e.to_string().contains("cycle"))
    );
    let own = BTreeMap::from([("a".to_owned(), shape(&[("parent", "a")])), point]);
    let projected = layout.project(&own).unwrap();
    let a = projected.current.iter().find(|t| t.entity == "a").unwrap();
    assert!(a.references.is_empty(), "a self reference stays logical");
    let ddl = kyubi_sql_sink::context_layout::prepare(&projected, "fixture", &plan()).unwrap();
    let created = ddl
        .iter()
        .find(|s| s.contains(&a.table.replace("{table}", "fixture")))
        .unwrap();
    assert!(!created.contains("FOREIGN KEY"), "{created}");
}

/// Run `steps` on SQLite with foreign keys on; each `probe` (index, query) answers after its step.
/// A step whose SQL starts with `!` must be refused by a constraint.
fn sqlite(steps: &[(String, Vec<serde_json::Value>)], probes: &[(usize, &str)]) -> Vec<i64> {
    let script = r#"
import sys, json, sqlite3
s = json.load(sys.stdin)
c = sqlite3.connect(':memory:')
c.execute('PRAGMA foreign_keys=ON')
out = []
for i, (q, p) in enumerate(s['steps']):
    if q.startswith('!'):
        try:
            c.execute(q[1:], p)
            out.append(-1)
        except sqlite3.IntegrityError:
            out.append(-2)
    else:
        c.execute(q, p)
    for at, query in s['probes']:
        if at == i:
            out.append(c.execute(query).fetchone()[0])
print(json.dumps(out))
"#;
    let mut child =
        std::process::Command::new(std::env::var_os("KYUBI_TEST_PLUGIN_PYTHON").unwrap())
            .args(["-c", script])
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
        .write_all(
            &serde_json::to_vec(&serde_json::json!({"steps": steps, "probes": probes})).unwrap(),
        )
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).unwrap()
}

#[test]
fn every_reading_refers_to_a_registered_channel_and_keeps_it_when_its_signal_leaves_the_model() {
    let plan = plan();
    let first = context(&[("p-1", "pump"), ("tk-2", "tank")], &[(0, 1)], "v1", 1000);
    let mut second = context(&[("p-1", "pump")], &[], "v2", 2000);
    second.transition(Some(&first)).unwrap();
    let layout = Layout::parse(include_str!("../layouts/context.toml"))
        .unwrap()
        .project(&first.schema)
        .unwrap();
    // A changed entity gets its own table, as the history tables do; the register keeps its name.
    let asset = layout.current.iter().find(|t| t.entity == "asset").unwrap();
    assert!(
        asset.table.starts_with("{table}_current_asset_"),
        "{}",
        asset.table
    );
    let point = layout.current.iter().find(|t| t.entity == "point").unwrap();
    assert!(point.registered);
    let ddl = kyubi_sql_sink::context_layout::prepare(&layout, "fixture", &plan).unwrap();
    let register = ddl
        .iter()
        .find(|s| s.contains("fixture_point_register ("))
        .unwrap();
    assert!(!register.contains("FOREIGN KEY"), "{register}");
    // Created before anything that refers to it.
    let at = |needle: &str| ddl.iter().position(|s| s.contains(needle)).unwrap();
    assert!(at("fixture_point_register (") < at("REFERENCES fixture_point_register"));
    let point_ddl = ddl
        .iter()
        .find(|s| s.contains(&format!("{} ", point.table.replace("{table}", "fixture"))))
        .unwrap();
    assert!(
        point_ddl.contains("FOREIGN KEY (log,id) REFERENCES fixture_point_register (log,id)"),
        "{point_ddl}"
    );
    // The readings' key, as PostgreSQL adds it to a table that may already hold readings.
    let (exists, fk) = kyubi_sql_sink::current::readings_reference(
        &layout,
        "fixture",
        &plan,
        "fixture_readings_v6",
        "log_id,point_id",
    )
    .unwrap()
    .unwrap();
    assert!(exists.is_none());
    assert!(
        fk[0].contains("ADD CONSTRAINT fixture_readings_v6_point_fk FOREIGN KEY (log_id,point_id) REFERENCES fixture_point_register (log,id) NOT VALID"),
        "{fk:?}"
    );
    // Channels: the pump's and the tank's named signals, and one nobody named yet.
    let channels: Vec<String> = first
        .things
        .iter()
        .filter(|t| t.entity == "point")
        .map(|t| t.id.clone())
        .chain(["unnamed-channel".to_owned()])
        .collect();
    let reading = |channel: &str, at: &str, value: f64| {
        let mut r = row(second.clone(), at);
        r.model = None;
        let mut steps = Vec::new();
        if let Some((sql, params)) =
            kyubi_sql_sink::current::reading(&layout, "fixture", &plan, &r, Some(channel)).unwrap()
        {
            steps.push((sql, json(params)));
        }
        steps.push((
            "INSERT INTO fixture_context_readings (log_id, position, point_id, value_f64) VALUES (?,?,?,?)".to_owned(),
            vec![log_id().into(), at.into(), channel.into(), value.into()],
        ));
        steps
    };
    let mut steps: Vec<(String, Vec<serde_json::Value>)> =
        ddl.iter().map(|s| (s.clone(), vec![])).collect();
    // SQLite cannot add a key to a table after it exists: the readings table is made with it.
    steps.push(("CREATE TABLE fixture_context_readings (log_id VARCHAR(128) NOT NULL, position VARCHAR(20) NOT NULL, point_id VARCHAR(256), value_f64 DOUBLE PRECISION, PRIMARY KEY(log_id, position), FOREIGN KEY (log_id, point_id) REFERENCES fixture_point_register (log, id))".into(), vec![]));
    for (sql, params) in
        kyubi_sql_sink::current::statements(&layout, "fixture", &plan, &row(first.clone(), "5"))
            .unwrap()
    {
        steps.push((sql, json(params)));
    }
    for (at, channel) in channels.iter().enumerate() {
        steps.extend(reading(channel, &format!("{}", 10 + at), 4.1));
    }
    let named = steps.len() - 1;
    // A reading that names no channel the register knows, written without registering it.
    steps.push((
        "!INSERT INTO fixture_context_readings (log_id, position, point_id, value_f64) VALUES (?,?,?,?)".to_owned(),
        vec![log_id().into(), "90".into(), "no-such-channel".into(), 1.0.into()],
    ));
    // The tank leaves the model; its readings stay, and so does its channel in the register.
    for (sql, params) in
        kyubi_sql_sink::current::statements(&layout, "fixture", &plan, &row(second.clone(), "6"))
            .unwrap()
    {
        steps.push((sql, json(params)));
    }
    let last = steps.len() - 1;
    let point_table = point.table.replace("{table}", "fixture");
    let readings_q = "SELECT COUNT(*) FROM fixture_context_readings";
    let register_q = "SELECT COUNT(*) FROM fixture_point_register";
    let points_q = format!("SELECT COUNT(*) FROM {point_table}");
    let seen = sqlite(
        &steps,
        &[
            (named, readings_q),
            (named, register_q),
            (last, readings_q),
            (last, register_q),
            (last, &points_q),
        ],
    );
    // 3 readings, 3 channels registered; the unknown channel refused (-2); after the tank left,
    // still 3 readings and 3 channels, and one current signal.
    assert_eq!(seen, [3, 3, -2, 3, 3, 1], "{seen:?}");
    if let Some(path) = std::env::var_os("KYUBI_REGISTER_DUMP") {
        let mut native = steps.clone();
        native.retain(|(sql, _)| !sql.starts_with("CREATE TABLE fixture_context_readings"));
        let at = ddl.len();
        native.insert(at, ("CREATE TABLE fixture_context_readings (log_id VARCHAR(128) NOT NULL, position VARCHAR(20) NOT NULL, point_id VARCHAR(256), value_f64 DOUBLE PRECISION, PRIMARY KEY(log_id, position))".into(), vec![]));
        for (i, sql) in fk.iter().enumerate() {
            native.insert(at + 1 + i, (sql.clone(), vec![]));
        }
        std::fs::write(path, serde_json::to_vec(&native).unwrap()).unwrap();
    }
}
