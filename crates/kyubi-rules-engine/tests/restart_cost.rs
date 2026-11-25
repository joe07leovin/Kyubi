//! A restart's work grows with what changed since the last checkpoint, never with the length
//! of the logs (audit N11): recovery reads the raw rows of the ticks after the newest
//! checkpoint only, with rules and with none.
#![expect(clippy::expect_used, reason = "fixtures name their failures")]
#[expect(dead_code, reason = "this fixture uses part of the shared support")]
mod support;
use async_trait::async_trait;
use kyubi_core::{
    ChainHead, Envelope, Hash32, Limit, LogKind, LogStore, ReadError, RowReader, SeqId,
    testing::InMemoryLogStore,
};
use kyubi_rules_contract::rules::{Position, SiteId, Tick};
use kyubi_rules_engine::{host, plan::Plan, runtime::Engine};
use std::{
    collections::BTreeMap,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};

/// The raw log, counting the rows a reader is handed.
struct Counted {
    log: InMemoryLogStore,
    rows: AtomicU64,
}
#[async_trait]
impl RowReader for Counted {
    async fn rows_since(
        &self,
        since: Option<SeqId>,
        limit: Limit,
    ) -> Result<Vec<Envelope>, ReadError> {
        let rows = self.log.rows_since(since, limit).await?;
        self.rows.fetch_add(rows.len() as u64, Ordering::Relaxed);
        Ok(rows)
    }
    async fn head(&self) -> Result<Option<ChainHead>, ReadError> {
        RowReader::head(&self.log).await
    }
}

fn engine(rules: bool) -> Engine {
    let mut policy = support::policy();
    if !rules {
        // The shipped interval (ten minutes): with no rule a checkpoint is still sealed every
        // ten ticks.
        policy.checkpoint_interval = 600_000;
    }
    let pack = support::pack();
    let plans = if rules {
        vec![
            Plan::check(
                &support::rule(),
                &support::binding(),
                &pack,
                &policy,
                BTreeMap::new(),
            )
            .expect("plan"),
        ]
    } else {
        Vec::new()
    };
    Engine::new(
        SiteId::new("site-a").expect("site"),
        support::log(LogKind::Rules),
        plans,
        pack,
        policy,
        Hash32::from_bytes([0; 32]),
    )
    .expect("engine")
}

/// Seal `seconds` of readings (one a second) and a tick each second, then restart: the raw
/// rows the ticks read, and those the restart reads. Then 30 s more, restarted and not: both
/// seal the same records.
async fn restart_reads(rules: bool, seconds: i64) -> (u64, u64) {
    let raw_log = support::log(LogKind::Raw);
    let mut raw = InMemoryLogStore::new(raw_log.clone());
    raw.append(vec![support::snapshot()]).await.expect("model");
    raw.append(
        (1..=seconds)
            .map(|s| support::reading(s * 1000, s % 30))
            .chain((seconds + 1..=seconds + 30).map(|s| support::reading(s * 1000, s % 30)))
            .collect(),
    )
    .await
    .expect("readings");
    let counted = Arc::new(Counted {
        log: raw.clone(),
        rows: AtomicU64::new(0),
    });
    let readers = host::Readers::from([(raw_log.clone(), counted.clone() as Arc<dyn RowReader>)]);
    let mut writer = InMemoryLogStore::new(support::log(LogKind::Rules));
    let model = Arc::new(support::layout());
    let page = Limit::new(10000).expect("page");
    let mut live = engine(rules);
    for now in (1..=seconds).map(|s| s * 1000) {
        // The model, then this second's reading and those before it.
        let seq = 1 + now as u64 / 1000;
        let tick = Tick {
            event_time: now,
            positions: vec![Position {
                log: raw_log.clone(),
                seq,
            }],
        };
        host::advance(&mut live, tick, &readers, &mut writer, model.clone(), page)
            .await
            .expect("tick");
    }
    let sealed = counted.rows.swap(0, Ordering::Relaxed);
    let mut restarted = engine(rules);
    let mut again = writer.clone();
    host::recover(&mut restarted, &readers, &mut again, model.clone(), page)
        .await
        .expect("recover");
    let restart = counted.rows.load(Ordering::Relaxed);
    for now in (seconds + 1..=seconds + 30).map(|s| s * 1000) {
        let tick = Tick {
            event_time: now,
            positions: vec![Position {
                log: raw_log.clone(),
                seq: 1 + now as u64 / 1000,
            }],
        };
        let kept = host::advance(
            &mut live,
            tick.clone(),
            &readers,
            &mut writer,
            model.clone(),
            page,
        )
        .await
        .expect("tick");
        let resumed = host::advance(
            &mut restarted,
            tick,
            &readers,
            &mut again,
            model.clone(),
            page,
        )
        .await
        .expect("tick after the restart");
        assert_eq!(resumed, kept, "at {now} with rules {rules}");
    }
    (sealed, restart)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_restart_reads_only_what_came_after_the_newest_checkpoint() {
    for rules in [true, false] {
        let (short_sealed, short) = restart_reads(rules, 120).await;
        let (long_sealed, long) = restart_reads(rules, 1200).await;
        println!(
            "rules {rules}: 120 s sealed reads {short_sealed}, restart reads {short}; \
             1200 s sealed reads {long_sealed}, restart reads {long}"
        );
        // A tick reads what it names, once: ten times the log is ten times the reads.
        assert!(
            long_sealed <= 10 * short_sealed + 10,
            "{long_sealed} vs {short_sealed}"
        );
        // A restart reads what came after the newest checkpoint (10 s here), not the log.
        assert_eq!(
            long, short,
            "restart reads grew with the log (rules {rules})"
        );
        assert!(short <= 50, "restart read {short} rows (rules {rules})");
    }
}
