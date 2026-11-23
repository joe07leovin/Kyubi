//! Real process kills through the existing WAL fault injector, with the real storage guard.
#![expect(clippy::expect_used, reason = "test fixtures name failures")]
#[path = "support/cut.rs"]
mod cut;
mod support;
use kyubi_core::{
    Chain, Envelope, Limit, LogKind, LogStore, RowReader,
    testing::{InMemoryLogStore, RecordingAlarms},
};
use kyubi_rules_contract::rules::{Position, RulesRecord, Tick};
use kyubi_rules_engine::host;
use kyubi_wal::{LogMode, Sealing, WalConfig, WalWriter, testing::FaultyStorage};
use std::{
    collections::BTreeMap,
    io::{BufRead, BufReader},
    path::Path,
    process::{Command, Stdio},
    sync::Arc,
    time::Duration,
};
type Failure = Box<dyn std::error::Error>;
fn config(path: &Path, storage: FaultyStorage) -> Result<WalConfig, Failure> {
    Ok(WalConfig::builder(
        path,
        support::log(LogKind::Rules),
        LogMode::Sealing,
        Arc::new(RecordingAlarms::new()),
    )
    .storage(Arc::new(storage))
    .plaintext("test fixture")
    .build()?)
}
fn fixture() -> (Vec<Envelope>, Vec<Tick>, Vec<Envelope>) {
    let mut chain = Chain::new(support::log(LogKind::Raw));
    let source = vec![
        chain.append(support::snapshot()).expect("snapshot"),
        chain.append(support::reading(1000, 20)).expect("reading"),
    ];
    let mut engine = support::engine();
    let model = support::layout();
    let mut records = Vec::new();
    let mut ticks = Vec::new();
    for event_time in (1000..=20000).step_by(1000) {
        let tick = Tick {
            event_time,
            positions: vec![Position {
                log: chain.log().clone(),
                seq: 2,
            }],
        };
        records.extend(
            engine
                .tick(
                    tick.clone(),
                    BTreeMap::from([(
                        chain.log().clone(),
                        if event_time == 1000 {
                            source.clone()
                        } else {
                            Vec::new()
                        },
                    )]),
                    &model,
                )
                .expect("tick"),
        );
        ticks.push(tick);
    }
    (records, ticks, source)
}
#[test]
#[ignore = "child entrypoint invoked by hundred_process_kills_deduplicate_all_rules_records"]
fn rules_crash_child() -> Result<(), Failure> {
    let directory = std::env::var_os("KYUBI_RULES_CRASH_DIR").ok_or("missing parent directory")?;
    let cut = std::env::var("KYUBI_RULES_CRASH_CUT")?.parse::<usize>()?;
    let partial = std::env::var("KYUBI_RULES_CRASH_PARTIAL")? == "1";
    let storage = FaultyStorage::new(); // No filesystem override: cloud overlay must be refused.
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    runtime.block_on(async {
        let writer =
            WalWriter::<Sealing>::open(config(Path::new(&directory), storage.clone())?).await?;
        let mut writer = cut::Cut {
            read_floor: 1,
            store: writer,
            remaining: Some(cut),
            hang: true,
            partial: if partial { Some(storage) } else { None },
        };
        let mut raw = InMemoryLogStore::new(support::log(LogKind::Raw));
        raw.append(vec![support::snapshot(), support::reading(1000, 20)])
            .await?;
        let readers = host::Readers::from([(
            support::log(LogKind::Raw),
            Arc::new(raw) as Arc<dyn RowReader>,
        )]);
        let mut engine = support::engine();
        let model = Arc::new(support::layout());
        for event_time in (1000..=20000).step_by(1000) {
            host::advance(
                &mut engine,
                Tick {
                    event_time,
                    positions: vec![Position {
                        log: support::log(LogKind::Raw),
                        seq: 2,
                    }],
                },
                &readers,
                &mut writer,
                model.clone(),
                Limit::new(10000)?,
            )
            .await?;
        }
        Err::<(), Failure>("child did not reach its cut".into())
    })
}
#[test]
fn hundred_process_kills_deduplicate_all_rules_records() -> Result<(), Failure> {
    let (expected, ticks, source) = fixture();
    assert!(expected.iter().any(|e| matches!(
        e.record().open::<RulesRecord>().map(Result::unwrap),
        Some(RulesRecord::IncidentEvent(_))
    )));
    assert!(expected.iter().any(|e| matches!(
        e.record().open::<RulesRecord>().map(Result::unwrap),
        Some(RulesRecord::ActionRequest(_))
    )));
    let incident_action_cut = expected
        .windows(2)
        .position(|pair| {
            matches!(
                pair[0].record().open::<RulesRecord>().map(Result::unwrap),
                Some(RulesRecord::IncidentEvent(_))
            ) && matches!(
                pair[1].record().open::<RulesRecord>().map(Result::unwrap),
                Some(RulesRecord::ActionRequest(_))
            )
        })
        .expect("fixture cuts between incident and action")
        + 1;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let gate = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR"))?;
    runtime.block_on(async {
        WalWriter::<Sealing>::open(config(gate.path(), FaultyStorage::new())?)
            .await?
            .close()
            .await?;
        Ok::<_, Failure>(())
    })?;
    let interesting = expected
        .iter()
        .enumerate()
        .filter(|(_, e)| {
            matches!(
                e.record().open::<RulesRecord>().map(Result::unwrap),
                Some(
                    RulesRecord::RuleResult(_)
                        | RulesRecord::IncidentEvent(_)
                        | RulesRecord::ActionRequest(_)
                        | RulesRecord::RuleCheckpoint(_)
                )
            )
        })
        .map(|(i, _)| i)
        .collect::<Vec<_>>();
    let mut seed = 31u64;
    for round in 0..100 {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        let cut = if round == 0 {
            incident_action_cut
        } else {
            interesting[seed as usize % interesting.len()]
        };
        let directory = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR"))?;
        let mut child = Command::new(std::env::current_exe()?)
            .args([
                "--ignored",
                "--exact",
                "rules_crash_child",
                "--nocapture",
                "--test-threads=1",
            ])
            .env("KYUBI_RULES_CRASH_DIR", directory.path())
            .env("KYUBI_RULES_CRASH_CUT", cut.to_string())
            .env(
                "KYUBI_RULES_CRASH_PARTIAL",
                if matches!(
                    expected[cut]
                        .record()
                        .open::<RulesRecord>()
                        .map(Result::unwrap),
                    Some(RulesRecord::RuleCheckpoint(_))
                ) {
                    "1"
                } else {
                    "0"
                },
            )
            .stdout(Stdio::piped())
            .spawn()?;
        let stdout = child.stdout.take().ok_or("child stdout")?;
        let (send, receive) = std::sync::mpsc::channel();
        let reader = std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if line == "HANG" {
                    let _ = send.send(());
                    break;
                }
            }
        });
        let reached = receive.recv_timeout(Duration::from_secs(60));
        child.kill()?;
        child.wait()?;
        reader.join().map_err(|_| "child reader panicked")?;
        reached?;
        runtime.block_on(async {
            let mut writer =
                WalWriter::<Sealing>::open(config(directory.path(), FaultyStorage::new())?).await?;
            let page = Limit::new(10000)?;
            let prefix = writer.reader().rows_since(None, page).await?;
            let mut raw = InMemoryLogStore::new(support::log(LogKind::Raw));
            raw.append(source.iter().map(|e| e.record().clone()).collect())
                .await?;
            let readers = host::Readers::from([(
                support::log(LogKind::Raw),
                Arc::new(raw) as Arc<dyn RowReader>,
            )]);
            let mut engine = support::engine();
            let model = Arc::new(support::layout());
            host::recover(&mut engine, &readers, &mut writer, model.clone(), page).await?;
            let last = prefix
                .iter()
                .filter_map(|e| {
                    if let Some(RulesRecord::Tick(t)) =
                        e.record().open::<RulesRecord>().map(Result::unwrap)
                    {
                        Some(t.event_time)
                    } else {
                        None
                    }
                })
                .max()
                .unwrap_or(0);
            for tick in ticks.iter().filter(|t| t.event_time > last) {
                host::advance(
                    &mut engine,
                    tick.clone(),
                    &readers,
                    &mut writer,
                    model.clone(),
                    page,
                )
                .await?;
            }
            assert_eq!(
                writer.reader().rows_since(None, page).await?,
                expected,
                "round {round}, cut {cut}"
            );
            writer.close().await?;
            Ok::<_, Failure>(())
        })?;
    }
    Ok(())
}
