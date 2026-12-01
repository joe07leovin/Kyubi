//! A bucket has no lock: two writers, the orphan scan (never a delete), and the signed removal
//! with its hold, merge and resume.
use super::fake::{Clock, Faulty, Gate, Memory};
use super::*;
use crate::manifest::{Hold, MANIFEST};
use ring::signature::KeyPair;

struct Signer {
    pair: ring::signature::Ed25519KeyPair,
}

impl Signer {
    fn new() -> Self {
        let pkcs8 =
            ring::signature::Ed25519KeyPair::generate_pkcs8(&ring::rand::SystemRandom::new())
                .unwrap();
        Self {
            pair: ring::signature::Ed25519KeyPair::from_pkcs8(pkcs8.as_ref()).unwrap(),
        }
    }
    fn setting(&self, name: &str) -> String {
        format!(
            "{name}:{}",
            kyubi_fs::hex::encode(self.pair.public_key().as_ref())
        )
    }
    fn hold(&self, by: &str, merge: bool) -> Hold {
        let mut hold = Hold {
            removal: "removal-1".into(),
            signed_by: by.into(),
            signature: String::new(),
            at: 1,
            merge,
        };
        let bytes = crate::hold::signed_bytes(&sample_log().to_string(), &hold);
        hold.signature = kyubi_fs::hex::encode(self.pair.sign(&bytes).as_ref());
        hold
    }
}

fn trusted(a: &mut Archive, signer: &Signer) {
    a.trust = Box::new(crate::hold::Signers::parse(&signer.setting("ana")).unwrap());
}

fn held_reason(e: crate::BoxError) -> String {
    match *e.downcast::<kyubi_sink_process::Error>().unwrap() {
        kyubi_sink_process::Error::Held(h) => h.reason,
        other => panic!("not held: {other}"),
    }
}

/// Every part name the manifest and its chapters name.
async fn named(a: &Archive) -> std::collections::BTreeSet<String> {
    let m = manifest_of(a).await;
    let mut names: std::collections::BTreeSet<String> =
        m.open.parts.iter().map(|p| p.path()).collect();
    let mut head = m.chapters.head.clone();
    while let Some(h) = head {
        let (_, c) = a.chapter(&h).await.unwrap();
        names.extend(c.parts.iter().map(|p| p.path()));
        head = c.previous;
    }
    names
}

fn parts(memory: &Memory) -> Vec<String> {
    memory
        .names()
        .into_iter()
        .filter(|n| crate::manifest::part_path(n, 48).is_some())
        .collect()
}

/// Two writers on one bucket: one paused between its part uploads and its swap, the other
/// committing many batches, closing chapters and scanning (clock moved past any age). Nothing is
/// ever deleted on the bucket; the scan reports exactly the paused writer's parts (count, bytes,
/// oldest), in the manifest and as the gauges; the paused one's swap fails, it restarts,
/// uploads again, swaps and confirms; every part a manifest names is there.
#[tokio::test]
async fn two_writers_on_one_bucket_delete_nothing_and_the_scan_reports_only_the_lost_parts() {
    let envelopes = mixed(200);
    let memory = Memory::default();
    let clock = Clock::default();
    let tune = |a: &mut Archive| a.policy.chapter_positions = 16;
    let a_store = Faulty::new(memory.clone());
    let a_seen = a_store.seen.clone();
    let mut a = archive(a_store, clock.clone(), tune);
    run(&mut a, &envelopes[..20], 10).await;
    let gate = Gate::new();
    let mut b_store = Faulty::new(memory.clone());
    b_store.gate = Some(gate.clone());
    let b_seen = b_store.seen.clone();
    let b = archive(b_store, clock.clone(), tune);
    let batch = envelopes[20..30].to_vec();
    let paused = tokio::spawn(async move {
        let mut b = b;
        let r = b.deliver(&batch).await.map_err(|e| e.to_string());
        (b, r)
    });
    gate.reached.notified().await;
    let lost: Vec<(String, u64)> = b_seen
        .lock()
        .unwrap()
        .writes
        .iter()
        .filter(|(n, _)| crate::manifest::part_path(n, 48).is_some())
        .cloned()
        .collect();
    assert!(!lost.is_empty());
    // A carries on: other batch sizes (so other part names), chapters closing, and a scan
    // each time the clock passes the scan period.
    for chunk in envelopes[20..150].chunks(7) {
        *clock.0.lock().unwrap() += 3_600_000;
        a.deliver(chunk).await.unwrap();
    }
    *clock.0.lock().unwrap() += 3_600_000;
    a.deliver(&envelopes[150..151]).await.unwrap();
    a.deliver(&envelopes[151..152]).await.unwrap();
    assert!(
        a_seen.lock().unwrap().removes.is_empty(),
        "a bucket writer deleted"
    );
    let named_now = named(&a).await;
    let unnamed: Vec<String> = parts(&memory)
        .into_iter()
        .filter(|n| !named_now.contains(n))
        .collect();
    // The paused writer's parts that nobody names (a part with the same rows as one the other
    // writer wrote has the same name, and is named).
    let mut want: Vec<String> = lost
        .iter()
        .map(|(n, _)| n.clone())
        .filter(|n| !named_now.contains(n))
        .collect();
    assert!(!want.is_empty());
    want.sort();
    want.dedup();
    assert_eq!(unnamed, want, "only the paused writer's parts are unnamed");
    let gauges = manifest_of(&a).await.orphans;
    assert_eq!(gauges.count as usize, want.len());
    assert_eq!(
        gauges.bytes,
        want.iter()
            .map(|n| memory.bytes(n).unwrap().len() as u64)
            .sum::<u64>()
    );
    assert!(gauges.oldest_ms.is_some());
    gate.release.add_permits(1);
    let (b, result) = paused.await.unwrap();
    assert_eq!(result.unwrap_err(), "Concurrent archive writer");
    assert!(b_seen.lock().unwrap().removes.is_empty());
    drop(b);
    // B restarts: the host replays from its checkpoint, B uploads what it needs and confirms.
    let mut b = archive(Faulty::new(memory.clone()), clock.clone(), tune);
    b.writer.resume(&envelopes[3]);
    run(&mut b, &envelopes[20..200], 13).await;
    for name in named(&b).await {
        assert!(
            memory.bytes(&name).is_some(),
            "{name} is named but not there"
        );
    }
    let temp = tempfile::tempdir().unwrap();
    let (held, words) = rebuild(&spill(&memory, temp.path()), &[]);
    assert!(held, "{words}");
}

/// Same run on a folder: the sweep deletes unnamed parts only under the lease, and a second
/// writer cannot reach its upload while the first holds it.
#[tokio::test]
async fn on_a_folder_only_the_lease_holder_writes_or_sweeps() {
    let temp = tempfile::tempdir().unwrap();
    let envelopes = mixed(60);
    let dir = folder(temp.path());
    let gate = Gate::new();
    let mut a_store = Faulty::new(crate::storage::Folder::new(dir.clone()));
    a_store.gate = Some(gate.clone());
    let a = archive(a_store, Clock::default(), |_| {});
    let batch = envelopes[..20].to_vec();
    let paused = tokio::spawn(async move {
        let mut a = a;
        let r = a.deliver(&batch).await.map_err(|e| e.to_string());
        (a, r)
    });
    gate.reached.notified().await;
    let b_store = Faulty::new(crate::storage::Folder::new(dir.clone()));
    let b_seen = b_store.seen.clone();
    let mut b = archive(b_store, Clock::default(), |_| {});
    let said = b.deliver(&envelopes[..20]).await.unwrap_err().to_string();
    assert!(said.contains("destination already owned"), "{said}");
    assert!(
        b_seen.lock().unwrap().writes.is_empty(),
        "the second writer uploaded"
    );
    gate.release.add_permits(1);
    let (_, r) = paused.await.unwrap();
    r.unwrap();
    // A leftover from a killed writer (a part named by nothing) is swept by the next commit.
    let stray = dir
        .join("v2/t=readings/w=0")
        .join(format!("{}.parquet", "a".repeat(64)));
    std::fs::create_dir_all(stray.parent().unwrap()).unwrap();
    std::fs::write(&stray, b"left by a killed writer").unwrap();
    let keep = dir.join("v2/notes.txt");
    std::fs::write(&keep, b"a person's file").unwrap();
    run(&mut b, &envelopes[20..], 20).await;
    assert!(!stray.exists());
    assert!(keep.exists(), "only part files are swept");
}

/// The signed removal with two writers on two hosts: A paused after its uploads and before its
/// swap, B idle. The hold swap succeeds; B's next commit is held (with who started it) and
/// uploads nothing; A's swap fails and A is then held. The removal deletes A's unnamed parts and
/// nothing a manifest or chapter names; after resume both write again, A uploads its parts
/// again and confirms; the rebuild check holds.
#[tokio::test]
async fn a_signed_removal_holds_every_writer_and_deletes_only_unnamed_parts() {
    let envelopes = mixed(120);
    let memory = Memory::default();
    let signer = Signer::new();
    let tune = |a: &mut Archive| a.policy.chapter_positions = 16;
    let mut b = archive(Faulty::new(memory.clone()), Clock::default(), tune);
    trusted(&mut b, &signer);
    run(&mut b, &envelopes[..40], 8).await;
    let gate = Gate::new();
    let mut a_store = Faulty::new(memory.clone());
    a_store.gate = Some(gate.clone());
    let a_seen = a_store.seen.clone();
    let mut a = archive(a_store, Clock::default(), tune);
    trusted(&mut a, &signer);
    let batch = envelopes[40..50].to_vec();
    let paused = tokio::spawn(async move {
        let mut a = a;
        let r = a.deliver(&batch).await.map_err(|e| e.to_string());
        (a, r)
    });
    gate.reached.notified().await;
    let a_parts: Vec<String> = a_seen
        .lock()
        .unwrap()
        .writes
        .iter()
        .map(|w| w.0.clone())
        .filter(|n| crate::manifest::part_path(n, 48).is_some())
        .collect();
    let mut remover = archive(Faulty::new(memory.clone()), Clock::default(), tune);
    trusted(&mut remover, &signer);
    let hold = signer.hold("ana", false);
    let held = remover.hold(&hold).await.unwrap();
    let before_named = named(&remover).await;
    let b_seen_before = memory.names();
    let reason = held_reason(b.deliver(&envelopes[40..48]).await.unwrap_err());
    assert_eq!(reason, "Unused files are being removed by ana");
    assert_eq!(memory.names(), b_seen_before, "a held writer uploaded");
    gate.release.add_permits(1);
    let (mut a, r) = paused.await.unwrap();
    assert_eq!(r.unwrap_err(), "Concurrent archive writer");
    let reason = held_reason(a.deliver(&envelopes[40..50]).await.unwrap_err());
    assert!(reason.contains("ana"), "{reason}");
    let (report, last) = remover.remove(&hold, held).await.unwrap();
    for name in &a_parts {
        assert!(
            memory.bytes(name).is_none() || before_named.contains(name),
            "{name} left"
        );
    }
    assert!(report.deleted >= 1);
    for name in &before_named {
        assert!(
            memory.bytes(name).is_some(),
            "{name} is named and was deleted"
        );
    }
    remover.resume(&hold, &last, &report).await.unwrap();
    // A's gate stays open from here on.
    gate.release
        .add_permits(tokio::sync::Semaphore::MAX_PERMITS / 2);
    run(&mut a, &envelopes[40..80], 10).await;
    run(&mut b, &envelopes[40..120], 9).await;
    for name in named(&b).await {
        assert!(
            memory.bytes(&name).is_some(),
            "{name} is named but not there"
        );
    }
    let temp = tempfile::tempdir().unwrap();
    let (held, words) = rebuild(&spill(&memory, temp.path()), &[]);
    assert!(held, "{words}");
}

/// A hold that is unsigned or badly signed keeps writers held, said in words, and no removal
/// runs under it; a removal killed after deleting some parts leaves the hold set (writers stay
/// held) until it is run again; a resume whose swap finds the manifest changed under the hold
/// stops and deletes nothing more.
#[tokio::test]
async fn a_bad_or_unfinished_hold_keeps_writers_held_and_never_deletes_twice() {
    let envelopes = mixed(60);
    let memory = Memory::default();
    let signer = Signer::new();
    let mut w = archive(Faulty::new(memory.clone()), Clock::default(), |_| {});
    trusted(&mut w, &signer);
    run(&mut w, &envelopes[..30], 10).await;
    // Planted: a hold no trusted key signed, written straight into the manifest.
    let mut forged = signer.hold("ana", false);
    forged.signature = kyubi_fs::hex::encode(&[7; 64]);
    let mut m = manifest_of(&w).await;
    m.hold = Some(forged.clone());
    memory.set(MANIFEST, serde_json::to_vec(&m).unwrap());
    let reason = held_reason(w.deliver(&envelopes[30..40]).await.unwrap_err());
    assert!(reason.contains("does not verify"), "{reason}");
    let said = w.removal(&forged).await.unwrap_err().to_string();
    assert!(said.contains("not signed as it must be"), "{said}");
    m.hold = None;
    memory.set(MANIFEST, serde_json::to_vec(&m).unwrap());
    // A stray part, then a removal killed after its first delete.
    memory.set(
        &format!("v2/t=readings/w=0/{}.parquet", "b".repeat(64)),
        b"x".to_vec(),
    );
    memory.set(
        &format!("v2/t=readings/w=0/{}.parquet", "c".repeat(64)),
        b"y".to_vec(),
    );
    let faulty = Faulty::new(memory.clone());
    let mut remover = archive(faulty.clone(), Clock::default(), |_| {});
    trusted(&mut remover, &signer);
    let hold = signer.hold("ana", false);
    faulty.seen.lock().unwrap().fail_at = Some(2);
    assert!(remover.removal(&hold).await.is_err());
    assert_eq!(
        manifest_of(&w).await.hold.as_ref(),
        Some(&hold),
        "the hold stays"
    );
    held_reason(w.deliver(&envelopes[30..40]).await.unwrap_err());
    // Run again (a new process): it carries on under its own hold and resumes.
    let report = remover.removal(&hold).await.unwrap();
    assert_eq!(report.deleted, 1);
    assert!(manifest_of(&w).await.hold.is_none());
    run(&mut w, &envelopes[30..40], 10).await;
    // A resume against a manifest that changed under the hold: stops, said in words.
    let held = remover.hold(&hold).await.unwrap();
    let (report, last) = remover.remove(&hold, held).await.unwrap();
    let mut changed = manifest_of(&w).await;
    changed.orphans.count = 99;
    memory.set(MANIFEST, serde_json::to_vec(&changed).unwrap());
    let said = remover
        .resume(&hold, &last, &report)
        .await
        .unwrap_err()
        .to_string();
    assert!(said.contains("changed under the hold"), "{said}");
}

/// After 10k one-record batches over several chapters, a merge under the hold leaves no dead
/// part (a full listing names nothing no manifest or chapter names), every input gone, parts
/// per chapter and table down to what `file_bytes` needs, links unchanged, and the rebuild
/// check holds. The resume swap carries `If-Match` the merge's last manifest version, not the
/// hold's. Killed between a chapter rewrite and its deletes, the run again leaves no dead
/// part. A commit tried during the merge is fenced.
#[tokio::test]
async fn a_merge_under_the_hold_keeps_every_row_and_link_and_leaves_no_dead_part() {
    let envelopes = mixed(10_000);
    let memory = Memory::default();
    let signer = Signer::new();
    let tune = |a: &mut Archive| {
        a.policy.chapter_positions = 256;
        a.config.window_ms = 86_400_000;
    };
    let mut w = archive(Faulty::new(memory.clone()), Clock::default(), tune);
    trusted(&mut w, &signer);
    run(&mut w, &envelopes, 1).await;
    let links_before = links(&w).await;
    let parts_before = parts(&memory).len();
    let faulty = Faulty::new(memory.clone());
    let mut remover = archive(faulty.clone(), Clock::default(), tune);
    trusted(&mut remover, &signer);
    let hold = signer.hold("ana", true);
    let held = remover.hold(&hold).await.unwrap();
    // Killed between the first chapter rewrite and its deletes.
    let deletes = |f: &Faulty<Memory>| f.seen.lock().unwrap().removes.len();
    let writes_before = faulty.seen.lock().unwrap().writes.len();
    faulty.seen.lock().unwrap().fail_at = Some(usize::MAX);
    let killed = {
        let seen = faulty.seen.clone();
        // Fail the first remove after the merge has rewritten a chapter: count the writes the
        // merge makes up to then by running it once on a copy.
        let copy = Memory::default();
        for n in memory.names() {
            copy.set(&n, memory.bytes(&n).unwrap());
        }
        let probe = Faulty::new(copy);
        let mut dry = archive(probe.clone(), Clock::default(), tune);
        trusted(&mut dry, &signer);
        let h = dry.manifest().await.unwrap().unwrap().0;
        let (report, last) = dry.remove(&hold, h.clone()).await.unwrap();
        let writes = probe.seen.lock().unwrap().writes.len();
        // In one process: the merge swapped the manifest, and the resume names that version,
        // not the hold's.
        assert!(report.merged > 0);
        assert_ne!(last.etag, h.etag, "the merge swapped the manifest");
        dry.resume(&hold, &last, &report).await.unwrap();
        let resume = probe
            .seen
            .lock()
            .unwrap()
            .wire
            .iter()
            .rev()
            .find(|w| w.name == MANIFEST)
            .cloned()
            .unwrap();
        assert_eq!(
            resume.condition, last.etag,
            "the resume names the merge's last version"
        );
        assert!(!resume.refused);
        assert_eq!(links(&dry).await, links_before, "chain links changed");
        seen.lock().unwrap().fail_at = Some(writes);
        remover.remove(&hold, held.clone()).await
    };
    assert!(killed.is_err());
    assert_eq!(deletes(&faulty), 0);
    assert!(faulty.seen.lock().unwrap().writes.len() > writes_before);
    held_reason(w.deliver(&envelopes[..1]).await.unwrap_err());
    // Run again: it reads the manifest the killed merge swapped (its own hold), finds the
    // merged-away inputs unnamed and deletes them, then resumes against that version.
    let again = remover.hold(&hold).await.unwrap();
    assert_ne!(
        again.etag, held.etag,
        "the killed merge had swapped the manifest"
    );
    let (report, last) = remover.remove(&hold, again.clone()).await.unwrap();
    assert!(report.deleted > 0 && report.merged == 0, "{report:?}");
    remover.resume(&hold, &last, &report).await.unwrap();
    let resume = faulty
        .seen
        .lock()
        .unwrap()
        .wire
        .iter()
        .rev()
        .find(|w| w.name == MANIFEST)
        .cloned()
        .unwrap();
    assert_eq!(
        resume.condition, last.etag,
        "the resume names the merge's last version"
    );
    assert!(!resume.refused);
    // One run lists at most `max_list_pages` pages; the operator runs it again for the rest.
    let mut more = report.more;
    while more {
        more = remover.removal(&hold).await.unwrap().more;
    }
    assert_eq!(links(&w).await, links_before, "chain links changed");
    let named_now = named(&w).await;
    let all = parts(&memory);
    let dead: Vec<&String> = all.iter().filter(|n| !named_now.contains(*n)).collect();
    assert!(dead.is_empty(), "dead parts are left: {dead:?}");
    assert!(
        all.len() * 10 < parts_before,
        "{} parts from {parts_before}",
        all.len()
    );
    // Per chapter and table (and window), what file_bytes needs: here one part each.
    let m = manifest_of(&w).await;
    let mut head = m.chapters.head.clone();
    while let Some(h) = head {
        let (_, c) = w.chapter(&h).await.unwrap();
        let mut groups = std::collections::BTreeMap::new();
        for p in &c.parts {
            let key = if p.table.starts_with('_') {
                String::new()
            } else {
                p.key.clone()
            };
            *groups.entry((p.table.clone(), key)).or_insert(0) += 1;
        }
        assert!(
            groups.values().all(|n| *n == 1),
            "chapter {}: {groups:?}",
            c.first
        );
        head = c.previous;
    }
    let temp = tempfile::tempdir().unwrap();
    let (held, words) = rebuild(&spill(&memory, temp.path()), &[]);
    assert!(held, "{words}");
    // Writers leave held and carry on.
    run(&mut w, &envelopes[..1], 1).await;
}

async fn links(a: &Archive) -> Vec<String> {
    let m = manifest_of(a).await;
    let mut out = Vec::new();
    let mut head = m.chapters.head.clone();
    while let Some(h) = head {
        let (_, c) = a.chapter(&h).await.unwrap();
        out.push(c.link.clone());
        head = c.previous;
    }
    out
}

/// The loopback S3 simulator (`tests/bucket.py`), killed when dropped.
struct Simulator(std::process::Child, String);
impl Drop for Simulator {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn simulator(root: &Path) -> Simulator {
    use std::io::{BufRead, BufReader};
    let mut child = std::process::Command::new(
        std::env::var_os("KYUBI_PARQUET_DUCKDB_PYTHON").expect("a Python for the simulator"),
    )
    .arg(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/bucket.py"))
    .arg(root)
    .stdout(std::process::Stdio::piped())
    .spawn()
    .unwrap();
    let port = BufReader::new(child.stdout.take().unwrap())
        .lines()
        .next()
        .unwrap()
        .unwrap();
    Simulator(child, port)
}

fn on_the_wire(port: &str) -> (SetupDraft, kyubi_credentials::CredentialValues) {
    let mut d = draft("s3://plant/line");
    for (k, v) in [
        ("endpoint", format!("http://127.0.0.1:{port}")),
        ("access_key", "env:FIXTURE_ID".into()),
        ("secret_key", "env:FIXTURE_SECRET".into()),
    ] {
        d.values.insert(k.into(), v);
    }
    let creds = [("access_key", "sample"), ("secret_key", "test-secret")]
        .into_iter()
        .map(|(k, v)| {
            (
                k.into(),
                kyubi_credentials::SecretValue::new(
                    v.into(),
                    policy().unwrap().credential_value_bytes,
                )
                .unwrap(),
            )
        })
        .collect();
    (d, creds)
}

/// Over a real HTTP S3 wire (the loopback simulator): the open check finds the bucket honours
/// conditional writes; the first manifest goes out `If-None-Match: *` and the next `If-Match`
/// the ETag the writer read; a listing pages through every name with its continuation token;
/// a store that ignores conditions is refused at open, in words.
#[tokio::test]
async fn over_the_s3_wire_the_swap_names_the_version_it_read() {
    let root = tempfile::tempdir().unwrap();
    let sim = simulator(root.path());
    let (settings, creds) = on_the_wire(&sim.1);
    let envelopes = mixed(30);
    let mut native = Native::default();
    native
        .open(sample_log(), settings.clone(), vec![], creds.clone())
        .await
        .unwrap();
    native.deliver(envelopes[..10].to_vec()).await.unwrap();
    let a = native.archive.as_ref().unwrap();
    let read = a
        .store
        .read(MANIFEST, 1 << 20)
        .await
        .unwrap()
        .unwrap()
        .etag
        .unwrap();
    native.deliver(envelopes[10..20].to_vec()).await.unwrap();
    let wire = std::fs::read_to_string(root.path().join("wire.log")).unwrap();
    let swaps: Vec<&str> = wire
        .lines()
        .filter(|l| l.contains("/v2/manifest.json\t"))
        .collect();
    assert_eq!(swaps.len(), 2, "{wire}");
    assert!(swaps[0].ends_with("\t*\t"), "{}", swaps[0]);
    assert!(
        swaps[1].ends_with(&format!("\t\t{read}")),
        "{} vs {read}",
        swaps[1]
    );
    // Paged listing: three names a page, every name once.
    let a = native.archive.as_ref().unwrap();
    let mut token = None;
    let mut listed = Vec::new();
    loop {
        let page = a
            .store
            .list(
                "v2",
                token.as_deref(),
                crate::storage::PageBounds {
                    keys: 3,
                    bytes: 1 << 20,
                    depth: 4,
                    entries: 100_000,
                },
            )
            .await
            .unwrap();
        assert!(page.entries.len() <= 3);
        listed.extend(page.entries.into_iter().map(|l| l.name));
        token = page.next;
        if token.is_none() {
            break;
        }
    }
    let mut want: Vec<String> = named(a).await.into_iter().collect();
    want.push(MANIFEST.into());
    want.sort();
    let parts_listed: Vec<String> = listed
        .iter()
        .filter(|n| crate::manifest::part_path(n, 48).is_some() || n.as_str() == MANIFEST)
        .cloned()
        .collect();
    assert_eq!(parts_listed, want);
    // A store that ignores conditional writes is refused when the output opens.
    std::fs::write(root.path().join("ignore"), b"").unwrap();
    let said = Native::default()
        .open(sample_log(), settings, vec![], creds)
        .await
        .unwrap_err()
        .to_string();
    assert!(
        said.contains("does not honour conditional writes"),
        "{said}"
    );
}

/// A bucket that refuses a continuation token (not one it gave, or one that has expired) does
/// not fail the listing for ever: the next page begins again at the prefix and says so, and a
/// listing that carries on says nothing. The simulator answers `400` to the token.
#[tokio::test]
async fn a_bucket_that_refuses_the_token_restarts_the_listing() {
    let root = tempfile::tempdir().unwrap();
    let sim = simulator(root.path());
    let (settings, creds) = on_the_wire(&sim.1);
    let mut native = Native::default();
    native
        .open(sample_log(), settings, vec![], creds)
        .await
        .unwrap();
    native.deliver(mixed(30)).await.unwrap();
    let store = &native.archive.as_ref().unwrap().store;
    let bounds = crate::storage::PageBounds {
        keys: 2,
        bytes: 1 << 20,
        depth: 4,
        entries: 100_000,
    };
    let first = store.list("v2", None, bounds).await.unwrap();
    assert!(!first.restarted && first.entries.len() == 2);
    let token = first.next.clone().expect("more than two names");
    let carried = store.list("v2", Some(&token), bounds).await.unwrap();
    assert!(!carried.restarted, "a token the bucket took is no restart");
    std::fs::write(root.path().join("refuse-token"), b"").unwrap();
    let again = store.list("v2", Some(&token), bounds).await.unwrap();
    assert!(again.restarted, "a refused token began nothing again");
    let names = |p: &crate::storage::Page| -> Vec<String> {
        p.entries.iter().map(|l| l.name.clone()).collect()
    };
    assert_eq!(names(&again), names(&first), "it began at the prefix");
    assert!(again.next.is_some());
    // The first request carries no token, so there is nothing to restart.
    let fresh = store.list("v2", None, bounds).await.unwrap();
    assert!(!fresh.restarted);
}

fn merge_tune(a: &mut Archive) {
    a.policy.chapter_positions = 64;
    a.config.window_ms = 86_400_000;
}

/// Debris no manifest or chapter names: part-shaped files of a killed or lost writer.
fn debris() -> Vec<String> {
    ["a", "b", "c"]
        .iter()
        .map(|c| format!("v2/t=readings/w=0/{}.parquet", c.repeat(64)))
        .collect()
}

/// After a merge rewrites the closed chapters (`chapters.rewritten` changes), a writer that opens
/// afterwards builds its filter of names from the rewritten chapters: its sweep keeps every merged
/// part (and the open chapter's) and counts exactly the debris, nothing else, on a bucket where
/// it never deletes. The names of the parts merged away are not kept in any filter.
#[tokio::test]
async fn a_sweep_after_a_merge_keeps_the_merged_parts_and_counts_only_real_orphans() {
    let envelopes = mixed(1_100);
    let memory = Memory::default();
    let signer = Signer::new();
    let clock = Clock::default();
    let mut w = archive(Faulty::new(memory.clone()), clock.clone(), merge_tune);
    run(&mut w, &envelopes[..1_000], 1).await;
    let before = (
        parts(&memory).len(),
        manifest_of(&w).await.chapters.rewritten,
    );
    let mut remover = archive(Faulty::new(memory.clone()), clock.clone(), merge_tune);
    trusted(&mut remover, &signer);
    let hold = signer.hold("ana", true);
    let mut merged = 0;
    loop {
        let report = remover.removal(&hold).await.unwrap();
        merged += report.merged;
        if !report.more {
            break;
        }
    }
    assert!(merged > 0);
    let m = manifest_of(&w).await;
    assert!(m.chapters.rewritten > before.1, "the merge rewrote nothing");
    assert!(
        parts(&memory).len() * 10 < before.0,
        "the merge packed nothing"
    );
    let wanted = debris();
    for name in &wanted {
        memory.set(name, b"debris".to_vec());
    }
    // A writer opening after the merge: a new filter, the scan due at once.
    let after = Faulty::new(memory.clone());
    let seen = after.seen.clone();
    let mut s = archive(after, clock.clone(), merge_tune);
    run(&mut s, &envelopes[1_000..], 10).await;
    assert!(
        seen.lock().unwrap().removes.is_empty(),
        "a bucket writer deleted"
    );
    let named_now = named(&s).await;
    for name in &named_now {
        assert!(memory.bytes(name).is_some(), "{name} is named and gone");
    }
    let unnamed: Vec<String> = parts(&memory)
        .into_iter()
        .filter(|n| !named_now.contains(n))
        .collect();
    let mut unnamed_sorted = unnamed.clone();
    unnamed_sorted.sort();
    assert_eq!(unnamed_sorted, wanted, "only the debris is unnamed");
    let found = manifest_of(&s).await.orphans;
    assert_eq!(
        (found.count, found.bytes, found.kept_unknown),
        (wanted.len() as u64, 6 * wanted.len() as u64, 0),
        "{found:?}"
    );
}

/// The same on a folder, where the sweep deletes. A folder never takes a signed removal and its
/// commits already replace parts, so the archive is merged as a bucket and then laid out as the
/// folder it would be (`spill`): the writer that opens it, under the lease, builds its filter
/// from the rewritten chapters, keeps every merged part and removes exactly the debris.
#[tokio::test]
async fn a_folder_sweep_after_a_merge_keeps_the_merged_parts_and_removes_only_real_orphans() {
    use crate::storage::Folder;
    let envelopes = mixed(1_100);
    let memory = Memory::default();
    let signer = Signer::new();
    let clock = Clock::default();
    let mut w = archive(Faulty::new(memory.clone()), clock.clone(), merge_tune);
    run(&mut w, &envelopes[..1_000], 1).await;
    let mut remover = archive(Faulty::new(memory.clone()), clock.clone(), merge_tune);
    trusted(&mut remover, &signer);
    let hold = signer.hold("ana", true);
    let mut merged = 0;
    loop {
        let report = remover.removal(&hold).await.unwrap();
        merged += report.merged;
        if !report.more {
            break;
        }
    }
    assert!(merged > 0);
    let rewritten = manifest_of(&w).await.chapters.rewritten;
    assert!(rewritten > 0, "the merge rewrote nothing");
    let temp = tempfile::tempdir().unwrap();
    let dir = spill(&memory, temp.path());
    let wanted = debris();
    for name in &wanted {
        let path = dir.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, b"debris").unwrap();
    }
    let mut s = archive(Folder::new(dir.clone()), clock.clone(), merge_tune);
    run(&mut s, &envelopes[1_000..], 10).await;
    for name in &wanted {
        assert!(!dir.join(name).exists(), "{name} is debris and was kept");
    }
    let named_now = named(&s).await;
    for name in &named_now {
        assert!(dir.join(name).exists(), "{name} is named and was removed");
    }
    assert_eq!(manifest_of(&s).await.orphans.kept_unknown, 0);
    let (held, words) = rebuild(&dir, &[]);
    assert!(held, "{words}");
}

/// A scan part way through when a merge rewrites the closed chapters: the writer builds its
/// filter of names again from the rewritten chapters, and the scan begins again with it, so what
/// it reports as kept is a floor on the unnamed files that are really there (none here; the
/// debris is counted as the orphans it is), never what the dropped filter held less the names of
/// the new one.
#[tokio::test]
async fn a_scan_under_a_rebuilt_filter_still_reports_a_floor_of_unknown_files() {
    let envelopes = mixed(1_300);
    let memory = Memory::default();
    let signer = Signer::new();
    let clock = Clock::default();
    let scan_in_pages = |a: &mut Archive| {
        merge_tune(a);
        a.policy.list_page_keys = 10;
        a.policy.max_list_pages = 1;
    };
    let mut w = archive(Faulty::new(memory.clone()), clock.clone(), scan_in_pages);
    run(&mut w, &envelopes[..1_000], 1).await;
    // A new scan is due and is part way through: its pages counted names the filter holds.
    *clock.0.lock().unwrap() += i64::try_from(w.policy.orphan_scan_s).unwrap() * 1000 + 1;
    let mut at = 1_000;
    while w.held_so_far() == 0 {
        assert!(at < 1_100, "the scan counted nothing");
        run(&mut w, &envelopes[at..=at], 1).await;
        at += 1;
    }
    let before = manifest_of(&w).await.chapters.rewritten;
    let mut remover = archive(Faulty::new(memory.clone()), clock.clone(), merge_tune);
    trusted(&mut remover, &signer);
    let hold = signer.hold("ana", true);
    loop {
        if !remover.removal(&hold).await.unwrap().more {
            break;
        }
    }
    assert!(
        manifest_of(&w).await.chapters.rewritten > before,
        "the merge rewrote nothing"
    );
    let wanted = debris();
    for name in &wanted {
        memory.set(name, b"debris".to_vec());
    }
    run(&mut w, &envelopes[at..], 1).await;
    let found = manifest_of(&w).await.orphans;
    assert_eq!(found.kept_unknown, 0, "{found:?}");
    assert_eq!(found.count, wanted.len() as u64, "{found:?}");
}
