use crate::storage::Snapshot;
use crate::{Invalid, Result};
use crate::{Policy, digest, storage::Destination};
use base64::{Engine, engine::general_purpose::STANDARD};
use kyubi_core::{Envelope, Record};
use kyubi_presentation::arrow::Layout;
use serde::{Deserialize, Serialize};

#[derive(Default, Serialize, Deserialize)]
struct Manifest {
    pending: Option<Pending>,
    files: Vec<Part>,
    // Keeping the superseded name here makes cleanup restartable after publication.
    retired: Option<String>,
}
#[derive(Serialize, Deserialize)]
struct Pending {
    part: Part,
    replace: bool,
    encoded: String,
}
#[derive(Serialize, Deserialize)]
struct Part {
    file: String,
    sha256: String,
    first: u64,
    rows: usize,
    last_hash: String,
    hash_column: String,
    window: Option<i64>,
    window_ms: i64,
    layout: String,
    bytes: usize,
}
fn valid_file(name: &str) -> bool {
    name.strip_suffix(".parquet")
        .is_some_and(|hash| hash.len() == 64 && hash.bytes().all(|c| c.is_ascii_hexdigit()))
}
pub(crate) struct Archive {
    pub destination: Destination,
    pub log: String,
    pub window_ms: i64,
    pub file_bytes: usize,
    pub layout: Layout,
    /// What the layout really writes: each central part with the column name holding it.
    pub written: std::collections::BTreeSet<(String, String)>,
    pub policy: Policy,
}

impl Archive {
    async fn save_manifest(
        &self,
        manifest: &Manifest,
        before: Option<&Snapshot>,
    ) -> Result<Snapshot> {
        let json = serde_json::to_vec(manifest)?;
        let limit = self.policy.max_manifest_bytes;
        ensure!(json.len() <= limit, "Archive manifest capacity reached");
        self.destination
            .publish("manifest.json", json.clone(), before)
            .await?;
        let result = self
            .destination
            .read("manifest.json", limit)
            .await?
            .ok_or("Manifest disappeared")?;
        ensure!(result.bytes.as_ref() == json, "Concurrent archive writer");
        Ok(result)
    }

    async fn finish_pending(&self, manifest: &mut Manifest, before: &Snapshot) -> Result<Snapshot> {
        let pending = manifest
            .pending
            .take()
            .ok_or("Missing publication intent")?;
        let p = pending.part;
        ensure!(
            p.bytes <= self.policy.max_file_bytes
                && valid_file(&p.file)
                && p.file == format!("{}.parquet", p.sha256),
            "Invalid publication intent"
        );
        let bytes = STANDARD.decode(pending.encoded)?;
        ensure!(
            bytes.len() == p.bytes && digest(&bytes) == p.sha256,
            "Pending part digest differs"
        );
        self.destination.publish(&p.file, bytes, None).await?;
        if pending.replace {
            manifest.retired = Some(manifest.files.pop().ok_or("Missing superseded file")?.file);
        }
        manifest.files.push(p);
        self.save_manifest(manifest, Some(before)).await
    }

    fn window(&self, envelope: &Envelope) -> Option<i64> {
        match envelope.record() {
            Record::RawPayload(r) => Some(r.t_wall.get()),
            Record::DataGap(g) => Some(g.last_seen.get()),
            _ => None,
        }
        .map(|ms| ms.div_euclid(self.window_ms))
    }

    pub async fn deliver(&self, mut rows: &[Envelope]) -> Result<()> {
        let _lease = self.destination.lock()?;
        let limit = self.policy.max_manifest_bytes;
        let mut snapshot = self.destination.read("manifest.json", limit).await?;
        let mut manifest: Manifest = match &snapshot {
            Some(s) => serde_json::from_slice(&s.bytes)?,
            None => Manifest::default(),
        };
        if manifest.pending.is_some() {
            snapshot = Some(
                self.finish_pending(&mut manifest, snapshot.as_ref().ok_or("Missing manifest")?)
                    .await?,
            );
        }
        let mut expected = None;
        for p in &manifest.files {
            ensure!(
                valid_file(&p.file)
                    && p.file == format!("{}.parquet", p.sha256)
                    && p.rows > 0
                    && p.rows <= self.policy.max_rows
                    && expected.is_none_or(|id| id == p.first),
                "Invalid archive manifest"
            );
            expected = Some(
                p.first
                    .checked_add(p.rows as u64)
                    .ok_or("Sequence overflow")?,
            );
        }
        for pair in rows.windows(2) {
            ensure!(
                pair[0].id().next()? == pair[1].id() && pair[0].hash() == pair[1].prev_hash(),
                "Noncontiguous sealed batch"
            );
        }
        while let Some(r) = rows
            .first()
            .filter(|r| expected.is_some_and(|next| r.id().get() < next))
        {
            let index = manifest.files.partition_point(|p| p.first <= r.id().get());
            let p = index
                .checked_sub(1)
                .and_then(|i| manifest.files.get(i))
                .ok_or("Replay predates archive")?;
            let offset = usize::try_from(r.id().get() - p.first)?;
            let count = (p.rows - offset).min(rows.len());
            let end = offset + count - 1;
            let last = &rows[count - 1];
            let data = self
                .destination
                .read(&p.file, self.policy.max_file_bytes)
                .await?
                .ok_or("Missing replay file")?;
            ensure!(
                digest(&data.bytes) == p.sha256
                    && crate::part::verifies(data.bytes, &p.hash_column, end, last)?,
                "Replay evidence differs"
            );
            rows = &rows[count..];
        }
        let schema = digest(&serde_json::to_vec(&self.layout.columns)?);
        loop {
            if let Some(name) = manifest.retired.take() {
                ensure!(
                    valid_file(&name) && !manifest.files.iter().any(|f| f.file == name),
                    "Invalid retired filename"
                );
                self.destination.remove(&name).await?;
            }
            let Some(first) = rows.first() else {
                return Ok(());
            };
            if manifest.files.is_empty() && first.id() != kyubi_core::SeqId::FIRST {
                return Err(kyubi_sink_process::Error::Refused {
                    at: first.id(),
                    reason: "An empty archive must begin with the first sealed record".into(),
                }
                .into());
            }
            let window = self.window(first);
            let last = manifest.files.last();
            if let Some(part) = last {
                ensure!(
                    part.first.checked_add(part.rows as u64) == Some(first.id().get())
                        && part.last_hash == first.prev_hash().to_string(),
                    "Archive frontier differs from sealed batch"
                );
            }
            let mut active = last.filter(|p| {
                p.window == window
                    && p.window_ms == self.window_ms
                    && p.layout == schema
                    && p.rows < self.policy.max_rows
                    && p.bytes <= self.file_bytes
            });
            let mut previous = None;
            if let Some(p) = active {
                let old = self
                    .destination
                    .read(&p.file, self.file_bytes)
                    .await?
                    .ok_or("Missing active part")?;
                ensure!(digest(&old.bytes) == p.sha256, "Active part digest differs");
                previous = Some(old.bytes);
            }
            let window_rows = rows.iter().take_while(|r| self.window(r) == window).count();
            let mut n = window_rows.min(self.policy.max_rows - active.map_or(0, |p| p.rows));
            let bytes = loop {
                let candidate = crate::part::encode(
                    &self.log,
                    previous.clone(),
                    &rows[..n],
                    &self.layout,
                    self.policy.max_rows,
                )?;
                if candidate.len() <= self.file_bytes {
                    break candidate;
                }
                if n > 1 {
                    n = n.div_ceil(2);
                } else if active.take().is_some() {
                    previous = None;
                    n = window_rows.min(self.policy.max_rows);
                } else {
                    return Err(
                        Invalid("One sealed row exceeds the configured Parquet file size").into(),
                    );
                }
            };
            let sha256 = digest(&bytes);
            let file = format!("{sha256}.parquet");
            let part = Part {
                file: file.clone(),
                sha256,
                bytes: bytes.len(),
                first: active.map_or(first.id().get(), |p| p.first),
                rows: active.map_or(0, |p| p.rows) + n,
                last_hash: rows[n - 1].hash().to_string(),
                hash_column: self.layout.columns["evidence_hash"].clone(),
                window,
                window_ms: self.window_ms,
                layout: schema.clone(),
            };
            manifest.pending = Some(Pending {
                part,
                replace: active.is_some(),
                encoded: STANDARD.encode(bytes),
            });
            let intent = self.save_manifest(&manifest, snapshot.as_ref()).await?;
            snapshot = Some(self.finish_pending(&mut manifest, &intent).await?);
            rows = &rows[n..];
        }
    }
}
