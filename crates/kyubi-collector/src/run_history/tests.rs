use super::*;
use kyubi_adapter_contract::{
    adapter_capabilities::HistoryPage,
    adapter_source::{WireProtocol, WireSample},
    connection_setup::SetupDraft,
    installed_sources::{InstalledConnection, SourcePolicy},
};
use std::{
    collections::{BTreeMap, VecDeque},
    num::{NonZeroU64, NonZeroUsize},
    sync::{
        Mutex,
        atomic::{AtomicUsize, Ordering},
    },
};

enum Reply {
    Page(HistoryPage),
    Wait,
}
#[derive(Default)]
struct Evidence {
    calls: Mutex<Vec<HistoryQuery>>,
    closes: AtomicUsize,
    opens: AtomicUsize,
}
struct Factory {
    replies: Mutex<VecDeque<Reply>>,
    evidence: Arc<Evidence>,
    unsupported: bool,
}
struct Session {
    replies: VecDeque<Reply>,
    evidence: Arc<Evidence>,
}
#[async_trait::async_trait]
impl HistoryFactory for Factory {
    async fn history(&self, _: &SourceDefinition) -> Result<Box<dyn History>, SourceError> {
        self.evidence.opens.fetch_add(1, Ordering::SeqCst);
        if self.unsupported {
            return Err(SourceError::Unsupported);
        }
        Ok(Box::new(Session {
            replies: std::mem::take(&mut *self.replies.lock().unwrap()),
            evidence: self.evidence.clone(),
        }))
    }
}
#[async_trait::async_trait]
impl History for Session {
    async fn read(&mut self, query: HistoryQuery) -> Result<HistoryPage, SourceError> {
        self.evidence.calls.lock().unwrap().push(query);
        match self.replies.pop_front().unwrap_or(Reply::Wait) {
            Reply::Page(page) => Ok(page),
            Reply::Wait => std::future::pending().await,
        }
    }
    async fn close(&mut self) -> Result<(), SourceError> {
        self.evidence.closes.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
}
fn wire() -> WireChannel {
    WireChannel {
        protocol: WireProtocol {
            namespace: "fixture".into(),
        },
        address: "sensor".into(),
        encoding: "u32be".into(),
        settings: BTreeMap::new(),
    }
}
fn page(next: Option<&str>, complete: bool) -> Reply {
    Reply::Page(HistoryPage {
        eligibility: HistoryEligibility::Supported,
        samples: vec![WireSample {
            channel: wire(),
            payload: 7_u32.to_be_bytes().to_vec(),
            source_time_ms: Some(1100),
            quality: Some(1),
            status: Some(0),
        }],
        next: next.map(str::to_owned),
        complete,
    })
}
fn fixture(replies: Vec<Reply>) -> (Reader, SourceChannel, TimeSpan, Arc<Evidence>) {
    let mut policy: SourcePolicy =
        kyubi_config::input::parse_toml(kyubi_config::installed_sources::DEFAULTS).unwrap();
    policy.values = NonZeroUsize::new(1).unwrap();
    policy.recovery.max_requests_per_s = std::num::NonZeroU32::new(1000).unwrap();
    policy.recovery.overall_timeout_ms = NonZeroU64::new(50).unwrap();
    let definition = SourceDefinition {
        connection: InstalledConnection {
            resource: kyubi_adapter_contract::adapter::ResourceKind::Signals,
            id: "source-a".into(),
            adapter: "fixture-package".into(),
            version: "1.0.0".into(),
            digest: "11".repeat(32),
            runtime: None,
            enabled: true,
            settings: SetupDraft {
                adapter: "fixture-package".into(),
                values: BTreeMap::new(),
            },
            channels: vec![wire()],
            policy,
        },
        runtime_profile: None,
        security: crate::settings::bootstrap().security,
    };
    let channel = wire()
        .source_channel(&kyubi_core::DeviceId::new("source-a").unwrap())
        .unwrap();
    let evidence = Arc::new(Evidence::default());
    let factory = Arc::new(Factory {
        replies: Mutex::new(replies.into()),
        evidence: evidence.clone(),
        unsupported: false,
    });
    let (live, _) = mpsc::channel(2);
    (
        Reader::new(
            factory,
            definition,
            RunId::new(9),
            Arc::new(ReceiveClock::new(crate::engine_ports::system_clock())),
            live.downgrade(),
            50,
        ),
        channel,
        TimeSpan {
            start: TimestampMs::new(1000),
            end: TimestampMs::new(2000),
        },
        evidence,
    )
}

#[tokio::test(start_paused = true)]
async fn bounded_pages_keep_exact_payload_quality_scope_and_cursor() {
    let (mut reader, channel, span, evidence) =
        fixture(vec![page(Some("next"), false), page(None, true)]);
    let result = reader
        .read(&channel, span, &CancellationToken::new())
        .await
        .unwrap();
    assert!(matches!(result.end, HistoryEnd::Complete));
    assert_eq!(result.values.len(), 2);
    for value in result.values {
        assert_eq!(value.channel, channel);
        assert_eq!(value.payload.as_bytes(), 7_u32.to_be_bytes());
        assert_eq!(value.run, RunId::new(9));
        assert_eq!(value.t_origin, Some(TimestampMs::new(1100)));
        assert_eq!(value.source_quality.unwrap().native, Some(0));
        assert!(value.late.is_none());
    }
    reader.close().await;
    let calls = evidence.calls.lock().unwrap();
    assert_eq!(calls.len(), 2);
    assert!(calls[0].cursor.is_none());
    assert_eq!(calls[1].cursor.as_deref(), Some("next"));
    assert!(
        calls
            .iter()
            .all(|q| q.start_ms == 1000 && q.end_ms == 2000 && q.channel == wire())
    );
    assert_eq!(evidence.opens.load(Ordering::SeqCst), 1);
    assert_eq!(evidence.closes.load(Ordering::SeqCst), 1);
}

#[tokio::test(start_paused = true)]
async fn timeout_after_a_page_keeps_observed_values_and_discards_session() {
    let (mut reader, channel, span, evidence) =
        fixture(vec![page(Some("next"), false), Reply::Wait]);
    let result = reader
        .read(&channel, span, &CancellationToken::new())
        .await
        .unwrap();
    assert!(matches!(result.end, HistoryEnd::Interrupted));
    assert_eq!(result.values.len(), 1);
    assert_eq!(evidence.closes.load(Ordering::SeqCst), 1);
    assert!(reader.session.is_none());
}

#[tokio::test(start_paused = true)]
async fn aggregate_admission_releases_continuation_without_discarding_admitted_page() {
    let (mut reader, channel, span, evidence) =
        fixture(vec![page(Some("next"), false), page(None, true)]);
    reader
        .definition
        .connection
        .policy
        .recovery
        .max_values_per_chunk = NonZeroUsize::new(1).unwrap();
    let result = reader
        .read(&channel, span, &CancellationToken::new())
        .await
        .unwrap();
    assert!(matches!(result.end, HistoryEnd::Truncated));
    assert_eq!(result.values.len(), 1);
    assert_eq!(evidence.calls.lock().unwrap().len(), 1);
    assert_eq!(evidence.closes.load(Ordering::SeqCst), 1);
}

#[tokio::test(start_paused = true)]
async fn unknown_eligibility_is_preserved_and_session_released() {
    let (mut reader, channel, span, evidence) = fixture(vec![Reply::Page(HistoryPage {
        eligibility: HistoryEligibility::Unknown,
        samples: vec![],
        next: None,
        complete: false,
    })]);
    assert!(matches!(
        reader.read(&channel, span, &CancellationToken::new()).await,
        Err(HistoryError::Unknown)
    ));
    assert_eq!(evidence.closes.load(Ordering::SeqCst), 1);
}

#[tokio::test(start_paused = true)]
async fn cancellation_of_an_inflight_page_closes_owned_session() {
    let (mut reader, channel, span, evidence) = fixture(vec![Reply::Wait]);
    let stop = CancellationToken::new();
    let cancel = stop.clone();
    let task = tokio::spawn(async move { reader.read(&channel, span, &stop).await });
    tokio::task::yield_now().await;
    assert_eq!(evidence.calls.lock().unwrap().len(), 1);
    cancel.cancel();
    assert!(matches!(task.await.unwrap(), Err(HistoryError::Stopped)));
    assert_eq!(evidence.closes.load(Ordering::SeqCst), 1);
}

#[tokio::test(start_paused = true)]
async fn a_full_live_queue_pauses_history_even_with_a_hundred_percent_threshold() {
    let (mut reader, channel, span, evidence) = fixture(vec![page(None, true)]);
    let (live, mut intake) = mpsc::channel(1);
    live.send(Record::DataGap(kyubi_core::DataGap {
        channel: channel.id(),
        cause: kyubi_core::GapCause::Disconnected,
        last_seen: span.start,
        detected_at: span.end,
        lost: None,
    }))
    .await
    .unwrap();
    reader.live = live.downgrade();
    reader.busy_percent = 100;
    reader.definition.connection.policy.recovery.pause_poll_ms = NonZeroU64::new(1).unwrap();
    let task = tokio::spawn(async move {
        let result = reader.read(&channel, span, &CancellationToken::new()).await;
        reader.close().await;
        result
    });
    tokio::task::yield_now().await;
    assert!(evidence.calls.lock().unwrap().is_empty());
    intake.recv().await.unwrap();
    assert!(matches!(
        task.await.unwrap().unwrap().end,
        HistoryEnd::Complete
    ));
    assert_eq!(evidence.calls.lock().unwrap().len(), 1);
}
