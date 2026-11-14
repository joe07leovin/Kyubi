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
type Publications = Arc<Mutex<Vec<(String, Vec<u8>, bool)>>>;
struct Fake {
    available: Arc<AtomicBool>,
    acks: VecDeque<PublishToken>,
    next: u64,
    session: bool,
    publications: Publications,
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
        topic: &str,
        payload: Vec<u8>,
        retain: bool,
    ) -> Result<PublishToken, KokonoeTransportError> {
        if !self.available.load(Ordering::SeqCst) {
            return Err(KokonoeTransportError::NotConnected);
        }
        self.publications
            .lock()
            .unwrap()
            .push((topic.into(), payload, retain));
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
    deny_context: bool,
    directory: tempfile::TempDir,
    available: Arc<AtomicBool>,
    confirmed: Arc<Mutex<Vec<SeqId>>>,
    publications: Publications,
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
            deny_context: false,
            directory,
            available: Arc::new(AtomicBool::new(true)),
            confirmed: Arc::default(),
            publications: Arc::default(),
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
        if self.deny_context {
            settings.values.insert("deny".into(), "2".into());
        }
        let transport = Fake {
            available: self.available.clone(),
            acks: VecDeque::new(),
            next: 0,
            session: false,
            publications: self.publications.clone(),
        };
        let mut mappings = conformance::mappings();
        let row = kyubi_core::testing::context::snapshot("fixture", 1000, "temperature");
        let context = kyubi_core::context::ResolvedContext {
            path: kyubi_core::context::Path::Raw("2/tank/temperature".into()),
            topic: "2/tank/temperature".into(),
            owner: Some("2/tank".into()),
            name: Some("temperature".into()),
            role: None,
            edition: None,
        };
        mappings.push(kyubi_core::adapter_sink::MappingRow {
            channel: row.points[0].id.clone(),
            fields: std::collections::BTreeMap::from([
                ("context".into(), serde_json::to_string(&context).unwrap()),
                ("encoding".into(), "i64be".into()),
            ]),
        });
        // One state folder per log, as the host gives each log its own data directory.
        let mut backend = Package::new(
            self.format,
            self.policy(),
            self.directory.path().join(log.genesis().to_string()),
            Some(transport),
        );
        backend
            .open(log.clone(), settings, mappings, CredentialValues::new())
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

#[tokio::test]
async fn both_faces_confirm_context_before_advancing_and_rebirth_never_regresses_it() {
    for format in [Format::Json, Format::Sparkplug] {
        let installed = Installed::new(format);
        conformance::context_contract(installed.as_ref(), &installed.policy()).await;
        let messages = installed.publications.lock().unwrap();
        let mut newest = false;
        let mut topics = std::collections::BTreeSet::new();
        for (topic, payload, retained) in messages
            .iter()
            .filter(|(topic, _, _)| topic.starts_with("kyubi/context/"))
        {
            let value: serde_json::Value = serde_json::from_slice(payload).unwrap();
            topics.insert(topic);
            if *retained {
                if value["version"] == "approved-b" {
                    newest = true;
                }
                if newest {
                    assert_eq!(value["version"], "approved-b");
                }
            }
        }
        let point = kyubi_core::testing::context::channel().id().to_string();
        let layout = kyubi_sink_process::context_publication::Layout::load("layout.toml").unwrap();
        let identity = &layout.keys["point_identity"];
        let joined=messages.iter().filter(|(topic,_,_)|!topic.starts_with(&layout.root)).any(|(_,body,_)|match format {
            Format::Json=>serde_json::from_slice::<serde_json::Value>(body).ok().is_some_and(|v|v.get(identity).and_then(serde_json::Value::as_str)==Some(point.as_str())),
            Format::Sparkplug=>kyubi_mqtt::sparkplug_proto::decode(body).ok().is_some_and(|p|p.metrics.iter().any(|m|m.properties.as_ref().is_some_and(|properties|properties.keys.iter().zip(&properties.values).any(|(key,value)|key==identity&&matches!(&value.value,Some(kyubi_mqtt::sparkplug_proto::property_value::Value::StringValue(v)) if v==&point)))))
        });
        assert!(
            joined,
            "readings must expose the same point identity as context"
        );
        assert!(newest);
        assert_eq!(topics.len(), 2);
    }
}

#[tokio::test]
async fn context_honors_the_same_selection_and_clears_previous_retained_ownership() {
    for format in [Format::Json, Format::Sparkplug] {
        let mut installed = Installed::new(format);
        conformance::context_contract(installed.as_ref(), &installed.policy()).await;
        installed.publications.lock().unwrap().clear();
        Arc::get_mut(&mut installed).unwrap().deny_context = true;
        conformance::context_contract(installed.as_ref(), &installed.policy()).await;
        let messages = installed.publications.lock().unwrap();
        let cleared: Vec<_> = messages
            .iter()
            .filter(|(topic, _, _)| topic.starts_with("kyubi/context/"))
            .collect();
        assert_eq!(cleared.len(), 2);
        assert!(
            cleared
                .iter()
                .all(|(_, body, retain)| body.is_empty() && *retain)
        );
    }
}
