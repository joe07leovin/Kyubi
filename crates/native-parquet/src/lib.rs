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
    kyubi_sink_process::package::manifest(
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
    )
    .and_then(|mut manifest| {
        // It answers "describe yourself" for its contract check: the folder or bucket must be
        // there and writable; the files are its own, so their columns are shown unchecked.
        kyubi_sink_process::package::enable_describe(&mut manifest)?;
        Ok(manifest)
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

/// The one Parquet file this output writes for `rows` of `log` under `lines` (the signed
/// mapping lines as the `mapping_lines` setting holds them, or `shipped`): the same encoder a
/// folder and a bucket destination write, so the agreement test reads exactly what lands.
///
/// # Errors
/// The lines are refused, or the rows do not encode.
pub fn file(log: &str, rows: &[kyubi_core::Envelope], lines: &str) -> Result<Vec<u8>> {
    part::encode(log, None, rows, &layout(lines)?, rows.len())
}

fn layout(lines: &str) -> Result<Layout> {
    Ok(mapped_layout(lines)?.0)
}

/// The layout written under `lines`, and what it really writes: each central part with the
/// column name that holds it (the default, or the one a line gave it).
fn mapped_layout(lines: &str) -> Result<(Layout, std::collections::BTreeSet<(String, String)>)> {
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
    let written = bindings
        .iter()
        .filter_map(|(part, slot)| Some(((*part).to_owned(), layout.columns.get(slot)?.clone())))
        .collect();
    Ok((layout, written))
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
    let (layout, written) = mapped_layout(&v["mapping_lines"])?;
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
        layout,
        written,
        policy,
    })
}

#[derive(Default)]
struct Native(Option<Archive>, Vec<MappedLine>);
#[async_trait]
impl Backend for Native {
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
    fn lines(&mut self, lines: Vec<MappedLine>) {
        self.1 = lines;
    }
    /// (a) The folder or bucket is there and may be written: a folder is proved by writing and
    /// removing a probe file in it (`Destination::reachable`), a bucket by HEAD. (b) Every mapped field of the
    /// asked containers, and each outside any container: the files are this output's own, so
    /// each is answered as unchecked (a declared catalog schema is not read yet).
    async fn describe(&mut self, only: Vec<String>) -> Result<Vec<DescribedField>, Error> {
        self.0
            .as_ref()
            .ok_or(Error::Protocol)?
            .destination
            .reachable()
            .await
            .map_err(|e| Error::Detail(e.to_string()))?;
        // It writes from the mapping lines its setup signed, not the contract's lines: only a
        // line its columns really carry is answered; another is left unanswered (gone).
        let written = &self.0.as_ref().ok_or(Error::Protocol)?.written;
        Ok(asked(&self.1, &only)
            .filter(|l| written.contains(&(l.part.clone(), l.field.clone())))
            .map(|l| DescribedField::self_made(l.field.clone()))
            .collect())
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
