#![allow(clippy::unwrap_used)]
use super::*;

fn shipped() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../context/schema")
}

const LIMIT: NonZeroUsize = NonZeroUsize::new(1 << 20).unwrap();

fn offered() -> Vec<SchemaChoice> {
    choices(&shipped(), &[], &[], None, &BTreeMap::new(), LIMIT, 50).unwrap()
}

#[test]
fn every_pack_is_offered_with_its_own_card_and_the_recommended_one_first() {
    let all = offered();
    assert!(all.len() >= 3, "{all:?}");
    // A naming pack (ISA-5.1) is no structure: its own card's role keeps it out, never its id.
    assert!(all.iter().all(|c| c.title != "ISA-5.1"), "{all:?}");
    assert!(all[0].recommended, "the recommended pack leads");
    assert_eq!(all.iter().filter(|c| c.recommended).count(), 1);
    for c in &all {
        assert!(
            !c.title.is_empty() && !c.line.is_empty() && !c.icon.is_empty(),
            "{} has no card",
            c.id
        );
        assert!(
            !c.machine_types.is_empty(),
            "{} starts with no machine type",
            c.id
        );
    }
}

/// The example name is the pack's own template filled from the pack's own card example.
#[test]
fn the_example_reads_in_the_chosen_schema() {
    let all = offered();
    let isa95 = all.iter().find(|c| c.id == "isa95").unwrap();
    assert_eq!(isa95.example, "Group/site-a/Pumping/Line 1/P-101/speed");
    let isa88 = all.iter().find(|c| c.id == "isa88").unwrap();
    assert_eq!(isa88.example, "Reactor 1/Agitator/speed");
}

/// The preview's sample written straight through the CLR writer of its format (no copy of the
/// body anywhere else), for comparison.
fn encoded_directly() -> String {
    let sample: Sample =
        toml::from_str(include_str!("../../../config/schema-preview.toml")).unwrap();
    let log = kyubi_core::LogId::raw(kyubi_core::EdgeId::new(&sample.edge).unwrap());
    let envelope = kyubi_core::Envelope::seal(
        kyubi_core::SeqId::new(sample.seq).unwrap(),
        log.genesis(),
        kyubi_core::Record::RawPayload(kyubi_core::RawReading {
            channel: kyubi_core::SourceChannel {
                device: kyubi_core::DeviceId::new("preview").unwrap(),
                adapter: "preview".into(),
                address: kyubi_core::ChannelAddress::new("preview").unwrap(),
                encoding: kyubi_core::PayloadEncoding::F64Be,
            },
            payload: kyubi_core::Payload::from(sample.value.to_be_bytes().to_vec()),
            run: kyubi_core::RunId::new(1),
            t_wall: kyubi_core::TimestampMs::new(sample.source_time_ms),
            t_mono: kyubi_core::MonoNs::new(0),
            t_origin: Some(kyubi_core::TimestampMs::new(sample.source_time_ms)),
            source_id: None,
            source_quality: Some(kyubi_core::SourceQuality {
                class: kyubi_core::QualityClass::Good,
                native: None,
            }),
            late: None,
        }),
    );
    let mut writer = kyubi_clr::writer::Writer::shipped(&sample.format).unwrap();
    writer.open(log);
    let batch = writer.bodies(&[envelope]).unwrap();
    String::from_utf8(batch.items[0].1.bytes().to_vec()).unwrap()
}

#[test]
fn the_preview_shows_the_tree_and_the_sample_the_real_encoder_publishes() {
    let offered = offered();
    // The recommended pack (ISA-95) and one other.
    for pack in offered.iter().take(2) {
        let shown = preview(
            &shipped(),
            &[],
            &pack.id,
            None,
            None,
            &BTreeMap::new(),
            LIMIT,
        )
        .unwrap();
        assert_eq!(shown.tree.levels, pack.levels, "{}", pack.id);
        assert_eq!(shown.tree.machine_types, pack.machine_types, "{}", pack.id);
        // The topic: the pack's own example name, below the output's root (the output's setting,
        // never a name of this program's own).
        // The site part is the site id (the same one the message carries), the rest as named.
        let topic: Vec<_> = shown.sample.topic.split('/').collect();
        let example: Vec<_> = pack.example.split('/').collect();
        assert_eq!(topic.len(), example.len(), "{}", pack.id);
        let differing: Vec<_> = topic.iter().zip(&example).filter(|(a, b)| a != b).collect();
        assert!(
            differing.iter().all(|(a, _)| **a == "site-a") && differing.len() <= 1,
            "{} {differing:?}",
            pack.id
        );
        // Nothing of the program's own protocol names reaches the person.
        for shown_text in [&shown.sample.topic, &shown.sample.payload] {
            assert!(
                !shown_text.to_lowercase().contains("kokonoe"),
                "{shown_text}"
            );
        }
        // The payload: exactly what the CLR writer gives for the sample, and valid JSON; the
        // keys read first are keys the message has.
        assert_eq!(shown.sample.payload, encoded_directly(), "{}", pack.id);
        let json: serde_json::Value = serde_json::from_str(&shown.sample.payload).unwrap();
        assert_eq!(json["readable"]["value"], 1482.0, "{}", pack.id);
        assert_eq!(
            json["readable"]["quality"],
            kyubi_core::QualityClass::Good.code(),
            "{}",
            pack.id
        );
        assert_eq!(json["site"], "site-a", "{}", pack.id);
        assert!(!shown.sample.lead.is_empty());
        for key in &shown.sample.lead {
            assert!(json.get(key).is_some(), "{key} in {json}");
        }
    }
}

#[test]
fn a_customised_schema_is_previewed_as_customised_and_an_unknown_pack_is_refused() {
    let pack = &offered()[0];
    let mut levels = pack.levels.clone();
    levels.push("Cell".into());
    let shown = preview(
        &shipped(),
        &[],
        &pack.id,
        Some(&levels),
        None,
        &BTreeMap::new(),
        LIMIT,
    )
    .unwrap();
    assert_eq!(shown.tree.levels, levels);
    assert!(
        shown.sample.topic.ends_with("/Cell"),
        "{}",
        shown.sample.topic
    );
    assert!(
        preview(
            &shipped(),
            &[],
            "no-such-pack",
            None,
            None,
            &BTreeMap::new(),
            LIMIT
        )
        .is_err()
    );
}

#[test]
fn every_shipped_level_is_named_as_people_name_it_never_by_its_identifier() {
    for pack in offered() {
        for level in &pack.levels {
            assert!(
                level.chars().next().is_some_and(char::is_uppercase),
                "{}: level {level:?} reads as an identifier",
                pack.id
            );
        }
    }
}

#[test]
fn the_site_id_is_the_same_in_the_topic_and_the_message_and_measures_come_from_the_pack() {
    let isa95 = offered().into_iter().find(|p| p.id == "isa95").unwrap();
    let shown = preview(
        &shipped(),
        &[],
        "isa95",
        None,
        Some("cork-packaging"),
        &BTreeMap::new(),
        LIMIT,
    )
    .unwrap();
    assert!(
        shown.sample.topic.contains("/cork-packaging/"),
        "{}",
        shown.sample.topic
    );
    let message: serde_json::Value = serde_json::from_str(&shown.sample.payload).unwrap();
    assert!(
        message
            .as_object()
            .unwrap()
            .values()
            .any(|v| v == "cork-packaging"),
        "{message}"
    );
    // No site id configured yet: the sample's own, in both again.
    let unset = preview(
        &shipped(),
        &[],
        "isa95",
        None,
        None,
        &BTreeMap::new(),
        LIMIT,
    )
    .unwrap();
    let message: serde_json::Value = serde_json::from_str(&unset.sample.payload).unwrap();
    let site = message
        .as_object()
        .unwrap()
        .values()
        .filter_map(serde_json::Value::as_str)
        .find(|v| unset.sample.topic.split('/').any(|part| part == *v));
    assert!(site.is_some(), "{} / {message}", unset.sample.topic);
    // Every machine type the pack offers says what it measures.
    for kind in &isa95.machine_types {
        assert!(
            isa95.measures.get(kind).is_some_and(|m| !m.is_empty()),
            "{kind}"
        );
    }
}

/// The "a value is named" line and the published topic are one form: the same site id, the same
/// levels, for every pack offered, with the box's site id and without one.
#[test]
fn the_named_line_and_the_published_topic_agree() {
    for site in [None, Some("cork-packaging")] {
        let cards = choices(&shipped(), &[], &[], site, &BTreeMap::new(), LIMIT, 50).unwrap();
        for card in cards.iter().filter(|c| !c.example.is_empty()) {
            let shown = preview(
                &shipped(),
                &[],
                &card.id,
                None,
                site,
                &BTreeMap::new(),
                LIMIT,
            )
            .unwrap();
            assert_eq!(card.example, shown.sample.topic, "{} {site:?}", card.id);
        }
    }
}

/// ONT-001 is the one source of machine kinds and measures: a pack's card only names them. Every
/// shipped card's machine types and measures are ONT-001 words; anything else is refused here.
#[test]
fn every_card_names_only_ont_001_kinds_and_measures() {
    let dictionary = kyubi_context::dictionary_pack::Dictionary::load(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../context/dictionary"),
        &["ONT-001".into()],
        LIMIT,
    )
    .unwrap();
    let ontology = &dictionary.ontology;
    let mut cards = 0;
    let mut unknown = Vec::new();
    for entry in std::fs::read_dir(shipped()).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_none_or(|x| x != "toml") {
            continue;
        }
        let pack: toml::Value = toml::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        let Some(card) = pack.get("card") else {
            continue;
        };
        cards += 1;
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let types: Vec<&str> = card
            .get("machine_types")
            .and_then(toml::Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(toml::Value::as_str)
            .collect();
        for kind in &types {
            if !ontology.has_class(kind) {
                unknown.push(format!("{name}: machine type {kind}"));
            }
        }
        if let Some(measures) = card.get("measures").and_then(toml::Value::as_table) {
            for (kind, list) in measures {
                if !types.contains(&kind.as_str()) {
                    unknown.push(format!(
                        "{name}: measures for {kind}, not one of its machine types"
                    ));
                }
                for m in list
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(toml::Value::as_str)
                {
                    if !ontology.has_property(m) {
                        unknown.push(format!("{name}: measure {m} of {kind}"));
                    }
                }
            }
        }
    }
    assert!(cards >= 4, "{cards} cards");
    assert!(unknown.is_empty(), "not ONT-001 words: {unknown:#?}");
}
