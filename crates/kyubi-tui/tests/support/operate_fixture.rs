#![allow(clippy::unwrap_used)]
use kyubi_adapter_contract::operations::*;
use kyubi_core::*;
use std::time::Duration;
pub fn snapshot() -> Snapshot {
    let at = TimestampMs::new(60_000);
    Snapshot {
        storage: None,
        version: 1,
        instance: SeqId::FIRST,
        at,
        phase: Phase::Running,
        sealed_values: 1200,
        sealed_payload_bytes: 9600,
        sealed_gaps: 2,
        values_rate: Some(Rate {
            per_second: 24.0,
            window: Duration::from_secs(1),
        }),
        payload_rate: Some(Rate {
            per_second: 192.0,
            window: Duration::from_secs(1),
        }),
        append: Some(Duration::from_micros(1200)),
        worst_append: Some(Duration::from_millis(8)),
        append_failures: 0,
        raw_head: Some(SeqId::new(1250).unwrap()),
        sources: vec![
            SourceStatus {
                diagnostic: None,
                next_try: None,
                sealed_through: None,
                peer_versions: Vec::new(),
                down_since: None,
                device: DeviceId::new("batch-plc").unwrap(),
                epoch: Some(RunId::new(1)),
                link: Some(LinkSample {
                    state: LinkState::Up,
                    at,
                }),
                received_values: 1100,
                payload_bytes: 8800,
                last_received: Some(at),
            },
            SourceStatus {
                diagnostic: None,
                next_try: None,
                sealed_through: None,
                peer_versions: Vec::new(),
                down_since: None,
                device: DeviceId::new("idle-plc").unwrap(),
                epoch: Some(RunId::new(2)),
                link: Some(LinkSample {
                    state: LinkState::Up,
                    at,
                }),
                received_values: 1,
                payload_bytes: 8,
                last_received: Some(TimestampMs::new(1000)),
            },
            SourceStatus {
                diagnostic: None,
                next_try: None,
                sealed_through: None,
                peer_versions: Vec::new(),
                down_since: None,
                device: DeviceId::new("offline-plc").unwrap(),
                epoch: Some(RunId::new(3)),
                link: Some(LinkSample {
                    state: LinkState::Down,
                    at,
                }),
                received_values: 99,
                payload_bytes: 792,
                last_received: None,
            },
        ],
        faces: vec![
            FaceStatus {
                peer_versions: Vec::new(),
                name: "json".into(),
                broker: Some("fixture-destination".into()),
                link: Some(LinkSample {
                    state: LinkState::Up,
                    at,
                }),
                acknowledged: Some(SeqId::new(1248).unwrap()),
                backlog_records: Some(2),
                puback: Some(Duration::from_micros(4000)),
                puback_at: Some(at),
                diagnostic: None,
                state: None,
                next_try: None,
                sizes: None,
                unchecked: Vec::new(),
            },
            FaceStatus {
                peer_versions: Vec::new(),
                name: "secondary".into(),
                broker: None,
                link: Some(LinkSample {
                    state: LinkState::Connecting,
                    at,
                }),
                acknowledged: None,
                backlog_records: None,
                puback: None,
                puback_at: None,
                diagnostic: Some("position unavailable".into()),
                state: None,
                next_try: None,
                sizes: None,
                unchecked: Vec::new(),
            },
        ],
        decision: Some(DecisionStatus {
            record: RecordRef {
                log: LogId::raw(EdgeId::new("batch-demo").unwrap()),
                seq: SeqId::new(1200).unwrap(),
            },
            active: Some(Hash32::from_bytes([1; 32])),
            candidate: Hash32::from_bytes([1; 32]),
            outcome: kyubi_adapter_contract::runtime_config::ActivationOutcome::Activated,
            reason: "workers ready; runtime selected".into(),
            imported: None,
        }),
    }
}
