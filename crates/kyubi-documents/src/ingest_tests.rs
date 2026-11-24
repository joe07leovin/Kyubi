//! Preparation preserves the existing document and embedding results without owner locks.
#![allow(clippy::unwrap_used)]
use crate::{
    Documents, Kind, Settings,
    index::{Index, Prepared, passages},
};

#[test]
fn prepared_document_and_index_match_existing_calls_and_capacity_accounting() {
    let mut settings = Settings::shipped().unwrap();
    settings.passages = 2;
    let mut documents = Documents::new(&settings);
    let mut direct = Index::new(&settings).unwrap();
    let mut prepared = Index::new(&settings).unwrap();
    for (name, bytes) in [
        (
            "first.txt",
            &b"P-101 pressure high\nP-102 temperature high\n"[..],
        ),
        ("second.txt", &b"P-103 pressure low\n"[..]),
    ] {
        let original = documents
            .keep(name, Kind::Logbook, bytes, &settings, 1)
            .unwrap();
        let records = Documents::prepare(name, Kind::Logbook, bytes, &settings, 1).unwrap();
        assert_eq!(original, records);
        let version = crate::version(bytes);
        let text = passages(Kind::Logbook, bytes, &settings).unwrap();
        let cpu = Prepared::build(&settings, &version, &text, prepared.room()).unwrap();
        direct.add(&version, &text);
        prepared.add_prepared(cpu).unwrap();
        assert_eq!(direct, prepared);
        assert_eq!(direct.not_kept(), prepared.not_kept());
        for record in records {
            documents.take(record);
        }
    }
    assert!(
        documents
            .keep(
                "first.txt",
                Kind::Logbook,
                b"P-101 pressure high\nP-102 temperature high\n",
                &settings,
                2
            )
            .unwrap()
            .is_empty()
    );
    let mut different = settings.clone();
    different.dims += 1;
    let text = vec![(1, "not publishable".into())];
    let cpu = Prepared::build(&different, "different", &text, 1).unwrap();
    let before = prepared.len();
    assert!(prepared.add_prepared(cpu).is_err());
    assert_eq!(prepared.len(), before);
}

#[test]
fn older_settings_inherit_only_new_ingestion_fields_and_explicit_zero_refuses() {
    let original = Settings::shipped().unwrap();
    let mut text: toml::Table =
        toml::from_str(include_str!("../../../config/documents.toml")).unwrap();
    for key in [
        "name_bytes",
        "scan_entries",
        "scan_bytes",
        "work_items",
        "hint_bytes",
    ] {
        text.remove(key);
    }
    assert_eq!(
        Settings::parse(&toml::to_string(&text).unwrap()).unwrap(),
        original
    );
    for key in [
        "name_bytes",
        "scan_entries",
        "scan_bytes",
        "work_items",
        "hint_bytes",
    ] {
        let mut invalid = text.clone();
        invalid.insert(key.into(), toml::Value::Integer(0));
        assert!(Settings::parse(&toml::to_string(&invalid).unwrap()).is_err());
    }
}
