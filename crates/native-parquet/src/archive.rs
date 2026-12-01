//! The commit of one delivered batch (docs/designs/parquet-archive-clr.md): the CLR writer's
//! typed rows into their tables' parts, one `_ledger` row and the `_raw` bytes per position,
//! then the manifest swapped as the one commit point.
use crate::hold::Trust;
use crate::manifest::{
    Bounds, Chapter, Counts, Evidence, Frontier, Head, Hold, MANIFEST, Manifest, Open, Orphans,
    PartRef, Predecessor, Start, chapter_path, hex32,
};
use crate::storage::{Kind, PageBounds, Put, Removed, Snapshot, Store, Written};
use crate::table::{Decoded, Disposition, Encoding, LedgerRow, RawRow};
use crate::{LEDGER, Policy, RAW, Result, digest};
use arrow_array::RecordBatch;
use arrow_schema::DataType;
use kyubi_clr::output::{Audit, TypedRow};
use kyubi_clr::writer::{Batch, Writer};
use kyubi_core::{Envelope, Record, SeqId};
use parquet::file::metadata::KeyValue;
use std::collections::{BTreeMap, BTreeSet};

/// The time, for the orphan scan's cadence and a hold's age: a seam, so tests move it.
pub(crate) trait Clock: Send + Sync {
    fn now_ms(&self) -> i64;
}

pub(crate) struct SystemClock;
impl Clock for SystemClock {
    fn now_ms(&self) -> i64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .ok()
            .and_then(|d| i64::try_from(d.as_millis()).ok())
            .unwrap_or_default()
    }
}

/// What one setup fixes for the archive.
pub(crate) struct Config {
    pub log: String,
    pub genesis: String,
    pub window_ms: i64,
    pub file_bytes: usize,
    pub evidence: Option<Evidence>,
}

/// The part names the closed chapters name, kept between commits in a filter of fixed size
/// (`named_filter_bytes`): built by walking the chain back from the head a few chapters per
/// commit, then grown as chapters close; built again after a merge. Its mistakes are one way: a
/// name it holds that no chapter names is kept (not swept), a named one is never missed.
struct Named {
    rewritten: u64,
    filter: Filter,
    /// The newest head whose whole chain is in the filter.
    covered: Option<Head>,
    walk: Option<Walk>,
    /// Every name put in the filter, those it already held by chance too: at most the named
    /// parts there are, so the files it holds beyond this many are certainly not named.
    names: u64,
}

/// A walk of the chain towards `target`, from `next` back, ending where `stop` (a chapter
/// already covered) begins.
struct Walk {
    target: Head,
    next: Option<Head>,
    stop: Option<u64>,
}

/// The orphan scan of a bucket or a folder, carried on from commit to commit.
#[derive(Default)]
struct Scan {
    token: Option<String>,
    running: Orphans,
    /// Files this scan found that the filter holds and nothing else names (the closed chapters'
    /// parts, and any debris the filter cannot tell from them).
    held: u64,
    /// Folders the scan could not read, and the first reason: reported with its summary.
    unreadable: u64,
    unreadable_why: Option<String>,
    /// Why the last sweep failed, when it did (a failed sweep never fails a delivery).
    fault: Option<String>,
    last_ms: Option<i64>,
    summary: Option<Orphans>,
}

impl Scan {
    /// Drop what the pages so far counted; the place in the listing is kept.
    fn forget_counts(&mut self) {
        self.running = Orphans::default();
        self.held = 0;
        self.unreadable = 0;
        self.unreadable_why = None;
    }

    /// Begin again at the prefix, due at once: its counts and its place are dropped (the last
    /// summary stays until the new one is whole).
    fn restart(&mut self) {
        self.forget_counts();
        self.token = None;
        self.last_ms = None;
    }
}

pub(crate) struct Archive {
    pub store: Box<dyn Store>,
    pub writer: Writer,
    pub encoding: Encoding,
    /// The Arrow type of each column type the format writes, by its name.
    pub types: BTreeMap<String, DataType>,
    pub tables: BTreeSet<String>,
    pub config: Config,
    pub policy: Policy,
    pub trust: Box<dyn Trust>,
    pub clock: Box<dyn Clock>,
    named: Named,
    scan: Scan,
    /// Retired parts a reader held open at the last try (reported, tried again).
    pub busy: Vec<String>,
}

/// A batch planned in memory: nothing is written until it is whole.
struct Plan {
    uploads: Vec<(String, Vec<u8>)>,
    chapters: Vec<(String, Vec<u8>)>,
    manifest: Manifest,
}

enum Planned {
    Ready(Box<Plan>),
    /// The typed row at this position alone is over `file_bytes`.
    Oversize(SeqId, String),
}

/// New rows of one table and folder key, encoded once, with the positions they hold.
struct Rows<'a> {
    table: &'a str,
    key: String,
    format: &'a str,
    batch: RecordBatch,
    kv: Vec<KeyValue>,
    positions: Vec<u64>,
}

/// One packed part: its bytes, its row range in the new rows, and whether it carries the
/// active part's rows before them.
struct Packed {
    bytes: Vec<u8>,
    offset: usize,
    rows: usize,
    appended: bool,
}

pub(crate) fn kv_of(decoded: &Decoded) -> Vec<KeyValue> {
    decoded
        .kv
        .iter()
        .map(|(k, v)| KeyValue::new(k.clone(), v.clone()))
        .collect()
}

pub(crate) fn zeros() -> String {
    kyubi_fs::hex::encode(&[0; 32])
}

pub(crate) fn refused(at: SeqId, reason: impl Into<String>) -> crate::BoxError {
    kyubi_sink_process::Error::Refused {
        at,
        reason: reason.into(),
    }
    .into()
}

impl Archive {
    pub fn new(
        store: Box<dyn Store>,
        writer: Writer,
        config: Config,
        policy: Policy,
        trust: Box<dyn Trust>,
        clock: Box<dyn Clock>,
    ) -> Result<Self> {
        let encoding = Encoding::shipped()?;
        let profile = writer.profile();
        let tables = profile
            .profile()
            .tables
            .clone()
            .ok_or("This output's format names no tables")?;
        let mut names = BTreeSet::from([LEDGER.to_owned(), RAW.to_owned()]);
        for t in [Some(tables.readings), tables.context, tables.gaps]
            .into_iter()
            .flatten()
        {
            ensure!(
                crate::manifest::valid_table(&t, policy.max_table_bytes) && !t.starts_with('_'),
                "The format names a table that is not a plain name this output may use"
            );
            names.insert(t);
        }
        let mut types = BTreeMap::new();
        let p = profile.profile();
        // The columns of the rows' own fields, and those of the audit set the CLR writer adds.
        let columns = p
            .fields
            .iter()
            .chain(&p.context_fields)
            .chain(&p.gap_fields)
            .map(|rule| rule.column_type.ok_or("A row field without a type"))
            .collect::<std::result::Result<Vec<_>, _>>()?
            .into_iter()
            .chain(Audit::column_types());
        for column in columns {
            let word = profile
                .native("parquet", column)
                .ok_or("The format names no Parquet type for one of its columns")?;
            let ty = crate::table::arrow_type(word)?;
            ensure!(
                crate::table::holds(&ty, column),
                "The format's Parquet type for a column does not hold its values exactly"
            );
            types.insert(crate::table::type_name(column)?, ty);
        }
        let named = Named::new(policy.named_filter_bytes);
        Ok(Self {
            store,
            writer,
            encoding,
            types,
            tables: names,
            config,
            policy,
            trust,
            clock,
            named,
            scan: Scan::default(),
            busy: Vec::new(),
        })
    }

    /// The size of the filter of closed chapters' part names, for the tests that hold it fixed.
    #[cfg(test)]
    pub fn filter_bytes(&self) -> usize {
        self.named.filter.bits.len()
    }

    pub fn bounds(&self) -> Bounds {
        Bounds {
            max_table: self.policy.max_table_bytes,
            max_rows: self.policy.max_rows as u64,
            max_file_bytes: self.policy.max_file_bytes as u64,
            chapter_positions: self.policy.chapter_positions,
            tables: self.tables.clone(),
        }
    }

    /// The longest object name this output can write: for the open check of a folder.
    pub fn longest(&self) -> String {
        let table = self
            .tables
            .iter()
            .max_by_key(|t| t.len())
            .cloned()
            .unwrap_or_default();
        format!("v2/t={table}/w={}/{}.parquet", i64::MIN, "0".repeat(64))
    }

    pub async fn manifest(&self) -> Result<Option<(Snapshot, Manifest)>> {
        let Some(s) = self
            .store
            .read(MANIFEST, self.policy.max_manifest_bytes)
            .await?
        else {
            return Ok(None);
        };
        let m: Manifest = serde_json::from_slice(&s.bytes)?;
        m.check(&self.config.log, &self.bounds())?;
        Ok(Some((s, m)))
    }

    pub async fn chapter(&self, head: &Head) -> Result<(Snapshot, Chapter)> {
        let s = self
            .store
            .read(
                &chapter_path(head.first, &head.link),
                self.policy.max_chapter_bytes,
            )
            .await?
            .ok_or("An archive chapter is missing")?;
        let c: Chapter = serde_json::from_slice(&s.bytes)?;
        c.check(head.first, &self.bounds())?;
        ensure!(
            c.link == head.link,
            "An archive chapter's link differs from its chain"
        );
        Ok((s, c))
    }

    pub async fn part(&self, p: &PartRef) -> Result<Decoded> {
        let s = self
            .store
            .read(&p.path(), self.policy.max_file_bytes)
            .await?
            .ok_or("An archive part is missing")?;
        ensure!(
            digest(&s.bytes) == p.sha,
            "An archive part's digest differs"
        );
        let d = Decoded::read(s.bytes, self.policy.max_rows)?;
        ensure!(
            d.rows() as u64 == p.rows,
            "An archive part's rows differ from its listing"
        );
        Ok(d)
    }

    pub fn held(&self, hold: &Hold) -> crate::BoxError {
        let reason = match self.trust.verify(&self.config.log, hold) {
            Ok(()) => format!("Unused files are being removed by {}", hold.signed_by),
            Err(why) => format!("A removal hold keeps this archive paused, but {why}"),
        };
        kyubi_sink_process::Error::Held(kyubi_sink_process::Held::new(
            reason,
            format!("removal {} since {}", hold.removal, hold.at),
        ))
        .into()
    }

    /// Deliver one sealed batch: confirmed through its last position, or `Refused { at }` with
    /// every position before `at` committed.
    pub async fn deliver(&mut self, envelopes: &[Envelope]) -> Result<SeqId> {
        let through = envelopes.last().ok_or("An empty batch")?.id();
        for pair in envelopes.windows(2) {
            ensure!(
                pair[0].id().next()? == pair[1].id() && pair[0].hash() == pair[1].prev_hash(),
                "Noncontiguous sealed batch"
            );
        }
        let _lease = self.store.lease()?;
        let current = self.manifest().await?;
        if let Some((_, m)) = &current
            && let Some(hold) = &m.hold
        {
            return Err(self.held(hold));
        }
        let (snapshot, manifest) = match current {
            Some((s, m)) => (Some(s), m),
            None => (None, self.empty(envelopes).await?),
        };
        let next = manifest.frontier.next;
        let split = envelopes.partition_point(|e| e.id().get() < next);
        let (replayed, fresh) = envelopes.split_at(split);
        if let Some((at, why)) = self.check_replay(&manifest, replayed).await? {
            let upto = envelopes
                .iter()
                .position(|e| e.id() == at)
                .ok_or("Replay position")?;
            let batch = self.writer.rows(&envelopes[..=upto])?;
            self.writer.commit(&batch);
            return Err(refused(at, why));
        }
        let Some(first) = fresh.first() else {
            // All of it is archived (a replay, or a lost answer): what the last commit retired
            // is tried again; nothing else changes.
            for name in &manifest.retired {
                self.store.remove(name).await?;
            }
            let batch = self.writer.rows(envelopes)?;
            self.writer.commit(&batch);
            return Ok(through);
        };
        ensure!(
            first.id().get() == next
                && first.prev_hash().to_string() == manifest.frontier.last_hash,
            "Archive frontier differs from sealed batch"
        );
        let mut retired = Vec::new();
        for name in &manifest.retired {
            if let Removed::Busy(_) = self.store.remove(name).await? {
                retired.push(name.clone());
            }
        }
        let mut cut: Option<(SeqId, String)> = None;
        let (plan, batch) = loop {
            let upto = match &cut {
                Some((at, _)) => {
                    envelopes
                        .iter()
                        .position(|e| e.id() == *at)
                        .ok_or("Cut position")?
                        + 1
                }
                None => envelopes.len(),
            };
            let mut batch = self.writer.rows(&envelopes[..upto])?;
            if let Some((at, why)) = &cut {
                batch.items.retain(|(p, _)| p != at);
                batch.refused = Some((*at, why.clone()));
            }
            let mut m = manifest.clone();
            m.retired.clone_from(&retired);
            match self.plan(m, &batch, &envelopes[split..upto]).await? {
                Planned::Ready(plan) => break (plan, batch),
                Planned::Oversize(at, why) => cut = Some((at, why)),
            }
        };
        let Plan {
            uploads,
            chapters,
            mut manifest,
        } = *plan;
        for (name, bytes) in uploads {
            self.store.put(&name, bytes, Put::Plain).await?;
        }
        for (name, bytes) in chapters {
            self.close(&name, bytes).await?;
        }
        if let Some(summary) = &self.scan.summary {
            manifest.orphans = summary.clone();
        }
        manifest.orphans.sweep_failed.clone_from(&self.scan.fault);
        let json = crate::manifest::encode(&manifest)?;
        ensure!(
            json.len() <= self.policy.max_manifest_bytes,
            "Archive manifest capacity reached"
        );
        match self
            .store
            .put(MANIFEST, json.clone(), Put::Swap(snapshot.as_ref()))
            .await?
        {
            Written::Done(_) => {}
            Written::Changed => return Err(crate::Invalid("Concurrent archive writer").into()),
        }
        let back = self
            .store
            .read(MANIFEST, self.policy.max_manifest_bytes)
            .await?
            .ok_or("Manifest disappeared")?;
        ensure!(back.bytes.as_ref() == json, "Concurrent archive writer");
        // Folder: what this commit replaced goes now, under the lease; a busy one stays listed.
        self.busy.clear();
        for name in &manifest.retired {
            if let Removed::Busy(why) = self.store.remove(name).await? {
                self.busy.push(format!("{name}: {why}"));
            }
        }
        // The commit is made: a failed sweep is reported with the next manifest and tried again,
        // and never fails or holds back a delivery.
        self.scan.fault = self
            .sweep(&manifest)
            .await
            .err()
            .map(|e| self.reason(&e.to_string()));
        self.writer.commit(&batch);
        match batch.refused {
            Some((at, why)) => Err(refused(at, why)),
            None => Ok(through),
        }
    }

    /// The manifest of an archive not yet written: continuing a v1 archive, or at the log's
    /// first position, or where the setup's cited evidence says the earlier records went.
    async fn empty(&self, envelopes: &[Envelope]) -> Result<Manifest> {
        let first = envelopes.first().ok_or("An empty batch")?;
        let v1 = crate::v1::read(
            self.store.as_ref(),
            self.policy.max_manifest_bytes,
            self.policy.max_rows,
        )
        .await?;
        let (start, last_hash) = match v1.and_then(|(m, sha)| Some((m.next()?, sha))) {
            Some(((next, last_hash), manifest)) => (
                Start {
                    position: next,
                    predecessor: Some(Predecessor {
                        manifest,
                        next,
                        last_hash: last_hash.clone(),
                    }),
                    evidence: None,
                },
                last_hash,
            ),
            None if first.id() == SeqId::FIRST || self.config.evidence.is_some() => (
                Start {
                    position: first.id().get(),
                    predecessor: None,
                    evidence: self.config.evidence.clone(),
                },
                first.prev_hash().to_string(),
            ),
            None => {
                return Err(refused(
                    first.id(),
                    "An empty archive must begin with the log's first record, continue a \
                     version 1 archive, or cite the evidence that says where earlier records went",
                ));
            }
        };
        Ok(Manifest {
            version: 2,
            log: self.config.log.clone(),
            genesis: self.config.genesis.clone(),
            frontier: Frontier {
                next: start.position,
                last_hash,
                window: None,
            },
            open: Open {
                first: start.position,
                rows: 0,
                digest: zeros(),
                counts: Counts::default(),
                parts: Vec::new(),
            },
            start,
            chapters: Default::default(),
            counts: Counts::default(),
            retired: Vec::new(),
            orphans: Orphans::default(),
            hold: None,
        })
    }

    /// A replay that starts further back than the archive checks (`max_replay_chapters`): the
    /// output is held with this reason, not failed or refused, so it neither retries in a loop
    /// nor sets aside records that are archived.
    fn replay_too_old(&self, from: u64) -> crate::BoxError {
        kyubi_sink_process::Error::Held(kyubi_sink_process::Held::new(
            "These records were delivered before and are further back than this archive checks a \
             repeat. The output is held until it is started again from a later position",
            format!(
                "replay from position {from} is more than {} chapters behind the archive's head",
                self.policy.max_replay_chapters
            ),
        ))
        .into()
    }

    /// The ledger rows of positions `[from, to]`, read from the open chapter or the chapters
    /// back from the head (at most `max_replay_chapters`).
    async fn ledger_rows(&self, m: &Manifest, from: u64, to: u64) -> Result<Vec<LedgerRow>> {
        let mut parts: Vec<PartRef> = Vec::new();
        if to >= m.open.first {
            parts.extend(m.open.parts.iter().filter(|p| p.table == LEDGER).cloned());
        }
        let mut head = m.chapters.head.clone().filter(|_| from < m.open.first);
        let mut walked = 0;
        while let Some(h) = head {
            if walked >= self.policy.max_replay_chapters {
                return Err(self.replay_too_old(from));
            }
            walked += 1;
            let (_, c) = self
                .chapter(&h)
                .await
                .map_err(|_| crate::Invalid("Replay evidence differs"))?;
            if c.last >= from {
                parts.extend(c.parts.iter().filter(|p| p.table == LEDGER).cloned());
            }
            if c.first <= from {
                break;
            }
            head = c.previous.clone();
        }
        let mut out = Vec::new();
        for p in parts.iter().filter(|p| p.last >= from && p.first <= to) {
            out.extend(
                self.part(p)
                    .await?
                    .ledger()?
                    .into_iter()
                    .filter(|r| (from..=to).contains(&r.position)),
            );
            ensure!(
                out.len() <= self.policy.max_ledger_rows,
                "Replay is too long to check"
            );
        }
        out.sort_by_key(|r| r.position);
        Ok(out)
    }

    /// Each replayed position against its ledger row: the first one the ledger says was
    /// refused is refused again (with the ledger's why), never confirmed.
    async fn check_replay(
        &self,
        m: &Manifest,
        replayed: &[Envelope],
    ) -> Result<Option<(SeqId, String)>> {
        let start = m.start.position;
        let below = replayed.partition_point(|e| e.id().get() < start);
        if below > 0 {
            let p = m
                .start
                .predecessor
                .as_ref()
                .ok_or("Replay predates archive")?;
            let (v1, sha) = crate::v1::read(
                self.store.as_ref(),
                self.policy.max_manifest_bytes,
                self.policy.max_rows,
            )
            .await?
            .ok_or("Replay predates archive")?;
            ensure!(sha == p.manifest, "Replay evidence differs");
            v1.check_replay(
                self.store.as_ref(),
                &replayed[..below],
                self.policy.max_file_bytes,
            )
            .await?;
        }
        let rest = &replayed[below..];
        let (Some(first), Some(last)) = (rest.first(), rest.last()) else {
            return Ok(None);
        };
        let rows = self
            .ledger_rows(m, first.id().get(), last.id().get())
            .await?;
        ensure!(rows.len() == rest.len(), "Replay evidence differs");
        for (e, r) in rest.iter().zip(&rows) {
            ensure!(
                r.position == e.id().get()
                    && r.hash == *e.hash().as_bytes()
                    && r.prev_hash == *e.prev_hash().as_bytes(),
                "Replay evidence differs"
            );
            if r.disposition == Disposition::Refused {
                return Ok(Some((e.id(), r.why.clone().unwrap_or_default())));
            }
        }
        Ok(None)
    }

    fn window(&self, envelope: &Envelope) -> Option<i64> {
        match envelope.record() {
            Record::RawPayload(r) => Some(r.t_wall.get()),
            Record::DataGap(g) => Some(g.last_seen.get()),
            _ => None,
        }
        .map(|ms| ms.div_euclid(self.config.window_ms))
    }

    fn bounded_why(&self, why: &str) -> String {
        let mut end = why.len().min(self.policy.max_why_bytes);
        while !why.is_char_boundary(end) {
            end -= 1;
        }
        why[..end].to_owned()
    }

    /// Pack new rows into parts of at most `file_bytes` and `max_rows`, the first after the
    /// rows of `existing` (the active part, on a folder) when they fit together. `Err(offset)`:
    /// the row at `offset` alone is over `file_bytes`.
    fn pack(
        &self,
        existing: Option<&Decoded>,
        new: &Rows<'_>,
    ) -> Result<std::result::Result<Vec<Packed>, usize>> {
        let mut parts = Vec::new();
        let mut offset = 0;
        let mut prev = existing;
        let total = new.batch.num_rows();
        while offset < total {
            let room = self
                .policy
                .max_rows
                .saturating_sub(prev.map_or(0, Decoded::rows));
            let remaining = total - offset;
            let mut n = remaining.min(room).max(1);
            let bytes = loop {
                let slice = new.batch.slice(offset, n);
                let mut batches: Vec<&RecordBatch> =
                    prev.map(|p| p.batches.iter().collect()).unwrap_or_default();
                batches.push(&slice);
                let joined = arrow_select::concat::concat_batches(&new.batch.schema(), batches)?;
                let bytes = self.encoding.write(&joined, new.kv.clone())?;
                if bytes.len() <= self.config.file_bytes {
                    break bytes;
                }
                if n > 1 {
                    n = n.div_ceil(2);
                } else if prev.is_some() {
                    prev = None;
                    n = remaining.min(self.policy.max_rows);
                } else {
                    return Ok(Err(offset));
                }
            };
            parts.push(Packed {
                bytes,
                offset,
                rows: n,
                appended: prev.is_some(),
            });
            prev = None;
            offset += n;
        }
        Ok(Ok(parts))
    }

    /// Write new rows into the open chapter: on a folder appended to the table's active part
    /// when it fits, else (and always on a bucket) as new immutable parts.
    async fn emit(
        &self,
        m: &mut Manifest,
        uploads: &mut Vec<(String, Vec<u8>)>,
        new: Rows<'_>,
    ) -> Result<std::result::Result<(), usize>> {
        let active = if self.store.kind() == Kind::Folder {
            m.open
                .parts
                .iter()
                .rposition(|p| p.table == new.table)
                .filter(|&i| {
                    let p = &m.open.parts[i];
                    // The ledger and raw copy are filed by their part's first position, so
                    // the active one is the table's newest whatever its key.
                    (p.key == new.key || new.table == LEDGER || new.table == RAW)
                        && p.format == new.format
                        && (p.bytes as usize) < self.config.file_bytes
                        && (p.rows as usize) < self.policy.max_rows
                })
        } else {
            None
        };
        let existing = match active {
            Some(i) => {
                let d = self.part(&m.open.parts[i]).await?;
                ensure!(
                    kv_of(&d) == new.kv,
                    "The active part's columns differ from the rows"
                );
                Some(d)
            }
            None => None,
        };
        let packed = match self.pack(existing.as_ref(), &new)? {
            Ok(p) => p,
            Err(offset) => return Ok(Err(offset)),
        };
        for p in packed {
            let positions = &new.positions[p.offset..p.offset + p.rows];
            let mut part = PartRef {
                table: new.table.to_owned(),
                key: new.key.clone(),
                sha: digest(&p.bytes),
                rows: p.rows as u64,
                first: *positions.first().ok_or("An empty part")?,
                last: *positions.last().ok_or("An empty part")?,
                bytes: p.bytes.len() as u64,
                format: new.format.to_owned(),
            };
            if p.appended
                && let Some(i) = active
            {
                let old = m.open.parts.remove(i);
                part.first = old.first;
                part.rows += old.rows;
                part.key = old.key.clone();
                m.retired.push(old.path());
            } else if new.table == LEDGER || new.table == RAW {
                part.key = format!("p={}", part.first);
            }
            uploads.push((part.path(), p.bytes));
            m.open.parts.push(part);
        }
        Ok(Ok(()))
    }

    /// The ledger rows of `fresh`: one per position, through the batch's refused one.
    fn ledger(
        &self,
        batch: &Batch<TypedRow>,
        rows: &BTreeMap<u64, &TypedRow>,
        fresh: &[Envelope],
    ) -> Result<Vec<LedgerRow>> {
        let format = self.writer.profile().cite();
        let not_sent: BTreeMap<u64, &str> = batch
            .not_sent
            .iter()
            .map(|n| (n.at.get(), n.why.as_str()))
            .collect();
        let mut ledger = Vec::with_capacity(fresh.len());
        for e in fresh {
            let at = e.id().get();
            let mut row = LedgerRow {
                position: at,
                hash: *e.hash().as_bytes(),
                prev_hash: *e.prev_hash().as_bytes(),
                kind: e.kind().code(),
                disposition: Disposition::Written,
                table: None,
                why: None,
                format: format.clone(),
                losses: Vec::new(),
                row_sha: None,
            };
            if let Some(typed) = rows.get(&at) {
                row.table = Some(typed.table().to_owned());
                row.losses = typed
                    .losses()
                    .iter()
                    .map(|l| (l.field.clone(), l.reason.to_owned()))
                    .collect();
                row.row_sha = Some(crate::table::typed_row_sha(typed)?);
            } else if let Some(why) = not_sent.get(&at) {
                row.disposition = Disposition::NotSent;
                row.why = Some(self.bounded_why(why));
            } else if let Some((_, why)) = batch.refused.as_ref().filter(|(p, _)| p.get() == at) {
                row.disposition = Disposition::Refused;
                row.why = Some(self.bounded_why(why));
            } else {
                return Err("The writer gave no answer for a record".into());
            }
            let stop = row.disposition == Disposition::Refused;
            ledger.push(row);
            if stop {
                break;
            }
        }
        Ok(ledger)
    }

    /// Plan one batch in memory. `fresh` starts at the frontier and ends at the batch's refused
    /// position (inclusive) or its last.
    async fn plan(
        &self,
        mut m: Manifest,
        batch: &Batch<TypedRow>,
        fresh: &[Envelope],
    ) -> Result<Planned> {
        let format = self.writer.profile().cite();
        let mut uploads = Vec::new();
        let mut chapters = Vec::new();
        let rows: BTreeMap<u64, &TypedRow> =
            batch.items.iter().map(|(p, r)| (p.get(), r)).collect();
        let ledger = self.ledger(batch, &rows, fresh)?;
        let mut done = 0;
        while done < ledger.len() {
            let room = usize::try_from(self.policy.chapter_positions - m.open.rows)?;
            let segment = &ledger[done..ledger.len().min(done + room)];
            let envelopes = &fresh[done..done + segment.len()];
            // Data rows, by table and receipt-time window.
            let mut groups: BTreeMap<(String, i64), Vec<&TypedRow>> = BTreeMap::new();
            for (e, l) in envelopes.iter().zip(segment) {
                let window = self.window(e).or(m.frontier.window).unwrap_or_default();
                m.frontier.window = Some(window);
                if let (Some(t), Some(row)) = (&l.table, rows.get(&l.position)) {
                    groups.entry((t.clone(), window)).or_default().push(row);
                }
            }
            for ((table, window), typed) in groups {
                let positions: Vec<u64> = typed.iter().map(|r| r.audit().position()).collect();
                let (batch, kv) = self.encoding.data_batch(&table, &typed, &self.types)?;
                let new = Rows {
                    table: &table,
                    key: format!("w={}", window.saturating_mul(self.config.window_ms)),
                    format: &format,
                    batch,
                    kv,
                    positions,
                };
                let at = new.positions.clone();
                if let Err(offset) = self.emit(&mut m, &mut uploads, new).await? {
                    let at = SeqId::new(at[offset])?;
                    return Ok(Planned::Oversize(
                        at,
                        format!(
                            "one row of table {table} is larger than the file size of {} bytes",
                            self.config.file_bytes
                        ),
                    ));
                }
            }
            let positions: Vec<u64> = segment.iter().map(|l| l.position).collect();
            let (batch, kv) = self.encoding.ledger_batch(segment)?;
            let new = Rows {
                table: LEDGER,
                key: format!("p={}", positions[0]),
                format: &format,
                batch,
                kv,
                positions,
            };
            self.emit(&mut m, &mut uploads, new)
                .await?
                .map_err(|_| "One ledger row is larger than the file size")?;
            let mut raw = Vec::new();
            for e in envelopes {
                let bytes = e.to_bytes();
                for (chunk, piece) in bytes.chunks(self.policy.raw_chunk_bytes).enumerate() {
                    raw.push(RawRow {
                        position: e.id().get(),
                        hash: *e.hash().as_bytes(),
                        chunk: u16::try_from(chunk)?,
                        bytes: piece.to_vec(),
                    });
                }
            }
            let positions: Vec<u64> = raw.iter().map(|r| r.position).collect();
            let (batch, kv) = self.encoding.raw_batch(&raw)?;
            let new = Rows {
                table: RAW,
                key: format!("p={}", positions[0]),
                format: &format,
                batch,
                kv,
                positions,
            };
            self.emit(&mut m, &mut uploads, new)
                .await?
                .map_err(|_| "One raw chunk is larger than the file size")?;
            let mut digest = hex32(&m.open.digest)?;
            let mut counts = Counts::default();
            for l in segment {
                digest = crate::table::chain(digest, l);
                match l.disposition {
                    Disposition::Written => counts.written += 1,
                    Disposition::NotSent => counts.not_sent += 1,
                    Disposition::Refused => counts.refused += 1,
                }
            }
            m.open.digest = kyubi_fs::hex::encode(&digest);
            m.open.counts.add(&counts)?;
            m.counts.add(&counts)?;
            m.open.rows += segment.len() as u64;
            let last = segment.last().ok_or("An empty segment")?;
            m.frontier.next = last.position + 1;
            m.frontier.last_hash = kyubi_fs::hex::encode(&last.hash);
            if m.open.rows == self.policy.chapter_positions {
                chapters.push(self.seal_chapter(&mut m, last.position, digest)?);
            }
            done += segment.len();
        }
        Ok(Planned::Ready(Box::new(Plan {
            uploads,
            chapters,
            manifest: m,
        })))
    }

    /// Close the open chapter at `last`: its file, and the manifest's head moved to it.
    fn seal_chapter(
        &self,
        m: &mut Manifest,
        last: u64,
        digest: [u8; 32],
    ) -> Result<(String, Vec<u8>)> {
        let previous = m.chapters.head.clone();
        let link = crate::table::link(
            m.open.first,
            last,
            digest,
            m.open.counts.array(),
            previous.as_ref().map(|h| hex32(&h.link)).transpose()?,
        );
        let chapter = Chapter {
            version: 2,
            first: m.open.first,
            last,
            parts: std::mem::take(&mut m.open.parts),
            digest: m.open.digest.clone(),
            counts: m.open.counts,
            previous,
            link: kyubi_fs::hex::encode(&link),
        };
        let head = Head {
            first: chapter.first,
            link: chapter.link.clone(),
        };
        let file = (
            chapter_path(head.first, &head.link),
            crate::manifest::encode(&chapter)?,
        );
        m.chapters.count += 1;
        m.chapters.head = Some(head);
        m.open = Open {
            first: last + 1,
            rows: 0,
            digest: zeros(),
            counts: Counts::default(),
            parts: Vec::new(),
        };
        Ok(file)
    }

    /// Write a closed chapter's file (named by its first position and link, so only the same
    /// rows ever share a name). On a bucket it is created only where none is: one already there
    /// was written by another writer for the same rows, and is adopted when every part it names
    /// is there, else replaced exactly as read. A folder's lease admits no other writer.
    async fn close(&self, name: &str, bytes: Vec<u8>) -> Result<()> {
        if self.store.kind() == Kind::Folder {
            self.store.put(name, bytes, Put::Plain).await?;
            return Ok(());
        }
        if let Written::Done(_) = self.store.put(name, bytes.clone(), Put::Create).await? {
            return Ok(());
        }
        let existing = self
            .store
            .read(name, self.policy.max_chapter_bytes)
            .await?
            .ok_or("An archive chapter disappeared")?;
        if existing.bytes.as_ref() == bytes {
            return Ok(());
        }
        let theirs: Chapter = serde_json::from_slice(&existing.bytes)?;
        let mut whole = true;
        for p in &theirs.parts {
            let listed = self.store.list(&p.path(), None, self.page_bounds()).await?;
            whole &= listed.entries.iter().any(|l| l.name == p.path());
        }
        if whole {
            return Ok(());
        }
        match self
            .store
            .put(name, bytes, Put::Swap(Some(&existing)))
            .await?
        {
            Written::Done(_) => Ok(()),
            Written::Changed => Err(crate::Invalid("Concurrent archive writer").into()),
        }
    }

    /// Files the running scan has counted as held by the filter so far.
    #[cfg(test)]
    pub fn held_so_far(&self) -> u64 {
        self.scan.held
    }

    /// A reason as the manifest keeps it: at most `max_why_bytes`, cut at a character.
    fn reason(&self, why: &str) -> String {
        let mut end = why.len().min(self.policy.max_why_bytes);
        while !why.is_char_boundary(end) {
            end -= 1;
        }
        why[..end].to_owned()
    }

    pub fn page_bounds(&self) -> PageBounds {
        PageBounds {
            keys: self.policy.list_page_keys,
            bytes: self.policy.list_page_bytes,
            depth: self.policy.max_walk_depth,
            entries: self.policy.max_walk_entries,
        }
    }

    /// Bring the filter of the closed chapters' part names up to the manifest's head, reading at
    /// most `sweep_chapters` chapters. Whether it is whole now: nothing is swept before.
    async fn name_chapters(&mut self, m: &Manifest) -> Result<bool> {
        if m.chapters.rewritten != self.named.rewritten
            || self.named.filter.bits.len() != self.policy.named_filter_bytes
        {
            self.named = Named::new(self.policy.named_filter_bytes);
            self.named.rewritten = m.chapters.rewritten;
            // What the scan counted as held was counted against the filter just dropped, and
            // is compared with the names of the new one: the scan begins again at the prefix.
            self.scan.restart();
        }
        if self.named.walk.is_none() && self.named.covered != m.chapters.head {
            self.named.walk = m.chapters.head.clone().map(|target| Walk {
                next: Some(target.clone()),
                target,
                stop: self.named.covered.as_ref().map(|h| h.first),
            });
        }
        if let Some(mut walk) = self.named.walk.take() {
            let mut budget = self.policy.sweep_chapters;
            while let Some(h) = walk.next.clone() {
                if Some(h.first) == walk.stop {
                    walk.next = None;
                    break;
                }
                if budget == 0 {
                    break;
                }
                budget -= 1;
                let (_, c) = self.chapter(&h).await?;
                for p in &c.parts {
                    self.named.filter.insert(&p.sha);
                    self.named.names += 1;
                }
                walk.next = c.previous;
            }
            if walk.next.is_none() {
                self.named.covered = Some(walk.target);
            } else {
                self.named.walk = Some(walk);
            }
        }
        Ok(self.named.walk.is_none() && self.named.covered == m.chapters.head)
    }

    /// After a commit: every `orphan_scan_s` the archive is listed for unused files, a bounded
    /// number of pages per commit, carried on from where it stopped. A folder removes them under
    /// its lease; a bucket only counts them. Between scans a commit lists nothing; the open
    /// chapter's parts and the retired ones are named by the manifest itself, the closed
    /// chapters' by the filter, and nothing is removed until that is whole.
    async fn sweep(&mut self, m: &Manifest) -> Result<()> {
        let now = self.clock.now_ms();
        let folder = self.store.kind() == Kind::Folder;
        let due = self.scan.token.is_some()
            || self.scan.last_ms.is_none_or(|last| {
                now.saturating_sub(last)
                    >= i64::try_from(self.policy.orphan_scan_s)
                        .unwrap_or(i64::MAX)
                        .saturating_mul(1000)
            });
        if !due || !self.name_chapters(m).await? {
            return Ok(());
        }
        let own: BTreeSet<String> = m
            .open
            .parts
            .iter()
            .map(PartRef::path)
            .chain(m.retired.iter().cloned())
            .collect();
        let mut visited = 0u64;
        for _ in 0..self.policy.max_list_pages {
            if visited >= self.policy.max_walk_entries {
                break;
            }
            // The commit's whole budget of directory entries, less what its pages have read:
            // a page stops inside a folder when it is spent.
            let bounds = PageBounds {
                entries: self.policy.max_walk_entries - visited,
                ..self.page_bounds()
            };
            let page = self
                .store
                .list("v2", self.scan.token.as_deref(), bounds)
                .await?;
            visited = visited.saturating_add(page.visited);
            if page.restarted {
                // The store began again at the prefix: what the earlier pages counted is counted
                // again by this one, so it is dropped.
                self.scan.forget_counts();
            }
            self.scan.unreadable = self.scan.unreadable.saturating_add(page.unreadable);
            if self.scan.unreadable_why.is_none() {
                self.scan.unreadable_why = page.unreadable_why.map(|why| self.reason(&why));
            }
            for l in page.entries {
                let Some((_, _, sha)) =
                    crate::manifest::part_path(&l.name, self.policy.max_table_bytes)
                else {
                    continue;
                };
                if own.contains(&l.name) {
                    continue;
                }
                if self.named.filter.holds(&sha) {
                    self.scan.held += 1;
                    continue;
                }
                if folder {
                    self.store.remove(&l.name).await?;
                } else {
                    let r = &mut self.scan.running;
                    r.count += 1;
                    r.bytes += l.bytes;
                    r.oldest_ms = Some(r.oldest_ms.map_or(l.modified_ms, |o| o.min(l.modified_ms)));
                }
            }
            self.scan.token = page.next;
            if self.scan.token.is_none() {
                // A name the filter holds is a closed chapter's part, or debris it cannot tell
                // from one: what it holds beyond the names it was given is reported, so a
                // filter that has filled shows as unknown files, never as none.
                let mut summary = std::mem::take(&mut self.scan.running);
                summary.kept_unknown =
                    std::mem::take(&mut self.scan.held).saturating_sub(self.named.names);
                summary.unreadable = std::mem::take(&mut self.scan.unreadable);
                summary.unreadable_why = self.scan.unreadable_why.take();
                // A folder removed what it found: only what is kept is left to report.
                if folder {
                    summary = Orphans {
                        kept_unknown: summary.kept_unknown,
                        unreadable: summary.unreadable,
                        unreadable_why: summary.unreadable_why,
                        ..Orphans::default()
                    };
                }
                self.scan.summary = Some(summary);
                self.scan.last_ms = Some(now);
                break;
            }
        }
        Ok(())
    }
}

impl Named {
    fn new(filter_bytes: usize) -> Self {
        Self {
            rewritten: 0,
            filter: Filter::new(filter_bytes),
            covered: None,
            walk: None,
            names: 0,
        }
    }
}

/// A Bloom filter over part names, which are already uniform: a part's name is the sha256 of
/// its bytes, so its probes are slices of it and no hash is made. `insert` never fails and
/// `holds` never misses a name inserted.
struct Filter {
    bits: Vec<u8>,
}

impl Filter {
    const PROBES: usize = 8;

    fn new(bytes: usize) -> Self {
        Self {
            bits: vec![0; bytes.max(1)],
        }
    }

    /// The bit positions of a part's name (its 64 hex digits, as 8 words).
    fn probes(&self, sha: &str) -> Vec<(usize, u8)> {
        let total = (self.bits.len() as u64).saturating_mul(8);
        (0..Self::PROBES)
            .map(|i| {
                let word = sha
                    .get(i * 8..i * 8 + 8)
                    .and_then(|w| u32::from_str_radix(w, 16).ok())
                    .unwrap_or_default();
                let bit = u64::from(word) % total;
                (usize::try_from(bit / 8).unwrap_or_default(), 1 << (bit % 8))
            })
            .collect()
    }

    /// Put a name in; whether the filter already held it.
    fn insert(&mut self, sha: &str) -> bool {
        let held = self.holds(sha);
        for (byte, mask) in self.probes(sha) {
            self.bits[byte] |= mask;
        }
        held
    }

    fn holds(&self, sha: &str) -> bool {
        self.probes(sha)
            .into_iter()
            .all(|(byte, mask)| self.bits[byte] & mask != 0)
    }
}
