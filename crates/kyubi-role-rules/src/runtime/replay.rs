//! Check a historical window against its sealed rules log. Earlier ticks rebuild the
//! initial state of the window using their captured input positions.
use super::{Settings, host, model::SiteModel, plans};
use anyhow::{Context as _, ensure};
use kyubi_core::{KindOwners, LogId, LogKind, RowReader};
use kyubi_rules_contract::rules::RulesRecord;
use kyubi_rules_engine::host::{Readers, replay_tick};
use kyubi_wal::WalReader;
use std::{path::Path, sync::Arc};

#[derive(Default)]
pub(crate) struct Verified {
    pub(crate) ticks: u64,
    pub(crate) results: u64,
}

pub(crate) async fn verify(
    config: &Path,
    owners: &KindOwners,
    until: i64,
) -> anyhow::Result<Verified> {
    let settings = Settings::load(config)?;
    let since = until.saturating_sub(i64::from(settings.replay_days) * 86_400_000);
    let page = settings.reads.page();
    let channels = kyubi_collector::workspace::load(config)?;
    let edge = channels.edge_id(None)?;
    let log = |kind| LogId {
        edge: edge.clone(),
        kind,
    };
    let open = |path: &Path, kind| {
        Ok::<_, anyhow::Error>(WalReader::open_detached(host::wal(
            path,
            log(kind),
            owners,
        )?)?)
    };
    let rules = open(&host::dir(config), LogKind::Rules)?;
    let mut verified = Verified::default();
    let Some(stop) = rules.head().await? else {
        return Ok(verified);
    };
    let mut readers = Readers::new();
    for (kind, path) in [
        (
            LogKind::Raw,
            kyubi_collector::log_view::log_dir(config, None),
        ),
        (LogKind::Definitions, crate::book::dir(config)),
    ] {
        if path.exists() {
            let reader = open(&path, kind)?;
            readers.insert(log(kind), Arc::new(reader));
        }
    }
    let model = Arc::new(SiteModel::new(&channels.context.pack.projection));
    let mut engine = host::fresh_engine(
        plans::site(edge.as_str()).context("invalid rules site")?,
        log(LogKind::Rules),
        settings,
    )?;
    let mut expected = Vec::new().into_iter();
    let mut cursor = None;
    let mut in_window = false;
    while cursor != Some(stop.id()) {
        let rows = rules.rows_since(cursor, page).await?;
        ensure!(!rows.is_empty(), "rules log ended before its captured head");
        for row in rows.into_iter().take_while(|e| e.id() <= stop.id()) {
            let record = row
                .open::<RulesRecord>()
                .context("unexpected record in rules log")??;
            match record {
                RulesRecord::Tick(tick) => {
                    ensure!(
                        expected.as_slice().is_empty(),
                        "incomplete group before tick {}",
                        row.id().get()
                    );
                    if tick.event_time > until {
                        return Ok(verified);
                    }
                    expected = replay_tick(&mut engine, &tick, &readers, model.clone(), page)
                        .await?
                        .into_iter();
                    in_window = tick.event_time >= since;
                    verified.ticks += u64::from(in_window);
                }
                RulesRecord::RuleResult(_) if in_window => verified.results += 1,
                _ => {}
            }
            ensure!(
                expected.next().as_ref() == Some(&row),
                "replayed evidence differs at rules position {}",
                row.id().get()
            );
            cursor = Some(row.id());
        }
    }
    ensure!(
        expected.as_slice().is_empty(),
        "captured rules log ends in a partial tick"
    );
    Ok(verified)
}
