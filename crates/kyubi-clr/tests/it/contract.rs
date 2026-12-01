//! Shared value, revision-boundary and hostile-input contracts.
#![expect(
    clippy::unwrap_used,
    reason = "fixtures assert each failure at its cause"
)]
use futures_util::StreamExt;
use kyubi_clr::{
    Error, Limits, digest,
    profile::{Language, Profile, Wire},
    runtime::{Runtime, Stamp},
    table::{Binding, Pack, Rule, Table},
};
use kyubi_context_contract::context::{
    ContextError, ContextResolver, Knowledge, Path, PointMeaning, ResolvedContext,
};
use kyubi_core::{
    ActorId, ChannelAddress, DeviceId, EdgeId, LogId, LogReplay, MonoNs, PayloadEncoding, Record,
    RunId, SeqId, SourceChannel, TimestampMs, testing::InMemoryLogStore,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
    time::Instant,
};
fn limits() -> Limits {
    serde_json::from_str(include_str!("../../../../config/translation/limits.json")).unwrap()
}
fn profile(csv: bool) -> Arc<dyn Language> {
    Arc::new(
        Profile::load(
            if csv {
                include_bytes!("../../../../config/translation/csv.json")
            } else {
                include_bytes!("../../../../config/translation/http.json")
            },
            limits(),
        )
        .unwrap(),
    )
}
fn wire(csv: bool, key: &str, n: usize) -> Wire {
    if csv {
        Wire {
            path: format!("feed/{key}"),
            bytes: format!("{key},{n},1000,good,unit\n").into_bytes(),
        }
    } else {
        Wire{path:format!("push/{key}"),bytes:format!(r#"{{"name":"{key}","reading":{{"value":{n},"time":1000,"quality":"good","unit":"unit"}}}}"#).into_bytes()}
    }
}
fn channel(address: &str) -> SourceChannel {
    SourceChannel {
        device: DeviceId::new("fixture").unwrap(),
        adapter: "fixture".into(),
        address: ChannelAddress::new(address).unwrap(),
        encoding: PayloadEncoding::Json,
    }
}
fn bind(key: &str) -> Binding {
    Binding {
        key: key.into(),
        wire_key: format!("feed/{key}"),
        profile: "test".into(),
        channel: channel(key),
        fields: BTreeMap::from([("site".into(), "works".into()), ("name".into(), key.into())]),
        confirmed: BTreeSet::from(["site".into(), "name".into()]),
    }
}
#[derive(Debug)]
struct Resolver;
impl ContextResolver for Resolver {
    fn resolve(
        &self,
        _: &BTreeMap<String, String>,
        address: &str,
    ) -> Result<ResolvedContext, ContextError> {
        Ok(ResolvedContext {
            path: Path::Raw(address.into()),
            topic: address.into(),
            owner: None,
            name: None,
            role: None,
            edition: None,
        })
    }
    fn point(&self, _: &BTreeMap<String, String>, _: &BTreeSet<String>) -> PointMeaning {
        PointMeaning {
            kind: Knowledge::Sure("test-kind".into()),
            measure: Knowledge::Sure("test-measure".into()),
            sort: Knowledge::Unsure,
        }
    }
}
fn pack() -> Pack {
    Pack {
        rules: vec![Rule {
            kind: "test-kind".into(),
            measure: "test-measure".into(),
            path: "{site}/{name}".into(),
            key: "{name}".into(),
        }],
    }
}
fn compile(bindings: &[Binding], pack: &Pack, revision: &[u8]) -> Arc<Table> {
    Arc::new(
        Table::compile(
            &BTreeMap::from([("test".into(), profile(true))]),
            pack,
            bindings,
            &Resolver,
            digest(revision),
            limits(),
        )
        .unwrap(),
    )
}
fn actor() -> ActorId {
    ActorId::new("reviewer").unwrap()
}
fn stamp(n: usize) -> Stamp {
    Stamp {
        run: RunId::new(1),
        wall: TimestampMs::new(n as i64),
        mono: MonoNs::new(n as u64),
    }
}
fn store() -> InMemoryLogStore {
    InMemoryLogStore::new(LogId::raw(EdgeId::new("clr-test").unwrap()))
}
async fn rows(s: &impl LogReplay) -> Vec<kyubi_core::Envelope> {
    s.replay(SeqId::new(1).unwrap())
        .map(Result::unwrap)
        .collect()
        .await
}
#[test]
fn two_families_roundtrip_and_exact_numeric_digits() {
    for csv in [false, true] {
        let p = profile(csv);
        let mut w = wire(csv, "a", 1);
        if csv {
            w.bytes = b"a,123456789012345678901234567890,1000,good,unit\n".to_vec();
        } else {
            w.bytes = String::from_utf8(w.bytes)
                .unwrap()
                .replace("\"value\":1", "\"value\":123456789012345678901234567890")
                .into_bytes();
        }
        let model = p.decode(&w).unwrap();
        let encoded = p.encode(&model).unwrap();
        assert_eq!(
            serde_json::to_vec(&model).unwrap(),
            serde_json::to_vec(&p.decode(&encoded).unwrap()).unwrap()
        );
        assert_eq!(model.value.get(), "123456789012345678901234567890");
        assert!(p.fidelity().contains("normalize"));
    }
}
#[test]
fn hostile_profiles_and_packs_refused_at_load() {
    let original = include_str!("../../../../config/translation/http.json");
    for text in [
        "{".into(),
        original.replace("\"number\"", "\"execute\""),
        original.replace("[\"reading\",\"value\"]", "[\"reading\",\"0\"]"),
        original.replace("[\"reading\",\"value\"]", "[\"name\"]"),
        original.replace("\"bad\":3", "\"bad\":1"),
        original.replace("\"bad\":3", "\"bad\":3,\"bad\":2"),
        original.replace("\"push\"", "\"{unclosed\""),
        " ".repeat(limits().document_bytes + 1),
    ] {
        assert!(Profile::load(text.as_bytes(), limits()).is_err());
    }
    for text in [
        r#"{"rules":[{"kind":"k","measure":"m","path":"{broken","key":"x"}]}"#,
        r#"{"rules":[{"kind":"k","measure":"m","path":"x","key":"x"},{"kind":"k","measure":"m","path":"y","key":"x"}]}"#,
    ] {
        assert!(Pack::load(text.as_bytes(), &limits()).is_err());
    }
    let p = profile(false);
    let mut w = wire(false, "a", 1);
    w.bytes = vec![b'x'; limits().message_bytes + 1];
    assert!(matches!(p.decode(&w), Err(Error::Budget(_))));
    w.bytes = b"{not json}".to_vec();
    assert!(p.decode(&w).is_err());
}
#[test]
fn file_pin_tampering_is_refused_before_decode() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("shape.json");
    let bytes = include_bytes!("../../../../config/translation/http.json");
    std::fs::write(&path, bytes).unwrap();
    let pin = kyubi_fs::PinnedText {
        path,
        sha256: digest(bytes).to_string(),
        bytes: bytes.len().try_into().unwrap(),
    };
    Profile::pinned(&pin, limits()).unwrap();
    std::fs::write(&pin.path, b"{}").unwrap();
    assert!(matches!(
        Profile::pinned(&pin, limits()),
        Err(Error::Pin(_))
    ));
}
#[test]
fn compile_reuses_resolver_lists_gaps_and_rejects_claims_and_path_collisions() {
    let a = bind("a");
    let mut b = bind("b");
    let table = compile(std::slice::from_ref(&a), &pack(), b"first");
    assert_eq!(
        table
            .inward("works/a")
            .unwrap()
            .meaning
            .kind
            .value()
            .unwrap(),
        "test-kind"
    );
    let mut missing = a.clone();
    missing.confirmed.remove("site");
    let gap = compile(&[missing], &pack(), b"missing");
    assert_eq!(gap.gaps().len(), 1);
    assert!(gap.inward("works/a").is_none());
    let profiles = BTreeMap::from([("test".into(), profile(true))]);
    b.wire_key = a.wire_key.clone();
    assert!(
        Table::compile(
            &profiles,
            &pack(),
            &[a.clone(), b.clone()],
            &Resolver,
            digest(b"x"),
            limits()
        )
        .is_err()
    );
    b.wire_key = "feed/b".into();
    b.fields.insert("name".into(), "a".into());
    assert!(matches!(
        Table::compile(
            &profiles,
            &pack(),
            &[a.clone(), b],
            &Resolver,
            digest(b"x"),
            limits()
        ),
        Err(Error::Collision(_))
    ));
    let no_pack = compile(&[a], &Pack { rules: vec![] }, b"empty");
    assert!(no_pack.inward("a").is_some());
}
#[tokio::test]
async fn swap_under_load_preserves_order_and_last_revision_provenance() {
    let a = bind("a");
    let first = compile(std::slice::from_ref(&a), &pack(), b"first");
    let mut b = a.clone();
    b.channel = channel("renamed");
    let next = compile(&[b], &pack(), b"second");
    let runtime = Arc::new(
        Runtime::start(
            store(),
            first.clone(),
            actor(),
            TimestampMs::new(10),
            "first".into(),
        )
        .await
        .unwrap(),
    );
    let old = runtime.snapshot().await;
    let producer = runtime.clone();
    let start = Instant::now();
    let task = tokio::spawn(async move {
        for n in 0..2000 {
            producer
                .ingest(&wire(true, "a", n), channel("feed/a"), stamp(n))
                .await
                .unwrap();
            tokio::task::yield_now().await;
        }
    });
    tokio::task::yield_now().await;
    runtime
        .swap(
            next.clone(),
            actor(),
            TimestampMs::new(-100),
            "mapping".into(),
        )
        .await
        .unwrap();
    task.await.unwrap();
    assert_eq!(old.digest(), first.digest());
    let runtime = Arc::try_unwrap(runtime).unwrap();
    let store = runtime.into_store();
    let sealed = rows(&store).await;
    let mut active = None;
    let mut count = 0;
    for envelope in &sealed {
        assert_eq!(
            kyubi_core::Envelope::decode(&envelope.to_bytes()).unwrap(),
            *envelope
        );
        match envelope.record() {
            Record::TranslationTableRevision(r) => active = Some(r.digest),
            Record::RawPayload(r) => {
                let model: kyubi_clr::profile::Model =
                    serde_json::from_slice(r.payload.as_bytes()).unwrap();
                assert_eq!(model.value.get(), count.to_string());
                assert_eq!(
                    r.channel.address.as_str(),
                    if active == Some(first.digest()) {
                        "a"
                    } else {
                        "renamed"
                    }
                );
                count += 1;
            }
            _ => panic!("unexpected record"),
        }
    }
    assert_eq!(count, 2000);
    assert_eq!(sealed.len(), 2002);
    eprintln!(
        "swap load: {count} readings, {} seconds",
        start.elapsed().as_secs_f64()
    );
    let recovered = Runtime::resume(store, next).await.unwrap();
    recovered
        .ingest(&wire(true, "a", 2000), channel("feed/a"), stamp(2000))
        .await
        .unwrap();
}
#[tokio::test]
async fn unknown_raw_address_is_sealed_and_counted_without_decoding() {
    let table = compile(&[bind("a")], &pack(), b"first");
    let runtime = Runtime::start(store(), table, actor(), TimestampMs::new(0), "first".into())
        .await
        .unwrap();
    let w = Wire {
        path: "unknown/addr".into(),
        bytes: b"not valid JSON or CSV".to_vec(),
    };
    let sealed = runtime
        .ingest(&w, channel(&w.path), stamp(1))
        .await
        .unwrap();
    assert_eq!(runtime.unmapped().await, 1);
    let Record::RawPayload(r) = sealed[0].record() else {
        panic!("reading")
    };
    assert_eq!(r.channel.address.as_str(), w.path);
    assert_eq!(r.payload.as_bytes(), w.bytes);
}
#[tokio::test]
async fn failed_seal_stops_admission_and_resume_requires_durable_digest() {
    let table = compile(&[bind("a")], &pack(), b"first");
    let runtime = Runtime::start(
        store(),
        table.clone(),
        actor(),
        TimestampMs::new(0),
        "first".into(),
    )
    .await
    .unwrap();
    let mut store = runtime.into_store();
    store.fail_next_append_after(0);
    let runtime = Runtime::resume(store, table.clone()).await.unwrap();
    let next = compile(&[bind("a")], &pack(), b"second");
    assert!(
        runtime
            .swap(next.clone(), actor(), TimestampMs::new(1), "new".into())
            .await
            .is_err()
    );
    assert!(matches!(
        runtime
            .ingest(&wire(true, "a", 1), channel("feed/a"), stamp(1))
            .await,
        Err(Error::Stopped)
    ));
    assert_eq!(runtime.snapshot().await.digest(), table.digest());
    let store = runtime.into_store();
    assert_eq!(rows(&store).await.len(), 1);
    let restored = Runtime::resume(store, table).await.unwrap();
    restored
        .ingest(&wire(true, "a", 1), channel("feed/a"), stamp(1))
        .await
        .unwrap();
    assert!(Runtime::resume(restored.into_store(), next).await.is_err());
}
#[tokio::test]
async fn twenty_thousand_channels_compile_and_swap() {
    let bindings = (0..20000)
        .map(|i| bind(&format!("c{i}")))
        .collect::<Vec<_>>();
    let start = Instant::now();
    let first = compile(&bindings, &pack(), b"first");
    let seconds = start.elapsed().as_secs_f64();
    assert_eq!(first.channels(), 20000);
    let runtime = Runtime::start(store(), first, actor(), TimestampMs::new(0), "first".into())
        .await
        .unwrap();
    let start = Instant::now();
    let next = compile(&bindings, &pack(), b"second");
    runtime
        .swap(next, actor(), TimestampMs::new(1), "new".into())
        .await
        .unwrap();
    eprintln!(
        "compile channels=20000 first_seconds={seconds} compile_and_swap_seconds={}",
        start.elapsed().as_secs_f64()
    );
}
#[tokio::test]
async fn shared_profile_proof_measures_real_file_delivery() {
    use std::io::Write;
    for csv in [false, true] {
        let p = profile(csv);
        let samples = (0..64).map(|n| wire(csv, "a", n)).collect::<Vec<_>>();
        let mut file = tempfile::tempfile().unwrap();
        let profiles = BTreeMap::from([("test".into(), p.clone())]);
        let mut binding = bind("a");
        binding.wire_key = samples[0].path.clone();
        let initial = Arc::new(
            Table::compile(
                &profiles,
                &pack(),
                std::slice::from_ref(&binding),
                &Resolver,
                digest(b"initial"),
                limits(),
            )
            .unwrap(),
        );
        binding.channel = channel("replacement");
        let replacement = Arc::new(
            Table::compile(
                &profiles,
                &pack(),
                &[binding],
                &Resolver,
                digest(b"replacement"),
                limits(),
            )
            .unwrap(),
        );
        let case = kyubi_clr::proof::Case {
            language: p,
            samples,
            initial,
            replacement,
            source: channel("a"),
            hostile_profiles: vec![b"{}".to_vec()],
            hostile_packs: vec![b"{}".to_vec()],
        };
        kyubi_clr::proof::contract(store(), case, |wire| {
            file.write_all(&wire.bytes).unwrap();
            file.sync_all().unwrap();
            Ok(())
        })
        .await
        .unwrap();
    }
}

#[derive(Debug)]
struct GatedStore {
    inner: InMemoryLogStore,
    entered: Arc<tokio::sync::Notify>,
    release: Arc<tokio::sync::Notify>,
    delay: Arc<std::sync::atomic::AtomicBool>,
}
impl LogReplay for GatedStore {
    fn log(&self) -> &LogId {
        self.inner.log()
    }
    fn replay(
        &self,
        from: SeqId,
    ) -> kyubi_core::BoxStream<'_, Result<kyubi_core::Envelope, kyubi_core::LogStoreError>> {
        self.inner.replay(from)
    }
    fn head(&self) -> Option<kyubi_core::ChainHead> {
        self.inner.head()
    }
}
#[async_trait::async_trait]
impl kyubi_core::LogStore for GatedStore {
    async fn append(
        &mut self,
        records: Vec<Record>,
    ) -> Result<Vec<kyubi_core::Envelope>, kyubi_core::LogStoreError> {
        if self.delay.swap(false, std::sync::atomic::Ordering::SeqCst) {
            self.entered.notify_one();
            self.release.notified().await;
        }
        self.inner.append(records).await
    }
}
#[tokio::test]
async fn in_flight_old_reading_finishes_before_revision_and_new_reading() {
    let entered = Arc::new(tokio::sync::Notify::new());
    let release = Arc::new(tokio::sync::Notify::new());
    let delay = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let store = GatedStore {
        inner: store(),
        entered: entered.clone(),
        release: release.clone(),
        delay: delay.clone(),
    };
    let first = compile(&[bind("a")], &pack(), b"first");
    let second = compile(&[bind("a")], &pack(), b"second");
    let runtime = Arc::new(
        Runtime::start(
            store,
            first.clone(),
            actor(),
            TimestampMs::new(0),
            "first".into(),
        )
        .await
        .unwrap(),
    );
    delay.store(true, std::sync::atomic::Ordering::SeqCst);
    let producer = runtime.clone();
    let old = tokio::spawn(async move {
        producer
            .ingest(&wire(true, "a", 0), channel("feed/a"), stamp(0))
            .await
            .unwrap();
    });
    entered.notified().await;
    let swapper = runtime.clone();
    let new = second.clone();
    let swap = tokio::spawn(async move {
        swapper
            .swap(new, actor(), TimestampMs::new(1), "new".into())
            .await
            .unwrap();
    });
    tokio::task::yield_now().await;
    assert!(!swap.is_finished());
    release.notify_one();
    old.await.unwrap();
    swap.await.unwrap();
    runtime
        .ingest(&wire(true, "a", 1), channel("feed/a"), stamp(1))
        .await
        .unwrap();
    let sealed = rows(&Arc::try_unwrap(runtime).unwrap().into_store()).await;
    assert!(
        matches!(sealed[0].record(),Record::TranslationTableRevision(r) if r.digest==first.digest())
    );
    assert!(matches!(sealed[1].record(), Record::RawPayload(_)));
    assert!(
        matches!(sealed[2].record(),Record::TranslationTableRevision(r) if r.digest==second.digest())
    );
    assert!(matches!(sealed[3].record(), Record::RawPayload(_)));
}
#[test]
fn company_paths_encode_and_decode_the_same_confirmed_channel() {
    let table = compile(&[bind("a")], &pack(), b"first");
    let model = profile(true).decode(&wire(true, "a", 7)).unwrap();
    let encoded = table.encode(channel("a").id(), &model).unwrap();
    assert_eq!(encoded.path, "works/a");
    let (channel, again) = table.decode_inward(&encoded).unwrap();
    assert_eq!(channel.address.as_str(), "a");
    assert_eq!(again.value.get(), "7");
}

#[derive(Debug)]
struct Binary;
impl Language for Binary {
    fn digest(&self) -> kyubi_core::Hash32 {
        digest(b"fixture-binary-v1")
    }
    fn capability(&self) -> kyubi_clr::profile::Capability {
        kyubi_clr::profile::Capability::Both
    }
    fn lossless(&self) -> bool {
        true
    }
    fn fidelity(&self) -> &'static str {
        "lossless two-byte signed integer"
    }
    fn decode(&self, wire: &Wire) -> Result<kyubi_clr::profile::Model, Error> {
        let bytes: [u8; 2] = wire
            .bytes
            .as_slice()
            .try_into()
            .map_err(|_| Error::Wire("binary width"))?;
        Ok(kyubi_clr::profile::Model {
            key: wire.path.clone(),
            value: serde_json::value::RawValue::from_string(i16::from_be_bytes(bytes).to_string())?,
            time_ms: None,
            quality: None,
            unit: None,
            status: None,
        })
    }
    fn encode(&self, value: &kyubi_clr::profile::Model) -> Result<Wire, Error> {
        let n = value
            .value
            .get()
            .parse::<i16>()
            .map_err(|_| Error::Wire("binary range"))?;
        Ok(Wire {
            path: value.key.clone(),
            bytes: n.to_be_bytes().to_vec(),
        })
    }
}
#[test]
fn binary_codecs_use_the_same_lossless_port_and_direction_is_explicit() {
    use std::io::Write;
    let mut file = tempfile::tempfile().unwrap();
    let samples = vec![
        Wire {
            path: "a".into(),
            bytes: vec![255, 254],
        },
        Wire {
            path: "b".into(),
            bytes: vec![0, 0],
        },
    ];
    kyubi_clr::proof::check(&Binary, &samples, |wire| {
        file.write_all(&wire.bytes).unwrap();
        file.sync_all().unwrap();
        Ok(())
    })
    .unwrap();
    let original = include_str!("../../../../config/translation/http.json");
    let read = Profile::load(
        original.replace("\"both\"", "\"read\"").as_bytes(),
        limits(),
    )
    .unwrap();
    let w = wire(false, "a", 1);
    let model = read.decode(&w).unwrap();
    assert!(matches!(read.encode(&model), Err(Error::Direction)));
    let write = Profile::load(
        original.replace("\"both\"", "\"write\"").as_bytes(),
        limits(),
    )
    .unwrap();
    assert!(matches!(write.decode(&w), Err(Error::Direction)));
    write.encode(&model).unwrap();
}
#[test]
fn hostile_values_are_data_and_deep_messages_are_bounded() {
    let original = include_str!("../../../../config/translation/http.json");
    let text = Profile::load(
        original.replace("\"number\"", "\"string\"").as_bytes(),
        limits(),
    )
    .unwrap();
    let injection = "'; DROP TABLE readings; $(whoami) <script>";
    let body = serde_json::json!({"name":"a","reading":{"value":injection,"time":1000,"quality":"good","unit":"unit"}});
    let model = text
        .decode(&Wire {
            path: "push/a".into(),
            bytes: serde_json::to_vec(&body).unwrap(),
        })
        .unwrap();
    assert_eq!(
        serde_json::from_str::<String>(model.value.get()).unwrap(),
        injection
    );
    let json = Profile::load(
        original.replace("\"number\"", "\"json\"").as_bytes(),
        limits(),
    )
    .unwrap();
    let nested = format!("{}0{}", "[".repeat(4096), "]".repeat(4096));
    let body = format!(
        r#"{{"name":"a","reading":{{"value":{nested},"time":1000,"quality":"good","unit":"unit"}}}}"#
    );
    assert!(
        json.decode(&Wire {
            path: "push/a".into(),
            bytes: body.into_bytes()
        })
        .is_err()
    );
}

#[tokio::test]
async fn profile_only_and_pack_only_changes_have_new_digests_and_keep_wire_evidence() {
    let binding = bind("a");
    let first = compile(std::slice::from_ref(&binding), &pack(), b"same");
    let csv = include_str!("../../../../config/translation/csv.json").replace(
        "[\"name\",\"value\",\"time\",\"quality\",\"unit\"]",
        "[\"name\",\"time\",\"value\",\"quality\",\"unit\"]",
    );
    let profiles: BTreeMap<String, Arc<dyn Language>> = BTreeMap::from([(
        "test".into(),
        Arc::new(Profile::load(csv.as_bytes(), limits()).unwrap()) as Arc<dyn Language>,
    )]);
    let next = Arc::new(
        Table::compile(
            &profiles,
            &pack(),
            std::slice::from_ref(&binding),
            &Resolver,
            digest(b"same"),
            limits(),
        )
        .unwrap(),
    );
    assert_ne!(first.digest(), next.digest());
    let mut changed = pack();
    changed.rules[0].path = "other/{name}".into();
    let third = Table::compile(
        &profiles,
        &changed,
        &[binding],
        &Resolver,
        digest(b"same"),
        limits(),
    )
    .unwrap();
    assert_ne!(next.digest(), third.digest());
    assert!(third.inward("other/a").is_some());
    let runtime = Runtime::start(store(), first, actor(), TimestampMs::new(0), "first".into())
        .await
        .unwrap();
    let before = wire(true, "a", 7);
    runtime
        .ingest(&before, channel("feed/a"), stamp(0))
        .await
        .unwrap();
    runtime
        .swap(
            next,
            actor(),
            TimestampMs::new(1),
            "profile column order".into(),
        )
        .await
        .unwrap();
    let after = Wire {
        path: "feed/a".into(),
        bytes: b"a,1000,7,good,unit\n".to_vec(),
    };
    let rows = runtime
        .ingest(&after, channel("feed/a"), stamp(1))
        .await
        .unwrap();
    let Record::RawPayload(reading) = rows[0].record() else {
        panic!("reading")
    };
    let model: kyubi_clr::profile::Model =
        serde_json::from_slice(reading.payload.as_bytes()).unwrap();
    assert_eq!(model.value.get(), "7");
    assert_eq!(model.time_ms, Some(1000));
    let value: serde_json::Value = serde_json::from_slice(reading.payload.as_bytes()).unwrap();
    assert_eq!(
        serde_json::from_value::<Vec<u8>>(value["wire_bytes"].clone()).unwrap(),
        after.bytes
    );
}

#[test]
fn unresolved_schema_slots_are_gaps_and_schema_identity_participates_in_digest() {
    struct Missing;
    impl ContextResolver for Missing {
        fn resolve(
            &self,
            _: &BTreeMap<String, String>,
            _: &str,
        ) -> Result<ResolvedContext, ContextError> {
            Err(ContextError {
                field: "required-location".into(),
                reason: "confirmed value missing".into(),
            })
        }
    }
    let profiles = BTreeMap::from([("test".into(), profile(true))]);
    let binding = bind("a");
    let table = Table::compile(
        &profiles,
        &pack(),
        std::slice::from_ref(&binding),
        &Missing,
        digest(b"bundle"),
        limits(),
    )
    .unwrap();
    assert_eq!(table.gaps().len(), 1);
    assert!(table.ingress("feed/a").is_some());
    assert!(table.inward("works/a").is_none());
    let first = compile(
        std::slice::from_ref(&binding),
        &pack(),
        b"mapping-and-schema-v1",
    );
    let second = compile(&[binding], &pack(), b"mapping-and-schema-v2");
    assert_ne!(first.digest(), second.digest());
}

/// A language that trusts its input: it indexes by a length byte it never checks.
#[derive(Debug)]
struct Trusting;
impl Language for Trusting {
    fn digest(&self) -> kyubi_core::Hash32 {
        digest(b"fixture-trusting-v1")
    }
    fn capability(&self) -> kyubi_clr::profile::Capability {
        kyubi_clr::profile::Capability::Both
    }
    fn fidelity(&self) -> &'static str {
        "fixture"
    }
    fn decode(&self, wire: &Wire) -> Result<kyubi_clr::profile::Model, Error> {
        Binary.decode(wire)
    }
    fn decode_all(&self, wire: &Wire) -> Result<Vec<kyubi_clr::profile::Model>, Error> {
        let length = usize::from(*wire.bytes.first().ok_or(Error::Wire("empty"))?);
        // The bug: a length byte read as the truth.
        let _ = wire.bytes[length];
        Ok(vec![])
    }
    fn encode(&self, value: &kyubi_clr::profile::Model) -> Result<Wire, Error> {
        Binary.encode(value)
    }
}

/// A language that answers one record per bit: without bound.
#[derive(Debug)]
struct Unbounded;
impl Language for Unbounded {
    fn digest(&self) -> kyubi_core::Hash32 {
        digest(b"fixture-unbounded-v1")
    }
    fn capability(&self) -> kyubi_clr::profile::Capability {
        kyubi_clr::profile::Capability::Both
    }
    fn fidelity(&self) -> &'static str {
        "fixture"
    }
    fn decode(&self, wire: &Wire) -> Result<kyubi_clr::profile::Model, Error> {
        Binary.decode(wire)
    }
    fn decode_all(&self, wire: &Wire) -> Result<Vec<kyubi_clr::profile::Model>, Error> {
        let one = Binary.decode(&Wire {
            path: "x".into(),
            bytes: vec![0, 1],
        })?;
        Ok(vec![one; wire.bytes.len() * 8 + 2])
    }
    fn encode(&self, value: &kyubi_clr::profile::Model) -> Result<Wire, Error> {
        Binary.encode(value)
    }
}

#[test]
fn the_hostile_pass_finds_a_language_that_trusts_its_input_or_answers_without_bound() {
    let samples = vec![Wire {
        path: "a".into(),
        bytes: vec![1, 0x2A],
    }];
    assert!(matches!(
        kyubi_clr::proof::hostile(&Trusting, &samples),
        Err(Error::Wire("a hostile input made the language panic"))
    ));
    assert!(matches!(
        kyubi_clr::proof::hostile(&Unbounded, &samples),
        Err(Error::Wire(
            "a hostile input decoded into more records than bytes"
        ))
    ));
    // A careful language passes.
    kyubi_clr::proof::hostile(&Binary, &samples).unwrap();
}
