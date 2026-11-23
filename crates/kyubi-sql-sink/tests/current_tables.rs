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

fn row(context: Snapshot, position: &str) -> kyubi_sql_sink::Row {
    let evidence = kyubi_context_contract::testing::evidence();
    kyubi_sql_sink::Row {
        site: "fixture".into(),
        log_name: "fixture".into(),
        log: "fixture".into(),
        position: position.into(),
        evidence: "fixture".into(),
        readable: kyubi_sql_sink::Readable::from_envelope(&evidence[0]),
        context: Some(context),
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
    let ddl = kyubi_sql_sink::context_layout::prepare(&layout, "fixture", &plan).unwrap();
    let created = ddl
        .iter()
        .find(|s| s.contains("fixture_current_flow"))
        .unwrap();
    assert!(
        created.contains("FOREIGN KEY (log,upstream) REFERENCES fixture_current_asset (log,id)")
            && created.contains("PRIMARY KEY(log,id)"),
        "{created}"
    );
    let views = kyubi_sql_sink::current::views(&layout, "fixture", &plan, &first).unwrap();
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
        "SELECT COUNT(*) FROM fixture_current_flow",
        "SELECT COUNT(*) FROM fixture_current_asset WHERE kind IS NOT NULL",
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
        .find(|s| s.contains("fixture_current_a "))
        .unwrap();
    assert!(!created.contains("FOREIGN KEY"), "{created}");
}
