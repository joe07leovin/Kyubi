//! Run both production write paths against identical SQL tables and request latency.
use async_trait::async_trait;
use kyubi_sink_process::Error;
use kyubi_sql_sink::{
    Database, Param, Readable, Row,
    layout::Layout,
    profile::{Planned, SqlPlan},
};
use rusqlite::{Connection, OptionalExtension, params_from_iter, types::Value};
use std::{
    io::Write,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

struct Driver {
    db: Connection,
    requests: Arc<AtomicUsize>,
}

fn params(values: &[Param]) -> Vec<Value> {
    values
        .iter()
        .map(|p| match p {
            Param::Text(s) => Value::Text(s.clone()),
            Param::Null => Value::Null,
            Param::Integer(i) => Value::Integer(*i),
            Param::Unsigned(i) => Value::Text(i.to_string()),
            Param::Float(f) => Value::Real(*f),
            Param::Bool(b) => Value::Integer(i64::from(*b)),
        })
        .collect()
}

impl Driver {
    fn request(&self) {
        self.requests.fetch_add(1, Ordering::Relaxed);
        std::thread::sleep(Duration::from_micros(250));
    }
}

#[async_trait]
impl Database for Driver {
    fn binds(&self) -> bool {
        true
    }
    async fn execute(&mut self, sql: &str, values: &[Param]) -> Result<(), Error> {
        self.request();
        self.db
            .execute(sql, params_from_iter(params(values)))
            .map_err(|e| Error::Detail(e.to_string()))?;
        Ok(())
    }
    async fn query(&mut self, sql: &str, values: &[Param]) -> Result<Option<String>, Error> {
        self.request();
        self.db
            .query_row(sql, params_from_iter(params(values)), |r| r.get(0))
            .optional()
            .map_err(|e| Error::Detail(e.to_string()))
    }
    async fn statement(&mut self, sql: &str) -> Result<(), Error> {
        self.request();
        self.db
            .execute_batch(sql)
            .map_err(|e| Error::Detail(e.to_string()))
    }
}

#[tokio::test]
async fn ordered_and_batched_load_with_replay_and_conflict() {
    let envelope = &kyubi_context_contract::testing::evidence()[0];
    let mut rows: Vec<Row> = (1..=256)
        .map(|n| Row {
            log: "fixture".into(),
            site: "fixture".into(),
            site_name: None,
            log_name: "fixture".into(),
            position: n.to_string(),
            evidence: format!("{n:016x}"),
            context: None,
            readable: Readable::from_envelope(envelope),
        })
        .collect();
    let mut requests_before = 0;
    for bulk in [false, true] {
        let layout = Layout::parse(include_str!("../layouts/default.toml")).unwrap();
        let mut plan: SqlPlan =
            toml::from_str(include_str!("../../../connectors/native-postgres/sql.toml")).unwrap();
        plan.values = kyubi_sql_sink::values::ValuePlan::Bound {
            placeholder: "?".into(),
        };
        if bulk {
            let batch = plan.batch.as_mut().unwrap();
            batch.rows = 32.try_into().unwrap();
            batch.count = "SELECT CAST(COUNT(*) AS TEXT) FROM {table} WHERE {checks}".into();
            batch.matches = "evidence={evidence} COLLATE BINARY".into();
        } else {
            plan.batch = None;
        }
        let file = tempfile::NamedTempFile::new().unwrap();
        let db = Connection::open(file.path()).unwrap();
        db.execute_batch(&format!("CREATE TABLE log(log_id TEXT,position TEXT,evidence TEXT, PRIMARY KEY(log_id,position));CREATE TABLE log_readings({}, PRIMARY KEY(log_id,position));",layout.names())).unwrap();
        let requests = Arc::new(AtomicUsize::new(0));
        let mut sink = Planned::with_layout(
            Driver {
                db,
                requests: requests.clone(),
            },
            plan,
            layout,
            "log",
        )
        .unwrap();
        let start = Instant::now();
        sink.begin().await.unwrap();
        sink.put_rows(&rows).await.unwrap();
        sink.commit().await.unwrap();
        let elapsed = start.elapsed();
        let calls = requests.load(Ordering::Relaxed);
        writeln!(std::io::stdout().lock(), "SQL LOAD sqlite request_delay_us=250 batch={bulk} rows={} requests={calls} rows_per_second={:.1}",rows.len(), rows.len() as f64 / elapsed.as_secs_f64()).unwrap();
        if bulk {
            assert!(calls < requests_before / 2);
        } else {
            requests_before = calls;
        }
        sink.begin().await.unwrap();
        sink.put_rows(&rows).await.unwrap();
        sink.commit().await.unwrap();
        rows[8].evidence.push('a');
        sink.begin().await.unwrap();
        assert_eq!(sink.put_rows(&rows).await.unwrap_err().0, 8);
        sink.rollback().await;
        rows[8].evidence.pop();
        let db = Connection::open(file.path()).unwrap();
        let count: i64 = db
            .query_row(
                "SELECT COUNT(*) FROM log JOIN log_readings USING(log_id,position)",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(count, i64::try_from(rows.len()).unwrap());
        let saved: String = db
            .query_row("SELECT evidence FROM log WHERE position='9'", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(saved, rows[8].evidence);
    }
}
