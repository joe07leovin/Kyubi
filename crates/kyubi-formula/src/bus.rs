//! The formula engine on the engine bus: it reads the raw log (readings, their gaps and
//! business records), seals every pack's results as `FormulaResult` records in its own log, and
//! after a restart reads that log back first, so a figure already sealed is not sealed again.
//! Outputs read the results' log like any other log (the composition root attaches them); no
//! pack, formula or output is named here.
use crate::{Formulas, records::FormulaRecord};
use kyubi_core::{Envelope, Limit, LogId, LogKind, LogStore, RecordKind, SeqId, TimestampMs};
use kyubi_engine::{Class, EngineFuture, Health, Limits, Logs, Subscription};
use kyubi_profiler::read::Feed;
use std::collections::BTreeSet;

/// The bus's limits for the formula engine (`[bus]` in `config/formula.toml`).
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BusSettings {
    /// Raw-log rows read per step at most; a backlog is read over several steps.
    pub rows_per_step: u32,
    /// Resident memory the engine may hold, in bytes.
    pub memory_bytes: u64,
    /// CPU it may use, in milliseconds per second of wall time.
    pub cpu_ms_per_s: u32,
    /// Bytes counted per reading held, for the memory the engine reports.
    pub bytes_per_sample: u64,
}

/// The formula engine as the bus runs it.
pub struct FormulaEngine {
    formulas: Formulas,
    raw: LogId,
    page: Limit,
    limits: Limits,
    bytes_per_sample: u64,
    /// The last raw-log row fed.
    position: u64,
    sealed: u64,
}

impl FormulaEngine {
    /// The engine over `formulas` (packs loaded, instances bound), reading `raw`.
    ///
    /// # Errors
    /// A limit of the settings is zero or beyond what the bus takes.
    pub fn new(formulas: Formulas, raw: LogId, settings: &BusSettings) -> Result<Self, String> {
        let page = Limit::new(settings.rows_per_step.min(Limit::MAX))
            .map_err(|_| "rows_per_step must be at least 1".to_owned())?;
        let memory_bytes = std::num::NonZeroU64::new(settings.memory_bytes)
            .ok_or("memory_bytes must be at least 1")?;
        let cpu_ms_per_s = std::num::NonZeroU32::new(settings.cpu_ms_per_s)
            .ok_or("cpu_ms_per_s must be at least 1")?;
        Ok(Self {
            formulas,
            raw,
            page,
            limits: Limits {
                class: Class::Deferrable,
                memory_bytes,
                cpu_ms_per_s,
                pools: Vec::new(),
            },
            bytes_per_sample: settings.bytes_per_sample,
            position: 0,
            sealed: 0,
        })
    }

    /// The engine itself (its Look, health and budget).
    pub fn formulas(&self) -> &Formulas {
        &self.formulas
    }

    fn feed(&mut self, rows: &[Envelope]) {
        for row in rows {
            self.formulas.feed(row);
            self.position = row.id().get();
        }
    }

    async fn seal(&mut self, out: &mut dyn LogStore) -> Result<usize, String> {
        let results = self.formulas.take();
        if results.is_empty() {
            return Ok(0);
        }
        let records = results
            .iter()
            .map(|r| kyubi_core::Record::of(r).map_err(|e| e.to_string()))
            .collect::<Result<Vec<_>, _>>()?;
        let count = records.len();
        out.append(records).await.map_err(|e| e.to_string())?;
        self.sealed = self.sealed.saturating_add(count as u64);
        Ok(count)
    }
}

impl kyubi_engine::Engine for FormulaEngine {
    fn name(&self) -> &str {
        "formulas"
    }

    fn subscribe(&self) -> Subscription {
        Subscription {
            logs: BTreeSet::from([LogKind::Raw]),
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
            owners: BTreeSet::from(["kyubi-business".to_owned()]),
        }
    }

    fn results(&self) -> BTreeSet<String> {
        FormulaRecord::NAMES
            .iter()
            .map(|n| (*n).to_owned())
            .collect()
    }

    fn limits(&self) -> Limits {
        self.limits.clone()
    }

    fn start<'a>(
        &'a mut self,
        _logs: &'a Logs,
        out: &'a mut dyn LogStore,
    ) -> EngineFuture<'a, Result<(), String>> {
        Box::pin(async move {
            // What was sealed before: remembered, so the replay below seals only what changed.
            let first = SeqId::new(1).map_err(|e| e.to_string())?;
            let mut stream = out.replay(first);
            while let Some(row) = std::future::poll_fn(|cx| stream.as_mut().poll_next(cx)).await {
                let row = row.map_err(|e| e.to_string())?;
                if let Some(Ok(FormulaRecord::Result(result))) = row.open::<FormulaRecord>() {
                    self.formulas.remember(&result);
                }
            }
            Ok(())
        })
    }

    fn step<'a>(
        &'a mut self,
        _now: TimestampMs,
        logs: &'a Logs,
        out: &'a mut dyn LogStore,
    ) -> EngineFuture<'a, Result<usize, String>> {
        Box::pin(async move {
            let Some(reader) = logs.get(&self.raw) else {
                return Ok(0);
            };
            let rows = reader
                .rows_since(SeqId::new(self.position).ok(), self.page)
                .await
                .map_err(|e| e.to_string())?;
            self.feed(&rows);
            self.seal(out).await
        })
    }

    fn look(&self, question: &str) -> Option<serde_json::Value> {
        let (formula, instance) = question.split_once('/')?;
        let look = self.formulas.look(formula, instance)?;
        Some(serde_json::json!({ "look": format!("{look:?}") }))
    }

    fn health(&self) -> Health {
        let h = self.formulas.health();
        if h.overflowed > 0 || h.unreadable > 0 {
            Health::Degraded(format!(
                "{} readings beyond what is kept, {} unreadable business records",
                h.overflowed, h.unreadable
            ))
        } else {
            Health::Running
        }
    }

    fn held_bytes(&self) -> u64 {
        (self.formulas.samples() as u64).saturating_mul(self.bytes_per_sample)
    }

    fn finish<'a>(&'a mut self, out: &'a mut dyn LogStore) -> EngineFuture<'a, Result<(), String>> {
        Box::pin(async move { self.seal(out).await.map(|_| ()) })
    }
}
