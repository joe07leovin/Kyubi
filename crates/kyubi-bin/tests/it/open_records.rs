#![expect(
    clippy::unwrap_used,
    reason = "Fixture construction deliberately panics on invalid test data"
)]
//! A log sealed before open records reads back byte for byte, and every record opens, through
//! its owner, to the value it had. Lives above every owner; the core checks the same fixture
//! without opening bodies.

use kyubi_core::{EdgeId, Envelope, LogId, Record, verify};

fn log() -> LogId {
    LogId::raw(EdgeId::new("pbg-salts-edge01").unwrap())
}

fn unhex(text: &str) -> Vec<u8> {
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).unwrap())
        .collect()
}

/// The record as it was printed before open records: opened by its owner when the core keeps
/// it unopened, then shown as the closed list showed it.
fn shown(record: &Record) -> String {
    use kyubi_command_contract::command::CommandAudit;
    if let Some(value) = record.open::<CommandAudit>() {
        return format!("CommandAudit({:?})", value.unwrap());
    }
    use kyubi_context_contract::context_audit::MappingChange;
    if let Some(value) = record.open::<MappingChange>() {
        return format!("MappingChange({:?})", value.unwrap());
    }
    use kyubi_history_contract::GapRecovery;
    if let Some(value) = record.open::<GapRecovery>() {
        return format!("GapRecovery({:?})", value.unwrap());
    }
    format!("{record:?}")
}

#[test]
fn a_log_sealed_before_open_records_reads_back_byte_for_byte() {
    let text = include_str!("../../../kyubi-core/tests/fixtures/log-before-open-records.txt");
    let owners: Vec<_> = kyubi_command_contract::owners()
        .into_iter()
        .chain(kyubi_context_contract::owners())
        .chain(kyubi_history_contract::owners())
        .chain(kyubi_adapter_contract::owners())
        .collect();
    let mut envelopes = Vec::new();
    for line in text.lines() {
        let (hex, debug) = line.split_once('\t').unwrap();
        let bytes = unhex(hex);
        let envelope = Envelope::decode_old(&bytes, &owners).unwrap();
        assert_eq!(
            envelope.to_bytes(),
            bytes,
            "re-encoding changed a stored frame"
        );
        assert_eq!(envelope.stored_size(), bytes.len());
        assert_eq!(
            shown(envelope.record()),
            debug,
            "a record decoded differently"
        );
        assert_eq!(Envelope::kind_of(&bytes).unwrap(), envelope.kind());
        envelopes.push(envelope);
    }
    assert_eq!(envelopes.len(), 240);
    assert!(envelopes.iter().any(|e| e.assigned_site().is_some()));
    verify(&log(), &envelopes).unwrap();
}
