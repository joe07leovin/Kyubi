//! CSV file destination: one append-only file per log, one row per sealed record:
//! `sequence,log,key,kind,evidence` (evidence = the exact sealed bytes, base64).
//! A batch is appended in one write and flushed to disk before it counts as sent.
//! On open the file's last complete row tells what is already on disk, so a
//! replay never writes a row twice; a torn last row (crash mid-write) was never
//! confirmed and is cut off.
use async_trait::async_trait;
use base64::Engine as _;
use kyubi_core::{
    Envelope, LogId, Record, SeqId, adapter::*, adapter_sink::*, adapter_versions::*,
    connection_setup::*, credentials::CredentialValues,
};
use kyubi_sink_process::{Error, server::Backend};
use std::{
    io::{Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
};

/// Column header written at the top of every new file.
pub const HEADER: &str = "sequence,log,key,kind,evidence";

/// Package policy.
#[derive(serde::Deserialize)]
pub struct Policy {
    /// Package process worker threads.
    pub runtime_threads: std::num::NonZeroUsize,
    /// Package-owned protocol namespace.
    pub namespace: String,
    /// Longest row read back when resuming.
    pub max_row_bytes: std::num::NonZeroUsize,
}
/// Package policy data.
pub fn policy() -> Result<Policy, String> {
    toml::from_str(include_str!(
        "../../../connectors/native-csv-out/policy.toml"
    ))
    .map_err(|e| e.to_string())
}
/// Package-owned destination budgets.
pub fn delivery() -> Result<DeliveryPolicy, String> {
    toml::from_str(include_str!(
        "../../../connectors/native-csv-out/delivery.toml"
    ))
    .map_err(|e| e.to_string())
}
/// Served representation; a file announces no far-side version.
pub fn compatibility() -> Result<Compatibility, String> {
    toml::from_str(include_str!(
        "../../../connectors/native-csv-out/versions.toml"
    ))
    .map_err(|e| e.to_string())
}
/// Setup declaration with the served representation choices.
pub fn declaration() -> Result<SetupAdapter, String> {
    Ok(compatibility()?.setup(
        toml::from_str(include_str!(
            "../../../connectors/native-csv-out/setup.toml"
        ))
        .map_err(|e| e.to_string())?,
    ))
}
/// Standard sink manifest.
pub fn manifest(path: String, sha256: String, bytes: u64) -> Result<AdapterManifest, String> {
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
        toml::from_str(include_str!(
            "../../../connectors/native-csv-out/rating.toml"
        ))
        .map_err(|e| e.to_string())?,
        vec![],
        vec![policy()?.namespace],
        compatibility()?,
    )
}

/// Folder and file name prefix after validation.
fn location(settings: &SetupDraft) -> Result<(PathBuf, String), Error> {
    let directory = settings
        .values
        .get("directory")
        .map(PathBuf::from)
        .ok_or_else(|| Error::Detail("folder is required".into()))?;
    if !directory.is_absolute() {
        return Err(Error::Detail("folder must be an absolute path".into()));
    }
    let prefix = settings.values.get("prefix").cloned().unwrap_or_default();
    if !prefix
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
    {
        return Err(Error::Detail(
            "file name prefix may hold only letters, digits, dot, dash and underscore".into(),
        ));
    }
    Ok((directory, prefix))
}

/// File of one log: `<prefix><log>.csv`, other characters replaced by `_`. The
/// log column is checked on resume, so two logs can never share one file.
pub fn file_name(prefix: &str, log: &LogId) -> String {
    let log: String = log
        .to_string()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .collect();
    format!("{prefix}{log}.csv")
}

/// RFC 4180 field: quoted only when it holds a comma, quote or line break.
fn field(value: &str) -> String {
    if value.contains([',', '"', '\r', '\n']) {
        format!("\"{}\"", value.replace('"', "\"\""))
    } else {
        value.into()
    }
}

/// One row, LF-terminated.
pub fn row(log: &LogId, envelope: &Envelope) -> String {
    let key = match envelope.record() {
        Record::RawPayload(value) => value.channel.id().to_string(),
        Record::DataGap(gap) => gap.channel.to_string(),
        _ => log.to_string(),
    };
    format!(
        "{},{},{},{},{}\n",
        envelope.id().get(),
        field(&log.to_string()),
        field(&key),
        field(&format!("{:?}", envelope.record().kind())),
        base64::engine::general_purpose::STANDARD.encode(envelope.to_bytes()),
    )
}

/// Parse `sequence,log,...` of one complete row written by this package.
pub fn parse(line: &str) -> Option<(u64, String, Vec<u8>)> {
    let (sequence, rest) = line.split_once(',')?;
    let sequence = sequence.parse().ok()?;
    let (log, rest) = if let Some(quoted) = rest.strip_prefix('"') {
        let mut log = String::new();
        let mut chars = quoted.char_indices();
        let end = loop {
            let (index, c) = chars.next()?;
            if c == '"' {
                if quoted[index + 1..].starts_with('"') {
                    log.push('"');
                    chars.next();
                } else {
                    break index + 1;
                }
            } else {
                log.push(c);
            }
        };
        (log, quoted[end..].strip_prefix(',')?)
    } else {
        let (log, rest) = rest.split_once(',')?;
        (log.to_owned(), rest)
    };
    let evidence = rest.rsplit_once(',')?.1;
    let evidence = base64::engine::general_purpose::STANDARD
        .decode(evidence)
        .ok()?;
    Some((sequence, log, evidence))
}

/// Last sequence already on disk for `log`, cutting off a torn last row.
fn resume(path: &Path, log: &LogId, max_row: usize) -> Result<Option<u64>, Error> {
    let mut file = match std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(path)
    {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(Error::io(path, e)),
    };
    let length = file.metadata().map_err(|e| Error::io(path, e))?.len();
    let start = length.saturating_sub(max_row as u64 + 1);
    file.seek(SeekFrom::Start(start))
        .map_err(|e| Error::io(path, e))?;
    let mut tail = Vec::new();
    file.read_to_end(&mut tail)
        .map_err(|e| Error::io(path, e))?;
    if !tail.ends_with(b"\n") {
        // A row without its line end was never flushed whole and never confirmed.
        let keep = tail.iter().rposition(|b| *b == b'\n').map_or(0, |i| i + 1);
        file.set_len(start + keep as u64)
            .map_err(|e| Error::io(path, e))?;
        file.sync_all().map_err(|e| Error::io(path, e))?;
        tail.truncate(keep);
    }
    let text = String::from_utf8(tail)
        .map_err(|_| Error::Detail(format!("{} is not a text file", path.display())))?;
    let Some(last) = text.lines().last() else {
        return Ok(None);
    };
    if last == HEADER {
        return Ok(None);
    }
    let (sequence, owner, _) = parse(last).ok_or_else(|| {
        Error::Detail(format!(
            "{} does not end with a row this package wrote",
            path.display()
        ))
    })?;
    if owner != log.to_string() {
        return Err(Error::Detail(format!(
            "{} belongs to log {owner}, not {log}",
            path.display()
        )));
    }
    Ok(Some(sequence))
}

/// One destination session.
#[derive(Default)]
pub struct Native {
    file: Option<PathBuf>,
    log: Option<LogId>,
    written: Option<u64>,
}

#[async_trait]
impl Backend for Native {
    async fn validate(&mut self, settings: SetupDraft) -> Result<(), Error> {
        declaration()
            .map_err(Error::Detail)?
            .validate_draft_details(&settings)
            .map_err(Error::Detail)?;
        compatibility()
            .map_err(Error::Detail)?
            .check_selection(&settings)
            .map_err(Error::Detail)?;
        location(&settings).map(|_| ())
    }
    async fn open(
        &mut self,
        log: LogId,
        settings: SetupDraft,
        _: Vec<MappingRow>,
        credentials: CredentialValues,
    ) -> Result<(), Error> {
        if !credentials.is_empty() {
            return Err(Error::Protocol);
        }
        self.validate(settings.clone()).await?;
        let (directory, prefix) = location(&settings)?;
        if !directory.is_dir() {
            return Err(Error::Detail(format!(
                "folder {} does not exist",
                directory.display()
            )));
        }
        let path = directory.join(file_name(&prefix, &log));
        let max_row = policy().map_err(Error::Detail)?.max_row_bytes.get();
        self.written = resume(&path, &log, max_row)?;
        self.file = Some(path);
        self.log = Some(log);
        Ok(())
    }
    async fn deliver(&mut self, envelopes: Vec<Envelope>) -> Result<SeqId, Error> {
        let through = envelopes.last().ok_or(Error::Protocol)?.id();
        let path = self.file.clone().ok_or(Error::Protocol)?;
        let log = self.log.clone().ok_or(Error::Protocol)?;
        let mut rows = String::new();
        for envelope in &envelopes {
            // Rows already on disk were flushed: they are confirmed, not rewritten.
            if self
                .written
                .is_none_or(|written| envelope.id().get() > written)
            {
                rows.push_str(&row(&log, envelope));
            }
        }
        if rows.is_empty() {
            return Ok(through);
        }
        let parent = path.parent().ok_or(Error::Protocol)?;
        if !parent.is_dir() {
            return Err(Error::Detail(format!(
                "folder {} is not available",
                parent.display()
            )));
        }
        let created = !path.exists();
        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .map_err(|e| Error::io(&path, e))?;
        if created {
            rows.insert_str(0, &format!("{HEADER}\n"));
        }
        file.write_all(rows.as_bytes())
            .map_err(|e| Error::io(&path, e))?;
        file.sync_data().map_err(|e| Error::io(&path, e))?;
        if created {
            kyubi_fs::sync_dir(parent).map_err(|e| Error::io(parent, e))?;
        }
        self.written = Some(through.get());
        Ok(through)
    }
    async fn close(&mut self) -> Result<(), Error> {
        self.file = None;
        self.log = None;
        self.written = None;
        Ok(())
    }
}

/// Independent reader for tests and smoke: follows every `*.csv` file in
/// `directory` and writes one receipt line per complete row it reads.
pub async fn simulate(directory: PathBuf, receipts: PathBuf) -> Result<(), String> {
    std::fs::create_dir_all(&directory).map_err(|e| e.to_string())?;
    let mut offsets: std::collections::BTreeMap<PathBuf, u64> = Default::default();
    let mut out = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&receipts)
        .map_err(|e| e.to_string())?;
    loop {
        let mut files: Vec<PathBuf> = std::fs::read_dir(&directory)
            .map_err(|e| e.to_string())?
            .filter_map(|entry| entry.ok().map(|entry| entry.path()))
            .filter(|path| path.extension().is_some_and(|e| e == "csv"))
            .collect();
        files.sort();
        for path in files {
            let offset = offsets.entry(path.clone()).or_default();
            let Ok(mut file) = std::fs::File::open(&path) else {
                continue;
            };
            if file.seek(SeekFrom::Start(*offset)).is_err() {
                continue;
            }
            let mut bytes = Vec::new();
            if file.read_to_end(&mut bytes).is_err() {
                continue;
            }
            let complete = bytes.iter().rposition(|b| *b == b'\n').map_or(0, |i| i + 1);
            let text = String::from_utf8_lossy(&bytes[..complete]);
            for line in text.lines().filter(|line| *line != HEADER) {
                let (sequence, _, evidence) =
                    parse(line).ok_or_else(|| format!("unreadable row in {}", path.display()))?;
                writeln!(
                    out,
                    "{}",
                    serde_json::json!({"sequence": sequence, "evidence": evidence})
                )
                .map_err(|e| e.to_string())?;
            }
            out.sync_all().map_err(|e| e.to_string())?;
            *offset += complete as u64;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
}

/// Package process: the host session, or `--simulate <folder> <receipts>`.
pub async fn run(args: &[String]) -> Result<(), String> {
    if args.first().is_some_and(|arg| arg == "--simulate") {
        let directory = PathBuf::from(args.get(1).ok_or("Missing folder")?);
        let receipts = PathBuf::from(args.get(2).ok_or("Missing receipts path")?);
        std::fs::create_dir_all(&directory).map_err(|e| e.to_string())?;
        println!("READY {}", directory.display());
        return simulate(directory, receipts).await;
    }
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
