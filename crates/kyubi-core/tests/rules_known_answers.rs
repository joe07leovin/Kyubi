//! Independent Python big-endian known answers for every frozen record.
#![expect(
    clippy::expect_used,
    reason = "known-answer fixtures fail with a named cause"
)]
use kyubi_core::{Chain, EdgeId, Envelope, Hash32, LogId, RecordRef, SeqId, rules as r};
fn h() -> Hash32 {
    Hash32::from_bytes([7; 32])
}
fn reference() -> RecordRef {
    RecordRef {
        log: LogId::raw(EdgeId::new("box").expect("fixture edge")),
        seq: SeqId::new(2).expect("fixture seq"),
    }
}
fn verify(record: r::RulesRecord, hex: &str) {
    let expected: Vec<u8> = hex
        .trim()
        .as_bytes()
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| {
            u8::from_str_radix(std::str::from_utf8(pair).expect("hex ASCII"), 16).expect("hex byte")
        })
        .collect();
    if let r::RulesRecord::RuleResult(result) = &record {
        let mut revised = result.clone();
        revised.revision += 1;
        revised.supersedes = Some(h());
        assert_eq!(revised.result_key, result.result_key);
        assert_eq!(revised.revision, result.revision + 1);
        r::RulesRecord::RuleResult(revised)
            .validate()
            .expect("superseding metadata");
    }
    if let r::RulesRecord::ActionRequest(action) = &record {
        let mut malformed = action.clone();
        malformed.parameters = r::Bytes(b"not JSON".to_vec());
        let cause = r::RulesRecord::ActionRequest(malformed)
            .validate()
            .expect_err("malformed JSON");
        assert!(std::error::Error::source(&cause).is_some());
        let mut oversized = action.clone();
        oversized.parameters = r::Bytes(vec![b' '; r::MAX_PARAMETERS_BYTES + 1]);
        assert!(r::RulesRecord::ActionRequest(oversized).validate().is_err());
    }
    let mut chain = Chain::new(LogId {
        edge: reference().log.edge,
        kind: record.log_kind(),
    });
    let envelope = chain
        .append(record.into_record().expect("valid fixture"))
        .expect("correct log");
    let bytes = envelope.to_bytes();
    assert_eq!(&bytes[40..bytes.len() - 32], expected);
    assert_eq!(Envelope::decode(&bytes).expect("round trip"), envelope);
    for end in 0..bytes.len() {
        assert!(Envelope::decode(&bytes[..end]).is_err());
    }
}
#[test]
fn tick_known_answer() {
    verify(
        r::RulesRecord::Tick(r::Tick {
            event_time: -2,
            positions: vec![r::Position {
                log: reference().log,
                seq: 0,
            }],
        }),
        include_str!("../../../fixtures/rules/Tick.hex"),
    );
}
#[test]
fn ruleresult_known_answer() {
    verify(
        r::RulesRecord::RuleResult(r::RuleResult {
            site: r::SiteId::new("site").expect("fixture site"),
            rule_id: r::RuleId::new("rule").expect("fixture rule"),
            rule_def: h(),
            binding_def: h(),
            instance: r::InstanceKey::Thing("*".into()),
            window: r::WindowKey::Span(-2, 3),
            event_time: -2,
            result_key: h(),
            revision: 2,
            final_result: true,
            truth: r::ResultTruth::Unknown,
            value: r::Value::Integer(9007199254740993, "1".into()),
            complete: true,
            quality: r::Quality::Uncertain,
            as_of: vec![r::AsOf {
                name: "context".into(),
                reference: reference(),
            }],
            inputs: vec![r::InputLineage {
                name: "input".into(),
                log: reference().log,
                first_seq: 1,
                last_seq: 2,
                count: 2,
                time_source: r::TimeSource::Mixed,
                digest: h(),
            }],
            decided: vec![r::Decision {
                name: "condition".into(),
                truth: r::Truth::Unknown,
            }],
            supersedes: Some(h()),
        }),
        include_str!("../../../fixtures/rules/RuleResult.hex"),
    );
}
#[test]
fn ruleskip_known_answer() {
    verify(
        r::RulesRecord::RuleSkip(r::RuleSkip {
            site: r::SiteId::new("site").expect("fixture site"),
            rule_id: r::RuleId::new("rule").expect("fixture rule"),
            rule_def: h(),
            instance: r::InstanceKey::Thing("*".into()),
            window: r::WindowKey::Span(-2, 3),
            reading: reference(),
            reason: r::SkipReason::OutsideBinding,
        }),
        include_str!("../../../fixtures/rules/RuleSkip.hex"),
    );
}
#[test]
fn rulehealth_known_answer() {
    verify(
        r::RulesRecord::RuleHealth(r::RuleHealth {
            site: r::SiteId::new("site").expect("fixture site"),
            rule_id: r::RuleId::new("rule").expect("fixture rule"),
            instance: r::InstanceKey::Thing("*".into()),
            state: r::HealthState::Refused,
            since: -2,
            detail: "x".into(),
        }),
        include_str!("../../../fixtures/rules/RuleHealth.hex"),
    );
}
#[test]
fn incidentevent_known_answer() {
    verify(
        r::RulesRecord::IncidentEvent(r::IncidentEvent {
            incident_key: h(),
            site: r::SiteId::new("site").expect("fixture site"),
            rule_id: r::RuleId::new("rule").expect("fixture rule"),
            instance: r::InstanceKey::Thing("*".into()),
            event: r::IncidentKind::Confirmed,
            result_key: h(),
            result_revision: 2,
        }),
        include_str!("../../../fixtures/rules/IncidentEvent.hex"),
    );
}
#[test]
fn actionrequest_known_answer() {
    verify(
        r::RulesRecord::ActionRequest(r::ActionRequest {
            action_id: h(),
            site: r::SiteId::new("site").expect("fixture site"),
            incident_key: h(),
            action: "x".into(),
            step: 2,
            of_action: Some(h()),
            principal: "x".into(),
            policy: h(),
            target_scope: "x".into(),
            target_instance: "x".into(),
            target_entity_kind: "x".into(),
            target_external_id: Some("x".into()),
            expected_revision: Some(2),
            operation: "x".into(),
            parameters: r::Bytes(b"{}".to_vec()),
            valid_until_event: -2,
            valid_until_wall: -2,
        }),
        include_str!("../../../fixtures/rules/ActionRequest.hex"),
    );
}
#[test]
fn actionretraction_known_answer() {
    verify(
        r::RulesRecord::ActionRetraction(r::ActionRetraction {
            action_id: h(),
            reason: "x".into(),
            result_key: h(),
        }),
        include_str!("../../../fixtures/rules/ActionRetraction.hex"),
    );
}
#[test]
fn budgetsummary_known_answer() {
    verify(
        r::RulesRecord::BudgetSummary(r::BudgetSummary {
            site: r::SiteId::new("site").expect("fixture site"),
            scope: r::BudgetScope::Site,
            scope_name: "x".into(),
            from: -2,
            to: -2,
            suppressed: 2,
            first_action: h(),
            last_action: h(),
        }),
        include_str!("../../../fixtures/rules/BudgetSummary.hex"),
    );
}
#[test]
fn rulecheckpoint_known_answer() {
    verify(
        r::RulesRecord::RuleCheckpoint(r::RuleCheckpoint {
            rule_id: r::RuleId::new("rule").expect("fixture rule"),
            rule_def: h(),
            binding_def: h(),
            positions: vec![r::Position {
                log: reference().log,
                seq: 0,
            }],
            as_of: vec![r::AsOf {
                name: "context".into(),
                reference: reference(),
            }],
            state_format: 2,
            state: r::Bytes(b"{}".to_vec()),
            state_digest: h(),
        }),
        include_str!("../../../fixtures/rules/RuleCheckpoint.hex"),
    );
}
#[test]
fn ruledefinition_known_answer() {
    verify(
        r::RulesRecord::RuleDefinition(r::RuleDefinition {
            rule_id: r::RuleId::new("rule").expect("fixture rule"),
            version: 2,
            previous: Some(h()),
            canonical: r::Bytes(b"{}".to_vec()),
            def_hash: h(),
            tests_digest: h(),
            author: "x".into(),
            reason: "x".into(),
        }),
        include_str!("../../../fixtures/rules/RuleDefinition.hex"),
    );
}
#[test]
fn bindingdefinition_known_answer() {
    verify(
        r::RulesRecord::BindingDefinition(r::BindingDefinition {
            site: r::SiteId::new("site").expect("fixture site"),
            rule_id: r::RuleId::new("rule").expect("fixture rule"),
            version: 2,
            previous: Some(h()),
            canonical: r::Bytes(b"{}".to_vec()),
            def_hash: h(),
            author: "x".into(),
            reason: "x".into(),
        }),
        include_str!("../../../fixtures/rules/BindingDefinition.hex"),
    );
}
#[test]
fn settingsrevision_known_answer() {
    verify(
        r::RulesRecord::SettingsRevision(r::SettingsRevision {
            site: r::SiteId::new("site").expect("fixture site"),
            previous: Some(h()),
            entries: vec![r::Setting {
                name: "threshold".into(),
                value: r::Value::Bool(true),
                effective_from: -2,
            }],
            digest: h(),
            author: "x".into(),
            reason: "x".into(),
        }),
        include_str!("../../../fixtures/rules/SettingsRevision.hex"),
    );
}
#[test]
fn rulespackrevision_known_answer() {
    verify(
        r::RulesRecord::RulesPackRevision(r::RulesPackRevision {
            edition: "x".into(),
            previous: Some(h()),
            units: vec![r::Unit {
                code: "1".into(),
                dimension: "ratio".into(),
                factor: r::Finite::new(1.0).expect("finite fixture"),
                offset: r::Finite::new(-0.0).expect("finite fixture"),
                aliases: vec!["ratio".into()],
            }],
            attribute_units: vec![r::AttributeUnit {
                kind: "kind".into(),
                attribute: "attribute".into(),
                unit: "1".into(),
            }],
            kind_values: vec![r::KindValue {
                kind: "kind".into(),
                attribute: "attribute".into(),
                value: r::Value::Text("text".into()),
            }],
            state_maps: vec![r::StateMap {
                kind: "kind".into(),
                measure: "measure".into(),
                raw: "raw".into(),
                state: "state".into(),
            }],
            digest: h(),
        }),
        include_str!("../../../fixtures/rules/RulesPackRevision.hex"),
    );
}
