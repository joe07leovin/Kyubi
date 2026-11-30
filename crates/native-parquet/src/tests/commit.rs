//! One batch's commit: rows, ledger and raw copy; replay; refusal; restarts and kills.
use super::fake::{Clock, Faulty, Memory, Shared};
use super::*;
use crate::manifest::MANIFEST;
use crate::storage::Folder;
use kyubi_context_contract::context_rows::Snapshot;
use std::sync::Arc;

fn min_file_bytes() -> usize {
    policy().unwrap().min_file_bytes
}

/// The context record in force before `next`: what the host hands a writer that resumes there.
fn in_force(envelopes: &[Envelope], next: SeqId) -> Option<Envelope> {
    envelopes
        .iter()
        .take_while(|e| e.id() < next)
        .filter(|e| e.open::<Snapshot>().is_some())
        .last()
        .cloned()
}

#[test]
fn setup_requires_consent_and_bounds_before_open() {
    let root = tempfile::tempdir().unwrap();
    let dest = root.path().to_str().unwrap();
    for (k, v) in [
        ("plaintext", "disabled"),
        ("file_bytes", "9999999999"),
        ("file_bytes", "1"),
        ("window_ms", "0"),
        ("destination", "relative"),
        ("start_evidence", "x:y"),
        ("removal_signers", "nobody:zz"),
        ("format", "readable-row@3"),
    ] {
        let mut d = draft(dest);
        d.values.insert(k.into(), v.into());
        assert!(configure(&d, &sample_log(), None).is_err(), "{k}={v}");
    }
    assert_eq!(std::fs::read_dir(root.path()).unwrap().count(), 0);
}

/// Every position lands once: its ledger row, its raw copy, and its row in its table when
/// written; a restart mid-log and a replay that overlaps change nothing; the offline check
/// holds on the folder and on the bucket.
#[tokio::test]
async fn every_position_has_its_ledger_row_raw_copy_and_row_and_the_rebuild_check_holds() {
    let envelopes = mixed(300);
    for bucket in [false, true] {
        let temp = tempfile::tempdir().unwrap();
        let memory = Memory::default();
        let store = || -> Box<dyn Store> {
            if bucket {
                Box::new(memory.clone())
            } else {
                Box::new(Folder(folder(temp.path())))
            }
        };
        let tune = |a: &mut Archive| {
            a.policy.chapter_positions = 64;
            a.config.file_bytes = min_file_bytes();
        };
        let mut a = archive(
            Shared(Arc::<dyn Store>::from(store())),
            Clock::default(),
            tune,
        );
        run(&mut a, &envelopes[..150], 37).await;
        drop(a);
        // A restart: a new writer resumed from the record in force, then a replay overlapping
        // what is already archived.
        let mut a = archive(
            Shared(Arc::<dyn Store>::from(store())),
            Clock::default(),
            tune,
        );
        a.writer
            .resume(&in_force(&envelopes, envelopes[100].id()).unwrap());
        run(&mut a, &envelopes[100..], 41).await;
        run(&mut a, &envelopes[290..], 10).await;
        let m = manifest_of(&a).await;
        assert_eq!(m.frontier.next, 301);
        assert_eq!(m.counts.total(), Some(300));
        assert!(
            m.counts.written > 0 && m.counts.not_sent > 0,
            "{:?}",
            m.counts
        );
        assert_eq!(m.chapters.count, 4);
        let dir = if bucket {
            spill(&memory, temp.path())
        } else {
            folder(temp.path())
        };
        let (held, words) = rebuild(&dir, &[]);
        assert!(held, "{words}");
        assert!(words.contains("\"positions\": 300"), "{words}");
    }
}

/// A record whose typed row alone is over the file size is refused with why (never a stalled
/// output) and its raw copy kept; a replay of it after a kill before the host saved is refused
/// again from the ledger, and the next batch starts after it.
#[tokio::test]
async fn a_refused_position_is_refused_again_on_replay_and_delivery_goes_on_after_it() {
    let mut chain = Chain::new(sample_log());
    let big = "x".repeat(min_file_bytes() * 2);
    let mut records: Vec<Record> = (0..3).map(|i| reading(i, 1_700_000_000_000 + i)).collect();
    if let Record::RawPayload(r) = &mut records[2] {
        r.channel.encoding = PayloadEncoding::Utf8;
        r.payload = Payload::from(big.into_bytes());
    }
    records.push(reading(4, 1_700_000_000_004));
    let envelopes: Vec<Envelope> = records
        .into_iter()
        .map(|r| chain.append(r).unwrap())
        .collect();
    for bucket in [false, true] {
        let temp = tempfile::tempdir().unwrap();
        let store: Box<dyn Store> = if bucket {
            Box::new(Memory::default())
        } else {
            Box::new(Folder(folder(temp.path())))
        };
        let shared: Arc<dyn Store> = Arc::from(store);
        let tune = |a: &mut Archive| a.config.file_bytes = min_file_bytes();
        let mut a = archive(Shared(shared.clone()), Clock::default(), tune);
        let refused = |e: crate::BoxError| match *e.downcast::<kyubi_sink_process::Error>().unwrap()
        {
            kyubi_sink_process::Error::Refused { at, reason } => (at, reason),
            other => panic!("{other}"),
        };
        let (at, why) = refused(a.deliver(&envelopes).await.unwrap_err());
        assert_eq!(at, envelopes[2].id());
        assert!(why.contains("larger than the file size"), "{why}");
        // Killed before the host saved: a new writer is handed the whole batch again.
        let mut a = archive(Shared(shared.clone()), Clock::default(), tune);
        let (again, why_again) = refused(a.deliver(&envelopes).await.unwrap_err());
        assert_eq!((again, &why_again), (at, &why));
        assert_eq!(a.deliver(&envelopes[3..]).await.unwrap(), envelopes[3].id());
        let m = manifest_of(&a).await;
        assert_eq!(
            (m.counts.written, m.counts.refused, m.frontier.next),
            (3, 1, 5)
        );
        if !bucket {
            let (held, words) = rebuild(&folder(temp.path()), &[]);
            assert!(held, "{words}");
        }
    }
}

/// The manifest is swapped `If-Match` the version read (`If-None-Match: *` for the first), so
/// a second writer that read the same version loses with "Concurrent archive writer" and
/// confirms nothing.
#[tokio::test]
async fn the_manifest_swap_is_conditional_and_the_second_writer_loses() {
    let envelopes = mixed(40);
    let memory = Memory::default();
    let a_store = Faulty::new(memory.clone());
    let a_seen = a_store.seen.clone();
    let mut a = archive(a_store, Clock::default(), |_| {});
    run(&mut a, &envelopes[..10], 10).await;
    let first = a_seen
        .lock()
        .unwrap()
        .wire
        .iter()
        .find(|w| w.name == MANIFEST)
        .cloned()
        .unwrap();
    assert_eq!(first.condition.as_deref(), Some("*"));
    let gate = fake::Gate::new();
    let mut b_store = Faulty::new(memory.clone());
    b_store.gate = Some(gate.clone());
    let b_seen = b_store.seen.clone();
    let mut b = archive(b_store, Clock::default(), |_| {});
    let batch = envelopes[10..20].to_vec();
    let paused = tokio::spawn(async move {
        let r = b.deliver(&batch).await.map_err(|e| e.to_string());
        (b, r)
    });
    gate.reached.notified().await;
    let read = memory.etag(MANIFEST);
    run(&mut a, &envelopes[10..30], 5).await;
    gate.release.add_permits(1);
    let (_, result) = paused.await.unwrap();
    assert_eq!(result.unwrap_err(), "Concurrent archive writer");
    let swap = b_seen
        .lock()
        .unwrap()
        .wire
        .iter()
        .rev()
        .find(|w| w.name == MANIFEST)
        .cloned()
        .unwrap();
    assert_eq!(swap.condition, read, "the swap names the version it read");
    assert!(swap.refused);
    assert_eq!(manifest_of(&a).await.frontier.next, 31);
}

/// Kill after every write or remove of a commit (folder and bucket), restart with the record in
/// force, and the host replays from its checkpoint: the archive ends byte for byte as an
/// uninterrupted run, no position twice, none missing. Also a lost answer to a manifest swap
/// that did land: the replay confirms it.
#[tokio::test]
async fn a_kill_after_any_step_ends_as_an_uninterrupted_run() {
    let envelopes = mixed(90);
    let tune = |a: &mut Archive| {
        a.policy.chapter_positions = 16;
        a.config.file_bytes = min_file_bytes();
    };
    for bucket in [false, true] {
        for after in [false, true] {
            let reference = tempfile::tempdir().unwrap();
            let memory = Memory::default();
            let new_store = |dir: &Path, memory: &Memory| -> Box<dyn Store> {
                if bucket {
                    Box::new(memory.clone())
                } else {
                    Box::new(Folder(folder(dir)))
                }
            };
            let mut a = archive(
                Shared(Arc::<dyn Store>::from(new_store(reference.path(), &memory))),
                Clock::default(),
                tune,
            );
            run(&mut a, &envelopes, 9).await;
            let want = snapshot(&a, bucket, reference.path(), &memory).await;
            let mut kill = 0;
            loop {
                let temp = tempfile::tempdir().unwrap();
                let memory = Memory::default();
                let faulty = Faulty::new(Shared(Arc::<dyn Store>::from(new_store(
                    temp.path(),
                    &memory,
                ))));
                let seen = faulty.seen.clone();
                seen.lock().unwrap().fail_at = Some(kill);
                seen.lock().unwrap().fail_after_write = after;
                let mut a = archive(faulty.clone(), Clock::default(), tune);
                let mut confirmed = 0;
                let mut killed = false;
                while confirmed < envelopes.len() {
                    let end = (confirmed + 9).min(envelopes.len());
                    match a.deliver(&envelopes[confirmed..end]).await {
                        Ok(_) => confirmed = end,
                        Err(e) => {
                            assert!(e.to_string().contains("injected fault"), "{e}");
                            killed = true;
                            a = archive(faulty.clone(), Clock::default(), tune);
                            if let Some(e) = in_force(&envelopes, envelopes[confirmed].id()) {
                                a.writer.resume(&e);
                            }
                        }
                    }
                }
                let got = snapshot(&a, bucket, temp.path(), &memory).await;
                assert_eq!(
                    got, want,
                    "kill at step {kill} (after write: {after}, bucket: {bucket})"
                );
                if !killed {
                    break;
                }
                kill += 1;
            }
            assert!(kill > 20, "every step was reached: {kill}");
        }
    }
}

/// What an archive holds: the manifest and every file it and its chapters name, and on a
/// folder every file there is (a sweep leaves nothing unnamed).
async fn snapshot(
    a: &Archive,
    bucket: bool,
    dir: &Path,
    memory: &Memory,
) -> Vec<(String, Vec<u8>)> {
    let m = manifest_of(a).await;
    let mut names: Vec<String> = m.open.parts.iter().map(|p| p.path()).collect();
    let mut head = m.chapters.head.clone();
    while let Some(h) = head {
        let (_, c) = a.chapter(&h).await.unwrap();
        names.extend(c.parts.iter().map(|p| p.path()));
        names.push(crate::manifest::chapter_path(c.first, &c.link));
        head = c.previous;
    }
    names.push(MANIFEST.into());
    names.sort();
    let read = |n: &str| -> Vec<u8> {
        if bucket {
            memory.bytes(n).unwrap()
        } else {
            std::fs::read(folder(dir).join(n)).unwrap()
        }
    };
    if !bucket {
        let mut all = Vec::new();
        crate::storage::Folder(folder(dir))
            .list(
                "v2",
                None,
                crate::storage::PageBounds {
                    keys: 100_000,
                    bytes: 0,
                },
            )
            .await
            .unwrap()
            .entries
            .into_iter()
            .filter(|l| !l.name.ends_with(".lock"))
            .for_each(|l| all.push(l.name));
        assert_eq!(all, names, "a folder holds only what its manifest names");
    }
    names.iter().map(|n| (n.clone(), read(n))).collect()
}

/// A folder part a reader holds open when it is replaced is reported and tried again on a
/// later commit; delivery goes on.
#[tokio::test]
async fn a_busy_retired_part_is_reported_and_removed_later() {
    let temp = tempfile::tempdir().unwrap();
    let envelopes = mixed(30);
    let store = Faulty::new(Folder(folder(temp.path())));
    let seen = store.seen.clone();
    let mut a = archive(store, Clock::default(), |_| {});
    run(&mut a, &envelopes[..10], 10).await;
    let m = manifest_of(&a).await;
    let ledger = m
        .open
        .parts
        .iter()
        .find(|p| p.table == LEDGER)
        .unwrap()
        .path();
    seen.lock().unwrap().busy.push(ledger.clone());
    run(&mut a, &envelopes[10..20], 10).await;
    assert!(
        a.busy.iter().any(|b| b.starts_with(&ledger)),
        "{:?}",
        a.busy
    );
    assert!(manifest_of(&a).await.retired.contains(&ledger));
    assert!(folder(temp.path()).join(&ledger).exists());
    seen.lock().unwrap().busy.clear();
    run(&mut a, &envelopes[20..], 10).await;
    assert!(a.busy.is_empty());
    assert!(!folder(temp.path()).join(&ledger).exists());
    let (held, words) = rebuild(&folder(temp.path()), &[]);
    assert!(held, "{words}");
}

/// An empty archive offered a first batch mid-log, with no predecessor and no cited evidence,
/// is refused in words; with evidence cited it starts there and says why.
#[tokio::test]
async fn an_empty_archive_never_quietly_begins_mid_log() {
    let envelopes = mixed(20);
    let mut a = archive(Memory::default(), Clock::default(), |_| {});
    let said = a.deliver(&envelopes[5..]).await.unwrap_err().to_string();
    assert!(
        said.contains("must begin with the log's first record"),
        "{said}"
    );
    let mut a = archive(Memory::default(), Clock::default(), |a| {
        a.config.evidence = Some(crate::manifest::Evidence {
            position: 3,
            hash: envelopes[2].hash().to_string(),
        });
    });
    run(&mut a, &envelopes[5..], 5).await;
    let m = manifest_of(&a).await;
    assert_eq!(m.start.position, 6);
    assert_eq!(m.start.evidence.unwrap().position, 3);
}

/// A version 1 archive continues into v2: its files stay byte for byte, the chain runs across
/// (v2 starts at its next position after its last hash), a replay into the v1 range is checked
/// against its parts, and one that differs is refused.
#[tokio::test]
async fn a_version_1_archive_continues_into_version_2() {
    use arrow_array::{FixedSizeBinaryArray, RecordBatch, UInt64Array};
    let temp = tempfile::tempdir().unwrap();
    let dir = folder(temp.path());
    std::fs::create_dir_all(&dir).unwrap();
    let envelopes = mixed(40);
    let v1 = &envelopes[..12];
    let schema = Arc::new(arrow_schema::Schema::new(vec![
        arrow_schema::Field::new("record", arrow_schema::DataType::UInt64, false),
        arrow_schema::Field::new(
            "evidence_hash",
            arrow_schema::DataType::FixedSizeBinary(32),
            false,
        ),
    ]));
    let batch = RecordBatch::try_new(
        schema.clone(),
        vec![
            Arc::new(UInt64Array::from_iter_values(
                v1.iter().map(|e| e.id().get()),
            )),
            Arc::new(
                FixedSizeBinaryArray::try_from_iter(
                    v1.iter().map(|e| e.hash().as_bytes().to_vec()),
                )
                .unwrap(),
            ),
        ],
    )
    .unwrap();
    let mut bytes = Vec::new();
    let mut w = parquet::arrow::ArrowWriter::try_new(&mut bytes, schema, None).unwrap();
    w.write(&batch).unwrap();
    w.close().unwrap();
    let sha = digest(&bytes);
    std::fs::write(dir.join(format!("{sha}.parquet")), &bytes).unwrap();
    let v1_manifest = serde_json::json!({"files": [{
        "file": format!("{sha}.parquet"), "sha256": sha, "first": 1, "rows": 12,
        "last_hash": v1[11].hash().to_string(), "hash_column": "evidence_hash",
        "window": null, "window_ms": 1000, "layout": "x", "bytes": bytes.len()}],
        "pending": null, "retired": null});
    let v1_bytes = serde_json::to_vec(&v1_manifest).unwrap();
    std::fs::write(dir.join("manifest.json"), &v1_bytes).unwrap();
    let mut a = archive(Folder(dir.clone()), Clock::default(), |_| {});
    a.writer
        .resume(&in_force(&envelopes, envelopes[12].id()).unwrap());
    // Overlapping the v1 range: checked against the v1 part, then continued in v2.
    run(&mut a, &envelopes[8..], 10).await;
    let m = manifest_of(&a).await;
    assert_eq!(m.start.position, 13);
    assert_eq!(
        m.start.predecessor.as_ref().unwrap().manifest,
        digest(&v1_bytes)
    );
    assert_eq!(std::fs::read(dir.join("manifest.json")).unwrap(), v1_bytes);
    assert_eq!(
        std::fs::read(dir.join(format!("{sha}.parquet"))).unwrap(),
        bytes
    );
    let (held, words) = rebuild(&dir, &[]);
    assert!(held, "{words}");
    // A replay into the v1 range that is not what v1 holds is refused.
    let mut other = Chain::new(sample_log());
    let forged: Vec<Envelope> = (0..3)
        .map(|i| other.append(reading(100 + i, 5)).unwrap())
        .collect();
    let said = a.deliver(&forged).await.unwrap_err().to_string();
    assert!(said.contains("Replay evidence differs"), "{said}");
}

/// Records at every edge of the CLR's value matrix, text holding NUL (written as no value, a
/// recorded loss), a context set larger than the file size, and a flood of one not-sent kind:
/// each lands as written, a recorded loss or refused, never a stall; the check holds through
/// the raw copy.
#[tokio::test]
async fn every_value_kind_lands_as_written_a_loss_or_refused_never_a_stall() {
    let log = sample_log();
    let values: Vec<_> = kyubi_clr::writer::matrix::json_values()
        .into_iter()
        .map(|(v, _)| v)
        .collect();
    let mut chain = Chain::new(log.clone());
    let mut envelopes: Vec<Envelope> = kyubi_clr::writer::matrix::readings(&log, &values)
        .iter()
        .map(|e| chain.append(e.record().clone()).unwrap())
        .collect();
    for r in kyubi_core::testing::sample_records(1..400) {
        envelopes.push(chain.append(r).unwrap());
    }
    let temp = tempfile::tempdir().unwrap();
    let mut a = archive(Folder(folder(temp.path())), Clock::default(), |a| {
        a.config.file_bytes = min_file_bytes();
    });
    let refused = run(&mut a, &envelopes, 64).await;
    assert!(refused.is_empty(), "{refused:?}");
    let m = manifest_of(&a).await;
    assert_eq!(m.counts.written as usize, values.len());
    assert_eq!(m.counts.not_sent, 399);
    let (held, words) = rebuild(&folder(temp.path()), &[]);
    assert!(held, "{words}");
    // The NUL text's loss is in its ledger row.
    let ledger: Vec<_> = futures_util::future::join_all(
        m.open
            .parts
            .iter()
            .filter(|p| p.table == LEDGER)
            .map(|p| a.part(p)),
    )
    .await
    .into_iter()
    .flat_map(|d| d.unwrap().ledger().unwrap())
    .collect();
    assert!(
        ledger
            .iter()
            .any(|r| r.losses.iter().any(|(f, _)| f == "value_text")),
        "no loss recorded"
    );
}

/// "Describe yourself" (hole 49): a writable folder answers each signed line whose field the
/// format writes for a reading, as unchecked (the files are its own); a line naming a column
/// the format does not write is left unanswered (gone); a folder that cannot be made is said.
#[tokio::test]
async fn describe_answers_the_lines_the_format_writes_and_says_an_unwritable_folder() {
    let dir = tempfile::tempdir().unwrap();
    let mut native = Native::default();
    native
        .open(
            sample_log(),
            draft(dir.path().to_str().unwrap()),
            vec![],
            Default::default(),
        )
        .await
        .unwrap();
    let line = |field: &str| MappedLine {
        part: "value".into(),
        field: field.into(),
        layout_column: false,
    };
    native.lines(vec![line("value_f64"), line("pressure")]);
    assert_eq!(
        native.describe(Vec::new()).await.unwrap(),
        [DescribedField::self_made("value_f64")]
    );
    kyubi_sink_process::conformance::describe_claims_only_what_is_written(
        &manifest("native-parquet".into(), "0".repeat(64), 1).unwrap(),
        &mut native,
        line("value_f64"),
        Vec::new(),
    )
    .await;
    let file = dir.path().join("a-file");
    std::fs::write(&file, b"x").unwrap();
    let said = Native::default()
        .open(
            sample_log(),
            draft(file.join("archive").to_str().unwrap()),
            vec![],
            Default::default(),
        )
        .await
        .unwrap_err()
        .to_string();
    assert!(said.contains("cannot be made"), "{said}");
}
