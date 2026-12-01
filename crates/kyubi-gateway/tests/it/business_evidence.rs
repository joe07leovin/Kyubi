//! Business provenance resolution on a disposable native WAL.
#![allow(clippy::unwrap_used)]
use kyubi_business::business_action::BusinessTarget;
use kyubi_core::testing::{RecordingAlarms, sample_records};
use kyubi_core::{EdgeId, Envelope, Hash32, LogId, LogStore, Record, RecordRef, SeqId};
use kyubi_gateway::business_evidence::BusinessEvidenceReader;
use kyubi_wal::{LogMode, Sealing, WalConfig, WalReader, WalWriter};
use std::sync::Arc;
fn observation() -> kyubi_business::business::BusinessObservation {
    let fixture = include_str!("../../../kyubi-business/tests/fixtures/business-v1.txt");
    let hex = fixture
        .lines()
        .find_map(|line| line.strip_prefix("business_stored1 "))
        .unwrap();
    let bytes = hex
        .as_bytes()
        .as_chunks::<2>()
        .0
        .iter()
        .map(|p| u8::from_str_radix(std::str::from_utf8(p).unwrap(), 16).unwrap())
        .collect::<Vec<_>>();
    let envelope = Envelope::decode(&bytes).unwrap();
    let Some(Ok(value)) = envelope.open::<kyubi_business::business::BusinessObservation>() else {
        panic!("fixture is not business");
    };
    value.clone()
}
fn target() -> BusinessTarget {
    let identity = observation().identity;
    BusinessTarget {
        scope: identity.scope,
        instance: identity.instance,
        entity_kind: identity.entity_kind,
        external_id: identity.external_id,
    }
}
#[tokio::test]
async fn exact_durable_source_is_required_instead_of_a_caller_supplied_payload() {
    let temp = tempfile::tempdir().unwrap();
    let log = LogId::raw(EdgeId::new("business-test").unwrap());
    let config = || {
        WalConfig::builder(
            temp.path(),
            log.clone(),
            LogMode::Sealing,
            Arc::new(RecordingAlarms::new()),
        )
        .plaintext("test fixture")
        .build()
        .unwrap()
    };
    let mut writer = WalWriter::<Sealing>::open(config()).await.unwrap();
    writer
        .append(vec![
            Record::of(&observation()).unwrap(),
            sample_records(1..2).remove(0),
        ])
        .await
        .unwrap();
    writer.close().await.unwrap();
    let reader = WalReader::open_detached(config()).unwrap();
    let resolver =
        BusinessEvidenceReader::new(reader.clone(), target(), Hash32::from_bytes([0; 32])).unwrap();
    let reference = RecordRef {
        log: log.clone(),
        seq: SeqId::FIRST,
    };
    let resolved = resolver.resolve(&reference).unwrap();
    assert_eq!(resolved.observation, observation());
    assert_eq!(resolved.record, reference);
    for sequence in [2, 3] {
        assert!(
            resolver
                .resolve(&RecordRef {
                    log: log.clone(),
                    seq: SeqId::new(sequence).unwrap()
                })
                .is_err()
        );
    }
    assert!(
        resolver
            .resolve(&RecordRef {
                log: LogId::raw(EdgeId::new("other").unwrap()),
                seq: SeqId::FIRST
            })
            .is_err()
    );
    let mut foreign = target();
    foreign.external_id =
        kyubi_adapter_contract::submission::IdentityPart::new("other-order").unwrap();
    assert!(
        BusinessEvidenceReader::new(reader.clone(), foreign, Hash32::from_bytes([0; 32]))
            .unwrap()
            .resolve(&reference)
            .is_err()
    );
    assert!(
        BusinessEvidenceReader::new(reader, target(), Hash32::from_bytes([9; 32]))
            .unwrap()
            .resolve(&reference)
            .is_err()
    );
}
#[tokio::test]
async fn damage_after_open_is_not_accepted_as_normal_source_evidence() {
    let temp = tempfile::tempdir().unwrap();
    let log = LogId::raw(EdgeId::new("business-test").unwrap());
    let config = || {
        WalConfig::builder(
            temp.path(),
            log.clone(),
            LogMode::Sealing,
            Arc::new(RecordingAlarms::new()),
        )
        .plaintext("test fixture")
        .build()
        .unwrap()
    };
    let mut writer = WalWriter::<Sealing>::open(config()).await.unwrap();
    writer
        .append(vec![Record::of(&observation()).unwrap()])
        .await
        .unwrap();
    writer.close().await.unwrap();
    let reader = WalReader::open_detached(config()).unwrap();
    let resolver =
        BusinessEvidenceReader::new(reader, target(), Hash32::from_bytes([0; 32])).unwrap();
    let path = temp
        .path()
        .join(kyubi_wal::names::segment_file_name(SeqId::FIRST));
    let mut bytes = std::fs::read(&path).unwrap();
    *bytes.last_mut().unwrap() ^= 0x80;
    std::fs::write(&path, bytes).unwrap();
    assert!(
        resolver
            .resolve(&RecordRef {
                log,
                seq: SeqId::FIRST
            })
            .is_err()
    );
}
