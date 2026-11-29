//! A real source adapter over TCP, a real sealed WAL and publisher, our own broker,
//! then a subscriber started after publishing. No fake broker, in-memory WAL or encoder.
#![allow(clippy::unwrap_used, clippy::expect_used)]
use kyubi_adapter_contract::{
    adapter_source::{SourceOperation, SourceResult},
    connection_setup::SetupDraft,
};
use kyubi_broker::{Broker, settings::Settings};
use kyubi_core::{
    ChannelAddress, DeviceId, LogStore, MonoNs, Payload, PayloadEncoding, QualityClass, RawReading,
    Record, RunId, SourceChannel, SourceQuality, TimestampMs,
    testing::{RecordingAlarms, sample_log},
};
use kyubi_credentials::SecretValue;
use kyubi_mqtt::{
    BrokerAddr, Credentials, KokonoeProjection, KokonoePublisher, KokonoeTransport,
    MqttKokonoeTransportBuilder, PointPath, PositionFile, PublisherConfig, TopicMap, TopicTree,
};
use kyubi_source_process::server::{Backend, RequestContext};
use kyubi_wal::{LogMode, WalConfig, WalWriter};
use std::{collections::BTreeMap, num::NonZeroUsize, sync::Arc, time::Duration};

#[derive(serde::Deserialize)]
struct Fixture {
    deadline_ms: u64,
    credential_bytes: NonZeroUsize,
    broker: Settings,
}

#[tokio::test(flavor = "multi_thread")]
async fn owner_flow_source_wal_publisher_own_broker_and_retained_subscriber() {
    let mut fixture: Fixture =
        toml::from_str(include_str!("../../../testdata/owner-live-flow.toml")).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let deadline = Duration::from_millis(fixture.deadline_ms);
    let source_policy = template_source::policy().unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = listener.local_addr().unwrap();
    let simulator = tokio::spawn(template_source::simulate(
        listener,
        source_policy.fixture_version,
    ));
    let declaration = template_source::declaration().unwrap();
    let selected = template_source::channel().unwrap();
    let mut source = template_source::Native::default();
    let context = || RequestContext {
        request_id: 1,
        reply_bytes: source_policy.frame_bytes,
    };
    let opened = source
        .handle(
            SourceOperation::Open {
                connection: "owner-source".into(),
                resume: None,
                purpose: Default::default(),
                settings: SetupDraft {
                    adapter: declaration.id.clone(),
                    values: BTreeMap::from([("endpoint".into(), endpoint.to_string())]),
                },
                channels: vec![selected],
            },
            context(),
        )
        .await;
    assert!(
        matches!(opened, SourceResult::Opened { .. }),
        "real source did not open: {opened:?}"
    );
    let SourceResult::Read { samples } = source
        .handle(SourceOperation::Read { limit: 1 }, context())
        .await
    else {
        panic!("real source adapter did not return a bounded reading");
    };
    assert_eq!(samples.len(), 1);
    let sample = samples.into_iter().next().unwrap();
    let expected = u64::from_be_bytes(sample.payload.as_slice().try_into().unwrap());
    let channel = SourceChannel {
        device: DeviceId::new("owner-source").unwrap(),
        adapter: declaration.id,
        address: ChannelAddress::new(sample.channel.address).unwrap(),
        encoding: PayloadEncoding::from_name(&sample.channel.encoding).unwrap(),
    };
    let point = PointPath::unmapped(&channel.device, &channel.address).unwrap();
    let tree = TopicTree::default();
    let topic = tree.state(&point).to_string();
    let map = TopicMap::build(tree, [(channel.id(), point)]).unwrap();
    let raw = RawReading {
        channel,
        payload: Payload::from(sample.payload),
        run: RunId::new(1),
        t_wall: TimestampMs::new(0),
        t_mono: MonoNs::new(0),
        t_origin: sample.source_time_ms.map(TimestampMs::new),
        source_id: None,
        late: None,
        source_quality: sample.quality.map(|code| SourceQuality {
            class: QualityClass::from_code(code).unwrap(),
            native: sample.status,
        }),
    };
    let config = WalConfig::builder(
        dir.path().join("wal"),
        sample_log(),
        LogMode::Sealing,
        Arc::new(RecordingAlarms::new()),
    )
    .plaintext("owner flow fixture")
    .build()
    .unwrap();
    let mut writer = WalWriter::open(config).await.unwrap();
    let sealed = writer.append(vec![Record::RawPayload(raw)]).await.unwrap();
    assert_eq!(sealed.len(), 1);
    fixture.broker.state_dir = dir.path().join("broker");
    let account = fixture.broker.users[0].clone();
    let password = account
        .password
        .strip_prefix("example:")
        .unwrap()
        .to_owned();
    let queue = fixture.broker.limits.outbox;
    let broker = Broker::start(fixture.broker, &|reference| {
        reference
            .strip_prefix("example:")
            .map(str::to_owned)
            .ok_or_else(|| "fixture credential reference refused".to_owned())
    })
    .await
    .unwrap();
    let credentials = Credentials::new(
        SecretValue::new(account.name.clone(), fixture.credential_bytes).unwrap(),
        SecretValue::new(password.clone(), fixture.credential_bytes).unwrap(),
    );
    let transport = MqttKokonoeTransportBuilder::new("owner-flow-publisher")
        .credentials(credentials)
        .broker(BrokerAddr::new("127.0.0.1", broker.address().port(), false).unwrap())
        .connect_timeout(deadline)
        .failover_after(1)
        .build()
        .unwrap();
    let projection = KokonoeProjection::new(sample_log(), map, None);
    let mut publisher = KokonoePublisher::open(
        transport,
        projection,
        PositionFile::new(dir.path().join("publisher.pos")),
        sample_log(),
        PublisherConfig::default(),
    )
    .unwrap();
    // This currently exposes the real publisher/broker protocol incompatibility. It is a
    // required pass assertion, never ignored, expected-panic or changed to a fake partner.
    publisher
        .transport_mut()
        .connect()
        .await
        .expect("Kyubi publisher must connect to Kyubi broker");
    let mut replay = writer.reader();
    assert!(
        publisher.drain(&mut replay, deadline).await,
        "publisher must receive its broker acknowledgements"
    );
    assert_eq!(publisher.persisted(), Some(sealed[0].id()));
    let mut options =
        rumqttc::v5::MqttOptions::new("owner-flow-screen", "127.0.0.1", broker.address().port());
    options.set_credentials(account.name, password);
    let (subscriber, mut events) = rumqttc::v5::AsyncClient::new(options, queue);
    subscriber
        .subscribe(topic.clone(), rumqttc::v5::mqttbytes::QoS::AtLeastOnce)
        .await
        .unwrap();
    let observed = tokio::time::timeout(deadline, async {
        loop {
            if let rumqttc::v5::Event::Incoming(rumqttc::v5::Incoming::Publish(message)) =
                events.poll().await.unwrap()
            {
                if message.topic.as_ref() == topic.as_bytes() {
                    break message;
                }
            }
        }
    })
    .await
    .expect("subscriber started after publish must see the retained source value");
    let body: serde_json::Value = serde_json::from_slice(&observed.payload).unwrap();
    assert_eq!(body["value"].as_u64(), Some(expected));
    assert!(
        observed.retain,
        "this must be the retained state, not an accidental live resend"
    );
    subscriber.disconnect().await.unwrap();
    publisher.transport_mut().disconnect().await.unwrap();
    source.shutdown().await.unwrap();
    simulator.abort();
    broker.stop().await;
}
