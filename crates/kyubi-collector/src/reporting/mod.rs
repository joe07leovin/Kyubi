//! Report by exception at the collector's sealing boundary. A plan changes comparison state
//! only after its records are durable. Folded input receives a compact sealed receipt in the
//! same batch, so a crash cannot acknowledge counts that only existed in memory.
mod compare;
mod policy;
use compare::State;
use kyubi_core::{ChannelId, Record, SeqId};
use kyubi_observation_contract::{FoldedReadings, ReportingPolicy};
pub use policy::Policy;
use std::collections::BTreeMap;

pub(crate) struct Folder {
    policy: Policy,
    states: BTreeMap<ChannelId, State>,
    warned: bool,
}
pub(crate) struct Plan {
    pub records: Vec<Record>,
    updates: BTreeMap<ChannelId, Option<State>>,
    reset: bool,
    conservative: bool,
}
fn push(out: &mut Vec<Record>, base: u64, record: Record) -> anyhow::Result<SeqId> {
    let next = u64::try_from(out.len())?
        .checked_add(1)
        .and_then(|n| base.checked_add(n))
        .ok_or_else(|| anyhow::anyhow!("reporting sequence exhausted"))?;
    let seq = SeqId::new(next)?;
    out.push(record);
    Ok(seq)
}
struct Pending {
    receipt: FoldedReadings,
    last: usize,
}
fn flush(
    pending: &mut BTreeMap<ChannelId, Pending>,
    id: ChannelId,
    out: &mut Vec<Record>,
    base: u64,
    batch: &[Record],
) -> anyhow::Result<()> {
    if let Some(mut item) = pending.remove(&id) {
        let Some(Record::RawPayload(last)) = batch.get(item.last) else {
            return Err(anyhow::anyhow!("invalid fold input index"));
        };
        item.receipt.last = last.clone();
        push(out, base, Record::of(&item.receipt)?)?;
    }
    Ok(())
}
fn flush_all(
    pending: &mut BTreeMap<ChannelId, Pending>,
    out: &mut Vec<Record>,
    base: u64,
    batch: &[Record],
) -> anyhow::Result<()> {
    let keys: Vec<_> = pending.keys().copied().collect();
    for id in keys {
        flush(pending, id, out, base, batch)?;
    }
    Ok(())
}
impl Folder {
    pub(crate) fn new(policy: Policy) -> Self {
        Self {
            policy,
            states: BTreeMap::new(),
            warned: false,
        }
    }
    pub(crate) fn policy_record(&self) -> anyhow::Result<Record> {
        Ok(Record::of(&ReportingPolicy {
            digest: self.policy.digest,
            evidence: self.policy.evidence.clone(),
        })?)
    }
    fn state(
        &self,
        updates: &BTreeMap<ChannelId, Option<State>>,
        reset: bool,
        id: &ChannelId,
    ) -> Option<State> {
        updates.get(id).copied().unwrap_or_else(|| {
            if reset {
                None
            } else {
                self.states.get(id).copied()
            }
        })
    }
    pub(crate) fn plan(
        &self,
        batch: Vec<Record>,
        head: Option<SeqId>,
        budget: kyubi_wal::BatchPolicy,
    ) -> anyhow::Result<Plan> {
        let base = head.map_or(0, SeqId::get);
        let mut records = Vec::new();
        let mut pending = BTreeMap::new();
        let mut updates = BTreeMap::new();
        let mut reset = false;
        let mut entries = self.states.len();
        let mut conservative = false;
        for (input, record) in batch.iter().enumerate() {
            match record {
                Record::RawPayload(r) => {
                    let id = r.channel.id();
                    let band = self.policy.band(id);
                    let old = self.state(&updates, reset, &id);
                    // Recovered historical values retain every original reading and cannot become
                    // a live comparison baseline. A later live value begins a new baseline.
                    if r.late.is_some() {
                        flush(&mut pending, id, &mut records, base, &batch)?;
                        if old.is_some() {
                            entries -= 1;
                        }
                        updates.insert(id, None);
                        push(&mut records, base, record.clone())?;
                        continue;
                    }
                    let next = compare::capture(&self.policy, band, r, SeqId::FIRST);
                    if let (Some(old), Some(next)) = (old, next)
                        && !old.must_seal(&next, band)
                    {
                        let receipt = pending.entry(id).or_insert_with(|| Pending {
                            receipt: FoldedReadings {
                                channel: id,
                                baseline: old.seq,
                                count: 0,
                                since: r.t_wall,
                                until: r.t_wall,
                                run: r.run,
                                first_mono: r.t_mono.get(),
                                last_mono: r.t_mono.get(),
                                policy: self.policy.digest,
                                message_ids: Vec::new(),
                                last: r.clone(),
                            },
                            last: input,
                        });
                        updates.insert(
                            id,
                            Some(State {
                                last_mono: next.mono,
                                ..old
                            }),
                        );
                        receipt.last = input;
                        let receipt = &mut receipt.receipt;
                        receipt.count = receipt
                            .count
                            .checked_add(1)
                            .ok_or_else(|| anyhow::anyhow!("fold count overflow"))?;
                        receipt.until = r.t_wall;
                        receipt.last_mono = r.t_mono.get();
                        if let Some(id) = r.source_id.clone() {
                            receipt.message_ids.push(id);
                        }
                        continue;
                    }
                    flush(&mut pending, id, &mut records, base, &batch)?;
                    let seq = push(&mut records, base, record.clone())?;
                    if let Some(mut next) = next {
                        next.seq = seq;
                        if old.is_some() || entries < self.policy.limits.points.get() {
                            if old.is_none() {
                                entries += 1;
                            }
                            updates.insert(id, Some(next));
                        } else {
                            conservative = true;
                        }
                        if next.scale.is_none() && band.absolute != 0.0 {
                            conservative = true;
                        }
                    } else {
                        if old.is_some() {
                            entries -= 1;
                        }
                        updates.insert(id, None);
                        conservative = true;
                    }
                }
                Record::DataGap(gap) => {
                    flush(&mut pending, gap.channel, &mut records, base, &batch)?;
                    if self.state(&updates, reset, &gap.channel).is_some() {
                        entries -= 1;
                    }
                    updates.insert(gap.channel, None);
                    push(&mut records, base, record.clone())?;
                }
                Record::SourcePosition(_) => {
                    // All counts precede this source's durable replay receipt. Nothing
                    // is acknowledged at the source while its only evidence is a RAM count.
                    flush_all(&mut pending, &mut records, base, &batch)?;
                    push(&mut records, base, record.clone())?;
                }
                _ => {
                    flush_all(&mut pending, &mut records, base, &batch)?;
                    updates.clear();
                    reset = true;
                    entries = 0;
                    push(&mut records, base, record.clone())?;
                }
            }
        }
        flush_all(&mut pending, &mut records, base, &batch)?;
        // Accounting can cost more than a tiny original payload. In a tight batch budget,
        // keep the complete original input; never loop retrying an expanded, unwriteable batch.
        let fits = records
            .iter()
            .map(kyubi_wal::batcher::framed_len)
            .try_fold(0usize, |n, size| n.checked_add(size))
            .is_some_and(|n| n <= budget.max_bytes && records.len() <= budget.max_records);
        if !fits {
            return Ok(Plan {
                records: batch,
                updates: BTreeMap::new(),
                reset: true,
                conservative: true,
            });
        }
        Ok(Plan {
            records,
            updates,
            reset,
            conservative,
        })
    }
    pub(crate) fn commit(&mut self, plan: Plan) {
        if plan.reset {
            self.states.clear();
        }
        for (id, value) in plan.updates {
            match value {
                Some(value) => {
                    self.states.insert(id, value);
                }
                None => {
                    self.states.remove(&id);
                }
            }
        }
        if plan.conservative && !self.warned {
            self.warned = true;
            tracing::warn!(
                "reporting comparison/batch capacity or units unavailable; affected changes are kept in full"
            );
        }
    }
}
#[cfg(test)]
mod tests;
