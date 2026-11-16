//! The in-memory import log and the `LogImport` contract suite.

use std::sync::Arc;

use async_trait::async_trait;

use super::{IterStream, RecordingAlarms, replay_all, sample_log, sealed_chain};
use crate::alarm::{Alarm, AlarmKind, AlarmSite, Severity};
use crate::chain::{ChainHead, verify};
use crate::envelope::Envelope;
use crate::error::{ChainFault, ImportError, LogStoreError};
use crate::id::{Hash32, SeqId};
use crate::import::{ImportReceipt, plan_import};
use crate::log::{LogId, RecordRef};
use crate::ports::{AlarmSink, BoxStream, LogImport, LogReplay};
use crate::record::Record;
use crate::time::TimestampMs;

/// An in-memory import-mode log: implements [`LogImport`] with no I/O.
///
/// Applies [`plan_import`], raises an [`AlarmKind::Fork`] alarm on a fork
/// (stamped with time 0, since core has no clock), and can inject a storage
/// failure to test all-or-nothing imports.
pub struct InMemoryImportLog {
    log: LogId,
    envelopes: Vec<Envelope>,
    alarms: Arc<dyn AlarmSink>,
    fail_after: Option<usize>,
}

impl std::fmt::Debug for InMemoryImportLog {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("InMemoryImportLog")
            .field("log", &self.log)
            .field("envelopes", &self.envelopes)
            .field("fail_after", &self.fail_after)
            .finish_non_exhaustive()
    }
}

impl InMemoryImportLog {
    /// An empty import log for `log`, raising alarms to `alarms`.
    pub fn new(log: LogId, alarms: Arc<dyn AlarmSink>) -> Self {
        Self {
            log,
            envelopes: Vec::new(),
            alarms,
            fail_after: None,
        }
    }

    /// Makes the next `import` fail with a storage error after storing
    /// `envelopes` new envelopes of its batch. The failure fires once.
    pub fn fail_next_import_after(&mut self, envelopes: usize) {
        self.fail_after = Some(envelopes);
    }
}

impl LogReplay for InMemoryImportLog {
    fn log(&self) -> &LogId {
        &self.log
    }

    fn replay(&self, from: SeqId) -> BoxStream<'_, Result<Envelope, LogStoreError>> {
        let start = self.envelopes.partition_point(|e| e.id() < from);
        Box::pin(IterStream(self.envelopes[start..].iter().cloned().map(Ok)))
    }

    fn head(&self) -> Option<ChainHead> {
        self.envelopes.last().map(ChainHead::of)
    }
}

#[async_trait]
impl LogImport for InMemoryImportLog {
    async fn import(&mut self, envelopes: Vec<Envelope>) -> Result<ImportReceipt, ImportError> {
        let stored = &self.envelopes;
        let plan = plan_import(&self.log, self.head(), &envelopes, |id| {
            Ok(*stored[id.get() as usize - 1].hash())
        });
        let plan = match plan {
            Ok(plan) => plan,
            Err(ImportError::Fork {
                log,
                id,
                stored,
                received,
            }) => {
                self.alarms.raise(Alarm {
                    kind: AlarmKind::Fork { stored, received },
                    location: AlarmSite::Record(RecordRef {
                        log: log.clone(),
                        seq: id,
                    }),
                    raised_at: TimestampMs::new(0),
                });
                return Err(ImportError::Fork {
                    log,
                    id,
                    stored,
                    received,
                });
            }
            Err(other) => return Err(other),
        };
        let new = &envelopes[plan.already_present..];
        if let Some(n) = self.fail_after.take()
            && n < new.len()
        {
            return Err(ImportError::Storage("injected failure".into()));
        }
        self.envelopes.extend(new.iter().cloned());
        Ok(plan.receipt(envelopes.len()))
    }
}

/// What the [`LogImport`] contract suite needs from an implementation under test.
pub trait LogImportFixture {
    /// The store being tested.
    type Store: LogImport;

    /// Creates an empty import log for `log`.
    fn empty(&mut self, log: LogId) -> Self::Store;

    /// Makes the next `import` on `store` fail after `envelopes` new envelopes
    /// of its batch have been processed, as a storage failure would.
    fn fail_next_import_after(&mut self, store: &mut Self::Store, envelopes: usize);

    /// Every alarm raised so far by stores this fixture created.
    fn alarms(&self) -> Vec<Alarm>;
}

/// The source chain the contract imports: 8 envelopes sealed in [`sample_log`].
fn source() -> Vec<Envelope> {
    sealed_chain(&sample_log(), 8)
}

/// Envelopes `from..=to` of the source chain (1-based ids).
fn ids(src: &[Envelope], from: usize, to: usize) -> Vec<Envelope> {
    src[from - 1..to].to_vec()
}

async fn fresh_with<F: LogImportFixture>(fixture: &mut F, to: usize) -> F::Store {
    let mut store = fixture.empty(sample_log());
    if to > 0 {
        store.import(ids(&source(), 1, to)).await.unwrap();
    }
    store
}

async fn assert_unchanged<S: LogImport>(store: &S, expected: &[Envelope], what: &str) {
    assert_eq!(
        store.head(),
        expected.last().map(ChainHead::of),
        "{what}: head must not move"
    );
    assert_eq!(
        replay_all(store, SeqId::FIRST).await,
        expected,
        "{what}: nothing may be stored"
    );
}

fn chain_fault(result: Result<ImportReceipt, ImportError>) -> (usize, SeqId, ChainFault) {
    match result {
        Err(ImportError::Chain(e)) => (e.index, e.id, e.fault),
        other => panic!("expected ImportError::Chain, got {other:?}"),
    }
}

/// Runs the behaviour every [`LogImport`] must have. Panics on the first violation.
///
/// # Panics
/// The implementation violates the shared import contract.
pub async fn log_import_contract<F: LogImportFixture>(mut fixture: F) {
    let log = sample_log();
    let src = source();

    // An empty log reports its log, has no head, and replays nothing.
    let store = fixture.empty(log.clone());
    assert_eq!(store.log(), &log, "store must report its log");
    assert_eq!(store.head(), None);
    assert!(replay_all(&store, SeqId::FIRST).await.is_empty());

    // An empty batch is a no-op.
    let mut store = fixture.empty(log.clone());
    let receipt = store.import(Vec::new()).await.unwrap();
    assert_eq!(
        receipt,
        ImportReceipt {
            imported: 0,
            already_present: 0,
            head: None
        }
    );
    let mut store = fresh_with(&mut fixture, 2).await;
    let receipt = store.import(Vec::new()).await.unwrap();
    assert_eq!(receipt.imported + receipt.already_present, 0);
    assert_eq!(receipt.head, Some(ChainHead::of(&src[1])));

    // Import from genesis, then continue; the receipt carries the new head's id and hash.
    let mut store = fixture.empty(log.clone());
    let receipt = store.import(ids(&src, 1, 3)).await.unwrap();
    assert_eq!((receipt.imported, receipt.already_present), (3, 0));
    let head = receipt.head.expect("import must report a head");
    assert_eq!(head.id(), src[2].id(), "receipt head id");
    assert_eq!(head.hash(), src[2].hash(), "receipt head hash");
    let receipt = store.import(ids(&src, 4, 6)).await.unwrap();
    assert_eq!((receipt.imported, receipt.already_present), (3, 0));
    assert_eq!(receipt.head, Some(ChainHead::of(&src[5])));
    assert_eq!(store.head(), receipt.head);
    let all = replay_all(&store, SeqId::FIRST).await;
    assert_eq!(
        all,
        ids(&src, 1, 6),
        "stored envelopes must equal the source"
    );
    assert_eq!(verify(&log, &all).unwrap(), store.head());

    // A re-send of stored envelopes is a no-op.
    let alarms_before = fixture.alarms().len();
    let receipt = store.import(ids(&src, 1, 6)).await.unwrap();
    assert_eq!((receipt.imported, receipt.already_present), (0, 6));
    assert_eq!(receipt.head, Some(ChainHead::of(&src[5])));
    let receipt = store.import(ids(&src, 2, 4)).await.unwrap();
    assert_eq!((receipt.imported, receipt.already_present), (0, 3));
    assert_unchanged(&store, &ids(&src, 1, 6), "re-send").await;

    // A partly overlapping batch: old envelopes are no-ops, new ones are stored.
    let receipt = store.import(ids(&src, 5, 8)).await.unwrap();
    assert_eq!((receipt.imported, receipt.already_present), (2, 2));
    assert_eq!(receipt.head, Some(ChainHead::of(&src[7])));
    assert_eq!(replay_all(&store, SeqId::FIRST).await, src);
    assert_eq!(
        fixture.alarms().len(),
        alarms_before,
        "re-sends must not raise alarms"
    );

    // A gap is rejected.
    let mut store = fresh_with(&mut fixture, 3).await;
    let (index, id, fault) = chain_fault(store.import(ids(&src, 5, 6)).await);
    assert_eq!((index, id), (0, src[4].id()));
    assert!(
        matches!(fault, ChainFault::UnexpectedId { .. }),
        "gap: {fault:?}"
    );
    assert_unchanged(&store, &ids(&src, 1, 3), "gap").await;

    // Ids out of order inside a batch are rejected, in the overlap as in the new part.
    let (index, _, fault) = chain_fault(store.import(vec![src[0].clone(), src[2].clone()]).await);
    assert_eq!(index, 1);
    assert!(matches!(fault, ChainFault::UnexpectedId { .. }));
    let (index, _, _) = chain_fault(store.import(vec![src[3].clone(), src[5].clone()]).await);
    assert_eq!(index, 1);
    assert_unchanged(&store, &ids(&src, 1, 3), "out of order").await;

    // A broken link is rejected.
    let bad = Envelope::seal(
        src[3].id(),
        Hash32::from_bytes([9; 32]),
        src[3].record().clone(),
    );
    let (index, id, fault) = chain_fault(store.import(vec![bad]).await);
    assert_eq!((index, id), (0, src[3].id()));
    assert!(
        matches!(fault, ChainFault::BrokenLink { .. }),
        "link: {fault:?}"
    );
    assert_unchanged(&store, &ids(&src, 1, 3), "broken link").await;

    // A chain sealed for another log is rejected, from genesis and mid-chain.
    let other = LogId::derived(log.edge.clone());
    let foreign = sealed_chain(&other, 5);
    let mut empty = fixture.empty(log.clone());
    let (index, _, fault) = chain_fault(empty.import(ids(&foreign, 1, 2)).await);
    assert_eq!(index, 0);
    assert!(
        matches!(fault, ChainFault::BrokenLink { .. }),
        "foreign genesis: {fault:?}"
    );
    assert_unchanged(&empty, &[], "foreign genesis").await;
    let (index, _, _) = chain_fault(store.import(ids(&foreign, 4, 5)).await);
    assert_eq!(index, 0);
    assert_unchanged(&store, &ids(&src, 1, 3), "foreign continuation").await;

    // A fork: same id, different hash. Rejected even when the rest of the
    // batch is valid; nothing stored; one critical alarm naming the place.
    let alarms_before = fixture.alarms().len();
    let forked = Envelope::seal(
        src[1].id(),
        *src[0].hash(),
        Record::CheckResult {
            subject: RecordRef {
                log: log.clone(),
                seq: SeqId::FIRST,
            },
            check: crate::record::CheckId::new("forged").unwrap(),
            outcome: crate::record::CheckOutcome::Flagged,
        },
    );
    let mut batch = vec![forked.clone()];
    batch.extend(ids(&src, 3, 5));
    match store.import(batch).await {
        Err(ImportError::Fork {
            log: l,
            id,
            stored,
            received,
        }) => {
            assert_eq!(l, log);
            assert_eq!(id, src[1].id());
            assert_eq!(&stored, src[1].hash());
            assert_eq!(&received, forked.hash());
        }
        other => panic!("expected ImportError::Fork, got {other:?}"),
    }
    assert_unchanged(&store, &ids(&src, 1, 3), "fork").await;
    let alarms = fixture.alarms();
    assert_eq!(
        alarms.len(),
        alarms_before + 1,
        "a fork raises exactly one alarm"
    );
    let alarm = alarms.last().unwrap();
    assert_eq!(alarm.severity(), Severity::Critical);
    assert_eq!(
        alarm.location,
        AlarmSite::Record(RecordRef {
            log: log.clone(),
            seq: src[1].id(),
        })
    );
    assert_eq!(
        alarm.kind,
        AlarmKind::Fork {
            stored: *src[1].hash(),
            received: *forked.hash(),
        }
    );

    // All or nothing: a failure midway stores nothing; the log then continues.
    fixture.fail_next_import_after(&mut store, 1);
    let result = store.import(ids(&src, 3, 6)).await;
    assert!(matches!(result, Err(ImportError::Storage(_))), "{result:?}");
    assert_unchanged(&store, &ids(&src, 1, 3), "injected failure").await;
    let receipt = store.import(ids(&src, 4, 8)).await.unwrap();
    assert_eq!((receipt.imported, receipt.already_present), (5, 0));
    let all = replay_all(&store, SeqId::FIRST).await;
    assert_eq!(all, src);
    assert_eq!(verify(&log, &all).unwrap(), store.head());
}

/// Fixture running the contract against [`InMemoryImportLog`].
#[derive(Debug, Default)]
pub struct InMemoryImportFixture {
    alarms: RecordingAlarms,
}

impl LogImportFixture for InMemoryImportFixture {
    type Store = InMemoryImportLog;

    fn empty(&mut self, log: LogId) -> InMemoryImportLog {
        InMemoryImportLog::new(log, Arc::new(self.alarms.clone()))
    }

    fn fail_next_import_after(&mut self, store: &mut InMemoryImportLog, envelopes: usize) {
        store.fail_next_import_after(envelopes);
    }

    fn alarms(&self) -> Vec<Alarm> {
        self.alarms.alarms()
    }
}
