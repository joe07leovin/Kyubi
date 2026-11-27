//! Async log integration over existing ports. Replay has no writer parameter.
use crate::{model::Model, runtime::Engine};
use kyubi_core::{Envelope, Limit, LogId, LogStore, Record, RowReader, SeqId};
use kyubi_retry::Clock;
use kyubi_rules_contract::rules::{Position, RulesRecord, Tick};
use std::{collections::BTreeMap, sync::Arc};

/// Host failures preserve storage/evaluator causes.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// Source/log reader failure.
    #[error(transparent)]
    Read(#[from] kyubi_core::ReadError),
    /// Durable output failure.
    #[error(transparent)]
    Store(#[from] kyubi_core::LogStoreError),
    /// Evaluator admission/state failure.
    #[error(transparent)]
    Engine(#[from] crate::runtime::Error),
    /// Core sequence/bound refusal.
    #[error(transparent)]
    Value(#[from] kyubi_core::ValueError),
    /// Evaluation worker failed.
    #[error(transparent)]
    Worker(#[from] tokio::task::JoinError),
    /// An existing tail does not match deterministic reconstruction.
    #[error("rules recovery fork at sequence {0}")]
    Fork(u64),
    /// The input ended before its recorded position.
    #[error("input log {0} is missing evidence required by the tick")]
    Missing(LogId),
    /// A bounded replay cannot invent time-only triggers.
    #[error("time-only triggers require sealed ticks in range {start}..{end}")]
    DerivedTime {
        /// Inclusive start of the unticked range.
        start: i64,
        /// Inclusive end of the unticked range.
        end: i64,
    },
    /// Caller did not supply the required source log.
    #[error("missing source reader: {0}")]
    Source(LogId),
    /// Captured time cannot fit a millisecond timestamp.
    #[error("clock timestamp overflow")]
    Clock,
}
/// Existing reader ports keyed by their canonical log identity.
pub type Readers = BTreeMap<LogId, Arc<dyn RowReader>>;
async fn inputs(
    engine: &Engine,
    tick: &Tick,
    readers: &Readers,
    page: Limit,
) -> Result<BTreeMap<LogId, Vec<Envelope>>, Error> {
    let positions = engine
        .positions()
        .into_iter()
        .map(|p| (p.log, p.seq))
        .collect::<BTreeMap<_, _>>();
    let requested = tick.positions.iter().try_fold(0u64, |total, p| {
        total.checked_add(
            p.seq
                .saturating_sub(positions.get(&p.log).copied().unwrap_or(0)),
        )
    });
    if requested.is_none_or(|n| n > engine.policy.input_records_per_tick as u64) {
        return Err(crate::runtime::Error::Evidence(
            "input_records_per_tick exceeded; bookmark not advanced".into(),
        )
        .into());
    }
    let mut rows = BTreeMap::new();
    for position in &tick.positions {
        let reader = readers
            .get(&position.log)
            .ok_or_else(|| Error::Source(position.log.clone()))?;
        let mut seq = positions.get(&position.log).copied().unwrap_or(0);
        let mut records = Vec::new();
        while seq < position.seq {
            // Only the rows the tick names: a page past its position is read and thrown away,
            // and recovery replays every tick (audit N11).
            let wanted = u32::try_from(position.seq - seq).unwrap_or(u32::MAX);
            let limit = Limit::new(page.get().min(wanted))?;
            let batch = reader.rows_since(SeqId::new(seq).ok(), limit).await?;
            let mut count = 0;
            for e in batch
                .into_iter()
                .take_while(|e| e.id().get() <= position.seq)
            {
                seq = e.id().get();
                records.push(e);
                count += 1;
            }
            if count == 0 {
                return Err(Error::Missing(position.log.clone()));
            }
        }
        unreadable_refused(&records)?;
        rows.insert(position.log.clone(), records);
    }
    Ok(rows)
}
/// Capture a tick using the one injected clock and read-only durable heads.
/// The supplied epoch maps the clock's monotonic origin to UTC milliseconds.
/// # Errors
/// Propagates head failures and timestamp overflow; no output is written.
pub async fn capture(
    clock: &dyn Clock,
    epoch: i64,
    interval: i64,
    readers: &Readers,
) -> Result<Tick, Error> {
    if interval <= 0 {
        return Err(Error::Clock);
    }
    let elapsed = i64::try_from(clock.now().as_millis()).map_err(|_| Error::Clock)?;
    let now = epoch.checked_add(elapsed).ok_or(Error::Clock)?;
    let event_time = now
        .div_euclid(interval)
        .checked_mul(interval)
        .ok_or(Error::Clock)?;
    let mut positions = Vec::new();
    for (log, reader) in readers {
        positions.push(Position {
            log: log.clone(),
            seq: reader.head().await?.map(|h| h.id().get()).unwrap_or(0),
        });
    }
    Ok(Tick {
        event_time,
        positions,
    })
}
/// Evaluate and seal one tick. Engine state advances only after the durable append succeeds.
/// CPU work should be run by the composition root on its owned blocking worker; this async
/// boundary itself performs only reader/writer port operations.
/// # Errors
/// Propagates source failures, admission failures and output append/fork failures.
pub async fn advance(
    engine: &mut Engine,
    tick: Tick,
    readers: &Readers,
    writer: &mut dyn LogStore,
    model: Arc<dyn Model>,
    page: Limit,
) -> Result<Vec<Envelope>, Error> {
    let rows = inputs(engine, &tick, readers, page).await?;
    if writer.log() != &engine.log {
        return Err(Error::Fork(0));
    }
    let previous = engine.head();
    let (expected, undo) = evaluate(engine, tick, rows, model).await?;
    let started = engine.clock();
    match seal(writer, previous, &expected).await {
        Ok(()) => {
            engine.record_append(engine.clock().saturating_sub(started));
            engine.commit(undo);
            Ok(expected)
        }
        Err(error) => {
            // Engine state advances only after the durable append succeeds.
            engine.rollback(undo);
            Err(error)
        }
    }
}
async fn seal(
    writer: &mut dyn LogStore,
    previous: Option<kyubi_core::ChainHead>,
    expected: &[Envelope],
) -> Result<(), Error> {
    let head = writer.checked_head()?;
    let already = if head == previous {
        0
    } else {
        let head = head.ok_or(Error::Fork(0))?;
        expected
            .iter()
            .position(|e| kyubi_core::ChainHead::of(e) == head)
            .map(|i| i + 1)
            .ok_or(Error::Fork(head.id().get()))?
    };
    // A durable prefix may survive an interrupted append. Its chain head commits
    // to every preceding byte, so only the missing deterministic suffix is sealed.
    if already < expected.len() {
        let sealed = writer
            .append(
                expected[already..]
                    .iter()
                    .map(|e| e.record().clone())
                    .collect(),
            )
            .await?;
        if sealed != expected[already..] {
            return Err(Error::Fork(
                sealed.first().map(|e| e.id().get()).unwrap_or(0),
            ));
        }
    }
    Ok(())
}
/// Deterministic replay report. It deliberately has no output-log writer capability.
#[derive(Debug, Clone)]
pub struct Report {
    /// Evidence generated into the report only, not into the live rules log.
    pub records: Vec<Envelope>,
    /// Whether time had to be derived from readings instead of recorded ticks.
    pub derived_time: bool,
}
/// Replay the exact captured positions of an existing tick series.
/// # Errors
/// Propagates missing input records, invalid ticks and evaluation failures.
pub async fn replay(
    mut engine: Engine,
    ticks: &[Tick],
    readers: &Readers,
    model: Arc<dyn Model>,
    page: Limit,
) -> Result<Report, Error> {
    let mut records = Vec::new();
    for tick in ticks {
        let output = replay_tick(&mut engine, tick, readers, model.clone(), page).await?;
        if records.len().saturating_add(output.len()) > engine.policy.report_records {
            return Err(crate::runtime::Error::Evidence(
                "replay report record budget exceeded".into(),
            )
            .into());
        }
        records.extend(output);
    }
    Ok(Report {
        records,
        derived_time: false,
    })
}
/// Re-evaluate one recorded tick without a live writer, retaining state for the next tick.
///
/// # Errors
/// Refuses invalid ticks, unavailable evidence, and the engine's work limits.
pub async fn replay_tick(
    engine: &mut Engine,
    tick: &Tick,
    readers: &Readers,
    model: Arc<dyn Model>,
    page: Limit,
) -> Result<Vec<Envelope>, Error> {
    let rows = inputs(engine, tick, readers, page).await?;
    let (output, undo) = evaluate(engine, tick.clone(), rows, model).await?;
    engine.commit(undo);
    Ok(output)
}

/// Recover a partial rules tail by comparing every reconstructed record, not just results.
/// This also deduplicates ticks, incidents, skips, health transitions and checkpoint records.
/// # Errors
/// Refuses a fork or missing input and propagates durable write failures.
pub async fn recover(
    engine: &mut Engine,
    readers: &Readers,
    writer: &mut dyn LogStore,
    model: Arc<dyn Model>,
    page: Limit,
) -> Result<(), Error> {
    let page = Limit::new(
        page.get()
            .min(u32::try_from(engine.policy.output_records_per_tick).unwrap_or(u32::MAX)),
    )?;
    let head = writer.checked_head()?.map(|h| h.id().get()).unwrap_or(0);
    let mut end = head;
    let mut resume = 0;
    while end > 0 {
        let transaction = previous_transaction(writer, end, page, engine).await?;
        let first = transaction.first().ok_or(Error::Fork(end))?.id().get();
        let group = transaction
            .iter()
            .filter(|e| {
                matches!(
                    crate::rules_of(e.record()),
                    Some(RulesRecord::RuleCheckpoint(_))
                )
            })
            .cloned()
            .collect::<Vec<_>>();
        if !group.is_empty() {
            if group.iter().any(|e| {
                matches!(crate::rules_of(e.record()), Some(RulesRecord::RuleCheckpoint(c))
                if c.state_format != crate::runtime::checkpoint::STATE_FORMAT)
            }) {
                // Only tick positions are needed before the unreadable transaction.
                // Forgotten incident/latch/cooldown history stays explicitly unknown.
                let now = transaction
                    .iter()
                    .find_map(|e| match crate::rules_of(e.record()) {
                        Some(RulesRecord::Tick(t)) => Some(t.event_time),
                        _ => None,
                    })
                    .ok_or(Error::Fork(first))?;
                let floor =
                    now.saturating_sub(engine.plans.iter().map(|p| p.horizon).max().unwrap_or(0));
                let mut prior = first.saturating_sub(1);
                let mut ticks = Vec::new();
                while prior > 0 {
                    let old = previous_transaction(writer, prior, page, engine).await?;
                    prior = old
                        .first()
                        .ok_or(Error::Fork(prior))?
                        .id()
                        .get()
                        .saturating_sub(1);
                    if let Some(tick) = old
                        .into_iter()
                        .find(|e| matches!(crate::rules_of(e.record()), Some(RulesRecord::Tick(_))))
                    {
                        let reached = matches!(crate::rules_of(tick.record()), Some(RulesRecord::Tick(t)) if t.event_time < floor);
                        ticks.push(tick);
                        if ticks.len() > engine.policy.output_records_per_tick {
                            return Err(recovery_budget());
                        }
                        if reached {
                            break;
                        }
                    }
                }
                ticks.reverse();
                ticks.extend(transaction);
                check_recovery_buffer(&ticks, engine)?;
                recover_slice(engine, &ticks, readers, writer, model.clone(), page).await?;
                resume = end;
                break;
            }
            let probe = engine.clone();
            let candidate = group.clone();
            if tokio::task::spawn_blocking(move || probe.checkpoint_evidence(&candidate))
                .await?
                .is_ok()
            {
                recover_slice(engine, &group, readers, writer, model.clone(), page).await?;
                resume = group.last().ok_or(Error::Fork(end))?.id().get();
                break;
            }
        }
        end = first.saturating_sub(1);
    }
    while resume < head {
        let mut transaction = Vec::new();
        let mut cursor = resume;
        'read: loop {
            let rows = rules_page(writer, cursor + 1, head, page).await?;
            if rows.is_empty() {
                break;
            }
            for envelope in rows {
                if !transaction.is_empty()
                    && matches!(
                        crate::rules_of(envelope.record()),
                        Some(RulesRecord::Tick(_))
                    )
                {
                    break 'read;
                }
                cursor = envelope.id().get();
                transaction.push(envelope);
                check_recovery_buffer(&transaction, engine)?;
            }
            if cursor == head {
                break;
            }
        }
        if transaction.is_empty() {
            return Err(Error::Fork(resume));
        }
        recover_slice(engine, &transaction, readers, writer, model.clone(), page).await?;
        resume = cursor;
    }
    Ok(())
}
fn recovery_budget() -> Error {
    crate::runtime::Error::Evidence(
        "rules recovery transaction exceeds configured record/state budget".into(),
    )
    .into()
}
fn check_recovery_buffer(rows: &[Envelope], engine: &Engine) -> Result<(), Error> {
    if rows.len() > engine.policy.output_records_per_tick {
        return Err(recovery_budget());
    }
    Ok(())
}
async fn rules_page(
    store: &dyn LogStore,
    start: u64,
    end: u64,
    page: Limit,
) -> Result<Vec<Envelope>, Error> {
    let mut stream = store.replay(SeqId::new(start)?);
    let mut rows = Vec::new();
    while rows.len() < page.get() as usize {
        let Some(row) = std::future::poll_fn(|cx| stream.as_mut().poll_next(cx)).await else {
            break;
        };
        let row = row?;
        if row.id().get() > end {
            break;
        }
        if row.id().get() != start + rows.len() as u64 {
            return Err(Error::Fork(row.id().get()));
        }
        rows.push(row);
    }
    unreadable_refused(&rows)?;
    Ok(rows)
}
/// A rules record that its owner cannot open stops the engine where the log is read.
fn unreadable_refused(rows: &[Envelope]) -> Result<(), Error> {
    crate::readable(rows).map_err(|error| {
        Error::Engine(kyubi_rules_contract::rules::RulesError::Sealed(error).into())
    })
}
async fn previous_transaction(
    store: &dyn LogStore,
    end: u64,
    page: Limit,
    engine: &Engine,
) -> Result<Vec<Envelope>, Error> {
    let mut cursor = end;
    let mut rows = Vec::new();
    while cursor > 0 {
        let start = cursor.saturating_sub(u64::from(page.get()) - 1).max(1);
        let batch = rules_page(store, start, cursor, page).await?;
        if batch.is_empty() {
            return Err(Error::Fork(cursor));
        }
        for row in batch.into_iter().rev() {
            let is_tick = matches!(crate::rules_of(row.record()), Some(RulesRecord::Tick(_)));
            rows.push(row);
            check_recovery_buffer(&rows, engine)?;
            if is_tick {
                rows.reverse();
                return Ok(rows);
            }
        }
        cursor = start - 1;
    }
    rows.reverse();
    Ok(rows)
}

async fn recover_slice(
    engine: &mut Engine,
    existing: &[Envelope],
    readers: &Readers,
    writer: &mut dyn LogStore,
    model: Arc<dyn Model>,
    page: Limit,
) -> Result<(), Error> {
    let mut at = 0;
    // A partial group is deliberately skipped: replay the preceding tick/group so all
    // record kinds, including missing sibling checkpoints, are deduplicated uniformly.
    let mut end = existing.len();
    while end > 0 {
        if !matches!(
            crate::rules_of(existing[end - 1].record()),
            Some(RulesRecord::RuleCheckpoint(_))
        ) {
            end -= 1;
            continue;
        }
        let mut start = end - 1;
        while start > 0
            && matches!(
                crate::rules_of(existing[start - 1].record()),
                Some(RulesRecord::RuleCheckpoint(_))
            )
        {
            start -= 1;
        }
        if existing[start..end].iter().any(|e|matches!(crate::rules_of(e.record()), Some(RulesRecord::RuleCheckpoint(c)) if c.state_format!=crate::runtime::checkpoint::STATE_FORMAT)) {
            return recover_unreadable(engine,existing,existing[start..end].iter().rposition(|e|matches!(crate::rules_of(e.record()), Some(RulesRecord::RuleCheckpoint(c)) if c.state_format!=crate::runtime::checkpoint::STATE_FORMAT)).map(|i|start+i).ok_or(Error::Fork(existing[start].id().get()))?,readers,writer,model,page).await;
        }
        let probe = engine.clone();
        let group = existing[start..end].to_vec();
        let references =
            tokio::task::spawn_blocking(move || probe.checkpoint_evidence(&group)).await?;
        if let Ok(references) = references {
            let mut evidence = BTreeMap::new();
            for reference in references {
                let reader = readers
                    .get(&reference.log)
                    .ok_or_else(|| Error::Source(reference.log.clone()))?;
                let rows = reader
                    .rows_since(SeqId::new(reference.seq.get() - 1).ok(), Limit::new(1)?)
                    .await?;
                let row = rows
                    .into_iter()
                    .next()
                    .filter(|e| e.id() == reference.seq)
                    .ok_or_else(|| Error::Missing(reference.log.clone()))?;
                evidence.insert((reference.log, reference.seq), row);
            }
            let mut proposed = engine.clone();
            let group = existing[start..end].to_vec();
            *engine = tokio::task::spawn_blocking(move || {
                proposed.restore(&group, &evidence)?;
                Ok::<_, crate::runtime::Error>(proposed)
            })
            .await??;
            at = end;
            break;
        }
        end = start;
    }
    while at < existing.len() {
        let Some(RulesRecord::Tick(tick)) = crate::rules_of(existing[at].record()) else {
            return Err(Error::Fork(existing[at].id().get()));
        };
        let rows = inputs(engine, &tick, readers, page).await?;
        let (expected, undo) = evaluate(engine, tick.clone(), rows, model.clone()).await?;
        let mut missing = Vec::new();
        let mut fork = None;
        for envelope in expected {
            if let Some(stored) = existing.get(at) {
                if stored != &envelope {
                    fork = Some(stored.id().get());
                    break;
                }
                at += 1;
            } else {
                missing.push(envelope);
            }
        }
        if let Some(seq) = fork {
            engine.rollback(undo);
            return Err(Error::Fork(seq));
        }
        if !missing.is_empty() {
            let sealed = match writer
                .append(missing.iter().map(|e| e.record().clone()).collect())
                .await
            {
                Ok(sealed) => sealed,
                Err(error) => {
                    engine.rollback(undo);
                    return Err(error.into());
                }
            };
            if sealed != missing {
                engine.rollback(undo);
                return Err(Error::Fork(
                    sealed.first().map(|e| e.id().get()).unwrap_or(0),
                ));
            }
        }
        engine.commit(undo);
    }
    Ok(())
}

async fn exact(readers: &Readers, reference: &kyubi_core::RecordRef) -> Result<Envelope, Error> {
    let reader = readers
        .get(&reference.log)
        .ok_or_else(|| Error::Source(reference.log.clone()))?;
    reader
        .rows_since(SeqId::new(reference.seq.get() - 1).ok(), Limit::new(1)?)
        .await?
        .into_iter()
        .next()
        .filter(|e| e.id() == reference.seq)
        .ok_or_else(|| Error::Missing(reference.log.clone()))
}
async fn recover_unreadable(
    engine: &mut Engine,
    existing: &[Envelope],
    index: usize,
    readers: &Readers,
    writer: &mut dyn LogStore,
    model: Arc<dyn Model>,
    page: Limit,
) -> Result<(), Error> {
    let ticks = existing
        .iter()
        .filter_map(|e| {
            if let Some(RulesRecord::Tick(t)) = crate::rules_of(e.record()) {
                Some(t)
            } else {
                None
            }
        })
        .collect::<Vec<_>>();
    let tick = ticks
        .last()
        .ok_or(Error::Fork(existing[index].id().get()))?
        .to_owned()
        .clone();
    let floor = tick
        .event_time
        .saturating_sub(engine.plans.iter().map(|p| p.horizon).max().unwrap_or(0));
    let lower = ticks
        .iter()
        .rev()
        .find(|t| t.event_time < floor)
        .map(|t| t.positions.clone())
        .unwrap_or_default();
    let cursor = engine.recovery_cursor(&lower);
    let rows = inputs(&cursor, &tick, readers, page).await?;
    let mut input_heads = BTreeMap::new();
    let mut evidence = BTreeMap::new();
    for position in &tick.positions {
        let mut seq = lower
            .iter()
            .find(|p| p.log == position.log)
            .map(|p| p.seq)
            .unwrap_or(0);
        let mut hash = if seq == 0 {
            position.log.genesis()
        } else {
            *exact(
                readers,
                &kyubi_core::RecordRef {
                    log: position.log.clone(),
                    seq: SeqId::new(seq)?,
                },
            )
            .await?
            .hash()
        };
        for envelope in rows.get(&position.log).into_iter().flatten() {
            if envelope.id().get() != seq + 1 || envelope.prev_hash() != &hash {
                return Err(crate::runtime::Error::Order.into());
            }
            seq = envelope.id().get();
            hash = *envelope.hash();
            let merged = ticks
                .iter()
                .find(|t| {
                    t.positions
                        .iter()
                        .any(|p| p.log == position.log && p.seq >= seq)
                })
                .map(|t| t.event_time)
                .unwrap_or(tick.event_time);
            evidence.insert(
                (position.log.clone(), envelope.id()),
                (envelope.clone(), merged),
            );
        }
        input_heads.insert(position.log.clone(), hash);
    }
    // Historical context/settings/pack references live outside the opaque payload.
    for envelope in existing[..=index]
        .iter()
        .rev()
        .take_while(|e| !matches!(crate::rules_of(e.record()), Some(RulesRecord::Tick(_))))
    {
        if let Some(RulesRecord::RuleCheckpoint(checkpoint)) = crate::rules_of(envelope.record()) {
            for as_of in &checkpoint.as_of {
                if evidence.contains_key(&(as_of.reference.log.clone(), as_of.reference.seq)) {
                    continue;
                }
                if evidence.len() >= engine.policy.input_records_per_tick {
                    return Err(crate::runtime::Error::Evidence(
                        "recovery input record budget exceeded".into(),
                    )
                    .into());
                }
                let envelope = exact(readers, &as_of.reference).await?;
                let merged = ticks
                    .iter()
                    .find(|t| {
                        t.positions.iter().any(|p| {
                            p.log == as_of.reference.log && p.seq >= as_of.reference.seq.get()
                        })
                    })
                    .map(|t| t.event_time)
                    .unwrap_or(floor);
                evidence.insert(
                    (as_of.reference.log.clone(), as_of.reference.seq),
                    (envelope, merged),
                );
            }
        }
    }
    // Backfill names its gap explicitly; fetch that bounded evidence even when
    // the gap began before the replay floor. Never manufacture a replacement gap.
    let gaps = evidence
        .values()
        .filter_map(|(e, _)| match e.record() {
            Record::RawPayload(r) => match &r.late {
                Some(kyubi_core::LateDelivery::Backfill { gap }) => Some(gap.clone()),
                _ => None,
            },
            _ => None,
        })
        .collect::<std::collections::BTreeSet<_>>();
    for reference in gaps {
        if evidence.contains_key(&(reference.log.clone(), reference.seq)) {
            continue;
        }
        if evidence.len() >= engine.policy.input_records_per_tick {
            return Err(crate::runtime::Error::Evidence(
                "recovery input record budget exceeded".into(),
            )
            .into());
        }
        let envelope = exact(readers, &reference).await?;
        if !matches!(envelope.record(), Record::DataGap(_)) {
            return Err(
                crate::runtime::Error::Evidence("backfill reference is not a gap".into()).into(),
            );
        }
        let merged = ticks
            .iter()
            .find(|t| {
                t.positions
                    .iter()
                    .any(|p| p.log == reference.log && p.seq >= reference.seq.get())
            })
            .map(|t| t.event_time)
            .unwrap_or(floor);
        evidence.insert((reference.log, reference.seq), (envelope, merged));
    }
    let mut tail_start = existing.len();
    while tail_start > index + 1
        && match crate::rules_of(existing[tail_start - 1].record()) {
            Some(RulesRecord::RuleCheckpoint(c)) => {
                c.state_format == crate::runtime::checkpoint::STATE_FORMAT
            }
            Some(RulesRecord::RuleHealth(h)) => h.detail.starts_with("state rebuilt:"),
            _ => false,
        }
    {
        tail_start -= 1;
    }
    let input = crate::runtime::recovery::Rebuild {
        tail_start,
        floor,
        tick,
        evidence: evidence
            .into_iter()
            .map(|((log, _), (envelope, at))| (log, envelope, at))
            .collect(),
        input_heads,
        sealed: existing.to_vec(),
    };
    let mut proposed = engine.clone();
    let (proposed, output) = tokio::task::spawn_blocking(move || {
        let output = proposed.rebuild(input, model.as_ref())?;
        Ok::<_, crate::runtime::Error>((proposed, output))
    })
    .await??;
    let already = existing.len() - tail_start;
    if output.len() < already || output[..already] != existing[tail_start..] {
        return Err(Error::Fork(existing[tail_start].id().get()));
    }
    let missing = &output[already..];
    if !missing.is_empty() {
        let sealed = writer
            .append(missing.iter().map(|e| e.record().clone()).collect())
            .await?;
        if sealed != missing {
            return Err(Error::Fork(
                sealed.first().map(|e| e.id().get()).unwrap_or(0),
            ));
        }
    }
    *engine = proposed;
    Ok(())
}

/// Evaluate one tick in place on the blocking worker. The engine is advanced and the undo
/// returned: the caller commits after sealing, or rolls back. A refused tick is rolled back
/// already. If the worker itself is lost, the engine is left empty and must be recovered.
async fn evaluate(
    engine: &mut Engine,
    tick: Tick,
    rows: BTreeMap<LogId, Vec<Envelope>>,
    model: Arc<dyn Model>,
) -> Result<(Vec<Envelope>, crate::runtime::Undo), Error> {
    let shell = engine.shell();
    let mut owned = std::mem::replace(engine, shell);
    let (owned, result) = tokio::task::spawn_blocking(move || {
        let result = owned.transaction(tick, rows, model.as_ref());
        (owned, result)
    })
    .await?;
    *engine = owned;
    Ok(result?)
}

/// Replay an unticked range using only monotonically merged reading event times.
/// Time-only triggers cannot be reconstructed and are refused with the complete range.
/// The report is explicitly marked; this path has no live output writer.
/// # Errors
/// Refuses time-only rules, missing/reordered evidence, work/report budgets and invalid timestamps.
pub async fn replay_derived(
    mut engine: Engine,
    rows: BTreeMap<LogId, Vec<Envelope>>,
    model: Arc<dyn Model>,
) -> Result<Report, Error> {
    let skew = engine.policy.max_source_skew;
    let times = rows
        .values()
        .flatten()
        .filter_map(|e| replay_event_time(e, skew))
        .collect::<Vec<_>>();
    let start = times.iter().min().copied().unwrap_or(0);
    let end = times.iter().max().copied().unwrap_or(start);
    if engine.plans.iter().any(|p| {
        p.triggers
            .iter()
            .any(|t| matches!(t, crate::plan::Trigger::Every(_)))
    }) {
        return Err(Error::DerivedTime { start, end });
    }
    if engine.head().is_some() {
        return Err(crate::runtime::Error::Evidence(
            "derived-time range must begin before sealed ticks".into(),
        )
        .into());
    }
    engine.policy.tick_interval = 1;
    engine.base_policy.tick_interval = 1;
    let mut now = start;
    let mut pending = BTreeMap::<LogId, Vec<Envelope>>::new();
    let mut positions = engine
        .positions()
        .into_iter()
        .map(|p| (p.log, p.seq))
        .collect::<BTreeMap<_, _>>();
    let mut records = Vec::new();
    let mut sources = rows
        .into_iter()
        .map(|(log, rows)| (log, std::collections::VecDeque::from(rows)))
        .collect::<BTreeMap<_, _>>();
    // Merge source heads by time, preserving each sealed source's sequence order.
    // Equal times use LogId order, exactly as captured ticks do.
    while let Some(log) = sources
        .iter()
        .filter_map(|(log, rows)| {
            rows.front()
                .map(|row| (replay_event_time(row, skew).unwrap_or(now).max(now), log))
        })
        .min()
        .map(|(_, log)| log.clone())
    {
        let envelope = sources
            .get_mut(&log)
            .and_then(|rows| rows.pop_front())
            .ok_or_else(|| Error::Missing(log.clone()))?;
        let at = replay_event_time(&envelope, skew).unwrap_or(now).max(now);
        if at > now && !pending.is_empty() {
            let tick = Tick {
                event_time: now,
                positions: positions
                    .iter()
                    .map(|(log, seq)| Position {
                        log: log.clone(),
                        seq: *seq,
                    })
                    .collect(),
            };
            let (output, undo) = evaluate(
                &mut engine,
                tick,
                std::mem::take(&mut pending),
                model.clone(),
            )
            .await?;
            engine.commit(undo);
            if records.len().saturating_add(output.len()) > engine.policy.report_records {
                return Err(crate::runtime::Error::Evidence(
                    "replay report record budget exceeded".into(),
                )
                .into());
            }
            records.extend(output);
        }
        now = at;
        positions.insert(log.clone(), envelope.id().get());
        pending.entry(log.clone()).or_default().push(envelope);
    }
    if !pending.is_empty() {
        let tick = Tick {
            event_time: now,
            positions: positions
                .into_iter()
                .map(|(log, seq)| Position { log, seq })
                .collect(),
        };
        let (output, undo) = evaluate(&mut engine, tick, pending, model).await?;
        engine.commit(undo);
        if records.len().saturating_add(output.len()) > engine.policy.report_records {
            return Err(crate::runtime::Error::Evidence(
                "replay report record budget exceeded".into(),
            )
            .into());
        }
        records.extend(output);
    }
    Ok(Report {
        records,
        derived_time: true,
    })
}

/// Identity namespace of a report. Historical replay preserves the live namespace;
/// draft rehearsal keys are pairs, so they never identify a live incident or action.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReportScope {
    /// Byte-identical reconstruction of the live evidence.
    Historical,
    /// Caller-supplied immutable rehearsal identity.
    Rehearsal(kyubi_core::Hash32),
}
/// A report-owned identity; the frozen inner key is never rewritten.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReportKey {
    /// Explicit live/rehearsal domain.
    pub scope: ReportScope,
    /// Existing frozen result, incident or action identity.
    pub key: kyubi_core::Hash32,
}
/// A draft report cannot be passed to a log writer through this interface.
/// Consumers must use its scoped identities when linking report records.
#[derive(Debug, Clone)]
pub struct DraftReport {
    rehearsal: kyubi_core::Hash32,
    report: Report,
}
impl DraftReport {
    /// Immutable evidence for display and comparison; not live output.
    pub fn evidence(&self) -> &Report {
        &self.report
    }
    /// Scope a frozen key without changing its encoding or the live identity formula.
    pub fn key(&self, key: kyubi_core::Hash32) -> ReportKey {
        ReportKey {
            scope: ReportScope::Rehearsal(self.rehearsal),
            key,
        }
    }
}
/// Evaluate a draft using the same deterministic kernel into a separate rehearsal namespace.
/// The host chooses a unique rehearsal identity before evaluation; no live writer is accepted.
/// # Errors
/// Propagates the same bounded evidence and evaluation refusals as historical replay.
pub async fn rehearse(
    engine: Engine,
    rehearsal: kyubi_core::Hash32,
    ticks: &[Tick],
    readers: &Readers,
    model: Arc<dyn Model>,
    page: Limit,
) -> Result<DraftReport, Error> {
    Ok(DraftReport {
        rehearsal,
        report: replay(engine, ticks, readers, model, page).await?,
    })
}

fn replay_event_time(envelope: &Envelope, skew: i64) -> Option<i64> {
    let r = kyubi_observation_contract::latest(envelope.record())
        .ok()
        .flatten()?;
    Some(
        r.t_origin
            .filter(|t| {
                t.get().abs_diff(r.t_wall.get()) <= skew.unsigned_abs()
                    || matches!(r.late, Some(kyubi_core::LateDelivery::Backfill { .. }))
            })
            .unwrap_or(r.t_wall)
            .get(),
    )
}
#[cfg(test)]
mod reporting_tests {
    use super::*;
    #[test]
    fn reporting_replay_uses_the_exact_last_time_and_keeps_clock_skew_policy() {
        use kyubi_core::*;
        let r = RawReading {
            channel: SourceChannel {
                device: DeviceId::new("fixture").unwrap(),
                adapter: "fixture".into(),
                address: ChannelAddress::new("point").unwrap(),
                encoding: PayloadEncoding::U64Be,
            },
            payload: 42_u64.to_be_bytes().to_vec().into(),
            run: RunId::new(1),
            t_wall: TimestampMs::new(2000),
            t_mono: MonoNs::new(0),
            t_origin: Some(TimestampMs::new(3000)),
            source_id: None,
            source_quality: None,
            late: None,
        };
        let receipt = kyubi_observation_contract::testing::receipt(r, 27);
        let row = Envelope::seal(
            SeqId::new(2).unwrap(),
            Hash32::from_bytes([0; 32]),
            Record::of(&receipt).unwrap(),
        );
        assert_eq!(replay_event_time(&row, 100), Some(2000));
        assert_eq!(replay_event_time(&row, 1000), Some(3000));
    }
}
