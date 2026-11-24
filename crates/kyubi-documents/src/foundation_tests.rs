//! Step 0: the store and the passage index.
#![allow(clippy::unwrap_used, clippy::expect_used)]
use crate::index::{Index, passages};
use crate::store::{Store, StoreError};
use crate::{DocumentRecord, Documents, Kind, Settings};
use kyubi_security::keyring::KeyRing;
use kyubi_security::keys::{KeyProvider as _, StoreKeys};
use std::num::{NonZeroU32, NonZeroUsize};
use std::path::Path;

fn settings() -> Settings {
    Settings::shipped().unwrap()
}

fn ring(dir: &Path) -> KeyRing {
    let keys = StoreKeys::with_rounds(dir.join("keys"), NonZeroU32::MIN);
    keys.issue_recovery().unwrap();
    KeyRing::open_or_create(
        &dir.join("keyring.json"),
        &keys,
        NonZeroUsize::new(1 << 20).unwrap(),
        1,
    )
    .unwrap()
}

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../testdata/documents")
            .join(name),
    )
    .unwrap()
}

fn keep(side: &mut Documents, name: &str, kind: Kind, bytes: &[u8], at: i64) -> String {
    let records = side.keep(name, kind, bytes, &settings(), at).unwrap();
    for r in records {
        side.take(r);
    }
    crate::version(bytes)
}

#[test]
fn the_same_bytes_are_stored_once_encrypted_and_a_changed_file_does_not_open() {
    let dir = tempfile::tempdir().unwrap();
    let ring = ring(dir.path());
    let store = Store::open(&dir.path().join("documents")).unwrap();
    let bytes = fixture("logbook-a1.txt");
    let (version, new) = store.put(&ring, &bytes).unwrap();
    assert!(new);
    assert_eq!(store.put(&ring, &bytes).unwrap(), (version.clone(), false));
    assert_eq!(store.versions().unwrap(), vec![version.clone()]);
    assert_eq!(&store.get(&ring, &version).unwrap()[..], &bytes[..]);
    // At rest the bytes are not readable.
    let file = std::fs::read(dir.path().join("documents").join(format!("{version}.kyd"))).unwrap();
    assert!(!file.windows(10).any(|w| w == &bytes[..10]));
    // A changed byte, or a file renamed to another version, does not open.
    let mut changed = file.clone();
    let last = changed.len() - 1;
    changed[last] ^= 1;
    std::fs::write(
        dir.path().join("documents").join(format!("{version}.kyd")),
        &changed,
    )
    .unwrap();
    assert!(matches!(
        store.get(&ring, &version),
        Err(StoreError::Damaged(_))
    ));
    let other = crate::version(b"other");
    assert!(matches!(
        store.get(&ring, &other),
        Err(StoreError::Missing(_))
    ));
}

#[test]
fn bounded_reads_and_repeated_puts_refuse_oversized_or_damaged_existing_content() {
    let dir = tempfile::tempdir().unwrap();
    let ring = ring(dir.path());
    let store = Store::open(&dir.path().join("documents")).unwrap();
    let bytes = b"private version remains recoverable";
    let (version, _) = store.put(&ring, bytes).unwrap();
    assert_eq!(
        store
            .get_bounded(&ring, &version, NonZeroUsize::new(bytes.len()).unwrap())
            .unwrap()
            .as_slice(),
        bytes
    );
    assert!(
        store
            .get_bounded(&ring, &version, NonZeroUsize::new(bytes.len() - 1).unwrap())
            .is_err()
    );
    let path = dir.path().join("documents").join(format!("{version}.kyd"));
    let mut damaged = std::fs::read(&path).unwrap();
    *damaged.last_mut().unwrap() ^= 1;
    std::fs::write(&path, &damaged).unwrap();
    assert!(matches!(
        store.put(&ring, bytes),
        Err(StoreError::Damaged(_))
    ));
    assert_eq!(std::fs::read(&path).unwrap(), damaged);
}

#[test]
fn immutable_publication_serializes_retries_and_refuses_each_storage_bound_before_writing() {
    use crate::store::StorageBudget;
    use std::num::NonZeroU64;
    let dir = tempfile::tempdir().unwrap();
    let ring = ring(dir.path());
    let folder = dir.path().join("documents");
    let store = Store::open(&folder).unwrap();
    let first = b"first accepted immutable document";
    let second = b"other accepted immutable document";
    let budget = StorageBudget {
        versions: NonZeroUsize::new(2).unwrap(),
        bytes: NonZeroU64::new(4096).unwrap(),
    };
    let lease = kyubi_fs::FileLease::acquire(&folder.join("publication")).unwrap();
    assert_eq!(
        store.put_with_budget(&ring, first, budget),
        Err(StoreError::Busy)
    );
    assert!(store.versions().unwrap().is_empty());
    drop(lease);
    let (version, _) = store.put_with_budget(&ring, first, budget).unwrap();
    let path = folder.join(format!("{version}.kyd"));
    let original = std::fs::read(&path).unwrap();
    let count_bound = StorageBudget {
        versions: NonZeroUsize::MIN,
        ..budget
    };
    assert_eq!(
        store.put_with_budget(&ring, second, count_bound),
        Err(StoreError::Budget)
    );
    let byte_bound = StorageBudget {
        bytes: NonZeroU64::new(original.len() as u64).unwrap(),
        ..budget
    };
    assert_eq!(
        store.put_with_budget(&ring, second, byte_bound),
        Err(StoreError::Budget)
    );
    assert_eq!(
        store.put_with_budget(&ring, first, byte_bound).unwrap(),
        (version.clone(), false)
    );
    assert_eq!(std::fs::read(&path).unwrap(), original);
    let pending = folder.join("interrupted-publication.tmp");
    std::fs::write(&pending, b"unfinished encrypted-frame fixture").unwrap();
    assert_eq!(
        store.put_with_budget(&ring, second, budget),
        Err(StoreError::Budget)
    );
    assert!(!store.has(&crate::version(second)));
    // Only this disposable fixture's unfinished file is removed; accepted evidence stays.
    std::fs::remove_file(pending).unwrap();
    let (other, _) = store.put_with_budget(&ring, second, budget).unwrap();
    let reopened = Store::open(&folder).unwrap();
    assert_eq!(reopened.get(&ring, &version).unwrap().as_slice(), first);
    assert_eq!(reopened.get(&ring, &other).unwrap().as_slice(), second);
    assert_eq!(std::fs::read(&path).unwrap(), original);
    assert_eq!(reopened.versions().unwrap().len(), 2);
}

#[test]
fn old_document_settings_inherit_the_shipped_storage_policy_but_zero_refuses() {
    let shipped = include_str!("../../../config/documents.toml");
    let mut older: toml::Table = toml::from_str(shipped).unwrap();
    older.remove("store_versions");
    older.remove("store_bytes");
    let inherited = Settings::parse(&toml::to_string(&older).unwrap()).unwrap();
    assert_eq!(inherited.store_versions, settings().store_versions);
    assert_eq!(inherited.store_bytes, settings().store_bytes);
    for name in ["store_versions", "store_bytes"] {
        let mut invalid = older.clone();
        invalid.insert(name.into(), toml::Value::Integer(0));
        assert!(Settings::parse(&toml::to_string(&invalid).unwrap()).is_err());
    }
}

#[test]
fn a_name_keeps_its_versions_in_order_and_folders_are_views_over_links() {
    let mut side = Documents::new(&settings());
    let first = keep(
        &mut side,
        "logbook-a1.txt",
        Kind::Logbook,
        &fixture("logbook-a1.txt"),
        10,
    );
    let mut edited = fixture("logbook-a1.txt");
    edited.extend_from_slice(b"2026-11-20 08:00 P-101 restarted after seal change\n");
    let second = keep(&mut side, "logbook-a1.txt", Kind::Logbook, &edited, 20);
    // Again the same bytes: no records, one version.
    assert!(
        side.keep("copy.txt", Kind::Logbook, &edited, &settings(), 30)
            .unwrap()
            .is_empty()
    );
    let history: Vec<&str> = side
        .history("logbook-a1.txt")
        .iter()
        .map(|k| k.version.as_str())
        .collect();
    assert_eq!(history, vec![first.as_str(), second.as_str()]);
    for (version, to) in [
        (&first, "machine:P-101"),
        (&second, "machine:P-101"),
        (&second, "site:A1"),
    ] {
        let link = DocumentRecord::DocumentLinked {
            version: version.clone(),
            to: to.into(),
            by: "operator".into(),
            at_ms: 40,
        };
        kyubi_core::RecordKind::check(&link).unwrap();
        side.take(link);
    }
    // The folder shows the latest version of each name.
    let folder: Vec<&str> = side
        .folder("machine:P-101")
        .iter()
        .map(|k| k.version.as_str())
        .collect();
    assert_eq!(folder, vec![second.as_str()]);
    assert_eq!(side.folder("site:A1").len(), 1);
    assert!(side.folder("machine:V-12").is_empty());
    let bad = DocumentRecord::DocumentLinked {
        version: first,
        to: "folder/x".into(),
        by: "operator".into(),
        at_ms: 1,
    };
    assert!(kyubi_core::RecordKind::check(&bad).is_err());
}

#[test]
fn the_index_rebuilt_from_the_store_equals_the_index_built_one_document_at_a_time() {
    let dir = tempfile::tempdir().unwrap();
    let ring = ring(dir.path());
    let store = Store::open(&dir.path().join("documents")).unwrap();
    let s = settings();
    let mut side = Documents::new(&s);
    let mut incremental = Index::new(&s).unwrap();
    for (name, kind) in [
        ("pumping-a1.dexpi.xml", Kind::Dexpi),
        ("p101-datasheet.pdf", Kind::Datasheet),
        ("logbook-a1.txt", Kind::Logbook),
        ("pid-210a.pdf", Kind::Pid),
    ] {
        let bytes = fixture(name);
        let (version, _) = store.put(&ring, &bytes).unwrap();
        keep(&mut side, name, kind, &bytes, 1);
        incremental.add(&version, &passages(kind, &bytes, &s).unwrap());
        incremental.add(&version, &passages(kind, &bytes, &s).unwrap());
    }
    let rebuilt = Index::rebuild(&s, &store, &ring, &side.versions()).unwrap();
    assert!(!rebuilt.is_empty());
    assert_eq!(rebuilt, incremental);
    assert_eq!(rebuilt.model(), "hashed-ngram");
}

#[test]
fn search_finds_a_passage_worded_differently_and_names_its_page() {
    let s = settings();
    let bytes = fixture("p101-datasheet.pdf");
    let mut index = Index::new(&s).unwrap();
    let version = crate::version(&bytes);
    index.add(&version, &passages(Kind::Datasheet, &bytes, &s).unwrap());
    // The page says "High temperature alarm at 80 °C"; the question shares stems, not wording.
    let hits = index
        .search("when do alarms sound for high temperatures", 3)
        .unwrap();
    let best = hits.first().expect("a passage");
    assert_eq!(best.version, version);
    assert_eq!(best.page, 2);
    assert!(
        best.text.to_lowercase().contains("temperature alarm"),
        "{}",
        best.text
    );
    assert!(index.search("zzz qqq", 3).unwrap().is_empty());
}

#[test]
fn memory_per_thousand_pages_is_measured_and_within_budget() {
    let s = settings();
    let mut index = Index::new(&s).unwrap();
    // A thousand datasheet-like pages of about 1,500 characters each.
    for page in 0..1000_u32 {
        let text: Vec<(u32, String)> = (0..2)
            .map(|half| {
                (
                    page + 1,
                    format!(
                        "Tag: P-{page}\nType: centrifugal pump half {half}\n{}",
                        "Flow 10 to 120 m3/h at rated speed. High pressure alarm 9.5 bar. "
                            .repeat(10)
                    ),
                )
            })
            .collect();
        index.add(&crate::version(&page.to_le_bytes()), &text);
    }
    let bytes = index.memory_bytes();
    eprintln!(
        "passage index: {} passages, {bytes} bytes per 1,000 pages",
        index.len()
    );
    // 256 dims x 4 bytes x 2 passages + text: under 4 MB per 1,000 pages.
    assert!(bytes < 4 << 20, "{bytes}");
}

struct Recorded(&'static str);

#[async_trait::async_trait]
impl kyubi_ask_contract::Drafter for Recorded {
    fn name(&self) -> &str {
        "recorded"
    }
    async fn draft(
        &self,
        _: &kyubi_ask_contract::Request<'_>,
        _: kyubi_ask_contract::Partial<'_>,
    ) -> Result<kyubi_ask_contract::Drafted, kyubi_ask_contract::Failure> {
        Ok(kyubi_ask_contract::Drafted {
            text: self.0.to_owned(),
            usage: kyubi_ask_contract::Usage::default(),
        })
    }
}

#[tokio::test]
async fn ask_answers_through_search_and_always_quotes_the_page() {
    let s = settings();
    let bytes = fixture("p101-datasheet.pdf");
    let mut index = Index::new(&s).unwrap();
    index.add(
        &crate::version(&bytes),
        &passages(Kind::Datasheet, &bytes, &s).unwrap(),
    );
    let limits = kyubi_ask_contract::Limits {
        request_bytes: 1 << 20,
        response_bytes: 1 << 16,
        timeout_seconds: 5,
        retries: 0,
        cannot_chars: 240,
    };
    let good =
        Recorded(r#"{"answer":"80 °C","passage":1,"quote":"High temperature alarm at 80 °C"}"#);
    let answer = crate::answer::answer(
        "when do alarms sound for high temperatures",
        &index,
        3,
        &[&good],
        &limits,
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!((answer.page, answer.version), (2, crate::version(&bytes)));
    // A quote that is not in the passage is refused.
    let made_up =
        Recorded(r#"{"answer":"95 °C","passage":1,"quote":"High temperature alarm at 95 °C"}"#);
    assert!(
        crate::answer::answer(
            "when do alarms sound for high temperatures",
            &index,
            3,
            &[&made_up],
            &limits
        )
        .await
        .is_err()
    );
}

#[tokio::test]
async fn documents_read_and_search_without_a_provider_and_drafting_refuses_explicitly() {
    let s = settings();
    let bytes = fixture("p101-datasheet.pdf");
    let read = crate::read(Kind::Datasheet, &bytes, &s).unwrap();
    assert!(
        !read.findings.is_empty(),
        "rule-based reading must not need a provider"
    );
    let mut index = Index::new(&s).unwrap();
    index.add(
        &crate::version(&bytes),
        &passages(Kind::Datasheet, &bytes, &s).unwrap(),
    );
    let question = "when do alarms sound for high temperatures";
    assert!(!index.search(question, 3).unwrap().is_empty());
    let limits = kyubi_ask_contract::Limits {
        request_bytes: 1 << 20,
        response_bytes: 1 << 16,
        timeout_seconds: 5,
        retries: 0,
        cannot_chars: 240,
    };
    assert_eq!(
        crate::answer::answer(question, &index, 3, &[], &limits).await,
        Err(kyubi_ask_contract::AskError::NoProvider)
    );
    let pages = crate::pdf::pages(&bytes, &s).unwrap();
    assert_eq!(
        crate::datasheet::ask(&pages, &[], &limits).await,
        Err(kyubi_ask_contract::AskError::NoProvider)
    );
    let empty = Index::new(&s).unwrap();
    assert_eq!(
        crate::answer::answer(question, &empty, 3, &[], &limits).await,
        Ok(None)
    );
}
