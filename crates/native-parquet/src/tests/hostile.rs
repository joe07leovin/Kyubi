//! What others can write to a bucket, and a tampered archive: each refused or found, in words,
//! and nothing deleted.
use super::fake::{Clock, Faulty, Memory};
use super::*;
use crate::archive::kv_of;
use crate::manifest::{Chapter, MANIFEST, Manifest};
use crate::storage::{Folder, Page, PageBounds};
use crate::table::Decoded;
use arrow_array::Array;
use std::sync::Arc;

async fn written(chapter: u64) -> (Memory, Archive, Manifest) {
    let memory = Memory::default();
    let mut a = archive(Faulty::new(memory.clone()), Clock::default(), |a| {
        a.policy.chapter_positions = chapter;
    });
    run(&mut a, &mixed(40), 10).await;
    let m = manifest_of(&a).await;
    (memory, a, m)
}

/// Each planted manifest is refused with its own words before anything is used, and nothing
/// on the bucket is deleted.
#[tokio::test]
async fn a_planted_manifest_or_chapter_is_refused_in_its_own_words() {
    let (memory, a, m) = written(16).await;
    let original = memory.bytes(MANIFEST).unwrap();
    let names = memory.names();
    let part = |f: fn(&mut crate::manifest::PartRef)| {
        let mut m = m.clone();
        f(&mut m.open.parts[0]);
        serde_json::to_vec(&m).unwrap()
    };
    let mut with_field: serde_json::Value = serde_json::from_slice(&original).unwrap();
    with_field["extra"] = serde_json::json!(1);
    let mut counts = m.clone();
    counts.counts.written += 1;
    let mut far = m.clone();
    far.chapters.head.as_mut().unwrap().first = 9_999;
    let oversize = vec![b' '; policy().unwrap().max_manifest_bytes + 1];
    for (bytes, words) in [
        (oversize, "exceeds read limit"),
        (serde_json::to_vec(&with_field).unwrap(), "unknown field"),
        (part(|p| p.sha = "../x".into()), "not a sha"),
        (part(|p| p.table = "../etc".into()), "not a plain name"),
        (part(|p| p.table = "a/b".into()), "not a plain name"),
        (part(|p| p.table = "secrets".into()), "does not write"),
        (part(|p| p.key = "w=../..".into()), "folder does not read"),
        (part(|p| p.rows = u64::MAX), "out of bounds"),
        (serde_json::to_vec(&counts).unwrap(), "do not add up"),
        (serde_json::to_vec(&far).unwrap(), "outside its range"),
    ] {
        memory.set(MANIFEST, bytes);
        let said = a.manifest().await.map(drop).unwrap_err().to_string();
        assert!(said.contains(words), "{words}: {said}");
    }
    // A chapter whose chain loops back, or that holds a part of a table it may not.
    memory.set(MANIFEST, original.clone());
    let head = m.chapters.head.clone().unwrap();
    let path = crate::manifest::chapter_path(head.first, &head.link);
    let mut c: Chapter = serde_json::from_slice(&memory.bytes(&path).unwrap()).unwrap();
    c.previous = Some(crate::manifest::Head {
        first: c.first,
        link: c.link.clone(),
    });
    memory.set(&path, serde_json::to_vec(&c).unwrap());
    let said = a.chapter(&head).await.map(drop).unwrap_err().to_string();
    assert!(said.contains("chain loops"), "{said}");
    // A part whose bytes are not its name is found when it is read.
    let p = m.open.parts.iter().find(|p| p.table == LEDGER).unwrap();
    memory.set(&p.path(), b"not the part".to_vec());
    let said = a.part(p).await.map(drop).unwrap_err().to_string();
    assert!(said.contains("digest differs"), "{said}");
    let mut kept = memory.names();
    kept.sort();
    let mut before = names;
    before.sort();
    assert_eq!(kept, before, "nothing was deleted");
}

/// A listing that never ends costs one scan at most `max_list_pages` pages.
#[tokio::test]
async fn a_listing_that_never_ends_is_bounded() {
    struct Endless(Memory, Arc<std::sync::atomic::AtomicUsize>);
    #[async_trait::async_trait]
    impl Store for Endless {
        fn kind(&self) -> crate::storage::Kind {
            self.0.kind()
        }
        fn lease(&self) -> Result<Option<kyubi_fs::FileLease>> {
            Ok(None)
        }
        async fn reachable(&self, l: &str) -> Result<()> {
            self.0.reachable(l).await
        }
        async fn read(&self, n: &str, l: usize) -> Result<Option<crate::storage::Snapshot>> {
            self.0.read(n, l).await
        }
        async fn put(
            &self,
            n: &str,
            d: Vec<u8>,
            p: crate::storage::Put<'_>,
        ) -> Result<crate::storage::Written> {
            self.0.put(n, d, p).await
        }
        async fn remove(&self, n: &str) -> Result<crate::storage::Removed> {
            self.0.remove(n).await
        }
        async fn list(&self, _: &str, _: Option<&str>, _: PageBounds) -> Result<Page> {
            self.1.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Ok(Page {
                entries: Vec::new(),
                next: Some("again".into()),
                ..Page::default()
            })
        }
    }
    let pages = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let mut a = archive(
        Endless(Memory::default(), pages.clone()),
        Clock::default(),
        |_| {},
    );
    run(&mut a, &mixed(10), 10).await;
    assert_eq!(
        pages.load(std::sync::atomic::Ordering::SeqCst),
        policy().unwrap().max_list_pages
    );
}

/// Tampering the archive is found by the rebuild check: a raw byte; a readings part swapped for
/// one with an altered cell (under the sha of its new bytes, named in its chapter in place of
/// the original) fails on that row's `row_sha` with its position and table; the same with the
/// ledger row's `row_sha` changed too (and the chapter's digest) fails on the chapter's link.
#[tokio::test]
async fn a_tampered_archive_is_found_by_the_rebuild_check() {
    let temp = tempfile::tempdir().unwrap();
    let dir = folder(temp.path());
    let mut a = archive(Folder::new(dir.clone()), Clock::default(), |a| {
        a.policy.chapter_positions = 32;
    });
    run(&mut a, &mixed(64), 64).await;
    let (held, words) = rebuild(&dir, &[]);
    assert!(held, "{words}");
    let m = manifest_of(&a).await;
    let head = m.chapters.head.clone().unwrap();
    let (_, chapter) = a.chapter(&head).await.unwrap();
    let chapter_file = dir.join(crate::manifest::chapter_path(head.first, &head.link));
    let original = std::fs::read(&chapter_file).unwrap();
    let readings = chapter
        .parts
        .iter()
        .find(|p| p.table == "readings")
        .unwrap()
        .clone();
    let decoded = a.part(&readings).await.unwrap();
    let batch = decoded.batches[0].clone();
    let column = batch.schema().index_of("value_i64").unwrap();
    let values = batch
        .column(column)
        .as_any()
        .downcast_ref::<arrow_array::Int64Array>()
        .unwrap();
    let row = (0..values.len()).find(|&i| values.is_valid(i)).unwrap();
    let altered: arrow_array::Int64Array = values
        .iter()
        .enumerate()
        .map(|(i, v)| if i == row { v.map(|x| x + 1) } else { v })
        .collect();
    let mut columns = batch.columns().to_vec();
    columns[column] = Arc::new(altered);
    let forged = arrow_array::RecordBatch::try_new(batch.schema(), columns).unwrap();
    let bytes = a.encoding.write(&forged, kv_of(&decoded)).unwrap();
    let mut swapped = readings.clone();
    swapped.sha = digest(&bytes);
    swapped.bytes = bytes.len() as u64;
    std::fs::write(dir.join(swapped.path()), &bytes).unwrap();
    let mut c = chapter.clone();
    for p in &mut c.parts {
        if *p == readings {
            *p = swapped.clone();
        }
    }
    std::fs::write(&chapter_file, serde_json::to_vec(&c).unwrap()).unwrap();
    let position = Decoded::read(bytes::Bytes::from(bytes.clone()), 8192)
        .unwrap()
        .data()
        .unwrap()[row]
        .0;
    let (held, words) = rebuild(&dir, &[]);
    assert!(!held);
    assert!(
        words.contains(&format!(
            "row_sha of position {position} in table readings differs"
        )),
        "{words}"
    );
    // Now the matching ledger row's row_sha too, and the chapter's digest after it.
    let ledger_part = c.parts.iter().find(|p| p.table == LEDGER).unwrap().clone();
    let mut rows = a.part(&ledger_part).await.unwrap().ledger().unwrap();
    let forged_sha = Decoded::read(bytes::Bytes::from(bytes), 8192)
        .unwrap()
        .data()
        .unwrap()[row]
        .2;
    for r in &mut rows {
        if r.position == position {
            r.row_sha = Some(forged_sha);
        }
    }
    let (batch, kv) = a.encoding.ledger_batch(&rows).unwrap();
    let ledger_bytes = a.encoding.write(&batch, kv).unwrap();
    let mut forged_ledger = ledger_part.clone();
    forged_ledger.sha = digest(&ledger_bytes);
    forged_ledger.bytes = ledger_bytes.len() as u64;
    std::fs::write(dir.join(forged_ledger.path()), &ledger_bytes).unwrap();
    for p in &mut c.parts {
        if *p == ledger_part {
            *p = forged_ledger.clone();
        }
    }
    c.digest = kyubi_fs::hex::encode(&rows.iter().fold([0; 32], crate::table::chain));
    std::fs::write(&chapter_file, serde_json::to_vec(&c).unwrap()).unwrap();
    let (held, words) = rebuild(&dir, &[]);
    assert!(!held);
    assert!(
        words.contains(&format!("chapter {}: its link differs", c.first)),
        "{words}"
    );
    // A raw byte altered (and the part renamed for it) breaks its seal.
    std::fs::write(&chapter_file, &original).unwrap();
    let (held, words) = rebuild(&dir, &[]);
    assert!(held, "{words}");
    let raw_part = chapter
        .parts
        .iter()
        .find(|p| p.table == RAW)
        .unwrap()
        .clone();
    let mut raw = a.part(&raw_part).await.unwrap().raw().unwrap();
    raw[3].bytes[50] ^= 1;
    let (batch, kv) = a.encoding.raw_batch(&raw).unwrap();
    let raw_bytes = a.encoding.write(&batch, kv).unwrap();
    let mut forged_raw = raw_part.clone();
    forged_raw.sha = digest(&raw_bytes);
    forged_raw.bytes = raw_bytes.len() as u64;
    std::fs::write(dir.join(forged_raw.path()), &raw_bytes).unwrap();
    let mut c = chapter.clone();
    for p in &mut c.parts {
        if *p == raw_part {
            *p = forged_raw.clone();
        }
    }
    std::fs::write(&chapter_file, serde_json::to_vec(&c).unwrap()).unwrap();
    let (held, words) = rebuild(&dir, &[]);
    assert!(!held);
    assert!(
        words.contains(&format!("position {}: its raw", raw[3].position)),
        "{words}"
    );
}

/// The output's open check builds its longest path: past 260 characters it writes (the
/// extended-length form on Windows), and a destination too long for the filesystem is refused
/// in words before any delivery.
#[tokio::test]
async fn a_destination_past_260_characters_writes_or_is_refused_in_words() {
    let temp = tempfile::tempdir().unwrap();
    let long = temp.path().join("a".repeat(100)).join("b".repeat(100));
    std::fs::create_dir_all(&long).unwrap();
    let mut native = Native::default();
    native
        .open(
            sample_log(),
            draft(long.to_str().unwrap()),
            vec![],
            Default::default(),
        )
        .await
        .unwrap();
    let a = native.archive.as_ref().unwrap();
    assert!(folder(&long).join(a.longest()).as_os_str().len() > 260);
    native.deliver(mixed(10)).await.unwrap();
    // A destination whose log folder and probe fit, but whose longest part path is past what
    // the filesystem takes (Linux: 4096 bytes): said at open, not a failed delivery later.
    // The longest path each platform's filesystem calls take (Windows through `\?\`).
    let limit = if cfg!(windows) {
        32_767
    } else if cfg!(target_os = "macos") {
        1024
    } else {
        4096
    };
    let longest = Archive::longest(native.archive.as_ref().unwrap()).len();
    let target = limit - longest / 2;
    let mut deep = temp.path().to_path_buf();
    let mut i = 0;
    while folder(&deep).as_os_str().len() + 202 < target {
        deep = deep.join(format!("{i:0>200}"));
        i += 1;
    }
    let pad = target - folder(&deep).as_os_str().len() - 1;
    deep = deep.join("c".repeat(pad));
    let said = Native::default()
        .open(
            sample_log(),
            draft(deep.to_str().unwrap()),
            vec![],
            Default::default(),
        )
        .await
        .unwrap_err()
        .to_string();
    assert!(
        said.contains("cannot hold this output's longest file path"),
        "{said}"
    );
}
