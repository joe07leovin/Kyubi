//! The health guard's view: its own sealed log (`rules/health` beside the rules log), the newest
//! `records` read back, each watch's latest level and the actions, newest first.
use kyubi_core::{EdgeId, LogId, LogKind, SeqId};
use kyubi_engine_api as api;
use kyubi_health::record::HealthEvent;
use std::path::Path;

/// The guard's view for the site at `config`; `running: false` when it has sealed nothing here.
pub(crate) fn view(
    config: &Path,
    owners: &kyubi_core::KindOwners,
    records: u64,
    shown: usize,
) -> Result<api::GuardView, api::Error> {
    let empty = api::GuardView {
        running: false,
        watches: Vec::new(),
        actions: Vec::new(),
        not_shown: 0,
    };
    let dir = kyubi_collector::state::store(config)
        .with_file_name("rules")
        .join("health");
    if !dir.join("MANIFEST").exists() {
        return Ok(empty);
    }
    let edge: EdgeId = kyubi_collector::workspace::load(config)
        .and_then(|c| c.edge_id(None))
        .map_err(|_| api::Error::Unavailable)?;
    let wal = kyubi_collector::at_rest::chosen(kyubi_wal::WalConfig::builder(
        &dir,
        LogId {
            edge,
            kind: LogKind::Derived,
        },
        kyubi_wal::LogMode::Sealing,
        std::sync::Arc::new(kyubi_collector::log_view::NoAlarms),
    ))
    .owners(owners.clone())
    .build()
    .map_err(|_| api::Error::Unavailable)?;
    let reader = kyubi_wal::WalReader::open_detached(wal).map_err(|_| api::Error::Unavailable)?;
    let Some(head) = reader.durable_head().map_err(|_| api::Error::Unavailable)? else {
        return Ok(empty);
    };
    let mut after = head
        .id()
        .get()
        .checked_sub(records)
        .and_then(|s| SeqId::new(s).ok());
    let page = kyubi_core::Limit::new(u32::try_from(records).unwrap_or(u32::MAX).max(1))
        .map_err(|_| api::Error::Unavailable)?;
    let mut watches = std::collections::BTreeMap::new();
    let mut actions = Vec::new();
    loop {
        let rows = reader
            .rows_since_blocking(after, page)
            .map_err(|_| api::Error::Unavailable)?;
        let Some(last) = rows.last() else { break };
        after = Some(last.id());
        for row in &rows {
            let Some(Ok(event)) = row.record().open::<HealthEvent>() else {
                continue;
            };
            if event.watch == "shed" {
                actions.push(api::GuardAction {
                    said: event.said,
                    at_ms: event.at_ms,
                });
            } else {
                watches.insert(
                    event.watch.clone(),
                    api::GuardWatch {
                        watch: event.watch,
                        said: event.said,
                        measured: event.measured.map(api::Number),
                        at_ms: event.at_ms,
                    },
                );
            }
        }
    }
    actions.reverse();
    let not_shown = actions.len().saturating_sub(shown) as u64;
    actions.truncate(shown);
    Ok(api::GuardView {
        running: true,
        watches: watches.into_values().collect(),
        actions,
        not_shown,
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use kyubi_core::{LogStore as _, Record};

    fn owners() -> kyubi_core::KindOwners {
        std::sync::Arc::new(kyubi_health::record::owners())
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn the_view_shows_each_watchs_latest_level_and_the_newest_actions() {
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join("channels.toml");
        std::fs::write(
            &config,
            format!(
                "[edge]\nid='guarded'\nstate_dir={:?}\nlog_dir={:?}\n",
                dir.path().join("state"),
                dir.path().join("raw")
            ),
        )
        .unwrap();
        // Nothing sealed yet: not running here.
        assert!(!view(&config, &owners(), 100, 10).unwrap().running);
        let health = kyubi_collector::state::store(&config)
            .with_file_name("rules")
            .join("health");
        std::fs::create_dir_all(&health).unwrap();
        let wal = kyubi_wal::WalConfig::builder(
            &health,
            LogId {
                edge: EdgeId::new("guarded").unwrap(),
                kind: LogKind::Derived,
            },
            kyubi_wal::LogMode::Sealing,
            std::sync::Arc::new(kyubi_collector::log_view::NoAlarms),
        )
        .owners(owners())
        .plaintext("test fixture")
        .build()
        .unwrap();
        let mut writer = kyubi_wal::WalWriter::<kyubi_wal::Sealing>::open(wal)
            .await
            .unwrap();
        let event = |watch: &str, said: &str, at_ms| {
            Record::of(&HealthEvent {
                watch: watch.into(),
                said: said.into(),
                measured: (watch == "memory").then_some(3e9),
                at_ms,
            })
            .unwrap()
        };
        writer
            .append(vec![
                event("memory", "attention", 1),
                event("memory", "short", 2),
                event("shed", "paused maths", 3),
                event("shed", "paused learning", 4),
                event("cpu", "ok", 5),
            ])
            .await
            .unwrap();
        writer.record_acked_head().await.unwrap();
        writer.close().await.unwrap();
        let seen = view(&config, &owners(), 100, 1).unwrap();
        assert!(seen.running);
        let memory = seen.watches.iter().find(|w| w.watch == "memory").unwrap();
        assert_eq!((memory.said.as_str(), memory.at_ms), ("short", 2));
        assert_eq!(memory.measured, Some(api::Number(3e9)));
        assert_eq!(seen.actions.len(), 1);
        assert_eq!(seen.actions[0].said, "paused learning");
        assert_eq!(seen.not_shown, 1);
    }
}
