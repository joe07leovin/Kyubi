//! The v2 manifest (the one commit point) and its closed chapters: what they hold, and every
//! check a manifest or chapter read from a store others can write must pass before it is used.
use crate::Result;
use serde::{Deserialize, Serialize};

pub(crate) const MANIFEST: &str = "v2/manifest.json";

/// Where the archive starts, and why there when not at the log's first position.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Start {
    pub position: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub predecessor: Option<Predecessor>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub evidence: Option<Evidence>,
}

/// A v1 archive this one continues.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Predecessor {
    /// sha256 of the v1 manifest's bytes.
    pub manifest: String,
    pub next: u64,
    pub last_hash: String,
}

/// A sealed evidence record that says the earlier positions are gone or archived elsewhere.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Evidence {
    pub position: u64,
    pub hash: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Frontier {
    pub next: u64,
    /// The hash of the position before `next` (the log's genesis for an archive at its start).
    pub last_hash: String,
    /// The receipt-time window of the position before `next`: a kind without a time takes it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window: Option<i64>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Counts {
    pub written: u64,
    pub not_sent: u64,
    pub refused: u64,
}

impl Counts {
    pub fn total(&self) -> Option<u64> {
        self.written
            .checked_add(self.not_sent)?
            .checked_add(self.refused)
    }
    pub fn array(&self) -> [u64; 3] {
        [self.written, self.not_sent, self.refused]
    }
    pub fn add(&mut self, other: &Self) -> Result<()> {
        self.written = self
            .written
            .checked_add(other.written)
            .ok_or("Count overflow")?;
        self.not_sent = self
            .not_sent
            .checked_add(other.not_sent)
            .ok_or("Count overflow")?;
        self.refused = self
            .refused
            .checked_add(other.refused)
            .ok_or("Count overflow")?;
        Ok(())
    }
}

/// One part file: its table, its folder key (`w=<start_ms>` or `p=<first>`), the sha of its
/// bytes (its name), the positions it holds and its format.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PartRef {
    pub table: String,
    pub key: String,
    pub sha: String,
    pub rows: u64,
    pub first: u64,
    pub last: u64,
    pub bytes: u64,
    pub format: String,
}

impl PartRef {
    pub fn path(&self) -> String {
        format!("v2/t={}/{}/{}.parquet", self.table, self.key, self.sha)
    }
}

/// The chapter still being filled.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Open {
    pub first: u64,
    pub rows: u64,
    /// The ledger digest of its rows so far (hex; zeros before the first).
    pub digest: String,
    pub counts: Counts,
    pub parts: Vec<PartRef>,
}

/// The newest closed chapter: the one the chain is walked back from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Head {
    pub first: u64,
    pub link: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Chapters {
    pub count: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub head: Option<Head>,
    /// How many times closed chapters were rewritten (a merge under a hold): a reader that
    /// keeps chapters' part names reads them again when it changes.
    #[serde(default)]
    pub rewritten: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Orphans {
    pub count: u64,
    pub bytes: u64,
    /// When the oldest was last modified (ms since the epoch).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub oldest_ms: Option<i64>,
    /// Files the closed chapters' filter held that the scan could not tell from named parts:
    /// debris it kept rather than risk a named part (more as the filter fills; none when it is
    /// sized for the archive). A floor: the files the filter held, less every name it was given
    /// (a name it held by chance included), so never more than the unnamed files there are, and
    /// zero when a filter that has filled holds them all among the names.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub kept_unknown: u64,
    /// Folders the scan could not read (permission denied, a read error) and skipped, and why
    /// the first could not be read: files in them are neither listed nor removed.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub unreadable: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unreadable_why: Option<String>,
    /// Why the last sweep failed after a commit, when it did: the commit stood, and the sweep is
    /// tried again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sweep_failed: Option<String>,
}

fn is_zero(n: &u64) -> bool {
    *n == 0
}

/// A signed removal in progress: every writer is held while it is set.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Hold {
    pub removal: String,
    pub signed_by: String,
    pub signature: String,
    pub at: i64,
    pub merge: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Manifest {
    pub version: u32,
    pub log: String,
    pub genesis: String,
    pub start: Start,
    pub frontier: Frontier,
    pub open: Open,
    pub chapters: Chapters,
    pub counts: Counts,
    pub retired: Vec<String>,
    pub orphans: Orphans,
    pub hold: Option<Hold>,
}

/// A closed chapter (`v2/index/<first>-<link>.json`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Chapter {
    pub version: u32,
    pub first: u64,
    pub last: u64,
    pub parts: Vec<PartRef>,
    pub digest: String,
    pub counts: Counts,
    /// The previous chapter (its first position and link); none for the first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub previous: Option<Head>,
    pub link: String,
}

/// A chapter's file: named by its first position and its link, so two writers that close the
/// same positions with different rows (another contract) never share a name.
pub(crate) fn chapter_path(first: u64, link: &str) -> String {
    format!("v2/index/{first}-{link}.json")
}

/// A manifest or chapter as its file holds it.
pub(crate) fn encode<T: Serialize>(value: &T) -> Result<Vec<u8>> {
    Ok(serde_json::to_vec(value)?)
}

pub(crate) fn hex32(text: &str) -> Result<[u8; 32]> {
    ensure!(
        text.len() == 64 && text.bytes().all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f')),
        "Invalid archive digest"
    );
    kyubi_fs::hex::decode_lower(text)
        .ok_or("Invalid archive digest")?
        .try_into()
        .map_err(|_| "Invalid archive digest".into())
}

/// A table folder name: a profile's plain name (letters, digits, `_`, not leading `_`, at most
/// `max` bytes) or one of the archive's own (`_ledger`, `_raw`).
pub(crate) fn valid_table(name: &str, max: usize) -> bool {
    if name == crate::LEDGER || name == crate::RAW {
        return true;
    }
    !name.is_empty()
        && name.len() <= max
        && !name.starts_with('_')
        && name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
}

/// A part's folder key: `w=<integer>` for a data table, `p=<position>` for the archive's own.
pub(crate) fn valid_key(table: &str, key: &str) -> bool {
    let own = table == crate::LEDGER || table == crate::RAW;
    match key.split_once('=') {
        Some(("p", n)) if own => !n.is_empty() && n.len() <= 20 && n.parse::<u64>().is_ok(),
        Some(("w", n)) if !own => !n.is_empty() && n.len() <= 21 && n.parse::<i64>().is_ok(),
        _ => false,
    }
}

/// The parts of `v2/` a removal may delete: `v2/t=<table>/<key>/<64 hex>.parquet`, and nothing
/// else (a lock, a temporary, a chapter, a probe, anything a person put there is left).
pub(crate) fn part_path(name: &str, max_table: usize) -> Option<(String, String, String)> {
    let mut it = name.split('/');
    let (v2, table, key, file) = (it.next()?, it.next()?, it.next()?, it.next()?);
    let table = table.strip_prefix("t=")?;
    let sha = file.strip_suffix(".parquet")?;
    (v2 == "v2"
        && it.next().is_none()
        && valid_table(table, max_table)
        && valid_key(table, key)
        && hex32(sha).is_ok())
    .then(|| (table.to_owned(), key.to_owned(), sha.to_owned()))
}

pub(crate) struct Bounds {
    pub max_table: usize,
    pub max_rows: u64,
    pub max_file_bytes: u64,
    pub chapter_positions: u64,
    /// The tables a part may hold: the profile's, `_ledger` and `_raw`.
    pub tables: std::collections::BTreeSet<String>,
}

fn check_parts(parts: &[PartRef], first: u64, last: Option<u64>, b: &Bounds) -> Result<()> {
    for p in parts {
        ensure!(
            valid_table(&p.table, b.max_table),
            "An archive part names a table that is not a plain name"
        );
        ensure!(
            b.tables.contains(&p.table),
            "An archive part names a table the format does not write"
        );
        ensure!(
            valid_key(&p.table, &p.key),
            "An archive part's folder does not read"
        );
        hex32(&p.sha).map_err(|_| "An archive part's name is not a sha")?;
        ensure!(
            p.rows > 0
                && p.rows <= b.max_rows
                && p.bytes > 0
                && p.bytes <= b.max_file_bytes
                && p.first <= p.last
                && p.first >= first
                && last.is_none_or(|l| p.last <= l)
                && p.format.len() <= 128,
            "An archive part's rows, bytes or positions are out of bounds"
        );
    }
    Ok(())
}

impl Manifest {
    /// Every rule a manifest from a store others can write must keep, each said in its own words.
    pub fn check(&self, log: &str, b: &Bounds) -> Result<()> {
        ensure!(self.version == 2, "The archive manifest is not version 2");
        ensure!(self.log == log, "The archive manifest is another log's");
        hex32(&self.genesis)?;
        hex32(&self.frontier.last_hash)?;
        hex32(&self.open.digest)?;
        if let Some(h) = &self.chapters.head {
            hex32(&h.link)?;
            ensure!(
                h.first >= self.start.position && h.first < self.open.first,
                "The archive's chapter head is outside its range"
            );
        }
        ensure!(
            (self.chapters.count == 0) == self.chapters.head.is_none(),
            "The archive's chapter count and head disagree"
        );
        ensure!(
            self.open.first >= self.start.position
                && self.open.rows <= b.chapter_positions
                && self.open.first.checked_add(self.open.rows) == Some(self.frontier.next),
            "The archive's open chapter does not end at its frontier"
        );
        ensure!(
            self.open.counts.total() == Some(self.open.rows),
            "The archive's open chapter counts do not add up"
        );
        ensure!(
            self.counts.total() == self.frontier.next.checked_sub(self.start.position),
            "The archive's counts do not add up to its range"
        );
        ensure!(
            self.start.predecessor.is_none() || self.start.evidence.is_none(),
            "The archive's start names both a predecessor and evidence"
        );
        if let Some(p) = &self.start.predecessor {
            hex32(&p.manifest)?;
            hex32(&p.last_hash)?;
            ensure!(
                p.next == self.start.position,
                "The archive's predecessor ends elsewhere"
            );
        }
        if let Some(e) = &self.start.evidence {
            hex32(&e.hash)?;
        }
        ensure!(
            self.retired
                .iter()
                .all(|r| part_path(r, b.max_table).is_some()),
            "The archive's retired list names something that is not a part"
        );
        if let Some(h) = &self.hold {
            ensure!(
                h.removal.len() <= 128 && h.signed_by.len() <= 128 && h.signature.len() <= 256,
                "The archive's hold is out of bounds"
            );
        }
        let last = self.frontier.next.checked_sub(1);
        check_parts(&self.open.parts, self.open.first, last, b)
    }
}

impl Chapter {
    pub fn check(&self, first: u64, b: &Bounds) -> Result<()> {
        ensure!(self.version == 2, "An archive chapter is not version 2");
        ensure!(
            self.first == first,
            "An archive chapter is filed under another position"
        );
        ensure!(
            self.last >= self.first
                && self.last - self.first < b.chapter_positions.max(1)
                && self.counts.total() == Some(self.last - self.first + 1),
            "An archive chapter's counts do not add up to its range"
        );
        hex32(&self.digest)?;
        hex32(&self.link)?;
        if let Some(p) = &self.previous {
            hex32(&p.link)?;
            ensure!(p.first < self.first, "An archive chapter chain loops");
        }
        check_parts(&self.parts, self.first, Some(self.last), b)
    }
}
