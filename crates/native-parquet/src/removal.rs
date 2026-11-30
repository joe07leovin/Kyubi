//! The signed removal of a bucket's unused files (docs/designs/parquet-archive-clr.md,
//! Orphans): hold every writer with one conditional swap, delete only what the held manifest and
//! its chapters do not name, optionally merge small parts, then resume. Kyubi never deletes a
//! part on a bucket any other way.
use crate::archive::{Archive, kv_of};
use crate::manifest::{Chapter, Hold, MANIFEST, Manifest, Orphans, PartRef, chapter_path, hex32};
use crate::storage::{Kind, Put, Snapshot, Written};
use crate::table::{Decoded, chain};
use crate::{LEDGER, RAW, Result, digest};
use std::collections::{BTreeMap, BTreeSet};

/// What a removal did.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Report {
    pub deleted: u64,
    /// Names under `v2/` that are not a part file: reported, never deleted.
    pub left: Vec<String>,
    /// Parts merged away (their rows now in fewer parts).
    pub merged: u64,
    /// The listing stopped at `max_list_pages`: run the removal again for the rest.
    pub more: bool,
}

/// Each ledger position's hash, table and `row_sha`: what a merged row must match.
type Expected<'a> = BTreeMap<u64, (&'a [u8; 32], Option<&'a str>, Option<[u8; 32]>)>;

/// One merged part: its bytes, and the row range of the merged rows it holds.
type Repacked = (Vec<u8>, usize, usize);

fn changed() -> crate::BoxError {
    crate::Invalid("The archive manifest changed under the hold; nothing more is deleted").into()
}

impl Archive {
    async fn swap(&self, m: &Manifest, before: &Snapshot) -> Result<Snapshot> {
        let json = crate::manifest::encode(m)?;
        if self
            .store
            .put(MANIFEST, json.clone(), Put::Swap(Some(before)))
            .await?
            == Written::Changed
        {
            return Err(changed());
        }
        let back = self
            .store
            .read(MANIFEST, self.policy.max_manifest_bytes)
            .await?
            .ok_or("Manifest disappeared")?;
        ensure!(back.bytes.as_ref() == json, "Concurrent archive writer");
        Ok(back)
    }

    fn ours(&self, m: &Manifest, hold: &Hold) -> Result<()> {
        self.trust
            .verify(&self.config.log, hold)
            .map_err(|why| format!("This removal is not signed as it must be: {why}"))?;
        ensure!(
            m.hold.as_ref() == Some(hold),
            "The archive's hold is not this removal's"
        );
        Ok(())
    }

    /// Step 1: set the hold, swapped against the manifest as read. From this swap on every
    /// writer's swap fails and every writer reads the hold and is held. A re-run of the same
    /// removal finds its own hold and carries on from the manifest as it is.
    pub async fn hold(&self, hold: &Hold) -> Result<Snapshot> {
        ensure!(
            self.store.kind() == Kind::Bucket,
            "A folder archive is swept under its lease; there is nothing to remove by hand"
        );
        self.trust
            .verify(&self.config.log, hold)
            .map_err(|why| format!("This removal is not signed as it must be: {why}"))?;
        let (snapshot, mut m) = self
            .manifest()
            .await?
            .ok_or("The archive has no manifest")?;
        match &m.hold {
            Some(h) if h == hold => Ok(snapshot),
            Some(h) => Err(format!("Another removal by {} holds this archive", h.signed_by).into()),
            None => {
                m.hold = Some(hold.clone());
                self.swap(&m, &snapshot).await
            }
        }
    }

    /// Every name the held manifest and its chapters name, walked from the head.
    async fn chain(&self, m: &Manifest) -> Result<(BTreeSet<String>, Vec<(Snapshot, Chapter)>)> {
        let mut named: BTreeSet<String> = m.open.parts.iter().map(PartRef::path).collect();
        let mut chapters = Vec::new();
        let mut head = m.chapters.head.clone();
        while let Some(h) = head {
            ensure!(
                (chapters.len() as u64) < m.chapters.count,
                "An archive chapter chain is longer than its count"
            );
            let (s, c) = self.chapter(&h).await?;
            named.extend(c.parts.iter().map(PartRef::path));
            named.insert(chapter_path(c.first, &c.link));
            head = c.previous.clone();
            chapters.push((s, c));
        }
        ensure!(
            chapters.len() as u64 == m.chapters.count,
            "An archive chapter chain is shorter than its count"
        );
        Ok((named, chapters))
    }

    /// Steps 2 to 4 under `hold` (which `before` holds): delete the parts nothing names, then
    /// merge small parts when the hold says so. Returns what it did and the manifest as it
    /// last swapped it, for the resume.
    pub async fn remove(&self, hold: &Hold, before: Snapshot) -> Result<(Report, Snapshot)> {
        let m: Manifest = serde_json::from_slice(&before.bytes)?;
        m.check(&self.config.log, &self.bounds())?;
        self.ours(&m, hold)?;
        let (named, chapters) = self.chain(&m).await?;
        let mut report = Report::default();
        let mut token: Option<String> = None;
        let mut pages = 0;
        loop {
            let page = self
                .store
                .list("v2", token.as_deref(), self.page_bounds())
                .await?;
            for l in page.entries {
                if named.contains(&l.name) || l.name == MANIFEST {
                    continue;
                }
                if crate::manifest::part_path(&l.name, self.policy.max_table_bytes).is_some() {
                    self.store.remove(&l.name).await?;
                    report.deleted += 1;
                } else {
                    report.left.push(l.name);
                }
            }
            pages += 1;
            token = page.next;
            if token.is_none() {
                break;
            }
            if pages >= self.policy.max_list_pages {
                report.more = true;
                break;
            }
        }
        let mut last = before;
        if hold.merge {
            last = self.merge(m, chapters, last, &mut report).await?;
        }
        Ok((report, last))
    }

    /// Merge each chapter's small parts, per table and folder, in position order: the same rows
    /// with the same cells, so every `row_sha`, ledger digest and link stays as it was (checked
    /// before anything is named). Closed chapters are rewritten `If-Match`; the open chapter by
    /// a manifest swap (hold kept); the inputs are then deleted in the same operation.
    async fn merge(
        &self,
        mut m: Manifest,
        chapters: Vec<(Snapshot, Chapter)>,
        before: Snapshot,
        report: &mut Report,
    ) -> Result<Snapshot> {
        let mut inputs = Vec::new();
        for (snapshot, mut c) in chapters {
            let digest = hex32(&c.digest)?;
            let (parts, gone) = self.merged(&c.parts, digest).await?;
            if gone.is_empty() {
                continue;
            }
            c.parts = parts;
            let name = chapter_path(c.first, &c.link);
            if self
                .store
                .put(
                    &name,
                    crate::manifest::encode(&c)?,
                    Put::Swap(Some(&snapshot)),
                )
                .await?
                == Written::Changed
            {
                return Err(changed());
            }
            inputs.extend(gone);
        }
        let digest = hex32(&m.open.digest)?;
        let (parts, gone) = self.merged(&m.open.parts, digest).await?;
        m.open.parts = parts;
        inputs.extend(gone);
        if inputs.is_empty() {
            return Ok(before);
        }
        m.chapters.rewritten += 1;
        let last = self.swap(&m, &before).await?;
        for name in &inputs {
            self.store.remove(name).await?;
            report.merged += 1;
        }
        Ok(last)
    }

    /// One chapter's parts with each group's small parts merged, and the names merged away.
    async fn merged(
        &self,
        parts: &[PartRef],
        ledger_digest: [u8; 32],
    ) -> Result<(Vec<PartRef>, Vec<String>)> {
        let mut groups: BTreeMap<(String, String, String), Vec<&PartRef>> = BTreeMap::new();
        // A data table merges within its window folder; the ledger and raw copy, filed by
        // first position, merge across the chapter (each merged part filed by its own first).
        let own = |t: &str| t == LEDGER || t == RAW;
        for p in parts {
            let key = if own(&p.table) {
                String::new()
            } else {
                p.key.clone()
            };
            groups
                .entry((p.table.clone(), key, p.format.clone()))
                .or_default()
                .push(p);
        }
        let mut ledger = Vec::new();
        for p in parts.iter().filter(|p| p.table == LEDGER) {
            ledger.extend(self.part(p).await?.ledger()?);
        }
        ledger.sort_by_key(|r| r.position);
        let recomputed = ledger.iter().fold([0; 32], chain);
        ensure!(
            recomputed == ledger_digest,
            "A chapter's ledger differs from its digest; nothing is merged"
        );
        let expected: Expected<'_> = ledger
            .iter()
            .map(|r| (r.position, (&r.hash, r.table.as_deref(), r.row_sha)))
            .collect();
        let mut out = Vec::new();
        let mut gone = Vec::new();
        for ((table, key, format), mut group) in groups {
            let small: Vec<&PartRef> = group
                .iter()
                .copied()
                .filter(|p| (p.bytes as usize) < self.config.file_bytes)
                .collect();
            if small.len() < 2 {
                out.extend(group.into_iter().cloned());
                continue;
            }
            group.retain(|p| (p.bytes as usize) >= self.config.file_bytes);
            out.extend(group.into_iter().cloned());
            let mut sorted = small;
            sorted.sort_by_key(|p| p.first);
            let mut decoded = Vec::new();
            for p in &sorted {
                decoded.push(self.part(p).await?);
            }
            let positions = self.positions(&table, &decoded, &expected)?;
            let first = decoded.first().ok_or("An empty merge")?;
            let kv = kv_of(first);
            for d in &decoded {
                ensure!(kv_of(d) == kv, "Parts of one merge differ");
            }
            let schema = first.batches.first().ok_or("An empty part")?.schema();
            let batches: Vec<&arrow_array::RecordBatch> =
                decoded.iter().flat_map(|d| &d.batches).collect();
            let batch = arrow_select::concat::concat_batches(&schema, batches)?;
            let packed = self
                .repack(&batch, &kv)?
                .ok_or("A merged row is larger than the file size")?;
            for (bytes, offset, rows) in packed {
                let at = &positions[offset..offset + rows];
                let first = *at.first().ok_or("An empty part")?;
                let part = PartRef {
                    table: table.clone(),
                    key: if own(&table) {
                        format!("p={first}")
                    } else {
                        key.clone()
                    },
                    sha: digest(&bytes),
                    rows: rows as u64,
                    first,
                    last: *at.last().ok_or("An empty part")?,
                    bytes: bytes.len() as u64,
                    format: format.clone(),
                };
                // Re-read as written: the same rows, row for row, before it is named.
                let again = Decoded::read(bytes::Bytes::from(bytes.clone()), self.policy.max_rows)?;
                self.positions(&table, &[again], &expected)?;
                self.store.put(&part.path(), bytes, Put::Plain).await?;
                out.push(part);
            }
            gone.extend(sorted.iter().map(|p| p.path()));
        }
        Ok((out, gone))
    }

    /// The rows' positions, each checked against the chapter's ledger: a data row by its hash
    /// and `row_sha` recomputed from its cells, a ledger or raw row by its hash.
    fn positions(
        &self,
        table: &str,
        parts: &[Decoded],
        expected: &Expected<'_>,
    ) -> Result<Vec<u64>> {
        let mut out = Vec::new();
        for d in parts {
            if table == LEDGER {
                for r in d.ledger()? {
                    let (hash, _, _) = expected
                        .get(&r.position)
                        .ok_or("A merged row is not in the ledger")?;
                    ensure!(&&r.hash == hash, "A merged row differs from the ledger");
                    out.push(r.position);
                }
            } else if table == RAW {
                for r in d.raw()? {
                    let (hash, _, _) = expected
                        .get(&r.position)
                        .ok_or("A merged row is not in the ledger")?;
                    ensure!(&&r.hash == hash, "A merged row differs from the ledger");
                    out.push(r.position);
                }
            } else {
                for (at, hash, sha) in d.data(&self.encoding)? {
                    let (h, t, s) = expected
                        .get(&at)
                        .ok_or("A merged row is not in the ledger")?;
                    ensure!(
                        hash == kyubi_fs::hex::encode(*h) && *t == Some(table) && *s == Some(sha),
                        "A merged row differs from the ledger"
                    );
                    out.push(at);
                }
            }
        }
        Ok(out)
    }

    /// `batch` packed into parts of at most `file_bytes` and `max_rows` (bytes, offset, rows);
    /// none when one row alone is over.
    fn repack(
        &self,
        batch: &arrow_array::RecordBatch,
        kv: &[parquet::file::metadata::KeyValue],
    ) -> Result<Option<Vec<Repacked>>> {
        let mut out = Vec::new();
        let mut offset = 0;
        while offset < batch.num_rows() {
            let mut n = (batch.num_rows() - offset).min(self.policy.max_rows);
            let bytes = loop {
                let bytes = self.encoding.write(&batch.slice(offset, n), kv.to_vec())?;
                if bytes.len() <= self.config.file_bytes {
                    break bytes;
                }
                if n == 1 {
                    return Ok(None);
                }
                n = n.div_ceil(2);
            };
            out.push((bytes, offset, n));
            offset += n;
        }
        Ok(Some(out))
    }

    /// Step 5: clear the hold, swapped against the last manifest this removal swapped (`last`),
    /// with `orphans` reset to what is left. A `412` here means the manifest changed under the
    /// hold: the removal stops and says so, and deletes nothing more.
    pub async fn resume(&self, hold: &Hold, last: &Snapshot, report: &Report) -> Result<()> {
        let mut m: Manifest = serde_json::from_slice(&last.bytes)?;
        m.check(&self.config.log, &self.bounds())?;
        self.ours(&m, hold)?;
        m.hold = None;
        m.orphans = if report.more {
            m.orphans
        } else {
            Orphans::default()
        };
        self.swap(&m, last).await?;
        Ok(())
    }

    /// A whole signed removal: hold, delete (and merge), resume. A removal killed part way
    /// leaves the hold set; running it again carries on from the manifest as it is.
    pub async fn removal(&self, hold: &Hold) -> Result<Report> {
        let held = self.hold(hold).await?;
        let (report, last) = self.remove(hold, held).await?;
        self.resume(hold, &last, &report).await?;
        Ok(report)
    }
}
