//! What the reader seals from its simulator, compared with the golden recorded before its
//! translation moved onto the shared core.
#![allow(clippy::unwrap_used)]
use kyubi_adapter_contract::adapter_source::WireEvent;
use kyubi_plant_source::Driver;

#[tokio::test(flavor = "multi_thread")]
async fn simulator_runs_seal_what_the_golden_recorded() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut out = String::new();
    for service in ["single", "multiple"] {
        let simulator = kyubi_source_process::conformance::Simulator::start(
            &root.join("connectors/native-bacnet/smoke.toml"),
            "native-bacnet",
        );
        let mut settings = native_bacnet::DOCUMENTS
            .declaration()
            .unwrap()
            .initial_draft()
            .unwrap();
        settings.values.extend(simulator.settings());
        settings.values.insert("service".into(), service.into());
        settings
            .values
            .insert("points".into(), r#"["0:1:85","3:1:85","0:1:111"]"#.into());
        let channels = native_bacnet::Peer::channels(&settings).unwrap();
        let (mut peer, versions) = native_bacnet::Peer::open(&settings, &Default::default())
            .await
            .unwrap();
        out += &format!("{service} {versions:?}\n");
        for _ in 0..4 {
            for event in peer.poll(&channels).await.unwrap() {
                let WireEvent::Reading { selected, sample } = event else {
                    out += &format!("{event:?}\n");
                    continue;
                };
                out += &format!(
                    "{} {} {} time={:?} quality={:?} status={:?} {}\n",
                    selected.address,
                    sample.channel.address,
                    sample.channel.encoding,
                    sample.source_time_ms,
                    sample.quality,
                    sample.status,
                    String::from_utf8(sample.payload).unwrap()
                );
            }
        }
        for ch in peer.browse(&settings).await.unwrap() {
            out += &format!("browse {} {}\n", ch.address, ch.encoding);
        }
    }
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/golden.txt");
    kyubi_clr::proof::golden(&path, &out).unwrap();
}

fn wires() -> Vec<kyubi_clr::profile::Wire> {
    let w = |path: &str, hex: &str| kyubi_clr::profile::Wire {
        path: path.into(),
        bytes: kyubi_fs::hex::decode_lower(hex).unwrap(),
    };
    vec![
        w("0:1:85", "3e443fc000003f4e8204004f"),
        w("0:1:85", "3e44412800003f4e8204204f"),
        w("0:1:85", "3e447fc000003f4e8204404f"),
        w("3:1:85", "3e91013f4e8204104f"),
        w("3:1:85", "3e113f"),
        w("0:1:111", "3e8204003f"),
        w("5:2:85", "3e21ff3f"),
        w("5:2:85", "3e3180003f"),
        w("8:123:77", "3e7507006162636465663f"),
    ]
}

#[tokio::test]
async fn property_values_call_the_shared_translation_contract() {
    use kyubi_clr::{
        profile::Language,
        proof::{Case, contract},
    };
    use std::{io::Write, sync::Arc};
    let limits: kyubi_clr::Limits =
        serde_json::from_str(include_str!("../../../../config/translation/limits.json")).unwrap();
    let language = Arc::new(native_bacnet::language::PropertyLanguage::load().unwrap());
    for wire in wires() {
        let model = language.decode(&wire).unwrap();
        assert_eq!(
            language.encode(&model).unwrap(),
            wire,
            "shortest-form input is exact"
        );
    }
    let source = kyubi_core::SourceChannel {
        device: kyubi_core::DeviceId::new("translation-reference").unwrap(),
        adapter: native_bacnet::policy().unwrap().namespace,
        address: kyubi_core::ChannelAddress::new("0:1:85").unwrap(),
        encoding: kyubi_core::PayloadEncoding::Json,
    };
    let case = Case::from_profile(language.clone(), wires(), source, limits).unwrap();
    let store = kyubi_core::testing::InMemoryLogStore::new(kyubi_core::LogId::raw(
        kyubi_core::EdgeId::new("translation-reference").unwrap(),
    ));
    let mut file = tempfile::tempfile().unwrap();
    let measured = contract(store, case, |wire| {
        // The reader's step: build the sealed value and store it durably.
        file.write_all(language.decode(wire)?.value.get().as_bytes())
            .unwrap();
        file.sync_all().unwrap();
        Ok(())
    })
    .await
    .unwrap();
    let rating: toml::Value = toml::from_str(include_str!(
        "../../../../connectors/native-bacnet/rating.toml"
    ))
    .unwrap();
    eprintln!(
        "bacnet translation per message {:?} beside its rated {} values/s",
        measured.translation_per_message, rating["values_per_second"]
    );
}

#[test]
fn flag_quality_is_data_and_hostile_values_are_refused() {
    use kyubi_clr::profile::{Language, Wire};
    let language = native_bacnet::language::PropertyLanguage::load().unwrap();
    let quality = |hex: &str| {
        language
            .decode(&Wire {
                path: "0:1:85".into(),
                bytes: kyubi_fs::hex::decode_lower(hex).unwrap(),
            })
            .map(|m| m.quality)
    };
    assert_eq!(quality("3e443fc000003f4e8204004f").unwrap(), Some(1));
    assert_eq!(quality("3e443fc000003f4e8204204f").unwrap(), Some(2));
    assert_eq!(quality("3e443fc000003f4e8204104f").unwrap(), Some(3));
    assert_eq!(quality("3e443fc000003f").unwrap(), None);
    for (path, hex) in [
        ("0:1:85", ""),
        ("0:1:85", "3e44"),
        ("0:1:85", "3e443fc000003f00"),
        ("0:1:85", "3e443fc000003f4e8203004f"),
        ("0:1:85", "3e0f3f"),
        ("0:1:85", "3e45ff3f"),
        ("0:1:85;drop", "3e443fc000003f"),
        ("../0:1:85", "3e443fc000003f"),
        ("0:01:85", "3e443fc000003f"),
    ] {
        let wire = Wire {
            path: path.into(),
            bytes: kyubi_fs::hex::decode_lower(hex).unwrap(),
        };
        assert!(language.decode(&wire).is_err(), "{path} {hex}");
    }
    let p = native_bacnet::policy().unwrap();
    let text = include_str!("../../../../connectors/native-bacnet/flags.toml");
    let flags = |t: &str| {
        kyubi_clr::flags::FlagQuality::new(
            toml::from_str(t).unwrap(),
            &kyubi_plant_source::limits(&p),
        )
    };
    assert!(flags(text).is_ok());
    assert!(flags(&text.replace("otherwise = 1", "otherwise = 0")).is_err());
}
