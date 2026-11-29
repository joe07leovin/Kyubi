//! `kyubi read` and `kyubi verify`: a read-only view of the log (ADR 0003).
//!
//! The log is opened without its writer's lock and nothing is repaired or written: a detached
//! [`WalReader`] serves only what is durable. Names come from the stored mapping when there is one
//! (the resolved context path and the unit); a tag without a mapping shows the PLC's own name.

use std::collections::{HashMap, VecDeque};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context as _, anyhow};
use kyubi_context::mapping_rules::{MappingStatus, RawMappingRow};
use kyubi_core::{
    Alarm, AlarmSink, ChannelId, DataGap, Envelope, GapCause, PayloadEncoding, QualityClass,
    Record, SeqId, SourceChannel, TimestampMs,
};
use kyubi_history_contract::RecoveryOutcome;

use kyubi_wal::names::MANIFEST_FILE;
use kyubi_wal::{LogMode, Manifest, OpenError, WalConfig, WalReader, open_read_only};

use crate::channels::{Channels, DEFAULT_LOG_DIR};
use crate::engine_ports::{Report, Tone};
use kyubi_adapter_contract::configuration::InspectionPolicy;

/// A reader never raises alarms: damage is returned to the caller, who prints it.
pub struct NoAlarms;

impl AlarmSink for NoAlarms {
    fn raise(&self, _: Alarm) {}
}

/// What to show.
#[derive(Debug, Clone, Default)]
pub struct Selection {
    /// Only the last this many of the records that match.
    pub last: Option<usize>,
    /// Only records from this point on.
    pub since: Option<Since>,
    /// Only records whose name contains this, any case.
    pub tag: Option<String>,
    /// Only gap records.
    pub gaps: bool,
}

/// Where `read --since` starts: a length of time ago, or a record.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Since {
    /// Records stored this long ago or later.
    Age(std::time::Duration),
    /// This record and the ones after it.
    Record(kyubi_core::SeqId),
}

impl std::str::FromStr for Since {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, String> {
        let text = text.trim();
        let wrong = || {
            format!(
                "`{text}` is not a length of time like 30s, 10m, 2h or 1d, nor a record number like 1200"
            )
        };
        if let Ok(number) = text.parse::<u64>() {
            return kyubi_core::SeqId::new(number)
                .map(Self::Record)
                .map_err(|_| "record numbers start at 1".to_owned());
        }
        let split = text.char_indices().next_back().map_or(0, |(at, _)| at);
        let (digits, unit) = text.split_at(split);
        let seconds = match unit {
            "s" => 1,
            "m" => 60,
            "h" => 3_600,
            "d" => 86_400,
            _ => return Err(wrong()),
        };
        let count: u64 = digits.parse().map_err(|_| wrong())?;
        count
            .checked_mul(seconds)
            .map(|s| Self::Age(std::time::Duration::from_secs(s)))
            .ok_or_else(wrong)
    }
}
/// The log's folder: `--log` if given, else `[edge] log_dir` of the configuration, else
/// `data/raw`. A configuration that cannot be read is not an error here; `read` says so itself.
pub fn log_dir(config: &Path, given: Option<&Path>) -> PathBuf {
    match given {
        Some(dir) => dir.to_owned(),
        None => Channels::load(config).map_or_else(
            |_| PathBuf::from(DEFAULT_LOG_DIR),
            |channels| channels.log_dir(),
        ),
    }
}

/// `verify` with its output given.
pub fn verify_to(
    dir: &Path,
    out: &mut dyn Write,
    paint: &dyn Report,
    owners: &kyubi_core::KindOwners,
) -> anyhow::Result<()> {
    let manifest = manifest_of(dir)?;
    let config = config_for(dir, &manifest, owners)?;
    let opened = open_read_only(&config).map_err(|e| damaged(dir, &e))?;
    let found = opened.recovered;
    writeln!(
        out,
        "Log: {} ({})",
        manifest.log,
        match manifest.mode {
            LogMode::Sealing => "sealed here",
            LogMode::Import => "imported",
        }
    )?;
    writeln!(out, "Records: {}", found.records)?;
    writeln!(out, "Segments: {}", found.segments.len())?;
    match &found.head {
        Some(head) => writeln!(out, "Head: record {} {}", head.id().get(), head.hash())?,
        None => writeln!(out, "Head: none (the log is empty)")?,
    }
    match &found.acked {
        Some(head) => writeln!(
            out,
            "Acknowledged head: record {} {}",
            head.id().get(),
            head.hash()
        )?,
        None => writeln!(out, "Acknowledged head: none yet")?,
    }
    writeln!(
        out,
        "{}",
        paint.ok(&format!(
            "Hash chain: OK ({} records checked, nothing was written)",
            found.records
        ))
    )?;
    Ok(())
}

/// What a pass over the log saw, for `--follow` to carry on from.
#[derive(Debug, Clone, Copy, Default)]
pub struct Shown {
    /// The last record looked at, shown or not.
    pub last_seen: Option<SeqId>,
}

/// The log's manifest: which log the folder holds.
pub fn manifest_of(dir: &Path) -> anyhow::Result<Manifest> {
    let bytes = match std::fs::read(dir.join(MANIFEST_FILE)) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Err(no_log(dir));
        }
        Err(e) => {
            return Err(e).with_context(|| format!("cannot read the log at {}", dir.display()));
        }
    };
    Manifest::decode(&bytes).map_err(|e| {
        anyhow!(
            "the log at {} is damaged: its MANIFEST cannot be read ({e})",
            dir.display()
        )
    })
}

fn no_log(dir: &Path) -> anyhow::Error {
    anyhow!(
        "no log found at {}; give the log's folder with --log <folder> (or set KYUBI_LOG_DIR)",
        dir.display()
    )
}

fn damaged(dir: &Path, error: &OpenError) -> anyhow::Error {
    match error {
        OpenError::NotInitialized { .. } => no_log(dir),
        OpenError::RecoveryBudget { .. } => anyhow!("{error}"),
        other => anyhow!("the log at {} is damaged: {other}", dir.display()),
    }
}

/// The reader's configuration: the log and mode the manifest names, nothing else of interest.
fn config_for(
    dir: &Path,
    manifest: &Manifest,
    owners: &kyubi_core::KindOwners,
) -> anyhow::Result<WalConfig> {
    crate::at_rest::chosen(WalConfig::builder(
        dir,
        manifest.log.clone(),
        manifest.mode,
        Arc::new(NoAlarms),
    ))
    .owners(owners.clone())
    .build()
    .map_err(|e| anyhow!("{e}"))
}

/// Opens the log in `dir` for reading, with the owners the composition root passed.
pub fn open(dir: &Path, owners: &kyubi_core::KindOwners) -> anyhow::Result<WalReader> {
    open_with_policy(dir, Default::default(), owners)
}
/// Read budgets do not change frame validation or old-log recovery admission.
pub fn open_with_policy(
    dir: &Path,
    policy: kyubi_adapter_contract::configuration::StoragePolicy,
    owners: &kyubi_core::KindOwners,
) -> anyhow::Result<WalReader> {
    open_on(dir, policy, owners, &crate::engine_ports::disk())
}
/// A reader opened through the given log opener: the engine opens its logs through the
/// opener the program passes in.
pub fn open_on(
    dir: &Path,
    policy: kyubi_adapter_contract::configuration::StoragePolicy,
    owners: &kyubi_core::KindOwners,
    logs: &crate::engine_ports::Logs,
) -> anyhow::Result<WalReader> {
    let manifest = manifest_of(dir)?;
    let config = logs
        .at_rest(WalConfig::builder(
            dir,
            manifest.log,
            manifest.mode,
            Arc::new(NoAlarms),
        ))
        .policy(policy)
        .owners(owners.clone())
        .storage(logs.storage())
        .build()?;
    logs.reader(config).map_err(|e| damaged(dir, &e))
}

/// The `records` newest readings of the site's log, oldest first, and when the newest was read
/// (a gap or a context snapshot is not a reading), after the context sealed last when there is
/// one (what the context tables are written from). Walks back from the head a bounded window of
/// sixteen records per reading asked, and reads the one context record the sealed-context hint
/// names; nothing is written.
///
/// # Errors
/// The log cannot be read, or holds no reading in that window.
pub async fn recent_readings(
    config: &Path,
    owners: &kyubi_core::KindOwners,
    records: std::num::NonZeroUsize,
) -> anyhow::Result<(Vec<kyubi_core::Envelope>, Option<TimestampMs>)> {
    use kyubi_core::LogReplay as _;
    let reader = open(&log_dir(config, None), owners)?;
    let Some(head) = reader.head() else {
        anyhow::bail!(
            "nothing has been read yet: Kyubi shows what it will send once a reading is in"
        );
    };
    let window = u64::try_from(records.get().saturating_mul(16)).unwrap_or(u64::MAX);
    let from = kyubi_core::SeqId::new(head.id().get().saturating_sub(window).max(1))?;
    let mut recent = std::collections::VecDeque::new();
    let mut at = None;
    let mut replay = reader.replay(from);
    while let Some(envelope) =
        std::future::poll_fn(|cx| futures_core::Stream::poll_next(replay.as_mut(), cx)).await
    {
        let envelope = envelope?;
        if let kyubi_core::Record::RawPayload(reading) = envelope.record() {
            at = Some(reading.t_wall);
            if recent.len() == records.get() {
                recent.pop_front();
            }
            recent.push_back(envelope);
        }
    }
    drop(replay);
    if recent.is_empty() {
        anyhow::bail!(
            "no reading among the newest records yet: Kyubi shows what it will send once a reading is in"
        );
    }
    // The context sealed last, first: what the delivery writes to its context tables. It is
    // the one record the sealed-context hint names (never a search back through the log).
    let mut out: Vec<kyubi_core::Envelope> = Vec::with_capacity(recent.len() + 1);
    if let Some(context) = sealed_context(config, &reader, recent.front().map(|e| e.id())).await? {
        out.push(context);
    }
    out.extend(recent);
    Ok((out, at))
}

/// The context record the sealed-context hint names, when it is a context record of this log
/// older than `before`; nothing when there is no usable hint (no context was ever sealed).
async fn sealed_context(
    config: &Path,
    reader: &WalReader,
    before: Option<kyubi_core::SeqId>,
) -> anyhow::Result<Option<kyubi_core::Envelope>> {
    let hint = crate::run_reload::context_hint(config);
    let maximum = crate::settings::effective(config)?
        .runtime
        .operations_max_bytes
        .get();
    let raw = reader.clone();
    let found =
        tokio::task::spawn_blocking(move || crate::run_reload::hinted_record(&hint, &raw, maximum))
            .await??;
    Ok(found.filter(|e| before.is_none_or(|b| e.id() < b)))
}

/// The wall clock, in milliseconds since 1970.
pub fn now() -> TimestampMs {
    let ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX));
    TimestampMs::new(ms)
}

/// Whether `error` is a closed output (the reader stopped reading).
pub fn broken_pipe(error: &anyhow::Error) -> bool {
    error
        .downcast_ref::<std::io::Error>()
        .is_some_and(|e| e.kind() == std::io::ErrorKind::BrokenPipe)
}

/// The names of channels: from the stored mapping where there is one, else the PLC's own.
#[derive(Debug)]
pub struct Names {
    quality: Option<kyubi_presentation::QualityWords>,
    quality_error: Option<String>,
    /// `(device, address)` to the resolved context path and the unit, from the stored mapping.
    mapped: HashMap<(String, String), (String, Option<String>)>,
    /// `(device, address)` of confirmed names that wait for a new look: mapped, and flagged.
    doubted: std::collections::HashSet<(String, String)>,
    /// The configured channels by identity, so a gap can be named.
    channels: HashMap<ChannelId, SourceChannel>,
    /// The sources whose JSON payloads are sample documents.
    samples: Samples,
}

/// No names, and the shipped sample sources (read once here, held by the names).
impl Default for Names {
    fn default() -> Self {
        Self {
            quality: None,
            quality_error: None,
            mapped: HashMap::new(),
            doubted: Default::default(),
            channels: HashMap::new(),
            samples: Samples::shipped(),
        }
    }
}

impl Names {
    /// Capture configured labels without silently replacing rejected package data.
    /// An absent workspace keeps the standalone, default-labelled log reader usable.
    pub fn load(config: &Path) -> Self {
        let channels = match crate::workspace::load(config) {
            Ok(channels) => channels,
            Err(e) => {
                eprintln!("kyubi: no names from {}: {e:#}", config.display());
                return if config.try_exists().unwrap_or(true) {
                    Self {
                        quality_error: Some(format!("{e:#}")),
                        ..Self::default()
                    }
                } else {
                    Self::default()
                };
            }
        };
        Self::from_channels(config, &channels)
    }

    /// Build names against the runtime's already-pinned configuration.
    pub fn from_channels(config: &Path, channels: &Channels) -> Self {
        let configured = channels
            .mapping_catalog
            .clone()
            .unwrap_or_else(|| crate::workspace::sources(channels));
        let mut names = Self {
            quality: None,
            quality_error: None,
            mapped: HashMap::new(),
            doubted: Default::default(),
            channels: configured.iter().map(|c| (c.id(), c.clone())).collect(),
            samples: Samples::shipped(),
        };
        let quality = (|| -> anyhow::Result<kyubi_presentation::QualityWords> {
            let policy = crate::settings::effective(config)?;
            let document = kyubi_config::installed_sources::selected_document(
                &crate::state::dir(config),
                &channels.installed,
                policy.packages,
                "quality-words.toml",
            )
            .map_err(anyhow::Error::msg)?;
            let words = match document {
                Some(text) => toml::from_str(&text)?,
                None => kyubi_presentation::QualityWords::default(),
            };
            words.validate().map_err(anyhow::Error::msg)?;
            Ok(words)
        })();
        match quality {
            Ok(words) => names.quality = Some(words),
            Err(e) => names.quality_error = Some(format!("{e:#}")),
        }
        if let Err(e) = names.load_mapping(config, channels, &configured) {
            eprintln!("kyubi: showing original source names: {e:#}");
        }
        names
    }

    fn load_mapping(
        &mut self,
        config: &Path,
        channels: &Channels,
        configured: &[SourceChannel],
    ) -> anyhow::Result<()> {
        let store = crate::state::store(config);
        let held = crate::mapping_bundle::current(&store)?;
        for mapping in mappings_at(&held.mapping, channels, configured)? {
            let name = mapping
                .path
                .as_ref()
                .map_or_else(|| mapping.address.as_str().to_owned(), ToString::to_string);
            self.mapped.insert(
                (
                    mapping.device.as_str().to_owned(),
                    mapping.address.as_str().to_owned(),
                ),
                (name, mapping.uom.as_ref().map(ToString::to_string)),
            );
        }
        // A name sent back for a new look stays mapped; its readings are flagged.
        let schema = channels.context.mapping_schema()?;
        if let Ok(bytes) = std::fs::read(&held.mapping) {
            for row in kyubi_mapping_csv::read_mapping_with(&schema, &bytes)? {
                if crate::behaviour::doubted(&row) {
                    self.doubted.insert((row.device, row.address));
                }
            }
        }
        Ok(())
    }

    /// How many of `channels` the stored mapping names, and how many it does not.
    pub fn mapped_counts(&self, channels: &[SourceChannel]) -> (usize, usize) {
        let mapped = channels
            .iter()
            .filter(|c| {
                self.mapped
                    .contains_key(&(c.device.as_str().to_owned(), c.address.as_str().to_owned()))
            })
            .count();
        (mapped, channels.len() - mapped)
    }

    /// The name to show for a channel and its unit, if the mapping gives one.
    fn name_of(&self, channel: &SourceChannel) -> (String, Option<String>) {
        match self.mapped.get(&(
            channel.device.as_str().to_owned(),
            channel.address.as_str().to_owned(),
        )) {
            Some((name, unit)) => (name.clone(), unit.clone()),
            None => (
                format!(
                    "{}/{}",
                    channel.device.as_str(),
                    crate::adapter_names::name(channel)
                ),
                None,
            ),
        }
    }

    /// The name of a channel known only by its identity: a configured one, else a short hash.
    fn name_of_id(&self, id: &ChannelId) -> (String, Option<String>) {
        match self.channels.get(id) {
            Some(channel) => self.name_of(channel),
            None => (format!("channel {}", &id.to_string()[..8]), None),
        }
    }
}

/// A point's latest record as `kyubi read --json` describes it, for the screens.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Latest {
    /// The point's address.
    pub point: String,
    /// Its mapped meaning.
    pub meaning: Option<String>,
    /// The value as text.
    pub value: Option<String>,
    /// The unit.
    pub unit: Option<String>,
    /// The quality word.
    pub quality: Option<String>,
    /// When it was read.
    pub at_ms: Option<i64>,
    /// The gap that ended its readings, with when.
    pub gap: Option<(String, i64)>,
    /// The name is not confirmed now: not mapped, or mapped and waiting for a new look.
    pub unconfirmed: bool,
}

impl Names {
    /// Names with one mapped meaning and its channel, for tests that need no installed source.
    #[cfg(any(test, feature = "test-support"))]
    pub fn with_meaning(
        channel: &SourceChannel,
        meaning: &str,
        unit: Option<&str>,
        also: &[SourceChannel],
    ) -> Self {
        let mut names = Self::default();
        for other in also {
            names.channels.insert(other.id(), other.clone());
        }
        names.mapped.insert(
            (
                channel.device.as_str().to_owned(),
                channel.address.as_str().to_owned(),
            ),
            (meaning.to_owned(), unit.map(str::to_owned)),
        );
        names.channels.insert(channel.id(), channel.clone());
        names
    }

    /// Exact channel metadata already retained for a reading or gap.
    pub fn channel_of<'a>(&'a self, envelope: &'a Envelope) -> Option<&'a SourceChannel> {
        match envelope.record() {
            Record::RawPayload(reading) => Some(&reading.channel),
            Record::DataGap(gap) => self.channels.get(&gap.channel),
            _ => None,
        }
    }

    /// The source's own name for a channel id, the same text a reading shows as its PLC tag.
    pub fn point_of(&self, envelope: &Envelope) -> Option<String> {
        let view = kyubi_observation_contract::reading_view(envelope).ok()?;
        let envelope = &*view;
        let channel = self.channel_of(envelope);
        Some(match channel {
            Some(c) => format!("{} {}", c.device.as_str(), crate::adapter_names::name(c)),
            None => match envelope.record() {
                Record::DataGap(gap) => format!("channel {}", &gap.channel.to_string()[..8]),
                _ => return None,
            },
        })
    }

    /// The same reading or gap `read` would show, named with the current mapping.
    pub fn latest_of(&self, envelope: &Envelope, policy: InspectionPolicy) -> Option<Latest> {
        let view = kyubi_observation_contract::reading_view(envelope).ok()?;
        let envelope = &*view;
        let point = self.point_of(envelope)?;
        let meaning = |channel: Option<&SourceChannel>| {
            channel.and_then(|c| {
                self.mapped
                    .get(&(c.device.as_str().to_owned(), c.address.as_str().to_owned()))
                    .cloned()
            })
        };
        let unconfirmed = |channel: Option<&SourceChannel>| {
            channel.is_none_or(|c| {
                let key = (c.device.as_str().to_owned(), c.address.as_str().to_owned());
                !self.mapped.contains_key(&key) || self.doubted.contains(&key)
            })
        };
        let default_words = kyubi_presentation::QualityWords::default();
        let words = self.quality.as_ref().unwrap_or(&default_words);
        let line = Line::of(envelope, self, policy);
        let at_ms = line.time.map(TimestampMs::get);
        match (&line.what, envelope.record()) {
            (What::Reading { value, quality, .. }, Record::RawPayload(reading)) => {
                let mapped = meaning(Some(&reading.channel));
                Some(Latest {
                    point,
                    meaning: mapped.as_ref().map(|m| m.0.clone()),
                    value: Some(value.text.clone()),
                    unit: mapped.and_then(|m| m.1).or_else(|| {
                        sample_unit(&self.samples, &reading.channel, reading.payload.as_bytes())
                    }),
                    quality: quality.map(|(class, _)| words.word(class).to_owned()),
                    at_ms,
                    gap: None,
                    unconfirmed: unconfirmed(Some(&reading.channel)),
                })
            }
            (
                What::Gap {
                    cause, last_seen, ..
                },
                Record::DataGap(gap),
            ) => {
                let mapped = meaning(self.channels.get(&gap.channel));
                Some(Latest {
                    point,
                    meaning: mapped.as_ref().map(|m| m.0.clone()),
                    value: None,
                    unit: mapped.and_then(|m| m.1),
                    quality: None,
                    at_ms,
                    gap: Some((cause_word(*cause).to_owned(), last_seen.get())),
                    unconfirmed: unconfirmed(self.channels.get(&gap.channel)),
                })
            }
            _ => None,
        }
    }
}

/// The confirmed mappings in the mapping file `file`, checked against the configuration. A
/// missing file gives none.
pub(crate) fn mappings_at(
    file: &Path,
    channels: &Channels,
    configured: &[SourceChannel],
) -> anyhow::Result<Vec<kyubi_context::ChannelMapping>> {
    let rows = confirmed_rows(file, channels)?;
    checked_mappings(&rows, channels, configured)
}

pub(crate) fn checked_mappings(
    rows: &[RawMappingRow],
    channels: &Channels,
    configured: &[SourceChannel],
) -> anyhow::Result<Vec<kyubi_context::ChannelMapping>> {
    if rows.is_empty() {
        return Ok(Vec::new());
    }
    let catalog = channels.mapping_catalog.as_deref().unwrap_or(configured);
    let checked = kyubi_context::context_mapping::check(&channels.context, catalog, rows).map_err(|found| {
        anyhow!(
            "the stored mapping no longer fits the configuration ({} problems; run `kyubi mapping check`)",
            found.len()
        )
    })?;
    // Keep disabled approved mappings stored, but do not publish/read them as
    // configured points. Legacy mapping validation remains unchanged.
    Ok(checked
        .into_iter()
        .filter(|m| {
            channels.mapping_catalog.is_none()
                || configured
                    .iter()
                    .any(|c| c.device == m.device && c.address == m.address)
        })
        .collect())
}

pub(crate) fn confirmed_rows(
    file: &Path,
    channels: &Channels,
) -> anyhow::Result<Vec<RawMappingRow>> {
    let bytes = match std::fs::read(file) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e.into()),
    };
    let rows: Vec<RawMappingRow> =
        kyubi_mapping_csv::read_mapping_with(&channels.context.mapping_schema()?, &bytes)
            .with_context(|| format!("the stored mapping {} cannot be read", file.display()))?
            .into_iter()
            .filter(|r| MappingStatus::parse(&r.status) == Some(MappingStatus::Confirmed))
            .collect();
    Ok(rows)
}

/// One record as shown.
#[derive(Debug, Clone, PartialEq)]
struct Line {
    id: SeqId,
    /// The record's own time, if it has one (checks and tombstones have none).
    time: Option<TimestampMs>,
    what: What,
}

#[derive(Debug, Clone, PartialEq)]
enum What {
    Folded {
        summary: String,
        received: u64,
        since: TimestampMs,
        baseline: SeqId,
        policy: kyubi_core::Hash32,
        last: Box<Line>,
    },
    Reading {
        name: String,
        /// The PLC's own name, for `--tag`.
        plc: String,
        value: Value,
        unit: Option<String>,
        quality: Option<(QualityClass, Option<u32>)>,
    },
    Gap {
        name: String,
        plc: String,
        cause: GapCause,
        last_seen: TimestampMs,
    },
    Other(String),
    /// An approved context snapshot. Destinations publish it apart from the sealed evidence
    /// stream (or not at all when it has no assets), so JSON gives it its own kind.
    Context(String),
    /// A `GapRecovery`: shown with `--gaps`, beside the gaps it closes.
    Recovery(String),
}

/// A value for people and for JSON.
#[derive(Debug, Clone, PartialEq)]
struct Value {
    text: String,
    json: serde_json::Value,
}

impl Line {
    fn of(envelope: &Envelope, names: &Names, policy: InspectionPolicy) -> Self {
        let id = envelope.id();
        match envelope.record() {
            Record::RawPayload(reading) => {
                let (name, mapped_unit) = names.name_of(&reading.channel);
                Self {
                    id,
                    time: Some(reading.t_wall),
                    what: What::Reading {
                        name,
                        plc: format!(
                            "{} {}",
                            reading.channel.device.as_str(),
                            crate::adapter_names::name(&reading.channel)
                        ),
                        value: reading_value(
                            &names.samples,
                            &reading.channel,
                            reading.payload.as_bytes(),
                            policy,
                        ),
                        unit: mapped_unit.or_else(|| {
                            sample_unit(&names.samples, &reading.channel, reading.payload.as_bytes())
                        }),
                        quality: reading.source_quality.map(|q| (q.class, q.native)),
                    },
                }
            }
            Record::DataGap(DataGap {
                channel,
                cause,
                last_seen,
                detected_at,
            }) => {
                let (name, _) = names.name_of_id(channel);
                Self {
                    id,
                    time: Some(*detected_at),
                    what: What::Gap {
                        plc: name.clone(),
                        name,
                        cause: *cause,
                        last_seen: *last_seen,
                    },
                }
            }
            Record::CheckResult {
                subject,
                check,
                outcome,
            } => Self {
                id,
                time: None,
                what: What::Other(format!(
                    "check {} on record {}: {}",
                    check.as_str(),
                    subject.seq.get(),
                    format!("{outcome:?}").to_lowercase()
                )),
            },
            Record::Unknown(_) if <kyubi_adapter_contract::runtime_config::RuntimeConfigChange as kyubi_core::RecordKind>::is(&envelope.kind()) => {
                match envelope.open::<kyubi_adapter_contract::runtime_config::RuntimeConfigChange>() {
                    Some(Ok(event)) => Self {
                        id,
                        time: Some(event.at),
                        what: What::Other(event.to_string()),
                    },
                    _ => Self {
                        id,
                        time: None,
                        what: What::Other(envelope.kind().describe()),
                    },
                }
            }
            Record::Unknown(unknown) => {
                use kyubi_business::{
                    business::BusinessObservation, business_action_audit::BusinessActionAudit,
                    business_execution::BusinessExecutionRecord,
                };
                if let Some(Ok(value)) = envelope.open::<kyubi_observation_contract::FoldedReadings>() {
                    Self {id,time:Some(value.until),what:What::Folded {
                        summary:value.to_string(),received:value.count,since:value.since,baseline:value.baseline,policy:value.policy,
                        last:Box::new(Self::of(&envelope.opened(Record::RawPayload(value.last)),names,policy)),
                    }}
                } else if let Some(Ok(value)) = envelope.open::<BusinessExecutionRecord>() {
                    Self {
                        id,
                        time: Some(value.at()),
                        what: What::Other(value.to_string()),
                    }
                } else if let Some(Ok(value)) = envelope.open::<BusinessActionAudit>() {
                    Self {
                        id,
                        time: Some(value.at()),
                        what: What::Other(value.to_string()),
                    }
                } else if let Some(Ok(value)) = envelope.open::<BusinessObservation>() {
                    Self {
                        id,
                        time: Some(value.received_at),
                        what: What::Other(format!(
                            "business {}/{}/{} revision {:?} ({} bytes)",
                            value.identity.scope.as_str(),
                            value.identity.instance.as_str(),
                            value.identity.external_id.as_str(),
                            value.identity.revision,
                            value.payload.len()
                        )),
                    }
                } else if let Some(Ok(audit)) =
                    envelope
                        .open::<kyubi_command_contract::command_execution::CommandExecutionRecord>()
                {
                    Self {
                        id,
                        time: Some(audit.at()),
                        what: What::Other(audit.to_string()),
                    }
                } else if let Some(Ok(audit)) =
                    envelope.open::<kyubi_command_contract::command::CommandAudit>()
                {
                    Self {
                        id,
                        time: Some(audit.at()),
                        what: What::Other(audit.to_string()),
                    }
                } else if let Some(Ok(s)) =
                    envelope.open::<kyubi_context_contract::context_rows::Snapshot>()
                {
                    Self {
                        id,
                        time: Some(kyubi_core::TimestampMs::new(s.valid_from)),
                        what: What::Context(format!(
                            "Context {}: {} types, {} things",
                            s.version,
                            s.schema.len(),
                            s.things.len()
                        )),
                    }
                } else if let Some(Ok(event)) =
                    envelope.open::<kyubi_context_contract::access_audit::AccessAudit>()
                {
                    Self {
                        id,
                        time: Some(event.at),
                        what: What::Other(event.to_string()),
                    }
                } else if let Some(Ok(change)) =
                    envelope.open::<kyubi_context_contract::context_audit::MappingChange>()
                {
                    Self {
                        id,
                        time: Some(change.at),
                        what: What::Other(crate::mapping_history::describe(&change)),
                    }
                } else if let Some(Ok(recovery)) =
                    envelope.open::<kyubi_history_contract::GapRecovery>()
                {
                    Self {
                        id,
                        time: None,
                        what: What::Recovery(recovery_text(&recovery)),
                    }
                } else {
                    Self {
                        id,
                        time: None,
                        what: What::Other(unknown.kind().describe()),
                    }
                }
            }
            Record::SourcePosition(event) => Self {
                id,
                time: Some(event.at),
                what: What::Other(format!(
                    "source {} sealed through at {}",
                    event.device,
                    event.at.get()
                )),
            },
            Record::SourceLifecycle(event) => Self {
                id,
                time: Some(event.at),
                what: What::Other(event.to_string()),
            },
            Record::TranslationTableRevision(event) => Self {
                id,
                time: Some(event.at),
                what: What::Other(event.to_string()),
            },
            Record::Tombstone {
                subject,
                reason,
                actor,
                note,
            } => Self {
                id,
                time: None,
                what: What::Other(format!(
                    "tombstone of record {} ({}) by {}: {note}",
                    subject.seq.get(),
                    format!("{reason:?}").to_lowercase(),
                    actor.as_str()
                )),
            },
        }
    }

    fn is_gap(&self) -> bool {
        matches!(self.what, What::Gap { .. } | What::Recovery(_))
    }

    fn matches_tag(&self, part: &str) -> bool {
        let part = part.to_lowercase();
        match &self.what {
            What::Reading { name, plc, .. } | What::Gap { name, plc, .. } => {
                name.to_lowercase().contains(&part) || plc.to_lowercase().contains(&part)
            }
            What::Folded { last, .. } => last.matches_tag(&part),
            What::Other(_) | What::Context(_) | What::Recovery(_) => false,
        }
    }

    fn name(&self) -> &str {
        match &self.what {
            What::Reading { name, .. } | What::Gap { name, .. } => name,
            What::Folded { last, .. } => last.name(),
            What::Other(_) | What::Context(_) | What::Recovery(_) => "",
        }
    }
}

/// A scalar `value` of `encoding` as text and JSON; what is not a number, a flag or text is shown as
/// hex (cut short if long).
/// Reuses the CLI scalar decoder without allocating an unbounded text/JSON payload.
/// `samples` are the sample sources the caller read once (`Sources::shipped`) and holds: the set
/// the outputs read samples by, never parsed again per preview.
pub fn payload_preview_with_policy(
    samples: &Samples,
    channel: &SourceChannel,
    bytes: &[u8],
    policy: InspectionPolicy,
) -> String {
    if bytes.len() > policy.scalar_decode_max_bytes.get() {
        return format!(
            "large payload ({} bytes); see bounded hex preview",
            bytes.len()
        );
    }
    reading_value(samples, channel, bytes, policy).text
}

/// The sources that seal sample documents (`sample-sources.toml`), the one set the outputs read
/// samples by too.
use kyubi_adapter_contract::sample_reading::Sources as Samples;

/// A reading's value: a sample source's sample document as its typed value, anything else by
/// its declared encoding.
fn reading_value(
    samples: &Samples,
    channel: &SourceChannel,
    bytes: &[u8],
    policy: InspectionPolicy,
) -> Value {
    samples
        .read(channel, bytes)
        .and_then(sample_value)
        .unwrap_or_else(|| decode_value_with_policy(channel.encoding, bytes, policy))
}

#[cfg(test)]
fn decode_value(encoding: PayloadEncoding, bytes: &[u8]) -> Value {
    decode_value_with_policy(encoding, bytes, InspectionPolicy::default())
}
/// A self-describing source's sample document shown as its typed value (not the document).
fn sample_value(reading: kyubi_adapter_contract::sample_reading::Reading) -> Option<Value> {
    use kyubi_adapter_contract::sample_reading::Value as V;
    use kyubi_core::ScalarValue as S;
    Some(match reading.value {
        V::Scalar(S::Signed(v)) => Value {
            text: v.to_string(),
            json: v.into(),
        },
        V::Scalar(S::Unsigned(v)) => Value {
            text: v.to_string(),
            json: v.into(),
        },
        V::Scalar(S::Float32(v)) => Value {
            text: v.to_string(),
            json: f64::from(v).into(),
        },
        V::Scalar(S::Float64(v)) => Value {
            text: v.to_string(),
            json: v.into(),
        },
        V::Scalar(S::Boolean(v)) => Value {
            text: v.to_string(),
            json: v.into(),
        },
        V::Text(v) => Value {
            text: v.clone(),
            json: v.into(),
        },
        V::Json(v) => Value {
            json: serde_json::from_str(&v).ok()?,
            text: v,
        },
    })
}

/// The unit a sample source's document carries, for a point with no mapped unit.
fn sample_unit(samples: &Samples, channel: &SourceChannel, bytes: &[u8]) -> Option<String> {
    samples.read(channel, bytes).and_then(|r| r.unit)
}

fn decode_value_with_policy(
    encoding: PayloadEncoding,
    bytes: &[u8],
    policy: InspectionPolicy,
) -> Value {
    fn number<const N: usize>(bytes: &[u8]) -> Option<[u8; N]> {
        bytes.try_into().ok()
    }
    fn int(n: impl Into<i128>) -> Option<Value> {
        let n: i128 = n.into();
        let json = i64::try_from(n)
            .map(serde_json::Value::from)
            .or_else(|_| u64::try_from(n).map(serde_json::Value::from))
            .unwrap_or_else(|_| serde_json::Value::String(n.to_string()));
        Some(Value {
            text: n.to_string(),
            json,
        })
    }
    fn float(f: f64) -> Option<Value> {
        let json = serde_json::Number::from_f64(f).map_or_else(
            || serde_json::Value::String(f.to_string()),
            serde_json::Value::Number,
        );
        Some(Value {
            text: f.to_string(),
            json,
        })
    }
    let decoded = match encoding {
        PayloadEncoding::F32Be => {
            number::<4>(bytes).and_then(|b| float(f64::from(f32::from_be_bytes(b))))
        }
        PayloadEncoding::F64Be => number::<8>(bytes).and_then(|b| float(f64::from_be_bytes(b))),
        PayloadEncoding::I8 => number::<1>(bytes).and_then(|b| int(i8::from_be_bytes(b))),
        PayloadEncoding::U8 => number::<1>(bytes).and_then(|b| int(b[0])),
        PayloadEncoding::I16Be => number::<2>(bytes).and_then(|b| int(i16::from_be_bytes(b))),
        PayloadEncoding::U16Be => number::<2>(bytes).and_then(|b| int(u16::from_be_bytes(b))),
        PayloadEncoding::I32Be => number::<4>(bytes).and_then(|b| int(i32::from_be_bytes(b))),
        PayloadEncoding::U32Be => number::<4>(bytes).and_then(|b| int(u32::from_be_bytes(b))),
        PayloadEncoding::I64Be => number::<8>(bytes).and_then(|b| int(i64::from_be_bytes(b))),
        PayloadEncoding::U64Be => number::<8>(bytes).and_then(|b| int(u64::from_be_bytes(b))),
        PayloadEncoding::Bool => match bytes {
            [0] => Some(Value {
                text: "false".to_owned(),
                json: false.into(),
            }),
            [1] => Some(Value {
                text: "true".to_owned(),
                json: true.into(),
            }),
            _ => None,
        },
        PayloadEncoding::Utf8 => std::str::from_utf8(bytes).ok().map(|s| Value {
            text: s.to_owned(),
            json: s.into(),
        }),
        PayloadEncoding::Json => {
            serde_json::from_slice::<serde_json::Value>(bytes)
                .ok()
                .map(|json| Value {
                    text: json.to_string(),
                    json,
                })
        }
        PayloadEncoding::Bytes => None,
    };
    decoded.unwrap_or_else(|| {
        let hex =
            kyubi_fs::hex::encode(&bytes[..bytes.len().min(policy.opaque_hex_preview_bytes.get())]);
        let text = if bytes.len() > policy.opaque_hex_preview_bytes.get() {
            format!("0x{hex}... ({} bytes)", bytes.len())
        } else {
            format!("0x{hex}")
        };
        Value {
            json: text.clone().into(),
            text,
        }
    })
}

/// Where the lines go, and how they are marked.
pub type Painted<'a> = (&'a mut dyn Write, &'a dyn Report);

/// Reads the log as the selection says, writes the lines, and says where it got to.
#[cfg(test)]
fn show(
    reader: &WalReader,
    names: &Names,
    selection: &Selection,
    now: TimestampMs,
    json: bool,
    out: &mut dyn Write,
    paint: &dyn Report,
) -> anyhow::Result<Shown> {
    show_with_policy(
        reader,
        names,
        selection,
        now,
        json,
        (out, paint),
        InspectionPolicy::default(),
    )
}
/// Reads the log as the selection says, writes the lines and says where it got to.
pub fn show_with_policy(
    reader: &WalReader,
    names: &Names,
    selection: &Selection,
    now: TimestampMs,
    json: bool,
    to: Painted<'_>,
    policy: InspectionPolicy,
) -> anyhow::Result<Shown> {
    let (out, paint) = to;
    if let Some(error) = &names.quality_error {
        anyhow::bail!("{error}");
    }
    let (lines, shown) = collect_with_policy(reader, names, selection, now, policy)?;
    let width = lines
        .iter()
        .map(|l| l.name().chars().count())
        .max()
        .unwrap_or(0)
        .min(policy.read_name_width.get());
    for line in &lines {
        write_line_with_words(
            out,
            paint,
            line,
            width,
            json,
            names
                .quality
                .as_ref()
                .unwrap_or(&kyubi_presentation::QualityWords::default()),
        )?;
    }
    out.flush()?;
    Ok(shown)
}

/// One look for records after `after`, for `--follow`.
pub fn follow_with_policy(
    reader: &WalReader,
    names: &Names,
    selection: &Selection,
    after: Option<SeqId>,
    json: bool,
    to: Painted<'_>,
    formatting: (usize, InspectionPolicy),
) -> anyhow::Result<Option<SeqId>> {
    let (out, paint) = to;
    if let Some(error) = &names.quality_error {
        anyhow::bail!("{error}");
    }
    let (name_width, policy) = formatting;
    let mut seen = after;
    let mut batch = Vec::new();
    scan(
        reader,
        names,
        selection,
        after,
        None,
        policy,
        &mut |line, id| {
            seen = Some(id);
            if let Some(line) = line {
                batch.push(line);
            }
        },
    )?;
    for line in &batch {
        write_line_with_words(
            out,
            paint,
            line,
            name_width,
            json,
            names
                .quality
                .as_ref()
                .unwrap_or(&kyubi_presentation::QualityWords::default()),
        )?;
    }
    out.flush()?;
    Ok(seen)
}

/// The lines the selection picks, oldest first, and the last record looked at.
fn collect_with_policy(
    reader: &WalReader,
    names: &Names,
    selection: &Selection,
    now: TimestampMs,
    policy: InspectionPolicy,
) -> anyhow::Result<(Vec<Line>, Shown)> {
    let head = reader.durable_head().map_err(read_failure)?;
    let Some(head) = head else {
        return Ok((Vec::new(), Shown::default()));
    };
    let unfiltered = selection.tag.is_none() && !selection.gaps;
    // Where to start: a record, or for the last N of everything, N before the head.
    let mut after = match selection.since {
        Some(Since::Record(from)) => from.get().checked_sub(1).and_then(|n| SeqId::new(n).ok()),
        _ => None,
    };
    if let (true, None, None, Some(last)) = (unfiltered, selection.since, after, selection.last) {
        let from = head
            .id()
            .get()
            .saturating_sub(u64::try_from(last).unwrap_or(u64::MAX));
        after = SeqId::new(from).ok();
    }
    let cutoff = match selection.since {
        Some(Since::Age(age)) => Some(TimestampMs::new(
            now.get()
                .saturating_sub(i64::try_from(age.as_millis()).unwrap_or(i64::MAX)),
        )),
        _ => None,
    };
    let mut ring: VecDeque<Line> = VecDeque::new();
    let mut seen = None;
    scan(
        reader,
        names,
        selection,
        after,
        cutoff,
        policy,
        &mut |line, id| {
            seen = Some(id);
            if let Some(line) = line {
                ring.push_back(line);
                if let Some(last) = selection.last
                    && ring.len() > last
                {
                    ring.pop_front();
                }
            }
        },
    )?;
    Ok((ring.into(), Shown { last_seen: seen }))
}

/// Walk one durable snapshot, including while the collector keeps appending. A record without
/// a time of its own takes the time of the one before. Do not refresh the head between batches:
/// that chases a busy writer and repeats verification of the prefix for each batch.
fn scan(
    reader: &WalReader,
    names: &Names,
    selection: &Selection,
    after: Option<SeqId>,
    cutoff: Option<TimestampMs>,
    policy: InspectionPolicy,
    each: &mut dyn FnMut(Option<Line>, SeqId),
) -> anyhow::Result<()> {
    let mut carried: Option<TimestampMs> = None;
    reader
        .visit_since_blocking(after, |envelope| {
            let line = Line::of(&envelope, names, policy);
            let time = line.time.or(carried);
            carried = time;
            let recent = cutoff.is_none_or(|c| time.is_some_and(|t| t >= c));
            let wanted = recent
                && (!selection.gaps || line.is_gap())
                && selection
                    .tag
                    .as_deref()
                    .is_none_or(|part| line.matches_tag(part));
            each(wanted.then_some(line), envelope.id());
            true
        })
        .map_err(read_failure)
}

fn read_failure(error: kyubi_core::ReadError) -> anyhow::Error {
    anyhow!("the log cannot be read: {error}")
}

fn write_line_with_words(
    out: &mut dyn Write,
    paint: &dyn Report,
    line: &Line,
    width: usize,
    json: bool,
    words: &kyubi_presentation::QualityWords,
) -> anyhow::Result<()> {
    if json {
        writeln!(out, "{}", json_of_with_words(line, words))?;
        return Ok(());
    }
    let time = line.time.map_or_else(|| " ".repeat(23), time_text);
    match &line.what {
        What::Reading {
            name,
            value,
            unit,
            quality,
            ..
        } => {
            let unit = unit
                .as_deref()
                .map_or_else(String::new, |u| format!(" {u}"));
            let quality_text = quality.map_or_else(
                || "no quality".to_owned(),
                |(class, native)| match native {
                    Some(code) if class != QualityClass::Good => {
                        format!("{} (0x{code:08x})", words.word(class))
                    }
                    _ => words.word(class).to_owned(),
                },
            );
            let tone = match quality.map(|q| q.0) {
                Some(QualityClass::Good) => Tone::Ok,
                Some(QualityClass::Uncertain) => Tone::Warn,
                Some(QualityClass::Bad) => Tone::Bad,
                None => Tone::Dim,
            };
            writeln!(
                out,
                "{:>8}  {time}  {}  {}{unit}  [{}]",
                line.id.get(),
                paint.paint(Tone::Bold, &format!("{name:<width$}")),
                value.text,
                paint.paint(tone, &quality_text)
            )?;
        }
        What::Gap {
            name,
            cause,
            last_seen,
            ..
        } => writeln!(
            out,
            "{:>8}  {time}  {}  {}",
            line.id.get(),
            paint.paint(Tone::Bold, &format!("{name:<width$}")),
            paint.paint(
                Tone::Warn,
                &format!(
                    "GAP: {} (no data since {})",
                    cause_word(*cause),
                    time_text(*last_seen)
                )
            )
        )?,
        What::Folded { summary, .. } => writeln!(out, "{:>8}  {time}  {summary}", line.id.get())?,
        What::Other(text) | What::Context(text) | What::Recovery(text) => {
            writeln!(out, "{:>8}  {time}  {text}", line.id.get())?
        }
    }
    Ok(())
}

fn json_of_with_words(line: &Line, words: &kyubi_presentation::QualityWords) -> serde_json::Value {
    if let What::Folded {
        last,
        received,
        since,
        baseline,
        policy,
        summary,
    } = &line.what
    {
        let mut row = json_of_with_words(last, words);
        if let Some(fields) = row.as_object_mut() {
            fields.insert("kind".into(), "folded".into());
            fields.insert("received".into(), (*received).into());
            fields.insert("since_ms".into(), since.get().into());
            fields.insert("baseline_record".into(), baseline.get().into());
            fields.insert("reporting_policy".into(), policy.to_string().into());
            fields.insert("text".into(), summary.clone().into());
        }
        return row;
    }
    let mut object = serde_json::json!({ "record": line.id.get() });
    let fields = object.as_object_mut();
    let Some(fields) = fields else {
        return object;
    };
    if let Some(time) = line.time {
        fields.insert("time_ms".to_owned(), time.get().into());
        fields.insert("time".to_owned(), time_text(time).into());
    }
    match &line.what {
        What::Reading {
            name,
            plc,
            value,
            unit,
            quality,
        } => {
            fields.insert("kind".to_owned(), "reading".into());
            fields.insert("name".to_owned(), name.clone().into());
            fields.insert("plc_tag".to_owned(), plc.clone().into());
            fields.insert("value".to_owned(), value.json.clone());
            fields.insert(
                "unit".to_owned(),
                unit.clone().map_or(serde_json::Value::Null, Into::into),
            );
            match quality {
                Some((class, native)) => {
                    fields.insert("quality".to_owned(), words.word(*class).into());
                    fields.insert(
                        "quality_code".to_owned(),
                        native.map_or(serde_json::Value::Null, Into::into),
                    );
                }
                None => {
                    fields.insert("quality".to_owned(), serde_json::Value::Null);
                }
            }
        }
        What::Gap {
            name,
            cause,
            last_seen,
            ..
        } => {
            fields.insert("kind".to_owned(), "gap".into());
            fields.insert("name".to_owned(), name.clone().into());
            fields.insert("cause".to_owned(), cause_word(*cause).into());
            fields.insert("last_seen_ms".to_owned(), last_seen.get().into());
            fields.insert("last_seen".to_owned(), time_text(*last_seen).into());
        }
        What::Folded { .. } => {} // handled above with the exact latest reading's fields
        What::Other(text) | What::Recovery(text) => {
            fields.insert("kind".to_owned(), "other".into());
            fields.insert("text".to_owned(), text.clone().into());
        }
        What::Context(text) => {
            fields.insert("kind".to_owned(), "context".into());
            fields.insert("text".to_owned(), text.clone().into());
        }
    }
    object
}

fn cause_word(cause: GapCause) -> &'static str {
    match cause {
        GapCause::Disconnected => "disconnected",
        GapCause::Silence => "silence",
        GapCause::Overflow => "overflow",
        GapCause::Downtime => "downtime",
        GapCause::EncodeFailure => "encode failure",
        GapCause::Reconfiguration => "reconfiguration",
    }
}

/// `time` as `2026-10-31 19:01 UTC`, to the minute.
pub fn utc_text(time: std::time::SystemTime) -> String {
    let secs = time
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX));
    let (year, month, day, hour, minute, _, _) =
        kyubi_fs::calendar::parts_ms(secs.saturating_mul(1_000));
    format!("{year:04}-{month:02}-{day:02} {hour:02}:{minute:02} UTC")
}

/// `2026-10-31 19:01:02.345` (UTC), to the millisecond.
pub fn time_text(time: TimestampMs) -> String {
    let (year, month, day, hour, minute, second, millis) = kyubi_fs::calendar::parts_ms(time.get());
    format!("{year:04}-{month:02}-{day:02} {hour:02}:{minute:02}:{second:02}.{millis:03}")
}

/// The `--gaps` line for a recovery: `NOT RECOVERABLE` (with the reason) for
/// a link that recovered nothing, `RECOVERED` for `Full` and `Partial`.
fn recovery_text(recovery: &kyubi_history_contract::GapRecovery) -> String {
    let seq = recovery.gap.seq.get();
    if let RecoveryOutcome::NotRecoverable(reason) = recovery.outcome {
        return format!("NOT RECOVERABLE: gap record {seq}: {reason:?}");
    }
    let values = recovery.recovered.map_or_else(
        || "no values".to_owned(),
        |v| {
            format!(
                "{} values, source time {} to {}",
                v.count,
                time_text(v.first_origin),
                time_text(v.last_origin)
            )
        },
    );
    // Recoveries sealed before amendment 8 did not record conflicts.
    let conflicts = recovery.dedupe.as_ref().map_or_else(String::new, |d| {
        format!(", {} conflicts", d.conflict_count())
    });
    format!(
        "RECOVERED: gap record {seq}: {:?}, {values}{conflicts}",
        recovery.outcome
    )
}

#[cfg(test)]
mod tests {
    use kyubi_core::testing::RecordingAlarms;
    use kyubi_core::{
        ChannelAddress, DeviceId, EdgeId, LogId, LogStore as _, MonoNs, RawReading, RunId,
        SourceQuality,
    };
    use kyubi_wal::{Sealing, WalWriter};

    use super::*;

    fn channel(tag: &str, encoding: PayloadEncoding) -> SourceChannel {
        SourceChannel {
            device: DeviceId::new("plc-1").unwrap(),
            adapter: "fixture".into(),
            address: ChannelAddress::new(format!("nsu=urn:x;s={tag}")).unwrap(),
            encoding,
        }
    }

    fn reading(tag: &str, value: f32, t_wall: i64, quality: Option<QualityClass>) -> Record {
        Record::RawPayload(RawReading {
            channel: channel(tag, PayloadEncoding::F32Be),
            payload: value.to_be_bytes().to_vec().into(),
            run: RunId::new(1),
            t_wall: TimestampMs::new(t_wall),
            t_mono: MonoNs::new(1),
            t_origin: None,
            source_id: None,
            source_quality: quality.map(|class| SourceQuality {
                class,
                native: (class != QualityClass::Good).then_some(0x4000_0000),
            }),
            late: None,
        })
    }

    #[test]
    fn reporting_receipts_are_structured_and_searchable_without_becoming_history_readings() {
        let Record::RawPayload(last) = reading("Tank.Level", 10.0, 2000, Some(QualityClass::Good))
        else {
            panic!("fixture")
        };
        let receipt = kyubi_observation_contract::testing::receipt(last, 27);
        let row = Envelope::seal(
            SeqId::new(4).unwrap(),
            kyubi_core::Hash32::from_bytes([0; 32]),
            Record::of(&receipt).unwrap(),
        );
        let line = Line::of(&row, &Names::default(), InspectionPolicy::default());
        assert!(line.matches_tag("Tank.Level"));
        let value = json_of_with_words(&line, &kyubi_presentation::QualityWords::default());
        assert_eq!(value["kind"], "folded");
        assert_eq!(value["received"], 27);
        assert_eq!(value["value"], 10.0);
        assert_eq!(value["record"], 4);
        assert_eq!(value["time_ms"], 2000);
        assert_eq!(value["baseline_record"], 1);
        assert!(value["text"].as_str().unwrap().contains("unchanged x27"));
    }
    #[test]
    fn a_not_recoverable_link_is_not_labelled_recovered() {
        use kyubi_core::RecordRef;
        use kyubi_history_contract::{GapRecovery, NotRecoverableReason, PartialReason};
        let make = |outcome| GapRecovery {
            gap: RecordRef {
                log: LogId::raw(EdgeId::new("edge-test").unwrap()),
                seq: SeqId::new(3).unwrap(),
            },
            recovered: None,
            outcome,
            dedupe: None,
        };
        let none = recovery_text(&make(RecoveryOutcome::NotRecoverable(
            NotRecoverableReason::NoHistory,
        )));
        assert_eq!(none, "NOT RECOVERABLE: gap record 3: NoHistory");
        for ok in [
            RecoveryOutcome::Full,
            RecoveryOutcome::Partial(PartialReason::CutShort),
        ] {
            assert!(recovery_text(&make(ok)).starts_with("RECOVERED: gap record 3"));
        }
    }

    fn gap(tag: &str, cause: GapCause, last_seen: i64, detected: i64) -> Record {
        Record::DataGap(DataGap {
            channel: channel(tag, PayloadEncoding::F32Be).id(),
            cause,
            last_seen: TimestampMs::new(last_seen),
            detected_at: TimestampMs::new(detected),
        })
    }

    /// A log of ten records in a folder; returns the folder and the reader.
    fn log(dir: &Path) -> WalReader {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let log = LogId::raw(EdgeId::new("edge-test").unwrap());
        let config =
            WalConfig::builder(dir, log, LogMode::Sealing, Arc::new(RecordingAlarms::new()))
                .plaintext("test fixture")
                .build()
                .unwrap();
        runtime.block_on(async {
            let mut wal = WalWriter::<Sealing>::open(config).await.unwrap();
            let mut records = Vec::new();
            for i in 0..4_i64 {
                #[allow(clippy::cast_precision_loss)]
                let level = 10.0 + i as f32;
                records.push(reading(
                    "Tank.Level",
                    level,
                    1_000 * (i + 1),
                    Some(QualityClass::Good),
                ));
                records.push(reading("Pump.Speed", 1450.0, 1_000 * (i + 1) + 1, None));
            }
            records.push(gap("Tank.Level", GapCause::Silence, 4_000, 9_000));
            records.push(reading(
                "Tank.Level",
                14.0,
                10_000,
                Some(QualityClass::Uncertain),
            ));
            wal.append(records).await.unwrap();
            wal.close().await.unwrap();
        });
        open(dir, &Default::default()).unwrap()
    }

    fn shown(reader: &WalReader, selection: &Selection, json: bool) -> String {
        let mut out = Vec::new();
        show(
            reader,
            &Names::default(),
            selection,
            TimestampMs::new(11_000),
            json,
            &mut out,
            &crate::engine_ports::Quiet,
        )
        .unwrap();
        String::from_utf8(out).unwrap()
    }

    /// A log opener that counts the readers it opens and can refuse them.
    struct Opener {
        refuse: bool,
        opened: std::sync::atomic::AtomicUsize,
    }
    impl crate::engine_ports::LogOpener for Opener {
        fn at_rest(&self, builder: kyubi_wal::WalConfigBuilder) -> kyubi_wal::WalConfigBuilder {
            builder.plaintext("test fixture")
        }
        fn storage(&self) -> Arc<dyn kyubi_wal::Storage> {
            Arc::new(kyubi_wal::OsStorage)
        }
        fn writer(
            &self,
            config: WalConfig,
        ) -> std::pin::Pin<
            Box<
                dyn std::future::Future<Output = Result<WalWriter<Sealing>, kyubi_wal::WalError>>
                    + Send,
            >,
        > {
            Box::pin(WalWriter::<Sealing>::open(config))
        }
        fn reader(&self, config: WalConfig) -> Result<WalReader, kyubi_wal::OpenError> {
            self.opened
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            if self.refuse {
                return Err(kyubi_wal::OpenError::IncompleteReplica {
                    dir: std::path::PathBuf::from("refused"),
                    reason: "the opener refuses",
                });
            }
            WalReader::open_detached(config)
        }
    }

    #[test]
    fn the_engine_reads_its_logs_through_the_opener_it_is_given_and_stops_on_its_refusal() {
        let directory = tempfile::tempdir().unwrap();
        drop(log(directory.path()));
        let counting: Arc<Opener> = Arc::new(Opener {
            refuse: false,
            opened: Default::default(),
        });
        let logs: crate::engine_ports::Logs = counting.clone();
        let owners = kyubi_core::KindOwners::default();
        assert!(open_on(directory.path(), Default::default(), &owners, &logs).is_ok());
        assert_eq!(counting.opened.load(std::sync::atomic::Ordering::SeqCst), 1);
        let logs: crate::engine_ports::Logs = Arc::new(Opener {
            refuse: true,
            opened: Default::default(),
        });
        let refused = open_on(directory.path(), Default::default(), &owners, &logs).unwrap_err();
        assert!(
            format!("{refused:#}").contains("the opener refuses"),
            "{refused:#}"
        );
    }

    #[test]
    fn live_read_finishes_at_its_opening_snapshot_and_next_read_sees_the_new_tail() {
        let directory = tempfile::tempdir().unwrap();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let log = LogId::raw(EdgeId::new("live-read").unwrap());
        let config =
            WalConfig::builder(directory.path(), log, LogMode::Sealing, Arc::new(NoAlarms))
                .plaintext("test fixture")
                .build()
                .unwrap();
        let mut writer = runtime
            .block_on(WalWriter::<Sealing>::open(config))
            .unwrap();
        runtime
            .block_on(writer.append(vec![
                reading("point", 1.0, 1, None),
                reading("point", 2.0, 2, None),
            ]))
            .unwrap();
        runtime.block_on(writer.record_acked_head()).unwrap();
        let reader = open(directory.path(), &Default::default()).unwrap();
        let mut seen = Vec::new();
        scan(
            &reader,
            &Names::default(),
            &Selection::default(),
            None,
            None,
            InspectionPolicy::default(),
            &mut |_, id| {
                seen.push(id.get());
                if seen.len() == 1 {
                    runtime
                        .block_on(writer.append(vec![reading("point", 3.0, 3, None)]))
                        .unwrap();
                    runtime.block_on(writer.record_acked_head()).unwrap();
                }
            },
        )
        .unwrap();
        assert_eq!(
            seen,
            [1, 2],
            "A finite read must not chase the writer's new head"
        );
        let mut next = Vec::new();
        scan(
            &reader,
            &Names::default(),
            &Selection::default(),
            Some(SeqId::new(2).unwrap()),
            None,
            InspectionPolicy::default(),
            &mut |_, id| next.push(id.get()),
        )
        .unwrap();
        assert_eq!(
            next,
            [3],
            "Incremental reads must neither repeat nor lose the new tail"
        );
        runtime.block_on(writer.close()).unwrap();
    }

    #[test]
    fn rejected_workspace_labels_cannot_fall_back_to_shipped_words() {
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join("channels.toml");
        std::fs::write(&config, "not valid = [").unwrap();
        let names = Names::load(&config);
        let reader = log(&dir.path().join("log"));
        let mut output = Vec::new();
        assert!(
            show(
                &reader,
                &names,
                &Selection::default(),
                TimestampMs::new(0),
                true,
                &mut output,
                &crate::engine_ports::Quiet
            )
            .is_err()
        );
        assert!(output.is_empty());
        assert!(
            Names::load(&dir.path().join("absent.toml"))
                .quality_error
                .is_none()
        );
    }
    /// A context snapshot is not sealed evidence a destination puts on its evidence stream, so a
    /// reader of `read --json` must be able to tell it from lifecycle records.
    #[test]
    fn a_context_snapshot_has_its_own_json_kind_and_the_same_text() {
        let envelopes = kyubi_context_contract::testing::evidence();
        let context = &envelopes[0];
        assert!(
            <kyubi_context_contract::context_rows::Snapshot as kyubi_core::RecordKind>::is(
                &context.record().kind()
            )
        );
        let line = Line::of(
            context,
            &Names::default(),
            kyubi_adapter_contract::configuration::InspectionPolicy::default(),
        );
        let json = json_of_with_words(&line, &Default::default());
        assert_eq!(json["kind"], "context");
        assert!(json["text"].as_str().unwrap().starts_with("Context "));
        let mut output = Vec::new();
        write_line_with_words(
            &mut output,
            &crate::engine_ports::Quiet,
            &line,
            10,
            false,
            &Default::default(),
        )
        .unwrap();
        assert!(String::from_utf8(output).unwrap().contains("Context "));
    }
    #[test]
    fn injected_quality_words_reach_human_and_json_readers() {
        let envelope = Envelope::seal(
            SeqId::new(1).unwrap(),
            kyubi_core::Hash32::from_bytes([0; 32]),
            reading("Point", 1.0, 1, Some(QualityClass::Good)),
        );
        let line = Line::of(
            &envelope,
            &Names::default(),
            kyubi_adapter_contract::configuration::InspectionPolicy::default(),
        );
        let words = kyubi_presentation::QualityWords {
            good: "valid".into(),
            ..Default::default()
        };
        assert_eq!(json_of_with_words(&line, &words)["quality"], "valid");
        let mut output = Vec::new();
        write_line_with_words(
            &mut output,
            &crate::engine_ports::Quiet,
            &line,
            10,
            false,
            &words,
        )
        .unwrap();
        assert!(String::from_utf8(output).unwrap().contains("[valid]"));
    }
    #[test]
    fn last_n_shows_the_newest_with_value_quality_and_the_exact_source_address() {
        let dir = tempfile::tempdir().unwrap();
        let reader = log(dir.path());
        let text = shown(
            &reader,
            &Selection {
                last: Some(2),
                ..Selection::default()
            },
            false,
        );
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 2, "{text}");
        assert!(lines[0].contains("GAP: silence"), "{text}");
        assert!(
            lines[1].contains("plc-1/nsu=urn:x;s=Tank.Level")
                && lines[1].contains("14  [uncertain (0x40000000)]")
                && lines[1].contains("1970-01-01 00:00:10.000"),
            "{text}"
        );
    }

    #[test]
    fn gap_names_use_package_sources_and_retained_disabled_catalogues() {
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join("channels.toml");
        let text = format!(
            "[edge]\nid = \"names-test\"\nstate_dir = {}\n",
            toml::Value::String(dir.path().join("state").to_string_lossy().into_owned())
        );
        std::fs::write(&config, &text).unwrap();
        let mut snapshot = Channels::parse_for_tests(&text);
        let selected = channel("Exact.Source", PayloadEncoding::F64Be);
        let expected = format!("{}/{}", selected.device, selected.address);
        snapshot.installed_channels.push(selected.clone());
        assert_eq!(
            Names::from_channels(&config, &snapshot).name_of_id(&selected.id()),
            (expected.clone(), None)
        );
        snapshot.installed_channels.clear();
        snapshot.mapping_catalog = Some(vec![selected.clone()]);
        assert_eq!(
            Names::from_channels(&config, &snapshot).name_of_id(&selected.id()),
            (expected, None)
        );
    }

    #[test]
    fn tag_gaps_since_and_json_pick_what_they_say() {
        let dir = tempfile::tempdir().unwrap();
        let reader = log(dir.path());
        let all = Selection::default();
        let pump = shown(
            &reader,
            &Selection {
                tag: Some("PUMP".to_owned()),
                ..all.clone()
            },
            false,
        );
        assert_eq!(pump.lines().count(), 4, "{pump}");
        assert!(pump.contains("1450  [no quality]"), "{pump}");
        let gaps = shown(
            &reader,
            &Selection {
                gaps: true,
                ..all.clone()
            },
            false,
        );
        assert_eq!(gaps.lines().count(), 1, "{gaps}");
        assert!(
            gaps.contains("GAP: silence (no data since 1970-01-01 00:00:04.000)"),
            "{gaps}"
        );
        // From record 9: the gap and the reading after it.
        let from = shown(
            &reader,
            &Selection {
                since: Some(Since::Record(SeqId::new(9).unwrap())),
                ..all.clone()
            },
            false,
        );
        assert_eq!(from.lines().count(), 2, "{from}");
        // The last second before "now" (11 s): only the final reading.
        let recent = shown(
            &reader,
            &Selection {
                since: Some(Since::Age(std::time::Duration::from_secs(1))),
                ..all.clone()
            },
            false,
        );
        assert_eq!(recent.lines().count(), 1, "{recent}");
        // JSON: one object per line, a gap with its cause.
        let json = shown(&reader, &Selection { gaps: true, ..all }, true);
        let object: serde_json::Value = serde_json::from_str(json.trim()).unwrap();
        assert_eq!(object["kind"], "gap");
        assert_eq!(object["cause"], "silence");
        assert_eq!(object["record"], 9);
    }

    #[test]
    fn verify_prints_records_segments_and_head_and_reports_damage() {
        let dir = tempfile::tempdir().unwrap();
        let _ = log(dir.path());
        let mut out = Vec::new();
        verify_to(
            dir.path(),
            &mut out,
            &crate::engine_ports::Quiet,
            &Default::default(),
        )
        .unwrap();
        let text = String::from_utf8(out).unwrap();
        assert!(text.contains("Log: edge-test/raw"), "{text}");
        assert!(text.contains("Records: 10"), "{text}");
        assert!(text.contains("Segments: 1"), "{text}");
        assert!(text.contains("Head: record 10 "), "{text}");
        assert!(text.contains("Hash chain: OK"), "{text}");
        // A folder with no log says so in plain words.
        let empty = tempfile::tempdir().unwrap();
        let error = verify_to(
            empty.path(),
            &mut Vec::new(),
            &crate::engine_ports::Quiet,
            &Default::default(),
        )
        .unwrap_err()
        .to_string();
        assert!(error.contains("no log found at"), "{error}");
    }

    #[test]
    fn values_are_decoded_by_their_encoding() {
        let v = |encoding, bytes: &[u8]| decode_value(encoding, bytes).text;
        assert_eq!(v(PayloadEncoding::U16Be, &[0x01, 0x00]), "256");
        assert_eq!(v(PayloadEncoding::I8, &[0xff]), "-1");
        assert_eq!(v(PayloadEncoding::Bool, &[1]), "true");
        assert_eq!(v(PayloadEncoding::Utf8, b"hi"), "hi");
        assert_eq!(v(PayloadEncoding::F64Be, &1.5_f64.to_be_bytes()), "1.5");
        // Opaque tagged bytes retain their tag and original byte order.
        let mut double = vec![11];
        double.extend_from_slice(&2.5_f64.to_le_bytes());
        assert_eq!(v(PayloadEncoding::Bytes, &double), "0x0b0000000000000440");
        assert_eq!(v(PayloadEncoding::Bytes, &[0xde, 0xad]), "0xdead");
        assert_eq!(
            time_text(TimestampMs::new(1_761_908_462_345)),
            "2025-10-31 11:01:02.345"
        );
    }

    #[test]
    fn the_log_folder_is_the_flag_then_the_configuration_then_data_raw() {
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join("channels.toml");
        std::fs::write(&config, "[edge]\nid = \"e\"\nlog_dir = \"/var/raw\"\n").unwrap();
        assert_eq!(log_dir(&config, None), PathBuf::from("/var/raw"));
        assert_eq!(
            log_dir(&config, Some(Path::new("/other"))),
            PathBuf::from("/other")
        );
        std::fs::write(&config, "[edge]\nid = \"e\"\n").unwrap();
        assert_eq!(log_dir(&config, None), PathBuf::from("data/raw"));
        assert_eq!(
            log_dir(&dir.path().join("none.toml"), None),
            PathBuf::from("data/raw")
        );
    }
    #[test]
    fn inspection_preview_policy_controls_decode_and_opaque_bytes() {
        let policy = InspectionPolicy {
            scalar_decode_max_bytes: std::num::NonZeroUsize::new(3).unwrap(),
            opaque_hex_preview_bytes: std::num::NonZeroUsize::new(2).unwrap(),
            ..Default::default()
        };
        let text = sample_channel("fixture", PayloadEncoding::Utf8);
        assert!(
            payload_preview_with_policy(&Samples::shipped(), &text, b"abcd", policy)
                .contains("large payload")
        );
        assert_eq!(
            payload_preview_with_policy(&Samples::shipped(), &text, b"abc", policy),
            "abc"
        );
        assert_eq!(
            decode_value_with_policy(PayloadEncoding::Bytes, &[1, 2, 3], policy).text,
            "0x0102... (3 bytes)"
        );
    }

    fn sample_channel(adapter: &str, encoding: PayloadEncoding) -> SourceChannel {
        SourceChannel {
            device: kyubi_core::DeviceId::new("d").unwrap(),
            adapter: adapter.into(),
            address: kyubi_core::ChannelAddress::new("a").unwrap(),
            encoding,
        }
    }

    /// The log view's names hold the shipped sample sources, the set every output's reader is
    /// given: no empty default of their own.
    #[test]
    fn the_names_hold_the_shipped_sample_sources() {
        assert_eq!(Names::default().samples, Samples::shipped());
        assert_ne!(Names::default().samples, Samples::default());
    }

    /// Look shows a sample source's reading as its typed value and unit (from the DDATA-only
    /// recording, EXAMPLE names), never the sample document's text; the same document from any
    /// other source is its JSON (the outputs' rule, context/formats/sample-sources.toml).
    #[test]
    fn a_sample_document_shows_as_its_typed_value_and_unit() {
        let recording =
            include_str!("../../native-mqtt-in/tests/fixtures/sparkplug_ddata_only.txt");
        let sampler = sample_channel("native-mqtt-in", PayloadEncoding::Json);
        let other = sample_channel("fixture", PayloadEncoding::Json);
        let shown: Vec<_> = recording
            .lines()
            .map(|l| {
                let payload = l.splitn(3, '\t').nth(2).unwrap().as_bytes();
                assert!(
                    reading_value(
                        &Samples::shipped(),
                        &other,
                        payload,
                        InspectionPolicy::default()
                    )
                    .text
                    .contains("\"key\""),
                    "not a sample source: the document as it is"
                );
                let v = reading_value(
                    &Samples::shipped(),
                    &sampler,
                    payload,
                    InspectionPolicy::default(),
                );
                (v.text, v.json)
            })
            .collect();
        assert_eq!(
            shown,
            [
                ("3.9568".to_owned(), serde_json::json!(3.9568)),
                ("1450".to_owned(), serde_json::json!(1450)),
                ("true".to_owned(), serde_json::json!(true)),
                ("auto".to_owned(), serde_json::json!("auto")),
            ]
        );
        let doc = br#"{"key":"k","value":1.5,"unit":"degC","topic":"t"}"#;
        assert_eq!(
            sample_unit(&Samples::shipped(), &sampler, doc).as_deref(),
            Some("degC")
        );
        assert_eq!(sample_unit(&Samples::shipped(), &other, doc), None);
        assert_eq!(
            reading_value(
                &Samples::shipped(),
                &sampler,
                br#"{"a":1}"#,
                InspectionPolicy::default()
            )
            .text,
            r#"{"a":1}"#,
            "other JSON stays as it is"
        );
    }
}
