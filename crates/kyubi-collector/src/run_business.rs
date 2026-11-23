//! Business ingress composition: bounded requests go to the existing raw writer.
use anyhow::{Result, anyhow, ensure};
use kyubi_adapter_contract::submission::DeliveryKey;
use kyubi_business::business::{
    BusinessIngest, BusinessObservation, DurableIndex, DurableReceipt, IngestError,
};
use kyubi_core::{LogReplay, Record, SeqId};
use kyubi_wal::{Sealing, WalWriter};
use std::{path::Path, sync::Arc};
use tokio::sync::{mpsc, oneshot};
use tokio_util::sync::CancellationToken;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct ProfileFile {
    bind: std::net::SocketAddr,
    #[serde(deserialize_with = "kyubi_credentials::deserialize_reference")]
    token: String,
    sources: Vec<Source>,
    capacity: usize,
}
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Source {
    scope: String,
    instance: String,
}
pub(crate) struct Profile {
    profile: ProfileFile,
    settings: kyubi_ingest_json::server_settings::JsonIngressSettings,
    credentials: Arc<dyn kyubi_credentials::CredentialProvider>,
}
impl Profile {
    pub fn read(
        path: &Path,
        settings: &kyubi_adapter_contract::configuration::ConfigurationPolicy,
        adapter_settings: kyubi_ingest_json::server_settings::JsonIngressSettings,
        credentials: Arc<dyn kyubi_credentials::CredentialProvider>,
    ) -> Result<Self> {
        let bytes = crate::adapter_settings::read(path, settings.runtime.runtime_input_max_bytes)?;
        adapter_settings.validate().map_err(anyhow::Error::msg)?;
        let value: ProfileFile = serde_json::from_slice(&bytes)
            .map_err(|_| anyhow!("invalid business ingress policy"))?;
        ensure!(
            value.bind.ip().is_loopback(),
            "business ingress requires loopback"
        );
        ensure!(
            (1..=settings.admission.max_capacity.get()).contains(&value.capacity),
            "business index capacity must fit the configured admission budget"
        );
        ensure!(
            value.token.len() <= adapter_settings.secret_ref_max_bytes as usize,
            "invalid ingress secret reference"
        );
        credentials.validate(&value.token)?;
        adapter_settings
            .validate_sources(
                value
                    .sources
                    .iter()
                    .map(|source| (source.scope.as_str(), source.instance.as_str())),
            )
            .map_err(anyhow::Error::msg)?;
        Ok(Self {
            profile: value,
            settings: adapter_settings,
            credentials,
        })
    }
    pub fn capacity(&self) -> usize {
        self.profile.capacity
    }
    pub async fn bind_with_limits(
        self,
        limits: kyubi_adapter_contract::configuration::IngressPolicy,
    ) -> Result<(tokio::net::TcpListener, kyubi_ingest_json::server::Policy)> {
        let limit = std::num::NonZeroUsize::new(kyubi_ingest_json::server::maximum_token_bytes())
            .ok_or_else(|| anyhow!("invalid ingress credential byte allowance"))?;
        let token = self.credentials.resolve(&self.profile.token, limit)?;
        let policy = kyubi_ingest_json::server::Policy::new_with_credential(
            token,
            self.profile
                .sources
                .into_iter()
                .map(|s| (s.scope, s.instance))
                .collect(),
            self.settings,
        )
        .map_err(|e| anyhow!(e))?;
        let listener = kyubi_ingest_json::server::bind(self.profile.bind).await?;
        Ok((listener, policy.with_limits(limits)))
    }
}
/// Requested policy validation is completed by the owner before this probe.
pub(crate) fn probe_settings(
    _config: &Path,
    _channels: &crate::channels::Channels,
    _provider: &dyn kyubi_credentials::CredentialProvider,
) -> Result<String> {
    Ok("Declared ingress limits validated. No listener was opened, credential resolved or connection tested. Start the collector with an explicit local ingress profile after restart.".into())
}
pub(crate) struct Request {
    pub observation: BusinessObservation,
    pub ack: oneshot::Sender<Result<DurableReceipt, IngestError>>,
}
pub(crate) struct Queue {
    sender: mpsc::Sender<Request>,
    stop: CancellationToken,
}
#[async_trait::async_trait]
impl BusinessIngest for Queue {
    async fn ingest(
        &self,
        observation: BusinessObservation,
    ) -> Result<DurableReceipt, IngestError> {
        let (ack, receipt) = oneshot::channel();
        tokio::select! {biased;()=self.stop.cancelled()=>return Err(IngestError::Unavailable),result=self.sender.send(Request{observation,ack})=>result.map_err(|_|IngestError::Unavailable)?}
        receipt.await.map_err(|_| IngestError::Unavailable)?
    }
}
#[cfg(test)]
pub(crate) fn channel(
    stop: CancellationToken,
) -> (Arc<dyn BusinessIngest>, mpsc::Receiver<Request>) {
    channel_with_capacity(stop, crate::settings::bootstrap().runtime.business_queue)
}
pub(crate) fn channel_with_capacity(
    stop: CancellationToken,
    capacity: std::num::NonZeroUsize,
) -> (Arc<dyn BusinessIngest>, mpsc::Receiver<Request>) {
    let (sender, receiver) = mpsc::channel(capacity.get());
    (Arc::new(Queue { sender, stop }), receiver)
}
pub(crate) async fn rebuild(wal: &WalWriter<Sealing>, capacity: usize) -> Result<DurableIndex> {
    let mut index = DurableIndex::new(capacity);
    let mut stream = wal.replay(SeqId::FIRST);
    while let Some(item) = std::future::poll_fn(|cx| stream.as_mut().poll_next(cx)).await {
        index.remember(wal.log(), &item?)?;
    }
    Ok(index)
}
pub(crate) async fn seal(
    wal: &mut WalWriter<Sealing>,
    index: &mut DurableIndex,
    request: Request,
    recent: &crate::run_backfill::Recent,
    counters: &crate::run::Counters,
    stop: &CancellationToken,
) -> Result<()> {
    let observation = request.observation;
    let checked = observation.validate().and_then(|()| {
        index.lookup(DeliveryKey {
            identity: observation.identity.digest(),
            content: observation.content_digest,
        })
    });
    match checked {
        Err(error) => {
            let _ = request.ack.send(Err(error.into()));
            return Ok(());
        }
        Ok(Some(receipt)) => {
            let _ = request.ack.send(Ok(receipt));
            return Ok(());
        }
        Ok(None) => {}
    }
    crate::run::append(wal, vec![Record::of(&observation)?], recent, counters, stop).await?;
    let head = wal
        .head()
        .ok_or_else(|| anyhow!("business append has no head"))?;
    let envelope = {
        let mut stream = wal.replay(head.id());
        std::future::poll_fn(|cx| stream.as_mut().poll_next(cx))
            .await
            .ok_or_else(|| anyhow!("business append cannot be replayed"))??
    };
    index.remember(wal.log(), &envelope)?;
    let Some(value) = envelope.open::<BusinessObservation>() else {
        return Err(anyhow!("business append returned wrong record"));
    };
    let value = value?;
    let mut receipt = index
        .lookup(DeliveryKey {
            identity: value.identity.digest(),
            content: value.content_digest,
        })?
        .ok_or_else(|| anyhow!("business receipt missing"))?;
    receipt.duplicate = false;
    let _ = request.ack.send(Ok(receipt));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use kyubi_core::testing::RecordingAlarms;
    use kyubi_core::{AlarmSink, EdgeId, LogId, TimestampMs};
    use kyubi_wal::{LogMode, WalConfig, testing::FaultyStorage};
    fn observation() -> BusinessObservation {
        kyubi_ingest_json::decode(include_bytes!(
            "../../../fixtures/business/submission-v1.json"
        ))
        .unwrap()
        .observation(TimestampMs::new(100))
    }
    #[test]
    fn launch_profile_uses_captured_input_and_index_admission_without_resolving_secrets() {
        use std::num::NonZeroUsize;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("profile.json");
        let body = br#"{"bind":"127.0.0.1:0","token":"env:KYUBI_DISPOSABLE_NOT_RESOLVED","sources":[{"scope":"cmms","instance":"test"}],"capacity":1000001}"#;
        std::fs::write(&path, body).unwrap();
        let mut policy = crate::settings::bootstrap();
        assert!(
            Profile::read(
                &path,
                &policy,
                Default::default(),
                Arc::new(crate::credential_tests::provider())
            )
            .is_err()
        );
        policy.admission.max_capacity = NonZeroUsize::new(1_000_001).unwrap();
        policy.validate().unwrap();
        assert_eq!(
            Profile::read(
                &path,
                &policy,
                Default::default(),
                Arc::new(crate::credential_tests::provider())
            )
            .unwrap()
            .capacity(),
            1_000_001
        );
        policy.runtime.runtime_input_max_bytes = NonZeroUsize::new(body.len() - 1).unwrap();
        assert!(
            Profile::read(
                &path,
                &policy,
                Default::default(),
                Arc::new(crate::credential_tests::provider())
            )
            .is_err()
        );
        policy.runtime.runtime_input_max_bytes = NonZeroUsize::new(body.len()).unwrap();
        assert!(
            Profile::read(
                &path,
                &policy,
                Default::default(),
                Arc::new(crate::credential_tests::provider())
            )
            .is_ok()
        );
        let ref_limit = kyubi_ingest_json::server_settings::JsonIngressSettings {
            secret_ref_max_bytes: 1,
            ..Default::default()
        };
        assert!(
            Profile::read(
                &path,
                &policy,
                ref_limit,
                Arc::new(crate::credential_tests::provider())
            )
            .err()
            .unwrap()
            .to_string()
            .contains("secret reference")
        );

        assert!(
            Profile::read(
                dir.path(),
                &policy,
                Default::default(),
                Arc::new(crate::credential_tests::provider())
            )
            .is_err()
        );
        std::fs::write(&path, br#"{"token":"PRIVATE_SUBMITTED_VALUE",broken}"#).unwrap();
        let error = Profile::read(
            &path,
            &policy,
            Default::default(),
            Arc::new(crate::credential_tests::provider()),
        )
        .err()
        .unwrap()
        .to_string();
        assert!(!error.contains("PRIVATE_SUBMITTED_VALUE"));
        assert!(!dir.path().join("raw").exists());
    }
    #[tokio::test]
    async fn native_http_uses_captured_source_header_and_body_admission() {
        use kyubi_ingest_json::{server, server_settings::JsonIngressSettings};
        use tokio::io::{AsyncBufReadExt as _, AsyncWriteExt as _};
        let token = "disposable-admission-token".repeat(2);
        let sources = vec![("test".into(), "one".into())];
        let one_source = JsonIngressSettings {
            max_sources: 1,
            ..Default::default()
        };
        assert!(
            server::Policy::new_with_settings(
                token.clone(),
                vec![("test".into(), "one".into()), ("test".into(), "two".into())],
                one_source
            )
            .is_err()
        );
        let header = format!(
            "POST {} HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {token}\r\nContent-Type: application/json\r\nContent-Length: 2\r\n\r\n",
            "/business/v1/observations"
        );
        for (settings, status) in [
            (
                JsonIngressSettings {
                    header_max_bytes: (header.len() - 1) as u64,
                    ..one_source
                },
                431,
            ),
            (
                JsonIngressSettings {
                    body_max_bytes: 1,
                    ..one_source
                },
                413,
            ),
        ] {
            let listener = server::bind("127.0.0.1:0".parse().unwrap()).await.unwrap();
            let address = listener.local_addr().unwrap();
            let stop = CancellationToken::new();
            let (port, mut pending) = channel(stop.clone());
            let policy =
                server::Policy::new_with_settings(token.clone(), sources.clone(), settings)
                    .unwrap();
            let serve_stop = stop.clone();
            let task = tokio::spawn(server::serve(listener, policy, port, serve_stop));
            let mut client = tokio::net::TcpStream::connect(address).await.unwrap();
            client.write_all(header.as_bytes()).await.unwrap();
            let mut reader = tokio::io::BufReader::new(client);
            let mut line = String::new();
            tokio::time::timeout(
                std::time::Duration::from_secs(2),
                reader.read_line(&mut line),
            )
            .await
            .unwrap()
            .unwrap();
            assert!(line.starts_with(&format!("HTTP/1.1 {status} ")), "{line}");
            assert!(
                pending.try_recv().is_err(),
                "refused HTTP input reached the WAL writer queue"
            );
            stop.cancel();
            task.await.unwrap().unwrap();
        }
    }
    #[tokio::test]
    async fn business_receipt_waits_for_sync_and_retry_survives_reopen() {
        let dir = tempfile::tempdir().unwrap();
        let storage = Arc::new(FaultyStorage::new());
        let config = WalConfig::builder(
            dir.path(),
            LogId::raw(EdgeId::new("test-edge").unwrap()),
            LogMode::Sealing,
            Arc::new(RecordingAlarms::new()) as Arc<dyn AlarmSink>,
        )
        .storage(storage.clone())
        .plaintext("test fixture")
        .build()
        .unwrap();
        let mut wal = WalWriter::<Sealing>::open(config.clone()).await.unwrap();
        assert!(WalWriter::<Sealing>::open(config.clone()).await.is_err());
        let index = rebuild(&wal, 2).await.unwrap();
        let gate = storage.pause_next_sync();
        let _release = gate.release_on_drop();
        let (ack, mut receipt) = oneshot::channel();
        let stop = CancellationToken::new();
        let sealing = tokio::spawn(async move {
            let mut index = index;
            seal(
                &mut wal,
                &mut index,
                Request {
                    observation: observation(),
                    ack,
                },
                &crate::run_backfill::Recent::default(),
                &crate::run::Counters::default(),
                &stop,
            )
            .await
            .unwrap();
            wal
        });
        let paused = gate.clone();
        tokio::task::spawn_blocking(move || paused.wait_until_paused())
            .await
            .unwrap();
        assert!(matches!(
            receipt.try_recv(),
            Err(oneshot::error::TryRecvError::Empty)
        ));
        gate.release();
        let wal = sealing.await.unwrap();
        let first = receipt.await.unwrap().unwrap();
        assert!(!first.duplicate);
        assert_eq!(wal.head().unwrap().id(), first.record.seq);
        wal.close().await.unwrap();
        let mut wal = WalWriter::<Sealing>::open(config).await.unwrap();
        let mut index = rebuild(&wal, 2).await.unwrap();
        let (ack, receipt) = oneshot::channel();
        let mut repeated = observation();
        repeated.received_at = TimestampMs::new(999);
        repeated.config_digest = kyubi_core::Hash32::from_bytes([5; 32]);
        seal(
            &mut wal,
            &mut index,
            Request {
                observation: repeated,
                ack,
            },
            &crate::run_backfill::Recent::default(),
            &crate::run::Counters::default(),
            &CancellationToken::new(),
        )
        .await
        .unwrap();
        let repeated = receipt.await.unwrap().unwrap();
        assert!(repeated.duplicate);
        assert_eq!(repeated.record, first.record);
        assert_eq!(repeated.hash, first.hash);
        let (ack, receipt) = oneshot::channel();
        let mut conflict = observation();
        conflict.payload = b"{}".to_vec();
        conflict.content_digest = kyubi_adapter_contract::submission::content_digest(
            conflict.operation,
            conflict.payload_kind,
            &conflict.payload,
        )
        .unwrap();
        seal(
            &mut wal,
            &mut index,
            Request {
                observation: conflict,
                ack,
            },
            &crate::run_backfill::Recent::default(),
            &crate::run::Counters::default(),
            &CancellationToken::new(),
        )
        .await
        .unwrap();
        assert!(matches!(
            receipt.await.unwrap(),
            Err(IngestError::Admission(
                kyubi_business::business::BusinessError::RevisionConflict
            ))
        ));
        assert_eq!(wal.head().unwrap().id(), first.record.seq);
        {
            let mut replay = wal.replay(first.record.seq);
            let saved = std::future::poll_fn(|cx| replay.as_mut().poll_next(cx))
                .await
                .unwrap()
                .unwrap();
            assert_eq!(saved.record(), &Record::of(&observation()).unwrap());
        }
        wal.close().await.unwrap();
    }

    #[tokio::test]
    async fn native_retained_delivery_uses_existing_writer_and_independent_wal_readback() {
        use kyubi_ingest_json::{
            delivery::{IngressSender, recover_page},
            http_read::HttpReadLimits,
            outbox::{Outbox, OutboxLimits},
            receipt::AcceptedReceipt,
        };
        use std::num::{NonZeroU64, NonZeroUsize};
        let dir = tempfile::tempdir().unwrap();
        let config = WalConfig::builder(
            dir.path().join("raw"),
            LogId::raw(EdgeId::new("native-delivery").unwrap()),
            LogMode::Sealing,
            Arc::new(RecordingAlarms::new()) as Arc<dyn AlarmSink>,
        )
        .plaintext("test fixture")
        .build()
        .unwrap();
        let mut wal = WalWriter::<Sealing>::open(config.clone()).await.unwrap();
        let stop = CancellationToken::new();
        let (port, mut requests) = channel(stop.clone());
        let writer = tokio::spawn(async move {
            let mut index = rebuild(&wal, 5).await.unwrap();
            for _ in 0..2 {
                let request = requests.recv().await.unwrap();
                seal(
                    &mut wal,
                    &mut index,
                    request,
                    &crate::run_backfill::Recent::default(),
                    &crate::run::Counters::default(),
                    &CancellationToken::new(),
                )
                .await
                .unwrap();
            }
            wal.close().await.unwrap();
        });
        let listener = kyubi_ingest_json::server::bind("127.0.0.1:0".parse().unwrap())
            .await
            .unwrap();
        let address = listener.local_addr().unwrap();
        let token = "disposable-fixture-token".repeat(2);
        let policy = kyubi_ingest_json::server::Policy::new(
            token.clone(),
            vec![("plant-a".into(), "cmms-1".into())],
        )
        .unwrap();
        let server_stop = stop.clone();
        let server = tokio::spawn(async move {
            kyubi_ingest_json::server::serve(listener, policy, port, server_stop)
                .await
                .unwrap()
        });
        let sender = IngressSender::new(
            address,
            token,
            HttpReadLimits {
                timeout_ms: NonZeroU64::new(2000).unwrap(),
                response_bytes: NonZeroUsize::new(8192).unwrap(),
                response_header_bytes: NonZeroUsize::new(4096).unwrap(),
                request_target_bytes: NonZeroUsize::new(1024).unwrap(),
                max_in_flight: NonZeroUsize::new(1).unwrap(),
                request_body_bytes: None,
            },
        )
        .unwrap();
        let path = dir.path().join("outbox.db");
        let limits = OutboxLimits {
            items: NonZeroUsize::new(5).unwrap(),
            bytes: NonZeroUsize::new(262144).unwrap(),
            receipt_bytes: NonZeroUsize::new(8192).unwrap(),
            database_bytes: NonZeroUsize::new(1048576).unwrap(),
        };
        let mut outbox = Outbox::open(&path, "plant-a", "cmms-1", limits).unwrap();
        let body = include_bytes!("../../../fixtures/business/submission-v1.json");
        outbox
            .stage([body.as_slice()], None, Some("next-page"))
            .unwrap();
        let pending = outbox.next_pending().unwrap().unwrap();
        let first = sender
            .send(&pending, &CancellationToken::new())
            .await
            .unwrap();
        let first = AcceptedReceipt::decode(&first, pending.key, limits.receipt_bytes).unwrap();
        // Simulate exit after remote sealing but before persisting the reply.
        drop(outbox);
        let runtime = tokio::runtime::Handle::current();
        let (outbox, report, repeated) = tokio::task::spawn_blocking(move || {
            let mut outbox = Outbox::open(&path, "plant-a", "cmms-1", limits).unwrap();
            let mut repeated = None;
            let report = recover_page(
                &mut outbox,
                |pending| {
                    let body = runtime.block_on(sender.send(pending, &CancellationToken::new()))?;
                    repeated = Some(
                        AcceptedReceipt::decode(&body, pending.key, limits.receipt_bytes).unwrap(),
                    );
                    Ok(body)
                },
                || false,
            )
            .unwrap();
            (outbox, report, repeated.unwrap())
        })
        .await
        .unwrap();
        assert_eq!(first, repeated);
        assert!(report.completed);
        assert_eq!(report.acknowledged, 1);
        assert_eq!(outbox.checkpoint().unwrap().as_deref(), Some("next-page"));
        assert!(!outbox.has_page().unwrap());
        writer.await.unwrap();
        stop.cancel();
        server.await.unwrap();
        let reader = kyubi_wal::WalReader::open_detached(config).unwrap();
        let rows = reader
            .rows_since_blocking(None, kyubi_core::Limit::new(2).unwrap())
            .unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].id(), first.record.seq);
        assert_eq!(*rows[0].hash(), first.hash);
        let Some(Ok(saved)) = rows[0].open::<BusinessObservation>() else {
            panic!("expected sealed business evidence")
        };
        assert_eq!(saved.payload, observation().payload);
        assert_eq!(saved.identity, observation().identity);
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::panic)]
mod configurable_deadline_tests {
    use kyubi_business::business::{BusinessIngest, IngestError};
    use kyubi_ingest_json::server::{Policy, bind, serve};
    use std::num::{NonZeroU64, NonZeroUsize};
    use std::{sync::Arc, time::Duration};
    use tokio::{io::AsyncReadExt, net::TcpStream};
    use tokio_util::sync::CancellationToken;
    struct NeverIngest;
    #[async_trait::async_trait]
    impl BusinessIngest for NeverIngest {
        async fn ingest(
            &self,
            _: kyubi_business::business::BusinessObservation,
        ) -> Result<kyubi_business::business::DurableReceipt, IngestError> {
            panic!("incomplete HTTP request must not be submitted")
        }
    }
    #[tokio::test]
    async fn captured_nondefault_deadline_closes_an_incomplete_request_without_ingest() {
        let listener = bind("127.0.0.1:0".parse().unwrap()).await.unwrap();
        let address = listener.local_addr().unwrap();
        let policy = Policy::new(
            "fixture-token".repeat(4),
            vec![("scope".into(), "instance".into())],
        )
        .unwrap()
        .with_limits(kyubi_adapter_contract::configuration::IngressPolicy {
            request_timeout_ms: NonZeroU64::new(25).unwrap(),
            max_in_flight: NonZeroUsize::new(1).unwrap(),
        });
        let stop = CancellationToken::new();
        let stopping = stop.clone();
        let server = tokio::spawn(serve(listener, policy, Arc::new(NeverIngest), stopping));
        let mut client = TcpStream::connect(address).await.unwrap();
        let mut byte = [0];
        assert_eq!(
            tokio::time::timeout(Duration::from_secs(1), client.read(&mut byte))
                .await
                .unwrap()
                .unwrap(),
            0
        );
        stop.cancel();
        server.await.unwrap().unwrap();
    }
}

#[cfg(test)]
mod credential_provider_tests {
    use super::*;
    #[tokio::test]
    async fn ingress_uses_the_registered_provider_before_binding() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("ingress.json");
        std::fs::write(&path, r#"{"bind":"127.0.0.1:0","token":"test:token","sources":[{"scope":"cmms","instance":"fixture"}],"capacity":1}"#).unwrap();
        let settings = crate::settings::bootstrap();
        let profile = Profile::read(
            &path,
            &settings,
            Default::default(),
            Arc::new(crate::credential_tests::provider()),
        )
        .unwrap();
        let (listener, _) = profile.bind_with_limits(settings.ingress).await.unwrap();
        assert!(listener.local_addr().unwrap().ip().is_loopback());
        let error = Profile::read(
            &path,
            &settings,
            Default::default(),
            Arc::new(kyubi_security::credentials::Resolver::environment()),
        )
        .err()
        .unwrap()
        .to_string();
        assert!(error.contains("test:token"));
        assert!(!error.contains(crate::credential_tests::CANARY));
    }
}
