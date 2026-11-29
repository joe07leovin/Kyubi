//! Both installed publisher formats pass the same unmodified delivery qualification.
#![allow(clippy::unwrap_used)]
use async_trait::async_trait;
use kyubi_core::{LogId, SeqId};
use kyubi_credentials::CredentialValues;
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
/// What the broker keeps retained per topic; it outlives a broker restart.
type Retained = Arc<Mutex<std::collections::BTreeMap<String, Vec<u8>>>>;
struct Fake {
    available: Arc<AtomicBool>,
    acks: VecDeque<PublishToken>,
    next: u64,
    session: bool,
    publications: Publications,
    retained: Retained,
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
        if retain {
            let mut kept = self.retained.lock().unwrap();
            if payload.is_empty() {
                kept.remove(topic);
            } else {
                kept.insert(topic.into(), payload.clone());
            }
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
    retained: Retained,
    /// Extra mapped channels (`line-0`, `line-1`, ...) for the order tests.
    lines: usize,
    batch: usize,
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
            retained: Arc::default(),
            lines: 0,
            batch: 2,
        })
    }
    /// The mapped rows this destination opens with (delivery's `Open` mappings).
    fn mappings(&self) -> Vec<kyubi_adapter_contract::adapter_sink::MappingRow> {
        let mut mappings = conformance::mappings();
        let row = kyubi_context_contract::testing::snapshot("fixture", 1000, "temperature");
        let context = kyubi_context_contract::context::ResolvedContext {
            path: kyubi_context_contract::context::Path::Raw("2/tank/temperature".into()),
            topic: "2/tank/temperature".into(),
            owner: Some("2/tank".into()),
            name: Some("temperature".into()),
            role: None,
            edition: None,
        };
        mappings.push(kyubi_adapter_contract::adapter_sink::MappingRow {
            channel: row
                .things
                .iter()
                .find(|t| t.entity == "point")
                .unwrap()
                .id
                .clone(),
            fields: std::collections::BTreeMap::from([
                ("context".into(), serde_json::to_string(&context).unwrap()),
                ("encoding".into(), "i64be".into()),
            ]),
        });
        mappings.extend((0..self.lines).map(|line| {
            let context = kyubi_context_contract::context::ResolvedContext {
                path: kyubi_context_contract::context::Path::Raw(format!("load/line-{line}")),
                topic: format!("load/line-{line}"),
                owner: Some("load".into()),
                name: Some(format!("line-{line}")),
                role: None,
                edition: None,
            };
            kyubi_adapter_contract::adapter_sink::MappingRow {
                channel: line_channel(line).id().to_string(),
                // As delivery builds every row: the source identity, its context, its encoding.
                fields: std::collections::BTreeMap::from([
                    ("device".into(), "device".into()),
                    ("address".into(), format!("line-{line}")),
                    ("context".into(), serde_json::to_string(&context).unwrap()),
                    ("encoding".into(), "f64be".into()),
                ]),
            }
        }));
        mappings
    }
    /// A JSON destination with `lines` mapped channels taking `batch` records per delivery.
    fn lines(lines: usize, batch: usize) -> Arc<Self> {
        let mut installed = Arc::into_inner(Self::new(Format::Json)).unwrap();
        installed.lines = lines;
        installed.batch = batch;
        Arc::new(installed)
    }
}
#[async_trait]
impl DeliveryFactory for Installed {
    async fn open(&self, log: &LogId) -> Result<Box<dyn Delivery>, Error> {
        let mut settings = fixture_settings(self.format);
        if self.deny_context {
            settings.values.insert("deny".into(), "2".into());
        }
        let transport = Fake {
            available: self.available.clone(),
            acks: VecDeque::new(),
            next: 0,
            session: false,
            publications: self.publications.clone(),
            retained: self.retained.clone(),
        };
        let mappings = self.mappings();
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
    fn policy(&self) -> kyubi_adapter_contract::adapter_sink::DeliveryPolicy {
        let mut policy = package::policy().unwrap();
        policy.batch_records = self.batch.try_into().unwrap();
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
    fn received(&self) -> Option<Vec<conformance::Received>> {
        Some(received(&self.publications.lock().unwrap()))
    }
    fn shipped(&self) -> Option<Arc<Self>> {
        let mut installed = Arc::into_inner(Self::new(self.format)).unwrap();
        installed.batch = package::policy().unwrap().batch_records.get();
        Some(Arc::new(installed))
    }
}
/// The stream a subscriber reads: JSON state topics and Sparkplug DDATA (a Sparkplug birth
/// is its own message type and topic, never the stream that carries the backlog).
fn received(publications: &[(String, Vec<u8>, bool)]) -> Vec<conformance::Received> {
    use kyubi_mqtt::sparkplug_proto::property_value::Value;
    use prost::Message as _;
    let mut out = vec![];
    for (topic, payload, _) in publications {
        if topic.contains("/DDATA/") {
            let decoded = kyubi_mqtt::sparkplug_proto::decode(payload).unwrap();
            for metric in decoded.metrics {
                let evidence = metric.encode_to_vec();
                let name = format!("{topic}/{:?}/{:?}", metric.name, metric.alias);
                let props = metric.properties.unwrap_or_default();
                for (key, value) in props.keys.iter().zip(props.values) {
                    if let ("seq", Some(Value::LongValue(seq))) = (key.as_str(), value.value) {
                        out.push(conformance::Received {
                            key: name.clone(),
                            sequence: seq,
                            evidence: evidence.clone(),
                        });
                    }
                }
            }
        } else if topic.ends_with("/state") && !payload.is_empty() {
            let value: serde_json::Value = serde_json::from_slice(payload).unwrap();
            if let Some(seq) = value.get("seq").and_then(serde_json::Value::as_u64) {
                out.push(conformance::Received {
                    key: topic.clone(),
                    sequence: seq,
                    evidence: payload.clone(),
                });
            }
        }
    }
    out
}
/// The fixture output's settings: the declared defaults, a loopback broker and Sparkplug names.
fn fixture_settings(format: Format) -> kyubi_adapter_contract::connection_setup::SetupDraft {
    let declaration = package::declaration(format).unwrap();
    let mut settings = kyubi_adapter_contract::connection_setup::SetupDraft {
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
    settings
}

/// What a generated screen is told (the QueryRoles answer) is what this output publishes, in
/// both formats: its endpoint, and each reading's topic (JSON root and leaf with the value key in
/// the payload; Sparkplug data under the answered `data_topic`). No setting or credential field
/// is passed through.
#[tokio::test]
async fn the_answer_a_screen_gets_is_what_each_format_publishes() {
    const LINES: usize = 2;
    for format in [Format::Json, Format::Sparkplug] {
        let installed = {
            let mut i = Arc::into_inner(Installed::new(format)).unwrap();
            i.lines = LINES;
            i.batch = 16;
            Arc::new(i)
        };
        let mut host = Host::new(installed.clone());
        let log = readings(&host.log, LINES, 8);
        assert!(host.run(&log, log.len(), || None).await);
        let settings = fixture_settings(format);
        // Answered from the very rows delivery opened with.
        let mappings = installed.mappings();
        let answer = package::query_roles(format, &settings, &[], &[], &mappings).unwrap();
        let roles = &answer.names;
        assert_eq!(
            (
                &roles["endpoint_host"][..],
                &roles["endpoint_port"][..],
                &roles["endpoint_tls"][..]
            ),
            ("127.0.0.1", "1883", "false")
        );
        assert!(
            roles.keys().all(|role| !role.starts_with("setting_")
                && !["username", "password", "client_key"].contains(&role.as_str())),
            "{roles:?}"
        );
        let messages = installed.publications.lock().unwrap();
        let topics: Vec<&String> = messages.iter().map(|(t, _, _)| t).collect();
        // Every line that carried readings is answered under the name it was published with.
        for line in 0..LINES {
            let address = format!("line-{line}");
            let point = answer
                .points
                .iter()
                .find(|p| p.address == address)
                .unwrap_or_else(|| panic!("no answer for {address}: {answer:?}"));
            let published = match format {
                Format::Json => {
                    let topic = &point.read["topic"];
                    topic.starts_with(&format!("{}/", roles["root"]))
                        && topic.ends_with(&format!("/{}", roles["suffix"]))
                        && messages.iter().any(|(t, body, _)| {
                            t == topic
                                && serde_json::from_slice::<serde_json::Value>(body)
                                    .ok()
                                    .is_some_and(|v| v.get(&roles["field_value"]).is_some())
                        })
                }
                // Data goes to the device's topic; the metric's name is announced in its birth.
                Format::Sparkplug => {
                    let birth = point.read["device_topic"].replace("/DDATA/", "/DBIRTH/");
                    point.read["device_topic"].starts_with(&format!("{}/", roles["data_topic"]))
                        && messages
                            .iter()
                            .any(|(t, _, _)| t == &point.read["device_topic"])
                        && messages.iter().any(|(t, body, _)| {
                            t == &birth
                                && String::from_utf8_lossy(body).contains(&point.read["metric"])
                        })
                }
            };
            assert!(published, "{point:?} is not what was published: {topics:?}");
        }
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

/// The same unmodified delivery and context contracts (kills, broker down,
/// restart, replica, context change) with `shape = "templates"`: this test
/// binary runs itself again with the shipped layout, switched to templates,
/// pinned through the reviewed package-data envelope.
#[tokio::test]
async fn installed_sparkplug_contracts_pass_with_templates_on() {
    use sha2::Digest as _;
    if std::env::var_os(kyubi_fs::TEXT_PINS_ENV).is_none() {
        let dir = tempfile::tempdir().unwrap();
        let text = include_str!("../../../config/publication-layout.toml")
            .replace(r#"shape = "flat""#, r#"shape = "templates""#);
        let path = dir.path().join("layout.toml");
        std::fs::write(&path, &text).unwrap();
        let pin = kyubi_fs::PinnedText {
            path,
            sha256: sha2::Sha256::digest(text.as_bytes())
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect(),
            bytes: text.len().try_into().unwrap(),
        };
        let envelope =
            serde_json::to_string(&std::collections::BTreeMap::from([("layout.toml", pin)]))
                .unwrap();
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "installed_sparkplug_contracts_pass_with_templates_on",
                "--exact",
                "--nocapture",
            ])
            .env(kyubi_fs::TEXT_PINS_ENV, envelope)
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert!(
            out.status.success() && stdout.contains("1 passed"),
            "{stdout}\n{}",
            String::from_utf8_lossy(&out.stderr)
        );
        return;
    }
    let layout = kyubi_mqtt::layout::Layout::load("layout.toml").unwrap();
    assert!(
        layout.sparkplug.unwrap().templates(),
        "the pinned layout is in use"
    );
    conformance::contract(
        Installed::new(Format::Sparkplug),
        Installed::new(Format::Sparkplug),
        Installed::new(Format::Sparkplug),
    )
    .await;
    let installed = Installed::new(Format::Sparkplug);
    conformance::context_contract(installed.as_ref(), &installed.policy()).await;
    // The context model's kind is born as a definition and the point as its instance.
    let messages = installed.publications.lock().unwrap();
    let template = |topic: &str| {
        messages
            .iter()
            .filter(|(t, _, _)| t.contains(topic))
            .filter_map(|(_, body, _)| kyubi_mqtt::sparkplug_proto::decode(body).ok())
            .flat_map(|p| p.metrics)
            .filter_map(|m| match m.value {
                Some(kyubi_mqtt::sparkplug_proto::metric::Value::TemplateValue(t)) => {
                    Some((m.name, t))
                }
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let definitions = template("/NBIRTH/");
    assert!(
        definitions
            .iter()
            .any(|(name, t)| name.as_deref() == Some("_types_/vessel")
                && t.is_definition == Some(true)),
        "{definitions:?}"
    );
    assert!(
        template("/DBIRTH/")
            .iter()
            .any(|(_, t)| t.template_ref.as_deref() == Some("vessel"))
    );
    println!("templates: {} definitions born", definitions.len());
}

#[tokio::test]
async fn delivery_preserves_transport_cause_instead_of_hiding_it_until_timeout() {
    let installed = Installed::new(Format::Json);
    let log = kyubi_core::testing::sample_log();
    let mut session = installed.open(&log).await.unwrap();
    installed.available(false);
    let records = kyubi_core::testing::sealed_chain(&log, 2)
        .into_iter()
        .map(|envelope| envelope.to_wire())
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
        let point = kyubi_context_contract::testing::channel().id().to_string();
        let layout = kyubi_sink_context::publication::Layout::load("layout.toml").unwrap();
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

// A restart never makes a subscriber see time run backwards: the order tests below play
// the host (deliver from its confirmed position, drop the session on a failure or a cut)
// over several mapped channels and check everything the broker received.
fn line_channel(line: usize) -> kyubi_core::SourceChannel {
    kyubi_core::SourceChannel {
        device: kyubi_core::DeviceId::new("device").unwrap(),
        adapter: "fixture".into(),
        address: kyubi_core::ChannelAddress::new(format!("line-{line}")).unwrap(),
        encoding: kyubi_core::PayloadEncoding::F64Be,
    }
}
/// `count` live readings, round robin over `lines` channels, sealed in one log.
fn readings(log: &LogId, lines: usize, count: u64) -> Vec<kyubi_core::Envelope> {
    let mut chain = kyubi_core::Chain::new(log.clone());
    (1..=count)
        .map(|n| {
            chain
                .append(kyubi_core::Record::RawPayload(kyubi_core::RawReading {
                    channel: line_channel(n as usize % lines),
                    payload: kyubi_core::Payload::from((n as f64).to_be_bytes().to_vec()),
                    t_wall: kyubi_core::TimestampMs::new(n as i64),
                    t_origin: Some(kyubi_core::TimestampMs::new(n as i64)),
                    t_mono: kyubi_core::MonoNs::new(n),
                    run: kyubi_core::RunId::new(1),
                    source_quality: None,
                    source_id: None,
                    late: None,
                }))
                .unwrap()
        })
        .collect()
}
/// The host side: the confirmed position and a way to cut a delivery short.
struct Host {
    installed: Arc<Installed>,
    log: LogId,
    confirmed: usize,
}
impl Host {
    fn new(installed: Arc<Installed>) -> Self {
        Self {
            installed,
            log: LogId::raw(kyubi_core::EdgeId::new("order-after-restart").unwrap()),
            confirmed: 0,
        }
    }
    /// Delivers `log[confirmed..until]` in one session. `cut` returns how long the next
    /// delivery may run before the process is killed (`None`: let it finish). Returns
    /// whether it reached `until`; on a failure or a cut the session is dropped unclosed.
    async fn run(
        &mut self,
        log: &[kyubi_core::Envelope],
        until: usize,
        mut cut: impl FnMut() -> Option<std::time::Duration>,
    ) -> bool {
        let Ok(mut session) = self.installed.open(&self.log).await else {
            return false;
        };
        while self.confirmed < until {
            let end = (self.confirmed + self.installed.batch).min(until);
            let batch = log[self.confirmed..end]
                .iter()
                .map(kyubi_core::Envelope::to_wire)
                .collect();
            let outcome = match cut() {
                Some(after) => tokio::time::timeout(after, session.deliver(batch))
                    .await
                    .unwrap_or(Err(Error::Timeout)),
                None => session.deliver(batch).await,
            };
            match outcome {
                Ok(through) => {
                    assert_eq!(through, log[end - 1].id());
                    self.confirmed = end;
                }
                Err(_) => return false,
            }
        }
        session.close().await.unwrap();
        true
    }
}
fn assert_in_order(installed: &Installed, log: &[kyubi_core::Envelope]) {
    let expected: Vec<u64> = log.iter().map(|e| e.id().get()).collect();
    conformance::forward_only(&installed.received().unwrap(), &expected).unwrap();
}
/// The broker keeps, per line, the newest reading of the log.
fn assert_retained_newest(installed: &Installed, log: &[kyubi_core::Envelope], lines: usize) {
    let retained = installed.retained.lock().unwrap();
    let newest: Vec<u64> = (0..lines)
        .map(|line| {
            let topic = retained
                .keys()
                .find(|t| t.contains(&format!("line-{line}/")) && t.ends_with("/state"))
                .unwrap();
            serde_json::from_slice::<serde_json::Value>(&retained[topic]).unwrap()["seq"]
                .as_u64()
                .unwrap()
        })
        .collect();
    for (line, seq) in newest.iter().enumerate() {
        let last = log
            .iter()
            .rev()
            .find(|e| e.id().get() as usize % lines == line)
            .unwrap();
        assert_eq!(*seq, last.id().get(), "line-{line}");
    }
}
/// Stop with readings taken but not confirmed: the broker goes away during a delivery
/// and the process stops without a clean close.
async fn stop_with_backlog(host: &mut Host, log: &[kyubi_core::Envelope]) {
    let mut session = host.installed.open(&host.log).await.unwrap();
    host.installed.available(false);
    let end = (host.confirmed + host.installed.batch).min(log.len());
    let batch = log[host.confirmed..end]
        .iter()
        .map(kyubi_core::Envelope::to_wire)
        .collect();
    assert!(session.deliver(batch).await.is_err());
    drop(session);
    host.installed.available(true);
}

#[tokio::test]
async fn load_ten_thousand_behind_at_a_restart_keeps_order_per_channel() {
    const LINES: usize = 4;
    let installed = Installed::lines(LINES, 256);
    let mut host = Host::new(installed.clone());
    let log = readings(&host.log, LINES, 10_200);
    assert!(host.run(&log, 200, || None).await);
    stop_with_backlog(&mut host, &log).await;
    assert_eq!(host.confirmed, 200, "nothing more was confirmed");
    let started = std::time::Instant::now();
    assert!(host.run(&log, log.len(), || None).await);
    println!("caught up 10,000 records in {:?}", started.elapsed());
    assert_in_order(&installed, &log);
    assert_retained_newest(&installed, &log, LINES);
}

#[tokio::test]
async fn five_kills_at_random_moments_keep_order_and_lose_nothing() {
    const LINES: usize = 3;
    let installed = Installed::lines(LINES, 16);
    let mut host = Host::new(installed.clone());
    let log = readings(&host.log, LINES, 4_000);
    // A seeded generator: the seed is printed so a failure can be replayed.
    let seed = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos() as u64
        | 1;
    println!("kill seed {seed}");
    let mut state = seed;
    let mut next = move || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    for kill in 0..5 {
        let at = next() % 40;
        let mut deliveries = 0;
        let before = host.confirmed;
        let ran = host
            .run(&log, log.len(), || {
                deliveries += 1;
                (deliveries > at).then(|| std::time::Duration::from_micros(next() % 3_000))
            })
            .await;
        assert!(!ran, "kill {kill} happened before the end of the log");
        assert!(host.confirmed >= before);
    }
    assert!(host.run(&log, log.len(), || None).await);
    assert_in_order(&installed, &log);
    assert_retained_newest(&installed, &log, LINES);
}

#[tokio::test]
async fn the_broker_restarting_while_kyubi_catches_up_keeps_order_and_retained_state() {
    const LINES: usize = 3;
    let installed = Installed::lines(LINES, 32);
    let mut host = Host::new(installed.clone());
    let log = readings(&host.log, LINES, 1_200);
    assert!(host.run(&log, 100, || None).await);
    stop_with_backlog(&mut host, &log).await;
    // Catching up: the broker restarts twice part way (it keeps its retained messages);
    // each time Kyubi reconnects to a new session and announces what was confirmed.
    for until in [400, 800] {
        assert!(host.run(&log, until, || None).await);
        stop_with_backlog(&mut host, &log).await;
    }
    assert!(host.run(&log, log.len(), || None).await);
    assert_in_order(&installed, &log);
    assert_retained_newest(&installed, &log, LINES);
}

#[tokio::test]
async fn a_foreign_retained_message_newer_or_older_than_the_log_is_never_read_and_is_replaced() {
    const LINES: usize = 2;
    let installed = Installed::lines(LINES, 32);
    let mut host = Host::new(installed.clone());
    let log = readings(&host.log, LINES, 300);
    assert!(host.run(&log, 50, || None).await);
    stop_with_backlog(&mut host, &log).await;
    // Someone else left messages on Kyubi's topics: one claims a sequence far past the log,
    // one an older sequence, and one is not JSON at all.
    let topics: Vec<String> = installed
        .retained
        .lock()
        .unwrap()
        .keys()
        .filter(|t| t.ends_with("/state"))
        .cloned()
        .collect();
    assert_eq!(topics.len(), LINES);
    for (topic, body) in topics.iter().zip([
        br#"{"seq":999999999,"value":"newer"}"#.to_vec(),
        br#"{"seq":1,"value":"older"}"#.to_vec(),
    ]) {
        installed
            .retained
            .lock()
            .unwrap()
            .insert(topic.clone(), body);
    }
    installed
        .retained
        .lock()
        .unwrap()
        .insert("kokonoe/foreign/state".into(), vec![0xff, 0x00, b'{']);
    let published = installed.publications.lock().unwrap().len();
    assert!(host.run(&log, log.len(), || None).await);
    // Kyubi never subscribes to its own topics, so foreign content cannot steer it: what
    // it published is in order and complete, and its own retained state replaced theirs.
    assert_in_order(&installed, &log);
    assert!(installed.publications.lock().unwrap().len() > published);
    assert_retained_newest(&installed, &log, LINES);
}

#[tokio::test]
async fn a_month_of_running_keeps_what_is_remembered_per_topic_bounded() {
    const LINES: usize = 4;
    let installed = Installed::lines(LINES, 256);
    let mut host = Host::new(installed.clone());
    let log = readings(&host.log, LINES, 30_000);
    // Many restarts over a long log: the evidence kept across a restart is one latest per
    // channel (plus unresolved gaps and the last context), never the history.
    for until in (5_000..=30_000).step_by(5_000) {
        assert!(host.run(&log, until, || None).await);
        let kept: i64 = rusqlite::Connection::open(
            installed
                .directory
                .path()
                .join(host.log.genesis().to_string())
                .join("evidence.db"),
        )
        .unwrap()
        .query_row("SELECT count(*) FROM evidence", [], |row| row.get(0))
        .unwrap();
        assert!(kept as usize <= LINES, "{kept} records kept after {until}");
    }
    assert_in_order(&installed, &log);
}
