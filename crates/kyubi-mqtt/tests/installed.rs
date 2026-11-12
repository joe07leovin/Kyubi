//! Both installed publisher formats pass the same unmodified delivery qualification.
#![allow(clippy::unwrap_used)]
use async_trait::async_trait;
use kyubi_core::{LogId, SeqId, credentials::CredentialValues};
use kyubi_mqtt::{
    KokonoeTransport, KokonoeTransportError, PublishToken,
    package::{self, Format, Package},
};
use kyubi_sink_process::{
    Delivery, DeliveryFactory, Error,
    conformance::{self, BackendSession, Fixture},
    server::Backend,
};
use std::{
    collections::VecDeque,
    path::Path,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};
struct Fake {
    available: Arc<AtomicBool>,
    acks: VecDeque<PublishToken>,
    next: u64,
    session: bool,
}
#[async_trait]
impl KokonoeTransport for Fake {
    fn failure_reason(&self) -> Option<String> {
        (!self.available.load(Ordering::SeqCst)).then(|| "fixture broker connection lost".into())
    }
    async fn connect(&mut self) -> Result<(), KokonoeTransportError> {
        if self.available.load(Ordering::SeqCst) {
            self.session = true;
            Ok(())
        } else {
            Err(KokonoeTransportError::AllBrokersUnreachable)
        }
    }
    fn set_will(&mut self, _topic: &str, _payload: Vec<u8>) {}
    fn try_next_session(&mut self) -> Option<bool> {
        if std::mem::take(&mut self.session) {
            Some(false)
        } else {
            None
        }
    }
    async fn disconnect(&mut self) -> Result<(), KokonoeTransportError> {
        Ok(())
    }
    async fn publish(
        &mut self,
        _topic: &str,
        _payload: Vec<u8>,
        _retain: bool,
    ) -> Result<PublishToken, KokonoeTransportError> {
        if !self.available.load(Ordering::SeqCst) {
            return Err(KokonoeTransportError::NotConnected);
        }
        self.next += 1;
        let token = PublishToken(self.next);
        self.acks.push_back(token);
        Ok(token)
    }
    fn try_next_ack(&mut self) -> Option<PublishToken> {
        if self.available.load(Ordering::SeqCst) {
            self.acks.pop_front()
        } else {
            None
        }
    }
    async fn next_ack(&mut self) -> Option<PublishToken> {
        if let Some(ack) = self.try_next_ack() {
            Some(ack)
        } else {
            std::future::pending().await
        }
    }
    fn session_present(&self) -> Option<bool> {
        Some(false)
    }
}
struct Installed {
    installation: conformance::InstalledFixture,
    format: Format,
    directory: tempfile::TempDir,
    available: Arc<AtomicBool>,
    confirmed: Arc<Mutex<Vec<SeqId>>>,
}
impl Installed {
    fn new(format: Format) -> Arc<Self> {
        let directory = tempfile::tempdir().unwrap();
        let installation = conformance::install_native(
            directory.path(),
            std::path::Path::new(env!("CARGO_BIN_EXE_kyubi-mqtt-adapter")),
            |artifact, hash, bytes| package::manifest(format, artifact, hash, bytes),
        )
        .unwrap();
        Arc::new(Self {
            installation,
            format,
            directory,
            available: Arc::new(AtomicBool::new(true)),
            confirmed: Arc::default(),
        })
    }
}
#[async_trait]
impl DeliveryFactory for Installed {
    async fn open(&self, log: &LogId) -> Result<Box<dyn Delivery>, Error> {
        let declaration = package::declaration(self.format).unwrap();
        let mut settings = kyubi_core::connection_setup::SetupDraft {
            adapter: declaration.id.clone(),
            values: declaration
                .fields
                .iter()
                .map(|field| (field.id.clone(), field.default.clone().unwrap_or_default()))
                .collect(),
        };
        for (key, value) in [
            ("host", "127.0.0.1"),
            ("port", "1883"),
            ("client_id", "fixture"),
            ("tls", "false"),
            ("group", "group"),
            ("edge_node", "node"),
        ] {
            if declaration.fields.iter().any(|field| field.id == key) {
                settings.values.insert(key.into(), value.into());
            }
        }
        let transport = Fake {
            available: self.available.clone(),
            acks: VecDeque::new(),
            next: 0,
            session: false,
        };
        let mut backend = Package::new(
            self.format,
            self.policy(),
            self.directory.path().to_owned(),
            Some(transport),
        );
        backend
            .open(
                log.clone(),
                settings,
                conformance::mappings(),
                CredentialValues::new(),
            )
            .await?;
        Ok(Box::new(BackendSession::new(
            Box::new(backend),
            self.policy(),
            self.confirmed.clone(),
        )))
    }
}
impl Fixture for Installed {
    fn installation(&self) -> Option<&conformance::InstalledFixture> {
        Some(&self.installation)
    }
    fn policy(&self) -> kyubi_core::adapter_sink::DeliveryPolicy {
        let mut policy = package::policy().unwrap();
        policy.batch_records = 2.try_into().unwrap();
        policy.idle_ms = 1.try_into().unwrap();
        policy
    }
    fn available(&self, available: bool) {
        self.available.store(available, Ordering::SeqCst);
    }
    fn confirmed(&self) -> Vec<SeqId> {
        self.confirmed.lock().unwrap().clone()
    }
    fn directory(&self) -> &Path {
        self.directory.path()
    }
}
#[tokio::test]
async fn installed_json_delivery_contract() {
    conformance::contract(
        Installed::new(Format::Json),
        Installed::new(Format::Json),
        Installed::new(Format::Json),
    )
    .await;
}
#[tokio::test]
async fn installed_sparkplug_delivery_contract() {
    conformance::contract(
        Installed::new(Format::Sparkplug),
        Installed::new(Format::Sparkplug),
        Installed::new(Format::Sparkplug),
    )
    .await;
}

#[tokio::test]
async fn delivery_preserves_transport_cause_instead_of_hiding_it_until_timeout() {
    let installed = Installed::new(Format::Json);
    let log = kyubi_core::testing::sample_log();
    let mut session = installed.open(&log).await.unwrap();
    installed.available(false);
    let records = kyubi_core::testing::sealed_chain(&log, 2)
        .into_iter()
        .map(|envelope| envelope.to_bytes())
        .collect();
    let error = session.deliver(records).await.unwrap_err();
    assert!(error.to_string().contains("fixture broker connection lost"));
    assert!(installed.confirmed().is_empty());
}
