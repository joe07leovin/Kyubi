//! Native Parquet archive package.
type Result<T, E = Box<dyn std::error::Error + Send + Sync>> = std::result::Result<T, E>;
#[derive(Debug, thiserror::Error)]
#[error("{0}")]
struct Invalid(&'static str);
macro_rules! ensure {
    ($condition:expr, $reason:literal $(,)?) => {
        if !$condition {
            return Err(Invalid($reason).into());
        }
    };
}
mod archive;
mod part;
mod storage;
#[cfg(test)]
mod tests;

use archive::Archive;
use async_trait::async_trait;
use kyubi_adapter_contract::{
    adapter::*, adapter_sink::*, adapter_versions::*, connection_setup::*,
};
use kyubi_core::{Envelope, LogId, SeqId};
use kyubi_credentials::CredentialValues;
use kyubi_presentation::arrow::Layout;
use kyubi_sink_process::{Error, server::Backend};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::num::NonZeroUsize;
use storage::Destination;

fn digest(bytes: &[u8]) -> String {
    kyubi_core::Hash32::from_bytes(Sha256::digest(bytes).into()).to_string()
}

/// Package-owned resource bounds.
#[derive(Deserialize)]
pub struct Policy {
    /// Package worker thread count.
    pub runtime_threads: NonZeroUsize,
    namespace: String,
    credential_value_bytes: NonZeroUsize,
    max_rows: usize,
    max_file_bytes: usize,
    max_manifest_bytes: usize,
    max_window_ms: i64,
}
macro_rules! document {
    ($file:literal) => {
        kyubi_sink_process::data::toml(
            $file,
            include_str!(concat!("../../../connectors/native-parquet/", $file)),
        )
        .map_err(|e| e.to_string())
    };
}
/// Reviewed package limits.
pub fn policy() -> Result<Policy, String> {
    document!("policy.toml")
}
fn delivery() -> Result<DeliveryPolicy, String> {
    document!("delivery.toml")
}
fn compatibility() -> Result<Compatibility, String> {
    document!("versions.toml")
}
fn declaration() -> Result<SetupAdapter, String> {
    Ok(compatibility()?.setup(document!("setup.toml")?))
}
/// Inventory declaration for the signed setup and package protocol.
pub fn manifest(path: String, sha256: String, bytes: u64) -> Result<AdapterManifest, String> {
    let credential_limit = policy()?.credential_value_bytes;
    let mut manifest = kyubi_sink_process::package::manifest(
        kyubi_sink_process::package::NativeArtifact {
            file: PackageFile {
                path,
                sha256,
                bytes,
            },
            version: env!("CARGO_PKG_VERSION").into(),
        },
        declaration()?,
        delivery()?,
        document!("rating.toml")?,
        [
            ("access_key", kyubi_credentials::CredentialPurpose::Username),
            ("secret_key", kyubi_credentials::CredentialPurpose::Password),
        ]
        .into_iter()
        .map(
            |(field, purpose)| kyubi_credentials::CredentialDeclaration {
                field: field.into(),
                purpose,
                value_max_bytes: credential_limit,
            },
        )
        .collect(),
        vec![policy()?.namespace],
        compatibility()?,
    )?;
    kyubi_sink_process::package::enable_query_roles(&mut manifest)?;
    Ok(manifest)
}

/// What a generated screen reads from this archive (docs/designs/output-map-gate.md, "Screens
/// from every output"), from the same settings and layout the archive writes with: where the
/// files are (`location`: a folder or `s3://bucket/prefix`, one answer for both), the readings
/// log's own directory under it, the manifest that lists every file, the file name pattern, the
/// window each file covers, and `column_<slot>` for every column. No credential field and no
/// other setting is passed through.
fn screen_answer(
    settings: &SetupDraft,
    edge: Option<&str>,
) -> Result<kyubi_adapter_contract::adapter_sink::ScreenAnswer> {
    declaration()?.validate_draft_details(settings)?;
    let v = &settings.values;
    let edge = kyubi_core::EdgeId::new(edge.ok_or("No collector identity for this output")?)
        .map_err(|_| Invalid("Invalid collector identity"))?;
    let log = kyubi_core::LogId::raw(edge).to_string();
    let layout = layout(&v["mapping_lines"])?;
    let mut names = std::collections::BTreeMap::from([
        ("location".to_owned(), v["destination"].clone()),
        ("directory".to_owned(), digest(log.as_bytes())),
        ("manifest".to_owned(), "manifest.json".to_owned()),
        ("file_pattern".to_owned(), "{sha256}.parquet".to_owned()),
        ("window_ms".to_owned(), v["window_ms"].clone()),
    ]);
    if v["destination"].starts_with("s3://") {
        names.insert("endpoint".to_owned(), v["endpoint"].clone());
        names.insert("region".to_owned(), v["region"].clone());
    }
    names.extend(
        layout
            .columns
            .iter()
            .map(|(slot, column)| (format!("column_{slot}"), column.clone())),
    );
    Ok(kyubi_adapter_contract::adapter_sink::ScreenAnswer {
        names,
        ..Default::default()
    })
}

#[derive(Deserialize)]
struct Edge {
    field: Vec<EdgeField>,
}
#[derive(Deserialize)]
struct EdgeField {
    name: String,
    from: Option<String>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Line {
    #[serde(default, rename = "by")]
    _by: Option<String>,
    part: String,
    field: String,
}

fn layout(lines: &str) -> Result<Layout> {
    let edge: Edge = toml::from_str(include_str!("../../../context/edge/parquet-readings.toml"))?;
    let mut layout = Layout::default();
    let bindings: std::collections::BTreeMap<_, _> = edge
        .field
        .iter()
        .filter_map(|f| Some((f.from.as_deref()?, f.name.as_str())))
        .map(|(part, name)| {
            let slot = layout
                .columns
                .iter()
                .find(|(_, field)| field.as_str() == name)
                .ok_or("Unknown default output column")?
                .0
                .clone();
            Ok((part, slot))
        })
        .collect::<Result<_>>()?;
    if lines != "shipped" {
        let overrides: Vec<Line> = serde_json::from_str(lines)?;
        ensure!(
            overrides.len() <= layout.columns.len(),
            "Too many output mapping lines"
        );
        let mut seen = std::collections::BTreeSet::new();
        for line in overrides {
            ensure!(
                seen.insert(line.part.clone()) && line.field.len() <= 128,
                "Invalid output mapping line"
            );
            *layout
                .columns
                .get_mut(
                    bindings
                        .get(line.part.as_str())
                        .ok_or("Unknown central mapping part")?,
                )
                .ok_or("Unknown output mapping part")? = line.field;
        }
    }
    layout.validate()?;
    Ok(layout)
}

fn configure(
    settings: &SetupDraft,
    log: &str,
    credentials: Option<&CredentialValues>,
) -> Result<Archive> {
    declaration()?.validate_draft_details(settings)?;
    compatibility()?.check_selection(settings)?;
    let v = &settings.values;
    ensure!(
        v["plaintext"] == "approved",
        "Signed setup must authorize readable Parquet outside Kyubi at-rest encryption"
    );
    let policy = policy()?;
    let window_ms: i64 = v["window_ms"].parse()?;
    let file_bytes: usize = v["file_bytes"].parse()?;
    ensure!(
        (1..=policy.max_window_ms).contains(&window_ms)
            && (1..=policy.max_file_bytes).contains(&file_bytes),
        "Window or file size outside package bounds"
    );
    let references = !v["access_key"].is_empty();
    ensure!(
        references != v["secret_key"].is_empty()
            && references == v["destination"].starts_with("s3://"),
        "Choose both S3 credential references for a bucket"
    );
    if let Some(values) = credentials {
        ensure!(
            values.len() == if references { 2 } else { 0 }
                && (!references
                    || (values.contains_key("access_key") && values.contains_key("secret_key"))),
            "Missing or unexpected S3 credentials"
        );
    }
    Ok(Archive {
        destination: Destination::new(
            &v["destination"],
            &v["region"],
            &v["endpoint"],
            log,
            credentials,
            std::time::Duration::from_millis(delivery()?.ack_timeout_ms.get()),
        )?,
        log: log.into(),
        file_bytes,
        window_ms,
        layout: layout(&v["mapping_lines"])?,
        policy,
    })
}

#[derive(Default)]
struct Native(Option<Archive>);
#[async_trait]
impl Backend for Native {
    fn query_roles(
        &self,
        settings: &SetupDraft,
        _lines: &[kyubi_adapter_contract::adapter_sink::MappedLine],
        _signals: &[kyubi_adapter_contract::adapter_sink::SignalIdentity],
        _mappings: &[MappingRow],
    ) -> Result<kyubi_adapter_contract::adapter_sink::ScreenAnswer, Error> {
        // Every reading is a row of the same files: the names are roles, never per point.
        let edge = std::env::var(kyubi_adapter_contract::adapter_source::COLLECTOR_ID_ENV).ok();
        screen_answer(settings, edge.as_deref()).map_err(|e| Error::Detail(e.to_string()))
    }
    async fn validate(&mut self, settings: SetupDraft) -> Result<(), Error> {
        configure(&settings, "validation", None)
            .map(drop)
            .map_err(|e| Error::Detail(e.to_string()))
    }
    async fn open(
        &mut self,
        log: LogId,
        settings: SetupDraft,
        _: Vec<MappingRow>,
        credentials: CredentialValues,
    ) -> Result<(), Error> {
        self.0 = Some(
            configure(&settings, &log.to_string(), Some(&credentials))
                .map_err(|e| Error::Detail(e.to_string()))?,
        );
        Ok(())
    }
    async fn deliver(&mut self, rows: Vec<Envelope>) -> Result<SeqId, Error> {
        let through = rows.last().ok_or(Error::Protocol)?.id();
        self.0
            .as_ref()
            .ok_or(Error::Protocol)?
            .deliver(&rows)
            .await
            .map_err(|e| match e.downcast::<Error>() {
                Ok(refusal) => *refusal,
                Err(other) => Error::Detail(other.to_string()),
            })?;
        Ok(through)
    }
    async fn close(&mut self) -> Result<(), Error> {
        self.0 = None;
        Ok(())
    }
}

/// Serve the standard sink process protocol over stdin/stdout.
pub async fn run(args: Vec<String>) -> Result<(), String> {
    if !args.is_empty() {
        return Err("Unexpected package arguments".into());
    }
    kyubi_sink_process::server::serve(
        tokio::io::stdin(),
        tokio::io::stdout(),
        &mut Native::default(),
        delivery()?,
    )
    .await
    .map_err(|e| e.to_string())
}
