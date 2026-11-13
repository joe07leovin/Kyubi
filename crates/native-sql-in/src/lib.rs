//! Read-only SQL polling, reusing all three Batch 1 drivers and the shared cursor lifecycle.
use async_trait::async_trait;
use kyubi_core::{
    adapter::AdapterManifest, adapter_source::*, adapter_versions::PeerVersion,
    connection_setup::SetupDraft, credentials::CredentialValues,
};
use kyubi_poll_source::{Cursors, Observation, PollSource, Polling, SourceDocuments};
use kyubi_sql_sink::{Connect, poll::PollDatabase};
use std::num::{NonZeroU64, NonZeroUsize};
/// Package-owned polling budgets.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Policy {
    /// Private runtime worker threads.
    pub runtime_threads: NonZeroUsize,
    /// Protocol response rows retained per poll.
    pub rows: NonZeroUsize,
    /// Exact encoded reading payload ceiling.
    pub row_bytes: NonZeroUsize,
    /// Whole SELECT/connect deadline.
    pub timeout_ms: NonZeroU64,
    /// Reference fixture pacing.
    pub poll_ms: NonZeroU64,
}
/// Read immutable package limits.
pub fn policy() -> Result<Policy, String> {
    toml::from_str(include_str!(
        "../../../connectors/native-sql-in/policy.toml"
    ))
    .map_err(|_| "Invalid SQL source policy".into())
}
/// Source inventory with only implemented driver/version declarations.
pub static DOCUMENTS: SourceDocuments = SourceDocuments {
    setup: include_str!("../../../connectors/native-sql-in/setup.toml"),
    versions: include_str!("../../../connectors/native-sql-in/versions.toml"),
    rating: include_str!("../../../connectors/native-sql-in/rating.toml"),
    namespace: "sql-poll",
    contract: CREDENTIAL_SOURCE_VERSION,
};
/// Installed native manifest.
pub fn manifest(path: String, hash: String, bytes: u64) -> Result<AdapterManifest, String> {
    DOCUMENTS.manifest(path, hash, bytes)
}
/// Shared read lifecycle, without engine or driver copies.
pub type Native = Polling<Sql>;
/// Owned SELECT-only session. No destination preparation or transaction write is called.
pub struct Sql {
    database: Box<dyn PollDatabase>,
    table: String,
}
async fn connect<D: Connect + PollDatabase>(
    s: &SetupDraft,
    c: &CredentialValues,
) -> Result<(Box<dyn PollDatabase>, String), SourceFailure> {
    let (db, version) = D::connect(s, c)
        .await
        .map_err(|_| SourceFailure::Unreachable)?;
    Ok((Box::new(db), version))
}
#[async_trait]
impl PollSource for Sql {
    fn documents() -> &'static SourceDocuments {
        &DOCUMENTS
    }
    fn validate(s: &SetupDraft) -> Result<(), SourceFailure> {
        DOCUMENTS
            .declaration()
            .map_err(|_| SourceFailure::Configuration)?
            .validate_draft_details(s)
            .map_err(|_| SourceFailure::Configuration)?;
        kyubi_sql_sink::table(&s.values["table"]).map_err(|_| SourceFailure::Configuration)?;
        let port = s.values["port"]
            .parse::<u16>()
            .map_err(|_| SourceFailure::Configuration)?;
        if port == 0 {
            return Err(SourceFailure::Configuration);
        }
        Ok(())
    }
    fn channels(s: &SetupDraft) -> Result<Vec<WireChannel>, SourceFailure> {
        Self::validate(s)?;
        Ok(vec![DOCUMENTS.channel(&s.values["table"])])
    }
    async fn connect(
        s: &SetupDraft,
        c: &CredentialValues,
    ) -> Result<(Self, Vec<PeerVersion>), SourceFailure> {
        Self::validate(s)?;
        let timeout = std::time::Duration::from_millis(
            policy()
                .map_err(|_| SourceFailure::Configuration)?
                .timeout_ms
                .get(),
        );
        let (database, version) = tokio::time::timeout(timeout, async {
            match s.values["dialect"].as_str() {
                "postgres" => connect::<native_postgres::Postgres>(s, c).await,
                "mysql" => connect::<native_mysql::Mysql>(s, c).await,
                "sqlserver" => connect::<native_sqlserver::Sqlserver>(s, c).await,
                _ => Err(SourceFailure::Configuration),
            }
        })
        .await
        .map_err(|_| SourceFailure::Unreachable)??;
        Ok((
            Self {
                database,
                table: s.values["table"].clone(),
            },
            vec![PeerVersion {
                label: "SQL polling server release".into(),
                version: Some(version),
            }],
        ))
    }
    async fn poll(
        &mut self,
        cursors: &Cursors,
        selected: &[WireChannel],
        limit: usize,
    ) -> Result<Vec<Observation>, SourceFailure> {
        let p = policy().map_err(|_| SourceFailure::Configuration)?;
        let selected = selected.first().ok_or(SourceFailure::Configuration)?;
        let after = cursors.stored(&self.table)?;
        let rows = tokio::time::timeout(
            std::time::Duration::from_millis(p.timeout_ms.get()),
            self.database.poll(after, limit.min(p.rows.get())),
        )
        .await
        .map_err(|_| SourceFailure::Disconnected)?
        .map_err(|_| SourceFailure::Disconnected)?;
        let mut previous = after;
        let mut observations = Vec::new();
        if rows.len() > limit.min(p.rows.get()) {
            return Err(SourceFailure::Budget);
        }
        for row in rows {
            if row.key != previous.checked_add(1).ok_or(SourceFailure::Budget)? {
                return Err(SourceFailure::Configuration);
            }
            previous = row.key;
            // Preserve the source field byte-for-byte as JSON text rather than coercing types.
            let _: &serde_json::value::RawValue =
                serde_json::from_str(&row.value).map_err(|_| SourceFailure::Configuration)?;
            let payload=kyubi_process::encode_bounded(&serde_json::json!({"identity":{"table":self.table,"key":row.key},"value_json":row.value,"source_time_ms":row.source_time_ms}),p.row_bytes.get()).map_err(|_|SourceFailure::Budget)?;
            observations.push(Observation {
                resource: self.table.clone(),
                position: row.key,
                sample: WireSample {
                    channel: selected.clone(),
                    payload,
                    source_time_ms: row.source_time_ms,
                    quality: Some(kyubi_core::QualityClass::Good.code()),
                    status: None,
                },
            });
        }
        Ok(observations)
    }
}
/// Serve the existing credential-aware source contract; source polling never writes SQL.
pub async fn run(args: &[String]) -> Result<(), String> {
    let limits = kyubi_source_process::server::arguments(args)?;
    kyubi_source_process::server::serve(
        tokio::io::stdin(),
        tokio::io::stdout(),
        &mut Native::default(),
        limits,
    )
    .await
    .map_err(|e| e.to_string())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    struct Rows(Vec<kyubi_sql_sink::poll::PollRow>);
    #[async_trait]
    impl PollDatabase for Rows {
        async fn poll(
            &mut self,
            _: u64,
            _: usize,
        ) -> Result<Vec<kyubi_sql_sink::poll::PollRow>, kyubi_sink_process::Error> {
            Ok(std::mem::take(&mut self.0))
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
            let mut sql = Sql {
                database: Box::new(Rows(vec![row(1), row(2)])),
                table: "source_events".into(),
            };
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
    async fn a_missing_or_out_of_order_key_stops_before_any_offer() {
        let dir = tempfile::tempdir().unwrap();
        let c = Cursors::open(dir.path().join("private"), "fixture".into()).unwrap();
        let channel = DOCUMENTS.channel("source_events");
        for keys in [[1, 3], [2, 3], [1, 1]] {
            let mut sql = Sql {
                database: Box::new(Rows(keys.into_iter().map(row).collect())),
                table: "source_events".into(),
            };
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
        let mut sql = Sql {
            database: Box::new(Rows(vec![bad])),
            table: "source_events".into(),
        };
        assert!(matches!(
            sql.poll(&c, &[DOCUMENTS.channel("source_events")], 1).await,
            Err(SourceFailure::Configuration)
        ));
    }
}
