//! Capability selection refuses an incomplete driver before any SQL is sent.
#![allow(clippy::unwrap_used)]
use async_trait::async_trait;
use kyubi_sink_process::Error;
use kyubi_sql_sink::{
    Driver, Param, Parameters,
    layout::Layout,
    profile::{Planned, SqlPlan},
};
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

struct Direct(Arc<AtomicUsize>);
#[async_trait]
impl Driver for Direct {
    async fn statement(&mut self, _: &str) -> Result<(), Error> {
        self.0.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
    async fn scalar(&mut self, _: &str) -> Result<Option<String>, Error> {
        self.0.fetch_add(1, Ordering::SeqCst);
        Ok(Some("direct".into()))
    }
}
fn bound_plan() -> SqlPlan {
    toml::from_str(include_str!("../../../connectors/native-postgres/sql.toml")).unwrap()
}
fn layout() -> Layout {
    Layout::parse(include_str!("../layouts/default.toml")).unwrap()
}
/// The shipped PostgreSQL format's writer, open on the sample log.
fn writer() -> kyubi_clr::writer::Writer {
    let mut writer = kyubi_clr::writer::Writer::shipped("readable-row@5").unwrap();
    writer.open(kyubi_core::testing::sample_log());
    writer
}
#[test]
fn reviewed_composition_refuses_missing_parameters_before_any_statement() {
    let calls = Arc::new(AtomicUsize::new(0));
    let result = Planned::with_layout(
        Direct(calls.clone()),
        bound_plan(),
        layout(),
        "fixture",
        writer(),
    );
    let cause = result.err().unwrap().to_string();
    assert!(cause.contains("cannot"), "{cause}");
    assert_eq!(calls.load(Ordering::SeqCst), 0);
    // The previous with_layout constructor accepted this same invalid pairing.
}
#[tokio::test]
async fn absent_parameter_capability_never_falls_back_to_statement_text() {
    let calls = Arc::new(AtomicUsize::new(0));
    let mut direct = Direct(calls.clone());
    let hostile = [Param::Text("'); DROP TABLE evidence; --".into())];
    assert!(direct.parameters().is_none());
    assert!(
        direct
            .execute("INSERT fixture VALUES ($1)", &hostile)
            .await
            .is_err()
    );
    assert!(direct.query("SELECT $1", &hostile).await.is_err());
    assert_eq!(calls.load(Ordering::SeqCst), 0);
    direct.execute("fixture statement", &[]).await.unwrap();
    assert_eq!(
        direct.query("fixture query", &[]).await.unwrap().as_deref(),
        Some("direct")
    );
    assert_eq!(calls.load(Ordering::SeqCst), 2);
    let mut plan = bound_plan();
    plan.values = kyubi_sql_sink::values::ValuePlan::Escaped {
        escape: "double-quote".into(),
        requires: vec![],
    };
    assert!(Planned::with_layout(direct, plan, layout(), "fixture", writer()).is_ok());
}
#[derive(Default)]
struct Bound {
    sent: Vec<(String, Vec<Param>)>,
    fail: bool,
}
#[async_trait]
impl Driver for Bound {
    fn parameters(&mut self) -> Option<&mut dyn Parameters> {
        Some(self)
    }
    async fn statement(&mut self, _: &str) -> Result<(), Error> {
        panic!("parameterized values must not use plain statements")
    }
    async fn scalar(&mut self, _: &str) -> Result<Option<String>, Error> {
        panic!("parameterized values must not use plain queries")
    }
}
#[async_trait]
impl Parameters for Bound {
    async fn execute_bound(&mut self, sql: &str, params: &[Param]) -> Result<(), Error> {
        if self.fail {
            return Err(Error::Io);
        }
        self.sent.push((sql.into(), params.to_vec()));
        Ok(())
    }
    async fn query_bound(&mut self, sql: &str, params: &[Param]) -> Result<Option<String>, Error> {
        self.execute_bound(sql, params).await?;
        Ok(Some("bound".into()))
    }
}
#[tokio::test]
async fn parameter_port_keeps_order_types_hostile_values_and_failure() {
    let mut bound = Bound::default();
    let values = [
        Param::Text("'); DROP TABLE evidence; --\0".into()),
        Param::Unsigned(u64::MAX),
        Param::Null,
    ];
    // A bounded fixture batch; no tasks, fan-out or unbounded transport queue is introduced.
    for sequence in 0..256 {
        let mut params = values.to_vec();
        params.push(Param::Integer(sequence));
        bound.execute("fixture insert", &params).await.unwrap();
        assert_eq!(
            bound
                .query("fixture read", &params)
                .await
                .unwrap()
                .as_deref(),
            Some("bound")
        );
    }
    assert_eq!(bound.sent.len(), 512);
    let (pairs, remainder) = bound.sent.as_chunks::<2>();
    assert!(remainder.is_empty(), "every insert must have its readback");
    for (sequence, pair) in pairs.iter().enumerate() {
        assert_eq!(pair[0].0, "fixture insert");
        assert_eq!(pair[1].0, "fixture read");
        assert_eq!(pair[0].1, pair[1].1);
        assert_eq!(&pair[0].1[..values.len()], &values);
        assert_eq!(pair[0].1.last(), Some(&Param::Integer(sequence as i64)));
    }
    bound.fail = true;
    assert!(bound.execute("fixture insert", &values).await.is_err());
    assert!(bound.query("fixture read", &values).await.is_err());
    assert_eq!(
        bound.sent.len(),
        512,
        "failed dispatch must not be reported sent"
    );
}
