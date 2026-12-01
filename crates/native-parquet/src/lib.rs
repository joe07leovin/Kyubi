//! Native Parquet archive package: every sealed record written as the CLR writer's typed rows
//! under the output's `format`, one Parquet file series per table the profile names, beside the
//! archive's own `_ledger` (what became of each position) and `_raw` (each envelope as sealed)
//! (docs/designs/parquet-archive-clr.md).
type BoxError = Box<dyn std::error::Error + Send + Sync>;
type Result<T, E = BoxError> = std::result::Result<T, E>;
#[derive(Debug, thiserror::Error)]
#[error("{0}")]
struct Invalid(&'static str);
macro_rules! ensure {
    ($condition:expr, $reason:literal $(,)?) => {
        if !$condition {
            return Err($crate::Invalid($reason).into());
        }
    };
}
mod archive;
mod hold;
mod manifest;
mod removal;
mod storage;
mod table;
#[cfg(test)]
mod tests;
mod v1;

use archive::Archive;
use async_trait::async_trait;
use kyubi_adapter_contract::{
    adapter::*, adapter_sink::*, adapter_versions::*, connection_setup::*,
};
use kyubi_core::{Envelope, LogId, SeqId};
use kyubi_credentials::CredentialValues;
use kyubi_sink_process::{Error, server::Backend};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::num::NonZeroUsize;

/// The archive's own tables: what became of each position, and each envelope as sealed.
const LEDGER: &str = "_ledger";
const RAW: &str = "_raw";

fn digest(bytes: &[u8]) -> String {
    kyubi_core::Hash32::from_bytes(Sha256::digest(bytes).into()).to_string()
}

/// Package-owned resource bounds (`connectors/native-parquet/policy.toml`).
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Policy {
    pub runtime_threads: NonZeroUsize,
    namespace: String,
    credential_value_bytes: NonZeroUsize,
    max_rows: usize,
    max_file_bytes: usize,
    min_file_bytes: usize,
    raw_chunk_bytes: usize,
    max_manifest_bytes: usize,
    max_chapter_bytes: usize,
    max_window_ms: i64,
    chapter_positions: u64,
    max_replay_chapters: usize,
    orphan_scan_s: u64,
    max_list_pages: usize,
    list_page_keys: usize,
    list_page_bytes: usize,
    max_walk_depth: usize,
    max_walk_entries: u64,
    named_filter_bytes: usize,
    sweep_chapters: usize,
    max_ledger_rows: usize,
    max_table_bytes: usize,
    max_why_bytes: usize,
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
    let p: Policy = document!("policy.toml")?;
    if p.max_rows == 0
        || p.chapter_positions == 0
        || p.max_list_pages == 0
        || p.list_page_keys == 0
        || p.max_walk_depth == 0
        || p.max_walk_entries == 0
        || p.named_filter_bytes == 0
        || p.sweep_chapters == 0
        || p.raw_chunk_bytes == 0
        || p.raw_chunk_bytes.saturating_mul(2) > p.min_file_bytes
        || p.min_file_bytes > p.max_file_bytes
    {
        return Err("the package's policy bounds do not hold together".into());
    }
    Ok(p)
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
        kyubi_sink_process::package::enable_hold(&mut manifest)?;
        Ok(manifest)
    })
}

/// The output's writer: the write profile its `format` setting names among the ones this
/// package takes (`formats.toml`, data). Rows need no addressing: a row names its own table.
///
/// # Errors
/// The format is not one this package serves, or does not load.
pub fn writer(settings: &SetupDraft) -> Result<kyubi_clr::writer::Writer, String> {
    kyubi_clr::writer::Writer::selected(
        settings.values.get(FORMAT).map(String::as_str),
        &kyubi_sink_process::data::text(
            "formats.toml",
            include_str!("../../../connectors/native-parquet/formats.toml"),
        )?,
        &compatibility()?.formats(),
    )
}

/// The Parquet part of each table this output writes for `envelopes` of `log` under `format`
/// (none: the first it serves), keyed by table: the same encoder a folder and a bucket write,
/// so the agreement test reads exactly what lands.
///
/// # Errors
/// The format is not served, or the rows do not encode.
pub fn files(
    log: &LogId,
    envelopes: &[Envelope],
    format: Option<&str>,
    contract: Option<&str>,
) -> Result<std::collections::BTreeMap<String, Vec<u8>>> {
    let mut settings = declaration()?.initial_draft()?;
    if let Some(f) = format {
        settings.values.insert(FORMAT.into(), f.into());
    }
    let mut writer = writer(&settings)?;
    writer.open(log.clone());
    writer.contract(contract);
    let archive = Archive::new(
        Box::new(storage::Folder::new(std::path::PathBuf::new())),
        writer,
        archive::Config {
            log: log.to_string(),
            genesis: log.genesis().to_string(),
            window_ms: 1,
            file_bytes: policy()?.max_file_bytes,
            evidence: None,
        },
        policy()?,
        Box::new(hold::Signers::parse("")?),
        Box::new(archive::SystemClock),
    )?;
    let batch = archive.writer.rows(envelopes)?;
    let mut tables: std::collections::BTreeMap<String, Vec<&kyubi_clr::output::TypedRow>> =
        std::collections::BTreeMap::new();
    for (_, row) in &batch.items {
        tables.entry(row.table().to_owned()).or_default().push(row);
    }
    tables
        .into_iter()
        .map(|(table, rows)| {
            let (batch, kv) = archive.encoding.data_batch(&table, &rows, &archive.types)?;
            Ok((table, archive.encoding.write(&batch, kv)?))
        })
        .collect()
}

/// `position:hash` of the evidence record a setup cites for an archive that starts mid-log.
fn evidence(text: &str) -> Result<Option<manifest::Evidence>> {
    if text.is_empty() {
        return Ok(None);
    }
    let (position, hash) = text
        .split_once(':')
        .ok_or("Cite the evidence record as position:hash")?;
    manifest::hex32(hash).map_err(|_| "Cite the evidence record's hash as 64 lowercase hex")?;
    Ok(Some(manifest::Evidence {
        position: position
            .parse()
            .map_err(|_| "Cite the evidence record's position as a number")?,
        hash: hash.to_owned(),
    }))
}

fn configure(
    settings: &SetupDraft,
    log: &LogId,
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
            && (policy.min_file_bytes..=policy.max_file_bytes).contains(&file_bytes),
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
    let mut writer = writer(settings)?;
    writer.open(log.clone());
    let text = |k: &str| v.get(k).map(String::as_str).unwrap_or_default();
    Archive::new(
        storage::open(
            &v["destination"],
            &v["region"],
            &v["endpoint"],
            &log.to_string(),
            credentials,
            std::time::Duration::from_millis(delivery()?.ack_timeout_ms.get()),
        )?,
        writer,
        archive::Config {
            log: log.to_string(),
            genesis: log.genesis().to_string(),
            window_ms,
            file_bytes,
            evidence: evidence(text("start_evidence"))?,
        },
        policy,
        Box::new(hold::Signers::parse(text("removal_signers"))?),
        Box::new(archive::SystemClock),
    )
}

fn failure(e: BoxError) -> Error {
    match e.downcast::<Error>() {
        Ok(error) => *error,
        Err(other) => Error::Detail(other.to_string()),
    }
}

#[derive(Default)]
struct Native {
    archive: Option<Archive>,
    lines: Vec<MappedLine>,
}
#[async_trait]
impl Backend for Native {
    async fn validate(&mut self, settings: SetupDraft) -> Result<(), Error> {
        let log = LogId::raw(
            kyubi_core::EdgeId::new("validation").map_err(|e| Error::Detail(e.to_string()))?,
        );
        configure(&settings, &log, None)
            .map(drop)
            .map_err(|e| Error::Detail(e.to_string()))
    }
    /// Opens only an archive it can write: the folder or bucket answers (a bucket honours
    /// conditional writes; a folder takes this output's longest path), and a removal's hold
    /// keeps it held, with who started the removal.
    async fn open(
        &mut self,
        log: LogId,
        settings: SetupDraft,
        _: Vec<MappingRow>,
        credentials: CredentialValues,
    ) -> Result<(), Error> {
        let archive = configure(&settings, &log, Some(&credentials))
            .map_err(|e| Error::Detail(e.to_string()))?;
        archive
            .store
            .reachable(&archive.longest())
            .await
            .map_err(|e| Error::Detail(e.to_string()))?;
        if let Some((_, m)) = archive.manifest().await.map_err(failure)?
            && let Some(hold) = &m.hold
        {
            return Err(failure(archive.held(hold)));
        }
        self.archive = Some(archive);
        Ok(())
    }
    /// Every record in the batch has its ledger row and raw copy; written records their row.
    /// The first record refused (by the format, or a row over the file size) ends the batch:
    /// the records before it are committed and it is reported refused, for the host to set
    /// aside; a replay of it is refused again from the ledger.
    async fn deliver(&mut self, rows: Vec<Envelope>) -> Result<SeqId, Error> {
        self.archive
            .as_mut()
            .ok_or(Error::Protocol)?
            .deliver(&rows)
            .await
            .map_err(failure)
    }
    fn lines(&mut self, lines: Vec<MappedLine>) {
        self.lines = lines;
    }
    fn contract(&mut self, contract: Option<String>) {
        if let Some(a) = self.archive.as_mut() {
            a.writer.contract(contract.as_deref());
        }
    }
    fn resume(&mut self, in_force: Envelope) {
        if let Some(a) = self.archive.as_mut() {
            a.writer.resume(&in_force);
        }
    }
    /// (a) The folder or bucket is there and may be written. (b) The mapped lines whose field
    /// the format writes for a reading (`Writer::answered`): the files are this output's own,
    /// so each is answered as unchecked.
    async fn describe(&mut self, only: Vec<String>) -> Result<Vec<DescribedField>, Error> {
        let archive = self.archive.as_ref().ok_or(Error::Protocol)?;
        archive
            .store
            .reachable(&archive.longest())
            .await
            .map_err(|e| Error::Detail(e.to_string()))?;
        let lines: Vec<MappedLine> = asked(&self.lines, &only).cloned().collect();
        Ok(archive
            .writer
            .answered(&lines)
            .into_iter()
            .map(|l| DescribedField::self_made(l.field.clone()))
            .collect())
    }
    async fn close(&mut self) -> Result<(), Error> {
        self.archive = None;
        Ok(())
    }
}

/// A removal of a bucket archive's unused files, signed by one of the setup's removal signers
/// over [`removal_bytes`]: while it runs every writer to the archive is held.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignedRemoval {
    pub removal: String,
    pub signed_by: String,
    /// Ed25519 signature, hex.
    pub signature: String,
    /// When it was signed (ms since the epoch).
    pub at: i64,
    /// Whether small parts are merged under the same hold.
    pub merge: bool,
}

impl SignedRemoval {
    fn hold(&self) -> manifest::Hold {
        manifest::Hold {
            removal: self.removal.clone(),
            signed_by: self.signed_by.clone(),
            signature: self.signature.clone(),
            at: self.at,
            merge: self.merge,
        }
    }
}

/// What a removal did: parts deleted, names under `v2/` it left (not part files), parts merged
/// away, and whether the listing stopped at its page bound (run it again for the rest).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemovalDone {
    pub deleted: u64,
    pub left: Vec<String>,
    pub merged: u64,
    pub more: bool,
}

/// The bytes a removal's signature covers, for `log`.
pub fn removal_bytes(log: &LogId, removal: &SignedRemoval) -> Vec<u8> {
    hold::signed_bytes(&log.to_string(), &removal.hold())
}

/// Run a signed removal on the bucket archive of `log` under `settings`: hold every writer,
/// delete only what nothing names (and merge, when asked), resume. Killed part way, the hold
/// stays (writers stay held) until the same removal is run again.
///
/// # Errors
/// The setup does not open, the archive is a folder, the signature does not verify, another
/// removal holds it, or the manifest changed under the hold (said in words).
pub async fn remove_unused(
    settings: &SetupDraft,
    log: &LogId,
    credentials: &CredentialValues,
    removal: &SignedRemoval,
) -> Result<RemovalDone, String> {
    let archive = configure(settings, log, Some(credentials)).map_err(|e| e.to_string())?;
    let done = archive
        .removal(&removal.hold())
        .await
        .map_err(|e| e.to_string())?;
    Ok(RemovalDone {
        deleted: done.deleted,
        left: done.left,
        merged: done.merged,
        more: done.more,
    })
}

/// The unused files the last scan found (count, bytes, oldest last-modified in ms) and the
/// files its filter kept that it could not tell from named parts: what the output's screen and
/// gauges show.
///
/// # Errors
/// The setup does not open, or the manifest does not read.
pub async fn unused_files(
    settings: &SetupDraft,
    log: &LogId,
    credentials: &CredentialValues,
) -> Result<(u64, u64, Option<i64>, u64), String> {
    let archive = configure(settings, log, Some(credentials)).map_err(|e| e.to_string())?;
    let found = archive.manifest().await.map_err(|e| e.to_string())?;
    Ok(found.map_or((0, 0, None, 0), |(_, m)| {
        (
            m.orphans.count,
            m.orphans.bytes,
            m.orphans.oldest_ms,
            m.orphans.kept_unknown,
        )
    }))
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
