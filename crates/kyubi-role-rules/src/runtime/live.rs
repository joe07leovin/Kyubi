//! What the rules runtime sealed, read back for the Rules screen: per rule, whether it fires
//! now (its latest result for some instance is true), since when, how many instances it
//! covers, and a refusal the engine sealed for it. Only the log's most recent records are read
//! (a bounded tail), so a rule with no result in that tail shows nothing now.
//!
//! And "would have fired" for a draft: the engine's derived-time replay of the draft over the
//! site's most recent raw readings, never written to the live rules log. It is remembered per
//! draft and raw log head, so a screen that asks again does not replay again.

use super::{host, model::SiteModel, plans};
use kyubi_core::{Envelope, Hash32, Limit, LogId, LogKind, Record, SeqId};
use kyubi_rules_contract::rules::{HealthState, InstanceKey, ResultTruth, RulesRecord};
use kyubi_rules_engine::runtime::Engine;
use kyubi_wal::{LogMode, WalConfig, WalReader};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
    sync::{Arc, Mutex},
};

const DAY_MS: i64 = 86_400_000;

/// One rule as the runtime last sealed it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Live {
    /// Latest truth per instance.
    pub(crate) truth: BTreeMap<String, bool>,
    /// When the earliest instance that is true now became true.
    pub(crate) since_ms: Option<i64>,
    /// The engine's refusal of its definition, if the latest health says so.
    pub(crate) refused: Option<String>,
}

impl Live {
    pub(crate) fn firing(&self) -> bool {
        self.truth.values().any(|t| *t)
    }
    pub(crate) fn met(&self) -> usize {
        self.truth.values().filter(|t| **t).count()
    }
}

fn owners() -> kyubi_core::KindOwners {
    Arc::new(
        kyubi_rules_contract::owners()
            .into_iter()
            .chain(kyubi_context_contract::owners())
            .collect(),
    )
}

fn reader(dir: &Path, log: LogId) -> Option<WalReader> {
    if !dir.exists() {
        return None;
    }
    let config = kyubi_collector::at_rest::chosen(WalConfig::builder(
        dir,
        log,
        LogMode::Sealing,
        Arc::new(kyubi_collector::log_view::NoAlarms),
    ))
    .owners(owners())
    .build()
    .ok()?;
    WalReader::open_detached(config).ok()
}

fn edge(config: &Path) -> Option<kyubi_core::EdgeId> {
    kyubi_collector::channels::Channels::load(config)
        .and_then(|c| c.edge_id(None))
        .ok()
}

/// The last `count` records of a log, oldest first.
fn tail(reader: &WalReader, count: u64, page: Limit) -> Vec<Envelope> {
    let Some(head) = reader.durable_head().ok().flatten() else {
        return Vec::new();
    };
    let mut after = head
        .id()
        .get()
        .checked_sub(count)
        .and_then(|s| SeqId::new(s).ok());
    let mut rows = Vec::new();
    loop {
        match reader.rows_since_blocking(after, page) {
            Ok(batch) if !batch.is_empty() => {
                after = batch.last().map(Envelope::id);
                rows.extend(batch);
            }
            _ => break,
        }
    }
    rows
}

fn instance(key: &InstanceKey) -> String {
    match key {
        InstanceKey::Thing(id) => id.clone(),
        InstanceKey::Across => String::new(),
    }
}

/// Fold sealed rules records into each rule's live state.
fn fold(records: impl IntoIterator<Item = RulesRecord>) -> BTreeMap<String, Live> {
    let mut rules: BTreeMap<String, Live> = BTreeMap::new();
    let mut true_since: BTreeMap<(String, String), i64> = BTreeMap::new();
    for record in records {
        match record {
            RulesRecord::RuleResult(r) => {
                let live = rules.entry(r.rule_id.as_str().to_owned()).or_default();
                let key = (r.rule_id.as_str().to_owned(), instance(&r.instance));
                let truth = r.truth == ResultTruth::True;
                if truth {
                    true_since.entry(key.clone()).or_insert(r.event_time);
                } else {
                    true_since.remove(&key);
                }
                live.truth.insert(key.1, truth);
                live.refused = None;
            }
            RulesRecord::RuleHealth(h) => {
                let live = rules.entry(h.rule_id.as_str().to_owned()).or_default();
                live.refused = (h.state == HealthState::Refused).then_some(h.detail);
            }
            _ => {}
        }
    }
    for ((rule, _), since) in true_since {
        if let Some(live) = rules.get_mut(&rule) {
            live.since_ms = Some(live.since_ms.map_or(since, |s: i64| s.min(since)));
        }
    }
    rules
}

/// Every rule's live state from the tail of the site's rules log; empty without one.
pub(crate) fn read(config: &Path) -> BTreeMap<String, Live> {
    let Some(edge) = edge(config) else {
        return BTreeMap::new();
    };
    let log = LogId {
        edge,
        kind: LogKind::Rules,
    };
    let Some(reader) = reader(&host::dir(config), log) else {
        return BTreeMap::new();
    };
    let reads = super::reads(config);
    fold(
        tail(&reader, reads.live_tail_records, reads.page())
            .iter()
            .filter_map(|e| e.record().open::<RulesRecord>()?.ok()),
    )
}

/// A draft's replay with what it was worked out from: the document and the raw log head.
type Replayed = ((Hash32, u64), Option<(u32, Vec<i64>)>);

/// What the Rules screen asked about one rule before, so asking again does not run again: a
/// draft's replay, and a version's test results, each with what it was worked out from.
#[derive(Debug, Default)]
pub(crate) struct Remembered {
    replay: Option<Replayed>,
    pub(crate) tests: Option<super::trial::Ran>,
}
static REMEMBERED: Mutex<BTreeMap<String, Remembered>> = Mutex::new(BTreeMap::new());

/// What is remembered about rule `id`, read by `read`.
pub(crate) fn recall<T>(id: &str, read: impl FnOnce(&Remembered) -> Option<T>) -> Option<T> {
    REMEMBERED.lock().ok()?.get(id).and_then(read)
}

/// Change what is remembered about rule `id` with `write`, keeping at most the site's
/// `replays_kept` rules.
pub(crate) fn keep(settings: &super::Settings, id: &str, write: impl FnOnce(&mut Remembered)) {
    let kept = settings
        .reads
        .replays_kept
        .or(super::Settings::shipped().reads.replays_kept)
        .map_or(0, std::num::NonZeroUsize::get);
    if let Ok(mut remembered) = REMEMBERED.lock()
        && let Some(entry) = room(&mut remembered, kept, id)
    {
        write(entry);
    }
}

/// When the draft `canonical` of rule `id` would have become true over the site's recent raw
/// readings: the days covered and the times. None when it cannot be worked out (no raw log or
/// context yet, a rule that does not check here, a time-only trigger the replay cannot place).
pub(crate) fn would_have_fired(
    config: &Path,
    id: &str,
    canonical: &[u8],
) -> Option<(u32, Vec<i64>)> {
    let settings = super::Settings::load(config).ok()?;
    let (raw, reader) = raw_log(config)?;
    let head = reader.durable_head().ok().flatten()?.id().get();
    let key = (
        kyubi_rules_contract::rules::definition_hash(canonical),
        head,
    );
    if let Some(answer) = recall(id, |r| {
        r.replay
            .as_ref()
            .filter(|(at, _)| *at == key)
            .map(|(_, answer)| answer.clone())
    }) {
        return answer;
    }
    let answer = replay(config, &settings, &reader, raw, id, canonical);
    keep(&settings, id, |r| r.replay = Some((key, answer.clone())));
    answer
}

/// The entry for `id`, at most `kept` rules: one forgotten (the first by id) to make room. None
/// when nothing is kept.
fn room<'a, T: Default>(
    remembered: &'a mut BTreeMap<String, T>,
    kept: usize,
    id: &str,
) -> Option<&'a mut T> {
    if kept == 0 {
        return None;
    }
    if !remembered.contains_key(id) {
        while remembered.len() >= kept {
            let first = remembered.keys().next().cloned()?;
            remembered.remove(&first);
        }
    }
    Some(remembered.entry(id.to_owned()).or_default())
}

fn replay(
    config: &Path,
    settings: &super::Settings,
    reader: &WalReader,
    raw: LogId,
    id: &str,
    canonical: &[u8],
) -> Option<(u32, Vec<i64>)> {
    let mut rows = tail(reader, settings.reads.replay_records, settings.reads.page());
    // The context the readings are read in: the latest snapshot at or before the tail.
    if !rows.iter().any(is_context) {
        return None;
    }
    let newest = rows.iter().filter_map(time).max()?;
    let from = newest - i64::from(settings.replay_days) * DAY_MS;
    let first_context = rows.iter().position(is_context)?;
    rows = rows
        .into_iter()
        .enumerate()
        .filter(|(at, e)| {
            *at >= first_context && (is_context(e) || time(e).is_some_and(|t| t >= from))
        })
        .map(|(_, e)| e)
        .collect();
    let oldest = rows.iter().filter_map(time).min()?;
    let fired = fired_over(config, settings, &raw, id, canonical, rows)
        .map_err(|error| tracing::info!("would have fired for {id}: {error}"))
        .ok()?;
    let days = u32::try_from((newest - oldest).div_euclid(DAY_MS) + 1).unwrap_or(u32::MAX);
    Some((days.min(settings.replay_days), fired))
}

/// A context snapshot.
pub(crate) fn is_context(e: &Envelope) -> bool {
    <kyubi_context_contract::context_rows::Snapshot as kyubi_core::RecordKind>::is(
        &e.record().kind(),
    )
}

/// The site's raw log and a reader of it; None without one.
pub(crate) fn raw_log(config: &Path) -> Option<(LogId, WalReader)> {
    let raw = LogId {
        edge: edge(config)?,
        kind: LogKind::Raw,
    };
    let reader = reader(
        &kyubi_collector::log_view::log_dir(config, None),
        raw.clone(),
    )?;
    Some((raw, reader))
}

/// The newest records of the raw log, as a draft is replayed over.
pub(crate) fn raw_tail(settings: &super::Settings, reader: &WalReader) -> Vec<Envelope> {
    tail(reader, settings.reads.replay_records, settings.reads.page())
}

/// When rule `id` (`canonical`) became true, per instance, over `rows` of the raw log `raw`,
/// in derived time and never written anywhere. Why not, when it cannot be worked out.
pub(crate) fn fired_over(
    config: &Path,
    settings: &super::Settings,
    raw: &LogId,
    id: &str,
    canonical: &[u8],
    rows: Vec<Envelope>,
) -> Result<Vec<i64>, String> {
    let channels = kyubi_collector::workspace::load(config).map_err(|e| e.to_string())?;
    let site = plans::site(raw.edge.as_str()).ok_or("this site's name is not a rules site")?;
    let pack = crate::book::shipped_pack().map_err(|e| e.to_string())?;
    let checked = plans::check(
        &[(id.to_owned(), canonical.to_vec())],
        &site,
        &pack,
        &settings.policy,
    );
    if let Some(reason) = checked.refused.get(id) {
        return Err(reason.to_string());
    }
    let plan = checked
        .running
        .into_iter()
        .next()
        .ok_or("the rule does not check here")?;
    let mut policy = settings.policy.clone();
    policy.report_records = policy.report_records.max(rows.len().saturating_mul(4));
    let engine = Engine::new(
        site,
        LogId {
            edge: raw.edge.clone(),
            kind: LogKind::Rules,
        },
        vec![plan],
        pack,
        policy,
        Hash32::from_bytes([0; 32]),
    )
    .map_err(|e| e.to_string())?;
    let model = Arc::new(SiteModel::new(&channels.context.pack.projection));
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?;
    let report = runtime
        .block_on(kyubi_rules_engine::host::replay_derived(
            engine,
            BTreeMap::from([(raw.clone(), rows)]),
            model,
        ))
        .map_err(|e| e.to_string())?;
    // Each time an instance became true.
    let mut was: BTreeSet<String> = BTreeSet::new();
    let mut fired = Vec::new();
    for record in report
        .records
        .iter()
        .filter_map(|e| e.record().open::<RulesRecord>()?.ok())
    {
        if let RulesRecord::RuleResult(r) = record {
            let key = instance(&r.instance);
            if r.truth == ResultTruth::True {
                if was.insert(key) {
                    fired.push(r.event_time);
                }
            } else {
                was.remove(&key);
            }
        }
    }
    Ok(fired)
}

/// A reading's event time.
pub(crate) fn time(envelope: &Envelope) -> Option<i64> {
    match envelope.record() {
        Record::RawPayload(r) => Some(r.t_origin.unwrap_or(r.t_wall).get()),
        Record::DataGap(_) => None,
        _ => None,
    }
}

#[cfg(test)]
mod tests {

    #[test]
    fn remembered_replays_stay_within_their_setting() {
        let mut remembered = BTreeMap::<String, Remembered>::new();
        for n in 0..10 {
            assert!(room(&mut remembered, 3, &format!("rule-{n}")).is_some());
            assert!(remembered.len() <= 3);
        }
        // The same rule again keeps its own entry, nothing else is forgotten.
        let before: Vec<_> = remembered.keys().cloned().collect();
        assert!(room(&mut remembered, 3, &before[1]).is_some());
        assert_eq!(remembered.keys().cloned().collect::<Vec<_>>(), before);
        // None kept: nothing is remembered.
        let mut none = BTreeMap::<String, Remembered>::new();
        assert!(room(&mut none, 0, "rule").is_none());
        assert!(none.is_empty());
    }

    use super::*;
    use kyubi_rules_contract::rules::{RuleHealth, RuleId, SiteId};

    #[test]
    fn firing_is_the_latest_truth_per_instance_and_a_refusal_is_kept() {
        let health = |state, detail: &str| {
            RulesRecord::RuleHealth(RuleHealth {
                site: SiteId::new("edge-test").unwrap(),
                rule_id: RuleId::new("hot").unwrap(),
                instance: InstanceKey::Across,
                state,
                since: 0,
                detail: detail.into(),
            })
        };
        let live = fold([health(HealthState::Refused, "refused: unknown name")]);
        assert_eq!(
            live["hot"].refused.as_deref(),
            Some("refused: unknown name")
        );
        assert!(!live["hot"].firing());
        let live = fold([
            health(HealthState::Refused, "x"),
            health(HealthState::Ok, "ok"),
        ]);
        assert_eq!(live["hot"].refused, None);
    }
}
