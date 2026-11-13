//! Default SQL wire composition; other engines select a driver artifact through profile data.
pub use kyubi_sql_sink::source::{DOCUMENTS, Policy, Schema, manifest, policy};
/// Source backed by the default PostgreSQL wire transport.
pub type Sql = kyubi_sql_sink::source::Sql<native_postgres::Postgres>;
/// Existing source contract over the generic polling implementation.
pub type Native = kyubi_poll_source::Polling<Sql>;
/// Serve the generic implementation over the default transport.
pub async fn run(args: &[String]) -> Result<(), String> {
    kyubi_sql_sink::source::run::<native_postgres::Postgres>(args).await
}
#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use async_trait::async_trait;
    use kyubi_core::adapter_source::SourceFailure;
    use kyubi_poll_source::{Cursors, PollSource};
    use kyubi_sql_sink::poll::PollDatabase;
    struct Rows(Vec<kyubi_sql_sink::poll::PollRow>);
    #[async_trait]
    impl PollDatabase for Rows {
        async fn select(
            &mut self,
            _: &str,
        ) -> Result<Vec<Vec<Option<String>>>, kyubi_sink_process::Error> {
            Ok(std::mem::take(&mut self.0)
                .into_iter()
                .map(|r| {
                    vec![
                        Some(r.key.to_string()),
                        Some(r.value),
                        r.source_time_ms.map(|v| v.to_string()),
                    ]
                })
                .collect())
        }
    }
    fn row(key: u64) -> kyubi_sql_sink::poll::PollRow {
        kyubi_sql_sink::poll::PollRow {
            key,
            value: "{\"value\":1.000}".into(),
            source_time_ms: Some(123),
        }
    }
    #[tokio::test]
    async fn immutable_keys_and_source_text_replay_identically() {
        let dir = tempfile::tempdir().unwrap();
        let c = Cursors::open(dir.path().join("private"), "fixture".into()).unwrap();
        let channel = DOCUMENTS.channel("source_events");
        let mut previous = None;
        for _ in 0..2 {
            let mut sql = Sql::with_database(
                Box::new(Rows(vec![row(1), row(2)])),
                &DOCUMENTS.declaration().unwrap().initial_draft().unwrap(),
            )
            .unwrap();
            let rows = sql
                .poll(&c, std::slice::from_ref(&channel), 2)
                .await
                .unwrap();
            assert_eq!(rows[0].sample.source_time_ms, Some(123));
            let payload = rows[0].sample.payload.clone();
            let value: serde_json::Value = serde_json::from_slice(&payload).unwrap();
            assert_eq!(value["identity"]["key"], 1);
            assert_eq!(value["value_json"], "{\"value\":1.000}");
            if let Some(p) = previous {
                assert_eq!(payload, p);
            }
            previous = Some(payload);
        }
    }
    #[tokio::test]
    async fn a_non_increasing_key_stops_before_any_offer() {
        let dir = tempfile::tempdir().unwrap();
        let c = Cursors::open(dir.path().join("private"), "fixture".into()).unwrap();
        let channel = DOCUMENTS.channel("source_events");
        for keys in [[2, 1], [1, 1], [0, 1]] {
            let mut sql = Sql::with_database(
                Box::new(Rows(keys.into_iter().map(row).collect())),
                &DOCUMENTS.declaration().unwrap().initial_draft().unwrap(),
            )
            .unwrap();
            assert!(
                sql.poll(&c, std::slice::from_ref(&channel), 2)
                    .await
                    .is_err()
            );
            assert_eq!(c.stored("source_events").unwrap(), 0);
        }
    }
    #[tokio::test]
    async fn invalid_json_never_becomes_a_successful_reading() {
        let dir = tempfile::tempdir().unwrap();
        let c = Cursors::open(dir.path().join("private"), "fixture".into()).unwrap();
        let mut bad = row(1);
        bad.value = "not JSON".into();
        let mut sql = Sql::with_database(
            Box::new(Rows(vec![bad])),
            &DOCUMENTS.declaration().unwrap().initial_draft().unwrap(),
        )
        .unwrap();
        assert!(matches!(
            sql.poll(&c, &[DOCUMENTS.channel("source_events")], 1).await,
            Err(SourceFailure::Configuration)
        ));
    }
    #[tokio::test]
    async fn gaps_are_valid_unless_contiguous_policy_is_selected() {
        let d = tempfile::tempdir().unwrap();
        let c = Cursors::open(d.path().join("positions"), "fixture".into()).unwrap();
        let channel = DOCUMENTS.channel("source_events");
        let mut settings = DOCUMENTS.declaration().unwrap().initial_draft().unwrap();
        let mut sql = Sql::with_database(Box::new(Rows(vec![row(5), row(42)])), &settings).unwrap();
        let samples = sql
            .poll(&c, std::slice::from_ref(&channel), 2)
            .await
            .unwrap();
        assert_eq!(
            samples.iter().map(|r| r.position).collect::<Vec<_>>(),
            [5, 42]
        );
        settings
            .values
            .insert("key_policy".into(), "contiguous".into());
        let mut sql = Sql::with_database(Box::new(Rows(vec![row(5)])), &settings).unwrap();
        assert!(sql.poll(&c, &[channel], 1).await.is_err());
    }
    #[tokio::test]
    async fn renamed_multi_column_schema_drives_query_and_exact_types() {
        struct Cells;
        #[async_trait]
        impl PollDatabase for Cells {
            async fn select(
                &mut self,
                query: &str,
            ) -> Result<Vec<Vec<Option<String>>>, kyubi_sink_process::Error> {
                assert!(
                    query.contains("event_number")
                        && query.contains("captured_at")
                        && query.contains("temperature")
                );
                assert!(!query.contains("source_time_ms"));
                Ok(vec![vec![
                    Some("9".into()),
                    Some("-5".into()),
                    Some("true".into()),
                    Some("2023-11-14T22:13:20.123Z".into()),
                ]])
            }
        }
        let mut s = DOCUMENTS.declaration().unwrap().initial_draft().unwrap();
        s.values.insert("key_column".into(), "event_number".into());
        s.values.insert(
            "value_columns".into(),
            r#"[{"column":"temperature","type":"signed"},{"column":"running","type":"boolean"}]"#
                .into(),
        );
        s.values.insert("time_column".into(), "captured_at".into());
        s.values.insert("time_format".into(), "rfc3339".into());
        let d = tempfile::tempdir().unwrap();
        let c = Cursors::open(d.path().join("positions"), "fixture".into()).unwrap();
        let mut sql = Sql::with_database(Box::new(Cells), &s).unwrap();
        let rows = sql
            .poll(&c, &[DOCUMENTS.channel("source_events")], 2)
            .await
            .unwrap();
        assert_eq!(rows[0].position, 9);
        assert_eq!(rows[0].sample.source_time_ms, Some(1700000000123));
        let payload: serde_json::Value = serde_json::from_slice(&rows[0].sample.payload).unwrap();
        let value: serde_json::Value =
            serde_json::from_str(payload["value_json"].as_str().unwrap()).unwrap();
        assert_eq!(value, serde_json::json!({"running":true,"temperature":-5}));
    }
    #[test]
    fn source_identifiers_and_value_types_are_validated_as_data() {
        for value in [
            r#"[{"column":"x;DROP_TABLE","type":"json"}]"#,
            r#"[{"column":"x","type":"invented"}]"#,
            r#"[{"column":"x","type":"text"},{"column":"x","type":"text"}]"#,
        ] {
            let mut s = DOCUMENTS.declaration().unwrap().initial_draft().unwrap();
            s.values.insert("value_columns".into(), value.into());
            assert!(Schema::parse(&s).is_err());
        }
    }
}
