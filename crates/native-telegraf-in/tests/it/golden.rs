//! What the reader seals for a fixed corpus of line-protocol requests, compared with the
//! golden recorded before its translation moved onto the shared core.
#![allow(clippy::unwrap_used)]
use kyubi_push_source::{Address, Codec};
use native_telegraf_in::{DOCUMENTS, LineProtocol, policy};

fn at(parameters: &str) -> Address {
    Address {
        path: String::new(),
        parameters: parameters
            .split('&')
            .filter(|pair| !pair.is_empty())
            .map(|pair| {
                let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
                (name.to_owned(), value.to_owned())
            })
            .collect(),
    }
}

#[test]
fn requests_seal_what_the_golden_recorded() {
    let settings = DOCUMENTS.declaration().unwrap().initial_draft().unwrap();
    let p = policy().unwrap();
    let mut out = String::new();
    let mut bodies: Vec<(&str, Vec<u8>)> = vec![
        ("", r#"machine\ room,site=west\,wing,a=1 temp\ field=12.5,ok=true,no=F,signed=-9i,unsigned=18446744073709551615u,text="a\"b\\c ü" -1"#.as_bytes().to_vec()),
        ("", b"cpu,host=a usage=0.1,idle=99i 1700000000123456789\r\ncpu usage=1e300 \n\n# comment\n   \ncpu x=-0.0".to_vec()),
        ("", b"cpu x=1i,x=2i\ncpu x=3i\ncpu\ncpu x=\ncpu x=1i trailing junk\ncpu x=1.5.5\ncpu,t x=1\ncpu x=99999999999999999999i\ncpu x=-1u\ncpu x=1i abc\nend\\".to_vec()),
        ("", [b"ok x=1i\n".as_slice(), &[0xff, 0xfe], b"\nok y=2i"].concat()),
        ("", b"m,t=1,t=2 x=1i".to_vec()),
        ("", b"m x=\"'; DROP TABLE readings;--\",y=\"../../etc\" 0".to_vec()),
    ];
    for precision in ["ns", "n", "us", "u", "ms", "s", "m", "h"] {
        bodies.push(("", format!("precision@{precision}").into_bytes()));
    }
    for (_, body) in &mut bodies {
        if let Some(precision) = std::str::from_utf8(body)
            .ok()
            .and_then(|s| s.strip_prefix("precision@"))
        {
            let precision = precision.to_owned();
            *body =
                b"cpu x=1i 1700000000\ncpu y=2i 9223372036854775807\ncpu z=3i -1700000000".to_vec();
            out += &record(
                &settings,
                body,
                &format!("precision={precision}&db=d&rp=r&org=o&bucket=b&consistency=any"),
                &p,
            );
        }
    }
    for (query, body) in &bodies {
        if !body.starts_with(b"cpu x=1i 1700000000\n") {
            out += &record(&settings, body, query, &p);
        }
    }
    for query in [
        "precision=x",
        "precision=s&precision=ms",
        "table=readings",
        "db=a&db=b",
        "x",
    ] {
        out += &record(&settings, b"cpu x=1i", query, &p);
    }
    let mut small = policy().unwrap();
    small.sample_bytes = 600.try_into().unwrap();
    let long = format!("cpu x=\"{}\"\ncpu x=1i", "a".repeat(600));
    out += &record(&settings, long.as_bytes(), "", &small);
    let many = (0..p.samples.get() + 1)
        .map(|i| format!("cpu x={i}i"))
        .collect::<Vec<_>>()
        .join("\n");
    out += &record(&settings, many.as_bytes(), "", &p);
    let mut points = settings.clone();
    for declared in [
        r#"[{"measurement":"cpu","tags":{"host":"a"},"field":"usage"}]"#,
        r#"[{"measurement":"cpu","tags":{},"field":"x"},{"measurement":"cpu","tags":{},"field":"x"}]"#,
        r#"[{"measurement":"","tags":{},"field":"x"}]"#,
        r#"[{"measurement":"m","tags":{"":"v"},"field":"x"}]"#,
        r#"[]"#,
    ] {
        points.values.insert("points".into(), declared.into());
        out += &format!("points {declared} -> {:?}\n", LineProtocol::points(&points));
    }
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/golden.txt");
    kyubi_clr::proof::golden(&path, &out).unwrap();
}

fn record(
    settings: &kyubi_adapter_contract::connection_setup::SetupDraft,
    body: &[u8],
    query: &str,
    p: &kyubi_push_source::Policy,
) -> String {
    let text = String::from_utf8_lossy(body);
    let mut out = format!(
        "request {query:?} bytes={} {:?}\n",
        body.len(),
        text.chars().take(240).collect::<String>()
    );
    match LineProtocol::parse(settings, body, &at(query), p) {
        Err(issue) => out += &format!("  refused {issue:?}\n"),
        Ok(batch) => {
            for r in &batch.readings {
                out += &format!(
                    "  reading at={} point={} time={:?} quality={:?} status={:?} {}\n",
                    r.position,
                    r.point,
                    r.source_time_ms,
                    r.quality,
                    r.status,
                    String::from_utf8_lossy(&r.payload)
                );
            }
            for e in &batch.errors {
                out += &format!("  error {e:?}\n");
            }
        }
    }
    out
}

fn wires() -> Vec<kyubi_clr::profile::Wire> {
    let w = |path: &str, line: &str| kyubi_clr::profile::Wire {
        path: path.into(),
        bytes: line.as_bytes().to_vec(),
    };
    vec![
        w("precision=ns", "cpu,host=a usage=0.25 1700000000123456789"),
        w("precision=ms", "cpu,host=b usage=-0.0 1700000000123"),
        w(
            "db=d&precision=s&rp=r",
            r#"machine\ room,site=west\,wing text="a\"b\\c ü" -1"#,
        ),
        w("bucket=b&org=o", "cpu,host=c usage=18446744073709551615u"),
        w("precision=ns", "cpu,host=a usage=true"),
    ]
}

#[tokio::test]
async fn lines_call_the_shared_translation_contract() {
    use kyubi_clr::{
        profile::Language,
        proof::{Case, contract},
    };
    use std::{io::Write, sync::Arc};
    let limits: kyubi_clr::Limits =
        serde_json::from_str(include_str!("../../../../config/translation/limits.json")).unwrap();
    let language =
        Arc::new(native_telegraf_in::language::LineLanguage::load(policy().unwrap()).unwrap());
    for wire in wires() {
        let model = language.decode(&wire).unwrap();
        assert_eq!(language.encode(&model).unwrap(), wire, "lossless");
    }
    let source = kyubi_core::SourceChannel {
        device: kyubi_core::DeviceId::new("translation-reference").unwrap(),
        adapter: policy().unwrap().namespace,
        address: kyubi_core::ChannelAddress::new(r#"["cpu",{"host":"a"},"usage"]"#).unwrap(),
        encoding: kyubi_core::PayloadEncoding::Json,
    };
    let case = Case::from_profile(language.clone(), wires(), source, limits).unwrap();
    let store = kyubi_core::testing::InMemoryLogStore::new(kyubi_core::LogId::raw(
        kyubi_core::EdgeId::new("translation-reference").unwrap(),
    ));
    let settings = DOCUMENTS.declaration().unwrap().initial_draft().unwrap();
    let p = policy().unwrap();
    let mut file = tempfile::tempfile().unwrap();
    let measured = contract(store, case, |wire| {
        // The reader's step: parse the request, build its sealed values, store them durably.
        let batch = LineProtocol::parse(&settings, &wire.bytes, &at(&wire.path), &p).unwrap();
        for r in batch.readings {
            file.write_all(&r.payload).unwrap();
        }
        file.sync_all().unwrap();
        Ok(())
    })
    .await
    .unwrap();
    let rating: toml::Value = toml::from_str(include_str!(
        "../../../../connectors/native-telegraf-in/rating.toml"
    ))
    .unwrap();
    eprintln!(
        "telegraf translation per message {:?} beside its rated {:?}",
        measured.translation_per_message,
        rating.get("values_per_second")
    );
}

#[test]
fn request_table_is_data_and_hostile_input_is_refused() {
    use kyubi_clr::profile::{Language, Wire};
    use native_telegraf_in::language::LineLanguage;
    let p = policy().unwrap();
    let language = LineLanguage::load(p.clone()).unwrap();
    for (path, line) in [
        ("", ""),
        ("", "cpu x=1i\ncpu y=2i"),
        ("", "cpu x=1i\r"),
        ("", "cpu x=1i,x=2i"),
        ("", "cpu"),
        ("", "# comment"),
        ("table=readings", "cpu x=1i"),
        ("precision=fortnight", "cpu x=1i"),
        ("rp=r&db=d", "cpu x=1i"),
        ("precision=s", "cpu x=1i 9223372036854775807"),
        ("", "cpu x=\"'; DROP TABLE readings;--\",y=2i"),
    ] {
        let wire = Wire {
            path: path.into(),
            bytes: line.as_bytes().to_vec(),
        };
        assert!(language.decode(&wire).is_err(), "{path:?} {line:?}");
    }
    assert!(
        language
            .decode(&Wire {
                path: String::new(),
                bytes: vec![b'c', 0xff, b' ', b'x', b'=', b'1'],
            })
            .is_err()
    );
    // The settings select the decoder module by name; any other name is refused.
    let mut settings = DOCUMENTS.declaration().unwrap().initial_draft().unwrap();
    assert_eq!(settings.values["decoder"], kyubi_clr::influx_line::NAME);
    for other in ["influx_line", "json", "../influx-line"] {
        settings.values.insert("decoder".into(), other.into());
        assert!(LineProtocol::parse(&settings, b"cpu x=1i", &at(""), &p).is_err());
    }
    // Text aimed at SQL or a path is only ever a value: sealed exactly, never run.
    let model = language
        .decode(&Wire {
            path: String::new(),
            bytes: b"cpu x=\"'; DROP TABLE readings;--\"".to_vec(),
        })
        .unwrap();
    assert!(
        model
            .value
            .get()
            .contains(r#""value":"'; DROP TABLE readings;--""#)
    );
    // A forged model (changed value or key) is refused.
    let mut forged = model.clone();
    forged.value = serde_json::value::RawValue::from_string(
        model.value.get().replace(r#""value":"'"#, r#""value":"x'"#),
    )
    .unwrap();
    assert!(language.encode(&forged).is_err());
    let mut forged = model.clone();
    forged.key = "other".into();
    assert!(language.encode(&forged).is_err());
    // Another precision or parameter is one data change; hostile tables are refused.
    let text = include_str!("../../../../connectors/native-telegraf-in/request.toml");
    let more = LineLanguage::new(&format!("{text}d = 86400000000000\n"), p.clone()).unwrap();
    assert!(
        more.decode(&Wire {
            path: "precision=d".into(),
            bytes: b"cpu x=1i 1".to_vec(),
        })
        .is_ok()
    );
    for hostile in [
        text.replace("default = \"ns\"", "default = \"fortnight\""),
        text.replace("ns = 1\n", "ns = 0\n"),
        text.replace("h = 3600000000000", "h = -1"),
        text.replace("\"db\", ", "\"db\", \"db\", "),
        text.replace("\"db\", ", "\"db; DROP\", "),
        text.replace("\"db\", ", "\"\", "),
        text.replace("default = \"ns\"", "default = \"ns\"\nrun = \"rm -rf /\""),
    ] {
        assert!(LineLanguage::new(&hostile, p.clone()).is_err(), "{hostile}");
    }
}
