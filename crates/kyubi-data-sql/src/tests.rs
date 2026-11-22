use super::*;
use serde_json::json;

const LIMITS: &str = include_str!("../../../config/data-query.toml");
const SHIPPED_VIEWS: &str = include_str!("../../../config/data-views.toml");

const VIEWS: &str = r#"
[[view]]
name = "sources"
description = "Each source and whether it is reading."
look = { operation = "sources" }
rows = "/sources"
[[view.column]]
name = "source"
path = "/source"
type = "text"
description = "The source's name."
[[view.column]]
name = "received"
path = "/received"
type = "integer"
description = "Readings received."

[[view]]
name = "readings"
description = "Latest reading per point."
look = { operation = "readings", limit = 2 }
rows = "/page/items"
next = "/page/next"
[[view.column]]
name = "point"
path = "/point"
type = "text"
description = "The point."
[[view.column]]
name = "value"
path = "/value"
type = "real"
description = "Its latest value."
"#;

fn limits() -> Limits {
    Limits::parse(LIMITS).unwrap()
}

fn views() -> Views {
    Views::parse(VIEWS, &limits()).unwrap()
}

#[test]
fn the_shipped_settings_and_views_are_valid() {
    let limits = limits();
    let views = Views::parse(SHIPPED_VIEWS, &limits).unwrap();
    assert!(!views.views.is_empty());
    // Every shipped view's empty table takes a query.
    for view in &views.views {
        let checked = check(&format!("SELECT * FROM {}", view.name), &views, &limits).unwrap();
        assert_eq!(checked.views, vec![view.name.clone()]);
        assert_eq!(checked.columns.len(), view.columns.len());
    }
}

#[test]
fn a_select_over_the_views_is_checked_and_names_what_it_reads() {
    let views = views();
    let checked = check(
        "SELECT s.source, count(r.point) AS points FROM sources s LEFT JOIN readings r \
         ON r.point LIKE s.source || '%' GROUP BY s.source ORDER BY points DESC",
        &views,
        &limits(),
    )
    .unwrap();
    assert_eq!(checked.views, vec!["readings", "sources"]);
    assert_eq!(checked.columns, vec!["source", "points"]);
    // Reading no column still names the table it counts.
    let counted = check("SELECT count(*) FROM readings", &views, &limits()).unwrap();
    assert_eq!(counted.views, vec!["readings"]);
    // A query naming no view reads none.
    let none = check("SELECT 1 + 1", &views, &limits()).unwrap();
    assert!(none.views.is_empty());
}

#[test]
fn anything_but_one_select_over_the_views_is_refused_with_its_reason() {
    let views = views();
    let limits = limits();
    for (sql, why) in [
        ("DROP TABLE sources", "only a SELECT"),
        ("DELETE FROM sources", "only a SELECT"),
        ("INSERT INTO sources VALUES ('x', 1)", "only a SELECT"),
        ("UPDATE sources SET received = 0", "only a SELECT"),
        ("CREATE TABLE t (x)", "only a SELECT"),
        ("CREATE TEMP VIEW v AS SELECT 1", "only a SELECT"),
        ("PRAGMA table_info(sources)", "PRAGMA"),
        (
            "SELECT * FROM pragma_table_info('sources')",
            "not one of the data views",
        ),
        ("ATTACH DATABASE '/tmp/x.db' AS x", "ATTACH"),
        ("VACUUM", "only a SELECT"),
        ("BEGIN", "only a SELECT"),
        ("SELECT load_extension('/tmp/x')", "load_extension"),
        ("SELECT readfile('/etc/passwd')", "readfile"),
        ("SELECT randomblob(10)", "randomblob"),
        ("SELECT * FROM sqlite_master", "not one of the data views"),
        ("SELECT * FROM sqlite_schema", "not one of the data views"),
        ("SELECT * FROM log", "no such table"),
        ("SELECT 1; SELECT 2", "one statement"),
        ("SELECT 1; DROP TABLE sources", "only a SELECT"),
        (
            "WITH RECURSIVE c(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM c) SELECT x FROM c",
            "recursive",
        ),
        ("SELECT * FROM sources WHERE source = ?", "no parameters"),
        (
            "SELECT * FROM sources WHERE source = :name",
            "no parameters",
        ),
        ("EXPLAIN SELECT * FROM sources", "only a SELECT"),
        ("", "empty"),
        ("   ", "empty"),
        ("SELEC 1", "syntax error"),
    ] {
        let Err(Refused(reason)) = check(sql, &views, &limits) else {
            panic!("{sql:?} was not refused");
        };
        assert!(reason.contains(why), "{sql:?}: {reason}");
    }
    let long = format!("SELECT '{}'", "x".repeat(limits.sql_bytes));
    assert!(
        check(&long, &views, &limits)
            .unwrap_err()
            .0
            .contains("longer than")
    );
}

fn read_side(request: &Value) -> std::future::Ready<Result<Value, String>> {
    let answer = match request["operation"].as_str() {
        Some("sources") => json!({"sources": [
            {"source": "plc-1", "received": 120},
            {"source": "plc-2", "received": true},
            {"source": "plc-3", "received": "not a number"},
        ]}),
        Some("readings") => {
            // Three pages of two, by `after`.
            let page = request.get("after").and_then(Value::as_u64).unwrap_or(0);
            let items: Vec<Value> = (page * 2..page * 2 + 2)
                .map(|i| json!({"point": format!("plc-1/D:{i}"), "value": i as f64 * 1.5}))
                .collect();
            json!({"page": {"items": items, "next": if page < 2 { json!(page + 1) } else { Value::Null }}})
        }
        _ => return std::future::ready(Err("unknown read".into())),
    };
    std::future::ready(Ok(answer))
}

async fn answer(sql: &str, limits: &Limits) -> Result<Answer, Refused> {
    let views = views();
    let checked = check(sql, &views, limits)?;
    let mut filled = BTreeMap::new();
    for name in &checked.views {
        let view = views.get(name).unwrap();
        filled.insert(name.clone(), fill(view, limits, |r| read_side(&r)).await?);
    }
    run(&checked, &views, limits, &filled)
}

#[tokio::test]
async fn a_query_reads_only_its_views_page_after_page_with_typed_values() {
    let limits = limits();
    let got = answer(
        "SELECT source, received FROM sources ORDER BY source",
        &limits,
    )
    .await
    .unwrap();
    assert_eq!(got.columns, vec!["source", "received"]);
    // true is 1; text that is not a number is null, never a made-up number.
    assert_eq!(
        got.rows,
        vec![
            vec![json!("plc-1"), json!(120)],
            vec![json!("plc-2"), json!(1)],
            vec![json!("plc-3"), Value::Null],
        ]
    );
    assert_eq!(
        got.views,
        vec![ViewFilled {
            view: "sources".into(),
            rows: 3,
            complete: true
        }]
    );
    assert_eq!(got.truncated, None);
    // Three pages followed by `after`.
    let paged = answer("SELECT count(*), sum(value) FROM readings", &limits)
        .await
        .unwrap();
    assert_eq!(paged.rows, vec![vec![json!(6), json!(22.5)]]);
}

#[tokio::test]
async fn limits_cut_views_and_answers_and_say_so() {
    let mut limits = limits();
    limits.view_rows = 3;
    let got = answer("SELECT point FROM readings", &limits).await.unwrap();
    assert_eq!(got.rows.len(), 3);
    assert_eq!(
        got.views,
        vec![ViewFilled {
            view: "readings".into(),
            rows: 3,
            complete: false
        }]
    );
    let mut limits = self::limits();
    limits.answer_rows = 2;
    let got = answer("SELECT point FROM readings", &limits).await.unwrap();
    assert_eq!(
        (got.rows.len(), got.truncated.as_deref()),
        (2, Some("rows"))
    );
    let mut limits = self::limits();
    limits.answer_bytes = 40;
    let got = answer("SELECT point FROM readings", &limits).await.unwrap();
    assert_eq!(got.truncated.as_deref(), Some("bytes"));
    assert!(got.rows.len() < 6);
    // A value a query makes is bounded too.
    let made = answer("SELECT printf('%.*c', 100000, 'x')", &limits).await;
    assert!(
        made.unwrap_err().0.contains("too big"),
        "a huge value is refused"
    );
}

#[tokio::test]
async fn a_query_that_runs_too_long_is_stopped() {
    let mut limits = limits();
    limits.time_ms = 50;
    limits.view_rows = 6;
    let started = Instant::now();
    // A cross join of the view with itself many times over: billions of rows to count.
    let refused = answer(
        "SELECT count(*) FROM readings a, readings b, readings c, readings d, readings e, \
         readings f, readings g, readings h, readings i, readings j, readings k, readings l",
        &limits,
    )
    .await
    .unwrap_err();
    assert!(refused.0.contains("was stopped"), "{refused}");
    assert!(started.elapsed() < Duration::from_secs(5));
}

#[test]
fn bad_views_and_settings_are_refused_when_read() {
    let limits = limits();
    for (text, why) in [
        (
            VIEWS.replace("name = \"sources\"", "name = \"Sources!\""),
            "not a table name",
        ),
        (
            VIEWS.replace("name = \"readings\"", "name = \"sources\""),
            "named twice",
        ),
        (
            VIEWS.replace("name = \"sources\"", "name = \"sqlite_x\""),
            "not a table name",
        ),
        (
            VIEWS.replace("operation = \"sources\"", "op = \"sources\""),
            "no operation",
        ),
        (
            VIEWS.replace("rows = \"/sources\"", "rows = \"sources\""),
            "JSON pointer",
        ),
        (
            VIEWS.replace("path = \"/received\"", "path = \"received\""),
            "JSON pointer",
        ),
        (
            VIEWS.replace("name = \"received\"", "name = \"source\""),
            "named twice",
        ),
        (
            VIEWS.replace("type = \"real\"", "type = \"blob\""),
            "unknown variant",
        ),
        (
            VIEWS.replace(
                "description = \"The point.\"",
                "description = \"x\"\nextra = 1",
            ),
            "unknown field",
        ),
    ] {
        let reason = Views::parse(&text, &limits).unwrap_err();
        assert!(reason.contains(why), "{why}: {reason}");
    }
    let mut few = limits.clone();
    few.views = 1;
    assert!(Views::parse(VIEWS, &few).unwrap_err().contains("more than"));
    for (from, to, why) in [
        ("answer_rows = 1000", "answer_rows = 0", "at least 1"),
        ("time_ms = 5000", "time_ms = 0", "at least 1"),
        (
            "sql_bytes = 8192",
            "sql_bytes = 99999999999",
            "larger than SQLite",
        ),
        ("\"abs\",", "\"abs()\",", "not a function name"),
    ] {
        let text = LIMITS.replace(from, to);
        let reason = Limits::parse(&text).unwrap_err();
        assert!(reason.contains(why), "{to}: {reason}");
    }
}
