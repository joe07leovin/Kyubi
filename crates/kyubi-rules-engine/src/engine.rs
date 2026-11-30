//! The rules runtime as an engine on the engine core's contract (refactor R1): it subscribes to
//! the raw and definitions logs, rebuilds its state from its checkpoint and the logs
//! (`host::recover`), and steps on wall time exactly as the rules host did (`host::advance`),
//! sealing only rules records through the bus's port.
use crate::host::{self, Readers};
use crate::{model::Model, runtime::Engine};
use kyubi_core::{Limit, LogId, LogKind, LogStore, RecordKind as _, TimestampMs};
use kyubi_engine::{Health, Limits, Logs, Subscription};
use kyubi_rules_contract::rules::{Position, RulesRecord, Tick};
use std::collections::BTreeSet;
use std::sync::Arc;

/// The rules engine with what it needs to step: its model, its logs and its paging.
pub struct RulesEngine {
    engine: Engine,
    model: Arc<dyn Model>,
    raw: LogId,
    definitions: LogId,
    last: Option<i64>,
    page: Limit,
    limits: Limits,
}

impl std::fmt::Debug for RulesEngine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RulesEngine")
            .field("raw", &self.raw)
            .field("definitions", &self.definitions)
            .field("last", &self.last)
            .finish_non_exhaustive()
    }
}

impl RulesEngine {
    /// The rules engine over the site's raw and definitions logs.
    pub fn new(
        engine: Engine,
        model: Arc<dyn Model>,
        raw: LogId,
        definitions: LogId,
        page: Limit,
        limits: Limits,
    ) -> Self {
        Self {
            engine,
            model,
            raw,
            definitions,
            last: None,
            page,
            limits,
        }
    }

    /// The rules engine itself (its policy, positions and state).
    pub fn engine(&self) -> &Engine {
        &self.engine
    }

    /// One tick at wall time `now_ms`: positions up to each log's head, at most the engine's
    /// input budget in all; nothing when no time has passed since the last tick.
    async fn tick(
        &mut self,
        now_ms: i64,
        readers: &Readers,
        writer: &mut dyn LogStore,
    ) -> Result<usize, String> {
        let interval = self.engine.policy().tick_interval.max(1);
        let event_time = now_ms.div_euclid(interval) * interval;
        if self.last.is_some_and(|last| event_time <= last) {
            return Ok(0);
        }
        let mut budget = u64::try_from(self.engine.policy().input_records_per_tick).unwrap_or(0);
        let done: std::collections::BTreeMap<LogId, u64> = self
            .engine
            .positions()
            .into_iter()
            .map(|p| (p.log, p.seq))
            .collect();
        let mut positions = Vec::new();
        // Definitions first: a rule approved before a reading is known when the reading is read.
        for log in [&self.definitions, &self.raw] {
            let Some(reader) = readers.get(log) else {
                continue;
            };
            let head = reader
                .head()
                .await
                .map_err(|e| e.to_string())?
                .map_or(0, |h| h.id().get());
            let from = done.get(log).copied().unwrap_or(0);
            let to = head.min(from.saturating_add(budget));
            budget -= to.saturating_sub(from);
            if to > 0 || done.contains_key(log) {
                positions.push(Position {
                    log: log.clone(),
                    seq: to,
                });
            }
        }
        positions.sort_by(|a, b| a.log.cmp(&b.log));
        let sealed = host::advance(
            &mut self.engine,
            Tick {
                event_time,
                positions,
            },
            readers,
            writer,
            self.model.clone(),
            self.page,
        )
        .await
        .map_err(|e| e.to_string())?;
        self.last = Some(event_time);
        Ok(sealed.len())
    }
}

impl kyubi_engine::Engine for RulesEngine {
    fn name(&self) -> &str {
        "rules"
    }

    fn subscribe(&self) -> Subscription {
        Subscription {
            logs: BTreeSet::from([LogKind::Raw, LogKind::Definitions]),
            kinds: ["RawPayload"]
                .into_iter()
                .chain(
                    <kyubi_core::DataGap as kyubi_core::RecordKind>::NAMES
                        .iter()
                        .copied(),
                )
                .chain(
                    <kyubi_observation_contract::FoldedReadings as kyubi_core::RecordKind>::NAMES
                        .iter()
                        .copied(),
                )
                .map(str::to_owned)
                .collect(),
            owners: BTreeSet::from(["kyubi-rules-contract".to_owned()]),
        }
    }

    fn results(&self) -> BTreeSet<String> {
        RulesRecord::NAMES.iter().map(|n| (*n).to_owned()).collect()
    }

    fn limits(&self) -> Limits {
        self.limits.clone()
    }

    fn start<'a>(
        &'a mut self,
        logs: &'a Logs,
        out: &'a mut dyn LogStore,
    ) -> kyubi_engine::EngineFuture<'a, Result<(), String>> {
        Box::pin(async move {
            host::recover(&mut self.engine, logs, out, self.model.clone(), self.page)
                .await
                .map_err(|e| e.to_string())
        })
    }

    fn step<'a>(
        &'a mut self,
        now: TimestampMs,
        logs: &'a Logs,
        out: &'a mut dyn LogStore,
    ) -> kyubi_engine::EngineFuture<'a, Result<usize, String>> {
        Box::pin(async move { self.tick(now.get(), logs, out).await })
    }

    fn look(&self, _question: &str) -> Option<serde_json::Value> {
        None
    }

    fn health(&self) -> Health {
        Health::Running
    }

    fn held_bytes(&self) -> u64 {
        self.engine.retained_bytes() as u64
    }
}
