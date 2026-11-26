//! Independent Python big-endian known answers for every frozen record.
#![expect(
    clippy::expect_used,
    reason = "known-answer fixtures fail with a named cause"
)]
use kyubi_core::{Chain, EdgeId, Envelope, Hash32, LogId, RecordRef, SeqId};
use kyubi_rules_contract::rules as r;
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

    for payload in [false, true] {
        let mut bad = record.clone();
        match &mut bad {
            r::RulesRecord::RuleDefinition(v) => {
                if payload {
                    v.canonical.0.push(b' ');
                } else {
                    v.def_hash = h();
                }
            }
            r::RulesRecord::BindingDefinition(v) => {
                if payload {
                    v.canonical.0.push(b' ');
                } else {
                    v.def_hash = h();
                }
            }
            r::RulesRecord::RuleProposal(v) => {
                if payload {
                    v.canonical.0.push(b' ');
                } else {
                    v.def_hash = h();
                }
            }
            r::RulesRecord::SettingsRevision(v) => {
                if payload {
                    v.entries[0].effective_from += 1;
                } else {
                    v.digest = h();
                }
            }
            r::RulesRecord::RulesPackRevision(v) => {
                if payload {
                    v.units[0].dimension.push('x');
                } else {
                    v.digest = h();
                }
            }
            _ => continue,
        }
        assert!(matches!(
            bad.validate(),
            Err(r::RulesError::Invalid {
                reason: r::Refusal::DigestMismatch
            })
        ));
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
            event_time: -10,
            positions: vec![r::Position {
                log: LogId::raw(EdgeId::new("box-13").expect("edge")),
                seq: 14,
            }],
        }),
        include_str!("../../../fixtures/rules/Tick.hex"),
    );
}
#[test]
fn ruleresult_known_answer() {
    verify(
        r::RulesRecord::RuleResult(r::RuleResult {
            site: r::SiteId::new("site-15").expect("id"),
            rule_id: r::RuleId::new("rule-id-16").expect("id"),
            rule_def: Hash32::from_bytes([
                69, 35, 84, 15, 21, 4, 205, 23, 16, 12, 72, 53, 232, 91, 126, 239, 212, 153, 17,
                88, 15, 142, 255, 240, 89, 154, 143, 40, 59, 230, 185, 227,
            ]),
            binding_def: Hash32::from_bytes([
                78, 201, 89, 159, 194, 3, 209, 118, 163, 1, 83, 108, 46, 9, 26, 25, 188, 133, 39,
                89, 178, 85, 189, 104, 24, 129, 10, 66, 197, 254, 209, 74,
            ]),
            instance: r::InstanceKey::Thing("thing-19".into()),
            window: r::WindowKey::Span(-20, 20),
            event_time: -21,
            result_key: Hash32::from_bytes([
                120, 95, 62, 199, 235, 50, 243, 11, 144, 205, 15, 207, 54, 87, 211, 136, 181, 255,
                66, 151, 242, 249, 113, 111, 246, 110, 155, 105, 192, 93, 221, 9,
            ]),
            revision: 23,
            final_result: true,
            truth: r::ResultTruth::Unknown,
            value: r::Value::Integer(9007199254741019, "unit-26".into()),
            complete: false,
            quality: r::Quality::Uncertain,
            as_of: vec![r::AsOf {
                name: "name-31".into(),
                reference: RecordRef {
                    log: LogId::raw(EdgeId::new("box-33").expect("edge")),
                    seq: SeqId::new(32).expect("seq"),
                },
            }],
            inputs: vec![r::InputLineage {
                name: "name-36".into(),
                log: LogId::raw(EdgeId::new("box-37").expect("edge")),
                first_seq: 35,
                last_seq: 2035,
                count: 36,
                time_source: r::TimeSource::Mixed,
                digest: Hash32::from_bytes([
                    115, 71, 92, 180, 10, 86, 142, 141, 168, 160, 69, 206, 209, 16, 19, 126, 21,
                    159, 137, 10, 196, 218, 136, 59, 107, 23, 220, 101, 27, 58, 128, 73,
                ]),
            }],
            decided: vec![r::Decision {
                name: "name-45".into(),
                truth: r::Truth::Unknown,
            }],
            supersedes: Some(Hash32::from_bytes([
                152, 1, 11, 217, 39, 15, 155, 16, 11, 98, 20, 162, 23, 84, 253, 51, 189, 200, 212,
                27, 43, 201, 249, 221, 22, 255, 84, 211, 195, 79, 253, 113,
            ])),
        }),
        include_str!("../../../fixtures/rules/RuleResult.hex"),
    );
}
#[test]
fn ruleskip_known_answer() {
    verify(
        r::RulesRecord::RuleSkip(r::RuleSkip {
            site: r::SiteId::new("site-49").expect("id"),
            rule_id: r::RuleId::new("rule-id-50").expect("id"),
            rule_def: Hash32::from_bytes([
                3, 27, 74, 245, 25, 126, 195, 10, 146, 111, 72, 207, 64, 225, 26, 125, 188, 71, 0,
                72, 162, 30, 64, 3, 183, 163, 192, 124, 93, 171, 27, 170,
            ]),
            instance: r::InstanceKey::Thing("thing-52".into()),
            window: r::WindowKey::Span(-53, 53),
            reading: RecordRef {
                log: LogId::raw(EdgeId::new("box-55").expect("edge")),
                seq: SeqId::new(54).expect("seq"),
            },
            reason: r::SkipReason::OutsideBinding,
        }),
        include_str!("../../../fixtures/rules/RuleSkip.hex"),
    );
}
#[test]
fn rulehealth_known_answer() {
    verify(
        r::RulesRecord::RuleHealth(r::RuleHealth {
            site: r::SiteId::new("site-57").expect("id"),
            rule_id: r::RuleId::new("rule-id-58").expect("id"),
            instance: r::InstanceKey::Thing("thing-59".into()),
            state: r::HealthState::Refused,
            since: -61,
            detail: "detail-62".into(),
        }),
        include_str!("../../../fixtures/rules/RuleHealth.hex"),
    );
}
#[test]
fn incidentevent_known_answer() {
    verify(
        r::RulesRecord::IncidentEvent(r::IncidentEvent {
            incident_key: Hash32::from_bytes([
                218, 78, 162, 165, 80, 111, 38, 147, 234, 225, 144, 217, 54, 10, 31, 49, 121, 60,
                152, 161, 173, 173, 229, 29, 147, 83, 58, 111, 82, 10, 206, 28,
            ]),
            site: r::SiteId::new("site-64").expect("id"),
            rule_id: r::RuleId::new("rule-id-65").expect("id"),
            instance: r::InstanceKey::Thing("thing-66".into()),
            event: r::IncidentKind::Confirmed,
            result_key: Hash32::from_bytes([
                162, 24, 85, 218, 8, 203, 16, 45, 29, 33, 124, 83, 220, 88, 36, 163, 167, 149, 193,
                193, 164, 78, 151, 27, 240, 26, 185, 218, 58, 42, 203, 191,
            ]),
            result_revision: 69,
        }),
        include_str!("../../../fixtures/rules/IncidentEvent.hex"),
    );
}
#[test]
fn actionrequest_known_answer() {
    verify(
        r::RulesRecord::ActionRequest(r::ActionRequest {
            action_id: Hash32::from_bytes([
                255, 90, 26, 224, 18, 175, 165, 212, 200, 137, 197, 10, 212, 39, 170, 245, 69, 211,
                26, 79, 172, 4, 255, 193, 196, 208, 61, 64, 59, 164, 37, 10,
            ]),
            site: r::SiteId::new("site-71").expect("id"),
            incident_key: Hash32::from_bytes([
                135, 34, 97, 98, 4, 33, 126, 221, 179, 158, 125, 249, 105, 224, 105, 138, 237, 142,
                89, 155, 166, 46, 210, 222, 28, 228, 155, 3, 173, 224, 254, 222,
            ]),
            action: "action-73".into(),
            step: 74,
            of_action: Some(Hash32::from_bytes([
                247, 78, 250, 190, 241, 46, 166, 25, 227, 11, 121, 189, 222, 248, 156, 255, 169,
                221, 164, 148, 118, 22, 129, 202, 134, 44, 255, 40, 113, 168, 89, 128,
            ])),
            principal: "principal-77".into(),
            policy: Hash32::from_bytes([
                52, 156, 65, 32, 27, 98, 219, 133, 17, 146, 102, 92, 80, 75, 53, 15, 249, 140, 107,
                69, 251, 98, 168, 162, 22, 31, 120, 182, 83, 77, 141, 233,
            ]),
            target_scope: "target_scope-79".into(),
            target_instance: "target_instance-80".into(),
            target_entity_kind: "target_entity_kind-81".into(),
            target_external_id: Some("target_external_id-83".into()),
            expected_revision: Some(85),
            operation: "operation-86".into(),
            parameters: r::Bytes("{\"parameters\":87}".as_bytes().to_vec()),
            valid_until_event: -88,
            valid_until_wall: -89,
        }),
        include_str!("../../../fixtures/rules/ActionRequest.hex"),
    );
}
#[test]
fn actionretraction_known_answer() {
    verify(
        r::RulesRecord::ActionRetraction(r::ActionRetraction {
            action_id: Hash32::from_bytes([
                105, 245, 156, 39, 59, 110, 102, 154, 195, 42, 109, 213, 225, 178, 203, 99, 51, 61,
                139, 0, 79, 150, 150, 68, 122, 238, 45, 66, 44, 230, 55, 99,
            ]),
            reason: "reason-91".into(),
            result_key: Hash32::from_bytes([
                130, 65, 100, 150, 9, 248, 140, 205, 42, 10, 91, 35, 58, 7, 165, 56, 236, 49, 63,
                246, 173, 246, 149, 170, 68, 169, 105, 219, 202, 57, 246, 125,
            ]),
        }),
        include_str!("../../../fixtures/rules/ActionRetraction.hex"),
    );
}
#[test]
fn budgetsummary_known_answer() {
    verify(
        r::RulesRecord::BudgetSummary(r::BudgetSummary {
            site: r::SiteId::new("site-93").expect("id"),
            scope: r::BudgetScope::Site,
            scope_name: "scope_name-95".into(),
            from: -96,
            to: -97,
            suppressed: 98,
            first_action: Hash32::from_bytes([
                140, 31, 16, 70, 33, 157, 221, 33, 106, 2, 63, 121, 35, 86, 221, 241, 39, 252, 227,
                114, 167, 46, 201, 180, 205, 172, 152, 158, 229, 176, 180, 85,
            ]),
            last_action: Hash32::from_bytes([
                173, 87, 54, 104, 101, 18, 110, 85, 100, 158, 203, 35, 174, 29, 72, 136, 117, 68,
                151, 110, 254, 164, 106, 72, 235, 93, 133, 166, 238, 180, 211, 6,
            ]),
        }),
        include_str!("../../../fixtures/rules/BudgetSummary.hex"),
    );
}
#[test]
fn rulecheckpoint_known_answer() {
    verify(
        r::RulesRecord::RuleCheckpoint(r::RuleCheckpoint {
            rule_id: r::RuleId::new("rule-id-101").expect("id"),
            rule_def: Hash32::from_bytes([
                55, 131, 79, 47, 37, 118, 47, 35, 225, 247, 74, 83, 28, 190, 68, 93, 183, 61, 103,
                101, 235, 230, 8, 120, 167, 223, 190, 205, 125, 74, 246, 225,
            ]),
            binding_def: Hash32::from_bytes([
                69, 79, 99, 172, 48, 200, 50, 41, 151, 239, 2, 94, 223, 246, 171, 210, 62, 13, 190,
                123, 138, 61, 81, 38, 168, 148, 228, 161, 104, 193, 181, 155,
            ]),
            positions: vec![r::Position {
                log: LogId::raw(EdgeId::new("box-106").expect("edge")),
                seq: 107,
            }],
            as_of: vec![r::AsOf {
                name: "name-110".into(),
                reference: RecordRef {
                    log: LogId::raw(EdgeId::new("box-112").expect("edge")),
                    seq: SeqId::new(111).expect("seq"),
                },
            }],
            state_format: 113,
            state: r::Bytes("{\"state\":114}".as_bytes().to_vec()),
            state_digest: Hash32::from_bytes([
                40, 218, 231, 200, 189, 226, 243, 202, 96, 143, 134, 208, 225, 106, 33, 77, 238,
                116, 199, 75, 238, 1, 28, 223, 221, 70, 188, 4, 182, 85, 188, 20,
            ]),
        }),
        include_str!("../../../fixtures/rules/RuleCheckpoint.hex"),
    );
}
#[test]
fn ruledefinition_known_answer() {
    verify(
        r::RulesRecord::RuleDefinition(r::RuleDefinition {
            rule_id: r::RuleId::new("rule-id-116").expect("id"),
            version: 117,
            previous: Some(Hash32::from_bytes([
                48, 56, 191, 181, 117, 190, 230, 160, 230, 25, 69, 239, 248, 120, 72, 53, 187, 44,
                114, 6, 52, 228, 39, 52, 103, 140, 8, 57, 148, 183, 240, 24,
            ])),
            canonical: r::Bytes("{\"canonical\":120}".as_bytes().to_vec()),
            def_hash: Hash32::from_bytes([
                181, 7, 0, 236, 139, 47, 194, 205, 86, 3, 165, 152, 77, 90, 20, 45, 225, 43, 215,
                79, 218, 145, 22, 42, 48, 216, 163, 198, 101, 137, 150, 78,
            ]),
            tests_digest: Hash32::from_bytes([
                27, 224, 3, 65, 8, 46, 37, 196, 226, 81, 202, 103, 19, 231, 103, 247, 19, 26, 40,
                35, 176, 5, 44, 175, 156, 155, 0, 110, 197, 18, 246, 203,
            ]),
            author: "author-123".into(),
            reason: "reason-124".into(),
        }),
        include_str!("../../../fixtures/rules/RuleDefinition.hex"),
    );
}
#[test]
fn bindingdefinition_known_answer() {
    verify(
        r::RulesRecord::BindingDefinition(r::BindingDefinition {
            site: r::SiteId::new("site-125").expect("id"),
            rule_id: r::RuleId::new("rule-id-126").expect("id"),
            version: 127,
            previous: Some(Hash32::from_bytes([
                101, 102, 35, 14, 58, 60, 227, 119, 76, 27, 188, 124, 24, 181, 144, 174, 15, 69,
                123, 188, 213, 17, 233, 14, 62, 125, 202, 42, 2, 231, 173, 220,
            ])),
            canonical: r::Bytes("{\"canonical\":130}".as_bytes().to_vec()),
            def_hash: Hash32::from_bytes([
                132, 154, 219, 116, 138, 143, 61, 137, 229, 153, 158, 231, 122, 86, 252, 91, 242,
                184, 156, 25, 146, 195, 97, 169, 152, 52, 246, 124, 245, 68, 220, 78,
            ]),
            author: "author-132".into(),
            reason: "reason-133".into(),
        }),
        include_str!("../../../fixtures/rules/BindingDefinition.hex"),
    );
}
#[test]
fn settingsrevision_known_answer() {
    verify(
        r::RulesRecord::SettingsRevision(r::SettingsRevision {
            site: r::SiteId::new("site-134").expect("id"),
            previous: Some(Hash32::from_bytes([
                54, 235, 226, 5, 188, 223, 196, 153, 162, 94, 105, 35, 244, 69, 15, 168, 212, 129,
                150, 206, 180, 250, 12, 224, 119, 217, 216, 236, 74, 54, 146, 109,
            ])),
            entries: vec![r::Setting {
                name: "name-139".into(),
                value: r::Value::Integer(9007199254741133, "unit-140".into()),
                effective_from: -141,
            }],
            digest: Hash32::from_bytes([
                26, 210, 52, 5, 17, 214, 83, 243, 254, 28, 79, 55, 254, 28, 226, 14, 78, 149, 49,
                226, 235, 161, 89, 75, 163, 203, 103, 108, 2, 210, 37, 47,
            ]),
            author: "author-143".into(),
            reason: "reason-144".into(),
        }),
        include_str!("../../../fixtures/rules/SettingsRevision.hex"),
    );
}
#[test]
fn rulespackrevision_known_answer() {
    verify(
        r::RulesRecord::RulesPackRevision(r::RulesPackRevision {
            edition: "edition-145".into(),
            previous: Some(Hash32::from_bytes([
                29, 40, 193, 32, 86, 140, 16, 225, 155, 157, 138, 190, 139, 102, 208, 152, 63, 163,
                210, 225, 30, 231, 117, 26, 202, 80, 248, 60, 111, 74, 67, 170,
            ])),
            units: vec![r::Unit {
                code: "code-150".into(),
                dimension: "dimension-151".into(),
                factor: r::Finite::new(152.25).expect("finite"),
                offset: r::Finite::new(153.25).expect("finite"),
                aliases: vec!["aliases-155".into()],
            }],
            attribute_units: vec![r::AttributeUnit {
                kind: "kind-158".into(),
                attribute: "attribute-159".into(),
                unit: "unit-160".into(),
            }],
            kind_values: vec![r::KindValue {
                kind: "kind-163".into(),
                attribute: "attribute-164".into(),
                value: r::Value::Integer(9007199254741158, "unit-165".into()),
            }],
            state_maps: vec![r::StateMap {
                kind: "kind-168".into(),
                measure: "measure-169".into(),
                raw: "raw-170".into(),
                state: "state-171".into(),
            }],
            digest: Hash32::from_bytes([
                16, 187, 195, 144, 184, 164, 3, 23, 253, 39, 165, 152, 115, 135, 25, 83, 103, 124,
                48, 55, 177, 172, 129, 50, 36, 218, 188, 52, 24, 232, 194, 24,
            ]),
        }),
        include_str!("../../../fixtures/rules/RulesPackRevision.hex"),
    );
}

#[test]
fn ruleproposal_known_answer() {
    verify(
        r::RulesRecord::RuleProposal(r::RuleProposal {
            rule_id: r::RuleId::new("rule-id-173").expect("id"),
            version: 174,
            canonical: r::Bytes("{\"canonical\":175}".as_bytes().to_vec()),
            def_hash: Hash32::from_bytes([
                148, 215, 64, 61, 188, 21, 163, 245, 51, 53, 132, 238, 244, 226, 239, 201, 213, 32,
                171, 124, 140, 232, 171, 113, 108, 234, 121, 196, 24, 76, 106, 26,
            ]),
            asked: "asked-177".into(),
            asked_by: "asked_by-178".into(),
            at_ms: -179,
        }),
        include_str!("../../../fixtures/rules/RuleProposal.hex"),
    );
}

#[test]
fn ruledecision_known_answer() {
    verify(
        r::RulesRecord::RuleDecision(r::RuleDecision {
            rule_id: r::RuleId::new("rule-id-180").expect("id"),
            version: 181,
            approved: false,
            by: "by-183".into(),
            reason: "reason-184".into(),
            at_ms: -185,
        }),
        include_str!("../../../fixtures/rules/RuleDecision.hex"),
    );
}

#[test]
fn rulerunstate_known_answer() {
    verify(
        r::RulesRecord::RuleRunState(r::RuleRunState {
            rule_id: r::RuleId::new("rule-id-186").expect("id"),
            running: 187,
            paused: false,
            by: "by-189".into(),
            reason: "reason-190".into(),
            at_ms: -191,
        }),
        include_str!("../../../fixtures/rules/RuleRunState.hex"),
    );
}

#[test]
fn ruleoffer_known_answer() {
    verify(
        r::RulesRecord::RuleOffer(r::RuleOffer {
            rule_id: r::RuleId::new("rule-id-192").expect("id"),
            version: 193,
            sites: vec![r::SiteId::new("sites-195").expect("id")],
            by: "by-196".into(),
            at_ms: -197,
        }),
        include_str!("../../../fixtures/rules/RuleOffer.hex"),
    );
}

#[test]
fn independently_derived_identity_vectors() {
    let expected: serde_json::Value =
        serde_json::from_str(include_str!("../../../fixtures/rules/identities.json"))
            .expect("vectors");
    let episode = r::Episode {
        binding: r::BindingId {
            site: r::SiteId::new("site-a").expect("site"),
            rule: r::RuleId::new("rule-b").expect("rule"),
        },
        instance: r::InstanceKey::Thing("*".into()),
        window: r::WindowKey::Span(-123, 456),
    };
    let a = Hash32::from_bytes(std::array::from_fn(|i| i as u8));
    let b = Hash32::from_bytes(std::array::from_fn(|i| (i + 32) as u8));
    assert_eq!(episode.result_key(&a, &b).to_string(), expected["result"]);
    assert_eq!(episode.incident_key().to_string(), expected["incident"]);
    assert_eq!(
        r::action_id(&episode.incident_key(), "notify", 7).to_string(),
        expected["action"]
    );
    assert_eq!(r::lineage_digest(&[a, b]).to_string(), expected["lineage"]);
}
#[test]
fn ruletests_known_answer() {
    verify(
        r::RulesRecord::RuleTests(r::RuleTests {
            rule_id: r::RuleId::new("rule-id-198").expect("id"),
            version: 199,
            canonical: r::Bytes("[]".as_bytes().to_vec()),
            tests_digest: Hash32::from_bytes([
                235, 230, 99, 77, 132, 229, 184, 148, 227, 180, 137, 72, 1, 220, 41, 94, 190, 229,
                209, 107, 13, 13, 185, 65, 119, 123, 51, 227, 208, 199, 139, 136,
            ]),
            by: "by-202".into(),
            at_ms: -203,
        }),
        include_str!("../../../fixtures/rules/RuleTests.hex"),
    );
}

#[test]
fn encoding_refuses_duplicate_input_positions_with_the_contract_reason() {
    let log = LogId::raw(EdgeId::new("source").expect("fixture edge"));
    let position = r::Position { log, seq: 1 };
    let record = r::RulesRecord::Tick(r::Tick {
        event_time: 0,
        positions: vec![position.clone(), position],
    });
    let reason = record
        .validate()
        .expect_err("duplicate input position")
        .to_string();
    assert_eq!(
        record
            .to_record()
            .expect_err("invalid evidence")
            .to_string(),
        reason
    );
}
