//! What the reader seals from a canned agent and from its simulator, compared with the
//! golden recorded before its translation moved onto the shared core.
#![allow(clippy::unwrap_used)]
use kyubi_adapter_contract::adapter_source::WireEvent;
use kyubi_plant_source::Driver;
use std::{
    io::{Read, Write},
    net::TcpListener,
};

const ITEMS: [&str; 12] = [
    "temp",
    "invalid",
    "unverifiable",
    "valid",
    "gone",
    "cond",
    "msg",
    "cdata",
    "offset",
    "fine",
    "empty",
    "other",
];

fn streams(instance: u64, first: u64, next: u64, body: &str) -> String {
    format!(
        r#"<MTConnectStreams xmlns="urn:mtconnect.org:MTConnectStreams:2.2"><Header instanceId="{instance}" firstSequence="{first}" nextSequence="{next}"/><Streams><DeviceStream><ComponentStream>{body}</ComponentStream></DeviceStream></Streams></MTConnectStreams>"#
    )
}

/// Every observation shape the reader distinguishes, at sequences from `from`.
fn observations(from: u64) -> String {
    let t = "2026-01-01T00:00:00.123Z";
    [
        format!(r#"<Samples><Temperature dataItemId="temp" sequence="{}" timestamp="{t}">1.250</Temperature>"#, from),
        format!(r#"<Temperature dataItemId="invalid" sequence="{}" timestamp="{t}" quality="INVALID">9</Temperature>"#, from + 1),
        format!(r#"<Temperature dataItemId="unverifiable" sequence="{}" timestamp="{t}" quality="UNVERIFIABLE">8</Temperature>"#, from + 2),
        format!(r#"<Temperature dataItemId="valid" sequence="{}" timestamp="{t}" quality="VALID">UNAVAILABLE</Temperature></Samples>"#, from + 3),
        format!(r#"<Events><Execution dataItemId="gone" sequence="{}" timestamp="{t}">UNAVAILABLE</Execution>"#, from + 4),
        format!(r#"<Message dataItemId="msg" sequence="{}" timestamp="{t}" nativeCode="A&amp;1">x &lt;&gt; &amp;&#x21; "q" 'a'</Message>"#, from + 6),
        format!(r#"<Message dataItemId="cdata" sequence="{}" timestamp="{t}"><![CDATA[<raw> & ]]></Message>"#, from + 7),
        format!(r#"<Program dataItemId="offset" sequence="{}" timestamp="2026-06-30T23:59:59+02:00">O1</Program>"#, from + 8),
        format!(r#"<Program dataItemId="fine" sequence="{}" timestamp="2026-01-01T00:00:00.123456789Z">ünï</Program>"#, from + 9),
        format!(r#"<Program dataItemId="empty" sequence="{}" timestamp="{t}"/></Events>"#, from + 10),
        format!(r#"<Condition><Unavailable dataItemId="cond" sequence="{}" timestamp="{t}" type="TEMPERATURE"/></Condition>"#, from + 5),
        format!(r#"<Samples><Temperature dataItemId="other" sequence="{}" timestamp="{t}">7</Temperature></Samples>"#, from + 11),
    ]
    .concat()
}

/// A canned agent: probe, current, then sample pages in order (continuing, a hole, a new
/// instance, an older position, a malformed page).
fn agent() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}/", listener.local_addr().unwrap());
    let probe = format!(
        r#"<MTConnectDevices xmlns="urn:mtconnect.org:MTConnectDevices:2.2"><Header instanceId="7"/><Devices><Device id="dev"><DataItems>{}</DataItems></Device></Devices></MTConnectDevices>"#,
        ITEMS
            .iter()
            .map(|i| format!(r#"<DataItem id="{i}" type="X" category="SAMPLE"/>"#))
            .collect::<String>()
    );
    let current = streams(7, 1, 13, &observations(1));
    let samples = [
        streams(7, 1, 25, &observations(13)),
        streams(7, 30, 42, &observations(30)),
        streams(8, 1, 13, &observations(1)),
        streams(8, 1, 13, ""),
        "<MTConnectStreams/>".to_owned(),
    ];
    std::thread::spawn(move || {
        let mut page = 0;
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut request = Vec::new();
            let mut buf = [0; 4096];
            while !request.windows(4).any(|w| w == b"\r\n\r\n") {
                let n = stream.read(&mut buf).unwrap();
                if n == 0 {
                    break;
                }
                request.extend(&buf[..n]);
            }
            let line = String::from_utf8_lossy(&request)
                .lines()
                .next()
                .unwrap_or("")
                .to_owned();
            let body = if line.contains("/probe") {
                probe.clone()
            } else if line.contains("/current") {
                current.clone()
            } else {
                page += 1;
                samples.get(page - 1).cloned().unwrap_or_default()
            };
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Type: application/xml\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
        }
    });
    address
}

fn settings(
    endpoint: &str,
    points: &[&str],
) -> kyubi_adapter_contract::connection_setup::SetupDraft {
    let mut s = native_mtconnect::DOCUMENTS
        .declaration()
        .unwrap()
        .initial_draft()
        .unwrap();
    s.values.insert("endpoint".into(), endpoint.into());
    s.values
        .insert("points".into(), serde_json::to_string(points).unwrap());
    s
}

fn record(
    out: &mut String,
    events: Result<Vec<WireEvent>, kyubi_adapter_contract::adapter_source::SourceFailure>,
) {
    match events {
        Err(e) => *out += &format!("poll failed {e:?}\n"),
        Ok(events) => {
            for event in events {
                let WireEvent::Reading { selected, sample } = event else {
                    *out += &format!("{event:?}\n");
                    continue;
                };
                assert_eq!(selected, sample.channel);
                *out += &format!(
                    "{} {} {:?} time={:?} quality={:?} status={:?} {}\n",
                    sample.channel.protocol.namespace,
                    sample.channel.address,
                    sample.channel.encoding,
                    sample.source_time_ms,
                    sample.quality,
                    sample.status,
                    String::from_utf8(sample.payload).unwrap()
                );
            }
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn agent_runs_seal_what_the_golden_recorded() {
    let mut out = String::new();
    let endpoint = agent();
    let s = settings(&endpoint, &ITEMS[..11]);
    let channels = native_mtconnect::Peer::channels(&s).unwrap();
    let (mut peer, versions) = native_mtconnect::Peer::open(&s, &Default::default())
        .await
        .unwrap();
    out += &format!("canned {versions:?}\n");
    for _ in 0..7 {
        out += "poll\n";
        record(&mut out, peer.poll(&channels).await);
    }
    for ch in peer.browse(&s).await.unwrap() {
        out += &format!("browse {} {}\n", ch.address, ch.encoding);
    }
    let missing = settings(&agent(), &["temp", "absent"]);
    out += &format!(
        "undeclared point {:?}\n",
        native_mtconnect::Peer::open(&missing, &Default::default())
            .await
            .err()
    );
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let simulator = kyubi_source_process::conformance::Simulator::start(
        &root.join("connectors/native-mtconnect/smoke.toml"),
        "native-mtconnect",
    );
    let mut s = settings("", &["temp"]);
    s.values.extend(simulator.settings());
    let channels = native_mtconnect::Peer::channels(&s).unwrap();
    let (mut peer, versions) = native_mtconnect::Peer::open(&s, &Default::default())
        .await
        .unwrap();
    out += &format!("simulator {versions:?}\n");
    for _ in 0..4 {
        out += "poll\n";
        record(&mut out, peer.poll(&channels).await);
    }
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/golden.txt");
    kyubi_clr::proof::golden(&path, &out).unwrap();
}

fn wires() -> Vec<kyubi_clr::profile::Wire> {
    let w = |path: &str, xml: &str| kyubi_clr::profile::Wire {
        path: path.into(),
        bytes: xml.as_bytes().to_vec(),
    };
    let t = r#"sequence="9" timestamp="2026-01-01T00:00:00.123Z""#;
    vec![
        w(
            "temp",
            &format!(r#"<Temperature dataItemId="temp" {t}>1.250</Temperature>"#),
        ),
        w(
            "temp",
            &format!(r#"<Temperature dataItemId="temp" {t} quality="INVALID">9</Temperature>"#),
        ),
        w(
            "temp",
            &format!(
                r#"<Temperature dataItemId="temp" {t} quality="UNVERIFIABLE">8</Temperature>"#
            ),
        ),
        w(
            "msg",
            &format!(
                r#"<Message dataItemId="msg" {t} nativeCode="A&amp;1">x &lt;&gt; &amp; "q" 'a' ünï</Message>"#
            ),
        ),
        w(
            "cond",
            &format!(r#"<Unavailable dataItemId="cond" {t} type="TEMPERATURE"></Unavailable>"#),
        ),
    ]
}

#[tokio::test]
async fn observations_call_the_shared_translation_contract() {
    use kyubi_clr::{
        profile::Language,
        proof::{Case, contract},
    };
    use std::{io::Write, sync::Arc};
    let limits: kyubi_clr::Limits =
        serde_json::from_str(include_str!("../../../../config/translation/limits.json")).unwrap();
    let language = Arc::new(native_mtconnect::language::ObservationLanguage::load().unwrap());
    for wire in wires() {
        let model = language.decode(&wire).unwrap();
        let again = language.decode(&language.encode(&model).unwrap()).unwrap();
        assert_eq!(model.value.get(), again.value.get(), "semantic round trip");
    }
    let source = kyubi_core::SourceChannel {
        device: kyubi_core::DeviceId::new("translation-reference").unwrap(),
        adapter: native_mtconnect::policy().unwrap().namespace,
        address: kyubi_core::ChannelAddress::new("temp").unwrap(),
        encoding: kyubi_core::PayloadEncoding::Json,
    };
    let case = Case::from_profile(language.clone(), wires(), source, limits).unwrap();
    let store = kyubi_core::testing::InMemoryLogStore::new(kyubi_core::LogId::raw(
        kyubi_core::EdgeId::new("translation-reference").unwrap(),
    ));
    let mut file = tempfile::tempfile().unwrap();
    let measured = contract(store, case, |wire| {
        // The reader's step: read the observation, build the sealed value, store it durably.
        file.write_all(language.decode(wire)?.value.get().as_bytes())
            .unwrap();
        file.sync_all().unwrap();
        Ok(())
    })
    .await
    .unwrap();
    let rating: toml::Value = toml::from_str(include_str!(
        "../../../../connectors/native-mtconnect/rating.toml"
    ))
    .unwrap();
    eprintln!(
        "mtconnect translation per message {:?} beside its rated {} values/s",
        measured.translation_per_message, rating["values_per_second"]
    );
}

#[test]
fn quality_is_data_and_hostile_observations_are_refused() {
    use kyubi_clr::{
        labels::LabelQuality,
        profile::{Language, Wire},
    };
    let language = native_mtconnect::language::ObservationLanguage::load().unwrap();
    let t = r#"sequence="1" timestamp="2026-01-01T00:00:00Z""#;
    for (path, xml) in [
        ("temp", String::new()),
        (
            "temp",
            format!(r#"<Temperature dataItemId="other" {t}>1</Temperature>"#),
        ),
        (
            "temp",
            format!(
                r#"<Temperature dataItemId="temp" {t}>1</Temperature><Temperature dataItemId="temp" {t}>2</Temperature>"#
            ),
        ),
        (
            "temp",
            format!(r#"<Temperature dataItemId="temp" {t}><b>1</b></Temperature>"#),
        ),
        (
            "temp",
            format!(
                r#"<Temperature dataItemId="temp" {t}>1</Temperature></MTConnectStreams><MTConnectStreams>"#
            ),
        ),
        (
            "temp",
            r#"<Temperature dataItemId="temp" sequence="1" timestamp="yesterday">1</Temperature>"#
                .to_owned(),
        ),
        (
            "temp",
            format!(r#"<Temperature dataItemId="temp" {t}>&xxe;</Temperature>"#),
        ),
        (
            "temp",
            format!(
                r#"<!DOCTYPE x [<!ENTITY e SYSTEM "file:///etc/passwd">]><Temperature dataItemId="temp" {t}>&e;</Temperature>"#
            ),
        ),
        ("temp", format!(r#"<Temperature dataItemId="temp" {t}>1"#)),
        ("temp", "x".repeat(70_000)),
    ] {
        assert!(
            language
                .decode(&Wire {
                    path: path.into(),
                    bytes: xml.clone().into_bytes()
                })
                .is_err(),
            "{xml:.200}"
        );
    }
    // Text aimed at SQL or a query language is only ever a value: sealed exactly, never run.
    let model = language
        .decode(&Wire {
            path: "temp".into(),
            bytes: format!(
                r#"<Temperature dataItemId="temp" {t}>'; DROP TABLE readings;--</Temperature>"#
            )
            .into_bytes(),
        })
        .unwrap();
    assert!(
        model
            .value
            .get()
            .contains(r#""value":"'; DROP TABLE readings;--""#)
    );
    // A forged model (changed quality, or names that are not XML names) is refused.
    let mut forged = model.clone();
    forged.quality = Some(1);
    forged.value = serde_json::value::RawValue::from_string(
        model
            .value
            .get()
            .replace("\"Temperature\"", "\"Temperature onload=x\""),
    )
    .unwrap();
    assert!(language.encode(&forged).is_err());
    let mut forged = model.clone();
    forged.quality = Some(3);
    assert!(language.encode(&forged).is_err());
    // Another quality word is one data change; hostile tables are refused before connect.
    let p = native_mtconnect::policy().unwrap();
    let text = include_str!("../../../../connectors/native-mtconnect/quality.toml");
    let load =
        |t: &str| LabelQuality::new(toml::from_str(t).unwrap(), &kyubi_plant_source::limits(&p));
    let more = load(&text.replace("\"UNVERIFIABLE\"", "\"SUSPECT\"")).unwrap();
    assert_eq!(more.quality(|f| (f == "@quality").then_some("SUSPECT")), 2);
    for hostile in [
        text.replace("quality = 3 }", "quality = 9 }"),
        text.replace("otherwise = 1", "otherwise = 0"),
        text.replace("equals = \"INVALID\"", "equals = \"\""),
        text.replace("field = \"value\"", "field = \"\""),
        text.replace("equals = \"INVALID\"", "equals = \"INVALID\\n\""),
    ] {
        assert!(load(&hostile).is_err(), "{hostile}");
    }
    assert!(
        toml::from_str::<LabelQuality>(
            &text.replace("otherwise = 1", "otherwise = 1\nrun = \"rm -rf /\"")
        )
        .is_err()
    );
}
