//! Immutable CSV folder source with stable file/content/line identities and replay-safe cursors.
use async_trait::async_trait;
use kyubi_core::{
    adapter::AdapterManifest, adapter_source::*, adapter_versions::PeerVersion,
    connection_setup::SetupDraft, credentials::CredentialValues,
};
use kyubi_poll_source::{Cursors, Observation, PollSource, Polling, SourceDocuments};
use sha2::{Digest, Sha256};
use std::{
    num::{NonZeroU64, NonZeroUsize},
    path::PathBuf,
};
/// Explicit folder scan and parsing budgets.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Policy {
    /// Maximum encoded replay boundary bytes.
    pub position_bytes: NonZeroUsize,
    /// Private runtime worker threads.
    pub runtime_threads: NonZeroUsize,
    /// Matching CSV files allowed in one scan.
    pub files: NonZeroUsize,
    /// Maximum bytes in one immutable published file.
    pub file_bytes: NonZeroUsize,
    /// Maximum rows admitted into a pending poll.
    pub rows: NonZeroUsize,
    /// Maximum encoded row payload bytes.
    pub row_bytes: NonZeroUsize,
    /// Reference host fixture pacing.
    pub poll_ms: NonZeroU64,
}
/// Load immutable package budgets.
pub fn policy() -> Result<Policy, String> {
    kyubi_poll_source::document(
        "policy.toml",
        include_str!("../../../connectors/native-csv-in/policy.toml"),
    )
    .map_err(|_| "Invalid CSV source policy".into())
}
/// Actual source form and protocol declaration.
pub static DOCUMENTS: SourceDocuments = SourceDocuments {
    setup: std::borrow::Cow::Borrowed(include_str!("../../../connectors/native-csv-in/setup.toml")),
    versions: std::borrow::Cow::Borrowed(include_str!(
        "../../../connectors/native-csv-in/versions.toml"
    )),
    rating: std::borrow::Cow::Borrowed(include_str!(
        "../../../connectors/native-csv-in/rating.toml"
    )),
    namespace: std::borrow::Cow::Borrowed("csv-file"),
    contract: SOURCE_VERSION,
    position_bytes: || Ok(policy()?.position_bytes),
};
/// Installed source inventory.
pub fn manifest(path: String, hash: String, bytes: u64) -> Result<AdapterManifest, String> {
    DOCUMENTS.manifest(path, hash, bytes)
}
/// Shared source lifecycle and sealed-through handoff.
pub type Native = Polling<Csv>;
/// Read-only immutable-file session.
pub struct Csv {
    folder: PathBuf,
    timestamp: String,
    format: Format,
}
#[derive(Clone)]
struct Format {
    extension: String,
    delimiter: u8,
    header: usize,
    columns: Vec<String>,
    time: String,
}
impl Format {
    fn parse(s: &SetupDraft) -> Result<Self, SourceFailure> {
        let delimiter = s.values["delimiter"].as_bytes();
        let extension = s.values["extension"].clone();
        if delimiter.len() != 1
            || !delimiter[0].is_ascii()
            || matches!(delimiter[0], 0 | b'\r' | b'\n' | b'"')
            || extension.is_empty()
            || extension.contains(['/', '\\', '.'])
        {
            return Err(SourceFailure::Configuration);
        }
        let header = s.values["header_row"]
            .parse()
            .map_err(|_| SourceFailure::Configuration)?;
        let columns: Vec<String> =
            serde_json::from_str(&s.values["columns"]).map_err(|_| SourceFailure::Configuration)?;
        if header == 0 && columns.is_empty() {
            return Err(SourceFailure::Configuration);
        }
        Ok(Self {
            extension,
            delimiter: delimiter[0],
            header,
            columns,
            time: s.values["time_format"].clone(),
        })
    }
    fn timestamp(&self, text: &str) -> Result<i64, SourceFailure> {
        kyubi_poll_source::parse_time(text, &self.time)
    }
}
#[async_trait]
impl PollSource for Csv {
    fn documents() -> &'static SourceDocuments {
        &DOCUMENTS
    }
    fn validate(s: &SetupDraft) -> Result<(), SourceFailure> {
        DOCUMENTS
            .declaration()
            .map_err(|_| SourceFailure::Configuration)?
            .validate_draft_details(s)
            .map_err(|_| SourceFailure::Configuration)?;
        Format::parse(s)?;
        if !PathBuf::from(&s.values["folder"]).is_absolute() {
            return Err(SourceFailure::Configuration);
        }
        Ok(())
    }
    fn channels(s: &SetupDraft) -> Result<Vec<WireChannel>, SourceFailure> {
        Self::validate(s)?;
        Ok(vec![DOCUMENTS.channel("rows")])
    }
    async fn connect(
        s: &SetupDraft,
        c: &CredentialValues,
    ) -> Result<(Self, Vec<PeerVersion>), SourceFailure> {
        Self::validate(s)?;
        if !c.is_empty() {
            return Err(SourceFailure::Configuration);
        }
        let folder =
            std::fs::canonicalize(&s.values["folder"]).map_err(|_| SourceFailure::Unreachable)?;
        if !folder.is_dir() {
            return Err(SourceFailure::Configuration);
        }
        Ok((
            Self {
                folder,
                format: Format::parse(s)?,
                timestamp: s.values["timestamp_column"].clone(),
            },
            DOCUMENTS
                .compatibility()
                .map_err(|_| SourceFailure::Configuration)?
                .unannounced(),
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
        let mut files = Vec::new();
        for entry in std::fs::read_dir(&self.folder).map_err(|_| SourceFailure::Unreachable)? {
            let entry = entry.map_err(|_| SourceFailure::Unreachable)?;
            if entry
                .path()
                .extension()
                .is_none_or(|s| s != self.format.extension.as_str())
            {
                continue;
            }
            if !entry
                .file_type()
                .map_err(|_| SourceFailure::Unreachable)?
                .is_file()
            {
                return Err(SourceFailure::Configuration);
            }
            files.push(entry.path());
            if files.len() > p.files.get() {
                return Err(SourceFailure::Budget);
            }
        }
        files.sort();
        let mut rows = Vec::new();
        for file in files {
            let bytes = kyubi_fs::read_bounded(&file, p.file_bytes).map_err(|e| {
                if e.kind() == std::io::ErrorKind::Other {
                    SourceFailure::Budget
                } else {
                    SourceFailure::Unreachable
                }
            })?;
            let name = file
                .file_name()
                .and_then(|s| s.to_str())
                .ok_or(SourceFailure::Configuration)?;
            let digest = kyubi_core::Hash32::from_bytes(Sha256::digest(&bytes).into()).to_string();
            let resource = format!("{name}\0{digest}");
            let after = cursors.stored(&resource)?;
            let mut reader = csv::ReaderBuilder::new()
                .delimiter(self.format.delimiter)
                .has_headers(false)
                .flexible(true)
                .from_reader(bytes.as_slice());
            let mut records = reader.records();
            let headers = if self.format.header == 0 {
                csv::StringRecord::from(self.format.columns.clone())
            } else {
                let mut header = None;
                for _ in 0..self.format.header {
                    header = Some(
                        records
                            .next()
                            .ok_or(SourceFailure::Configuration)?
                            .map_err(|_| SourceFailure::Configuration)?,
                    );
                }
                header.ok_or(SourceFailure::Configuration)?
            };
            if headers.is_empty()
                || headers.iter().any(str::is_empty)
                || headers
                    .iter()
                    .collect::<std::collections::BTreeSet<_>>()
                    .len()
                    != headers.len()
            {
                return Err(SourceFailure::Configuration);
            }
            let time_column = if self.timestamp.is_empty() {
                None
            } else {
                Some(
                    headers
                        .iter()
                        .position(|h| h == self.timestamp)
                        .ok_or(SourceFailure::Configuration)?,
                )
            };
            for record in records {
                let record = record.map_err(|_| SourceFailure::Configuration)?;
                if record.len() != headers.len() {
                    return Err(SourceFailure::Configuration);
                }
                let position = record.position().ok_or(SourceFailure::Configuration)?;
                let mut start =
                    usize::try_from(position.byte()).map_err(|_| SourceFailure::Budget)?;
                // csv can leave the LF half of CRLF at the previous record boundary.
                // Derive the physical start line from bytes, including skipped blank lines.
                while bytes
                    .get(start)
                    .is_some_and(|b| matches!(*b, b'\r' | b'\n'))
                {
                    start += 1;
                }
                let line = 1 + bytes[..start]
                    .iter()
                    .enumerate()
                    .filter(|(at, b)| {
                        **b == b'\n' || (**b == b'\r' && bytes.get(at + 1) != Some(&b'\n'))
                    })
                    .count() as u64;
                if line <= after {
                    continue;
                }
                let at = time_column
                    .map(|index| {
                        self.format
                            .timestamp(record.get(index).ok_or(SourceFailure::Configuration)?)
                    })
                    .transpose()?;
                let fields = headers
                    .iter()
                    .zip(record.iter())
                    .map(|(k, v)| (k.to_owned(), v.to_owned()))
                    .collect::<std::collections::BTreeMap<_, _>>();
                let payload=kyubi_process::encode_bounded(&serde_json::json!({"identity":{"file":name,"sha256":digest,"line":line},"fields":fields}),p.row_bytes.get()).map_err(|_|SourceFailure::Budget)?;
                rows.push(Observation {
                    resource: resource.clone(),
                    position: line,
                    sample: WireSample {
                        channel: selected.clone(),
                        payload,
                        source_time_ms: at,
                        quality: Some(kyubi_core::QualityClass::Good.code()),
                        status: None,
                    },
                });
                if rows.len() == limit.min(p.rows.get()) {
                    return Ok(rows);
                }
            }
        }
        Ok(rows)
    }
}
/// Serve the unchanged polling contract. No file is renamed, removed or acknowledged remotely.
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
    async fn source(folder: &std::path::Path) -> Csv {
        let mut s = DOCUMENTS.declaration().unwrap().initial_draft().unwrap();
        s.values
            .insert("folder".into(), folder.display().to_string());
        s.values
            .insert("timestamp_column".into(), "source_time_ms".into());
        Csv::connect(&s, &CredentialValues::new()).await.unwrap().0
    }
    #[tokio::test]
    async fn multiline_csv_replays_exact_file_and_physical_line_without_touching_input() {
        let dir = tempfile::tempdir().unwrap();
        let inbox = dir.path().join("inbox");
        std::fs::create_dir(&inbox).unwrap();
        let bytes = b"value,source_time_ms\r\n\"hello\nworld\",123\r\nsecond,456\r\n";
        std::fs::write(inbox.join("a.csv"), bytes).unwrap();
        let root = dir.path().join("private");
        let mut c = Cursors::open(root.clone(), "csv".into()).unwrap();
        let mut csv = source(&inbox).await;
        let channels = [DOCUMENTS.channel("rows")];
        let first = csv.poll(&c, &channels, 1).await.unwrap().remove(0);
        let value: serde_json::Value = serde_json::from_slice(&first.sample.payload).unwrap();
        assert_eq!(value["identity"]["line"], 2);
        assert_eq!(value["fields"]["value"], "hello\nworld");
        assert_eq!(first.sample.source_time_ms, Some(123));
        c.offered(first.resource.clone(), first.position).unwrap();
        drop(c);
        let mut c = Cursors::open(root, "csv".into()).unwrap();
        assert_eq!(
            csv.poll(&c, &channels, 1).await.unwrap()[0].sample.payload,
            first.sample.payload
        );
        c.offered(first.resource, first.position).unwrap();
        let token = c.token().unwrap();
        c.sealed_through(&token).unwrap();
        let next = csv.poll(&c, &channels, 1).await.unwrap().remove(0);
        let value: serde_json::Value = serde_json::from_slice(&next.sample.payload).unwrap();
        assert_eq!(value["identity"]["line"], 4);
        assert_eq!(next.sample.source_time_ms, Some(456));
        assert_eq!(std::fs::read(inbox.join("a.csv")).unwrap(), bytes);
    }
    #[tokio::test]
    async fn duplicate_headers_and_bad_time_are_explicit_failures() {
        for bytes in [
            "value,value,source_time_ms\n1,2,3\n",
            "value,source_time_ms\n1,wrong\n",
            "value,other\n1,2\n",
        ] {
            let dir = tempfile::tempdir().unwrap();
            let inbox = dir.path().join("inbox");
            std::fs::create_dir(&inbox).unwrap();
            std::fs::write(inbox.join("a.csv"), bytes).unwrap();
            let c = Cursors::open(dir.path().join("private"), "csv".into()).unwrap();
            let mut csv = source(&inbox).await;
            assert!(matches!(
                csv.poll(&c, &[DOCUMENTS.channel("rows")], 10).await,
                Err(SourceFailure::Configuration)
            ));
        }
    }
    #[tokio::test]
    async fn a_changed_published_version_is_not_mistaken_for_an_already_read_file() {
        let dir = tempfile::tempdir().unwrap();
        let inbox = dir.path().join("inbox");
        std::fs::create_dir(&inbox).unwrap();
        std::fs::write(inbox.join("a.csv"), "value,source_time_ms\none,1\n").unwrap();
        let mut c = Cursors::open(dir.path().join("private"), "csv".into()).unwrap();
        let mut csv = source(&inbox).await;
        let channels = [DOCUMENTS.channel("rows")];
        let old = csv.poll(&c, &channels, 1).await.unwrap().remove(0);
        c.offered(old.resource.clone(), old.position).unwrap();
        let token = c.token().unwrap();
        c.sealed_through(&token).unwrap();
        std::fs::write(inbox.join("a.csv"), "value,source_time_ms\ntwo,2\n").unwrap();
        let new = csv.poll(&c, &channels, 1).await.unwrap().remove(0);
        assert_ne!(new.resource, old.resource);
        assert_ne!(new.sample.payload, old.sample.payload);
    }
    #[tokio::test]
    async fn removed_inbox_is_a_failed_poll_not_an_empty_success() {
        let dir = tempfile::tempdir().unwrap();
        let inbox = dir.path().join("inbox");
        std::fs::create_dir(&inbox).unwrap();
        let mut csv = source(&inbox).await;
        let c = Cursors::open(dir.path().join("private"), "csv".into()).unwrap();
        std::fs::remove_dir(&inbox).unwrap();
        assert!(matches!(
            csv.poll(&c, &[DOCUMENTS.channel("rows")], 1).await,
            Err(SourceFailure::Unreachable)
        ));
    }
    #[tokio::test]
    async fn headerless_semicolon_and_rfc3339_are_selected_without_code_changes() {
        let d = tempfile::tempdir().unwrap();
        let inbox = d.path().join("inbox");
        std::fs::create_dir(&inbox).unwrap();
        std::fs::write(
            inbox.join("batch.dat"),
            "水;2023-11-14T22:13:20.123Z\nnext;2023-11-14T22:13:21.456Z\n",
        )
        .unwrap();
        let mut s = DOCUMENTS.declaration().unwrap().initial_draft().unwrap();
        for (k, v) in [
            ("folder", inbox.display().to_string()),
            ("extension", "dat".into()),
            ("delimiter", ";".into()),
            ("header_row", "0".into()),
            ("columns", r#"["reading","captured"]"#.into()),
            ("timestamp_column", "captured".into()),
            ("time_format", "rfc3339".into()),
        ] {
            s.values.insert(k.into(), v);
        }
        let (mut csv, _) = Csv::connect(&s, &CredentialValues::new()).await.unwrap();
        let c = Cursors::open(d.path().join("private"), "fixture".into()).unwrap();
        let rows = csv.poll(&c, &[DOCUMENTS.channel("rows")], 2).await.unwrap();
        assert_eq!(rows[0].position, 1);
        assert_eq!(rows[1].position, 2);
        assert_eq!(rows[0].sample.source_time_ms, Some(1700000000123));
        let body: serde_json::Value = serde_json::from_slice(&rows[0].sample.payload).unwrap();
        assert_eq!(body["fields"]["reading"], "水");
    }
    #[tokio::test]
    async fn header_record_and_naive_utc_format_are_data() {
        let d = tempfile::tempdir().unwrap();
        let inbox = d.path().join("inbox");
        std::fs::create_dir(&inbox).unwrap();
        std::fs::write(
            inbox.join("batch.txt"),
            "published by system\nname;clock\nvalue;14/11/2023 22:13:20\n",
        )
        .unwrap();
        let mut s = DOCUMENTS.declaration().unwrap().initial_draft().unwrap();
        for (k, v) in [
            ("folder", inbox.display().to_string()),
            ("extension", "txt".into()),
            ("delimiter", ";".into()),
            ("header_row", "2".into()),
            ("timestamp_column", "clock".into()),
            ("time_format", "%d/%m/%Y %H:%M:%S".into()),
        ] {
            s.values.insert(k.into(), v);
        }
        let (mut csv, _) = Csv::connect(&s, &CredentialValues::new()).await.unwrap();
        let c = Cursors::open(d.path().join("private"), "fixture".into()).unwrap();
        let rows = csv.poll(&c, &[DOCUMENTS.channel("rows")], 2).await.unwrap();
        assert_eq!(rows[0].position, 3);
        assert_eq!(rows[0].sample.source_time_ms, Some(1700000000000));
    }
}
