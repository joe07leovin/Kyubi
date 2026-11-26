use super::*;
use serde_json::{Value, json};

struct Example {
    id: &'static str,
    sentence: &'static str,
    when: Value,
    condition: &'static str,
}

fn examples() -> Vec<Example> {
    vec![
        Example {
            id: "hot-change",
            sentence: "Flag TK-201 above 80 degrees Celsius when its temperature changes",
            when: json!({"on_change":["input_1"]}),
            condition: "input_1 > 80",
        },
        Example {
            id: "periodic",
            sentence: "Check TK-201 temperature every two seconds",
            when: json!({"every":"2s"}),
            condition: "input_1 > 0",
        },
        Example {
            id: "rising",
            sentence: "Flag TK-201 when its temperature rises above 80 degrees Celsius",
            when: json!({"on_rise":"input_1 > 80"}),
            condition: "true",
        },
        Example {
            id: "falling",
            sentence: "Flag TK-201 when its temperature falls back below 80 degrees Celsius",
            when: json!({"on_fall":"input_1 > 80"}),
            condition: "true",
        },
        Example {
            id: "band",
            sentence: "Watch TK-201 temperature with a high threshold of 80 and a reset below 40 degrees Celsius",
            when: json!({"hysteresis":{"on":"input_1 > 80","off":"input_1 < 40"}}),
            condition: "true",
        },
    ]
}

fn approved(config: &Path, runtime: &tokio::runtime::Runtime) {
    let book = crate::book::Kept;
    let writing = kyubi_collector::definitions_log::Writing::definitions(config);
    for case in examples() {
        let file = runtime
            .block_on(crate::rules_ask::tests::tank_draft(
                case.sentence,
                case.id,
                case.when,
                case.condition,
            ))
            .unwrap();
        let (id, version) = book
            .propose(&writing, "engineer", case.sentence, &file, T0)
            .unwrap();
        let view = book.rule(config, &id).unwrap();
        assert_eq!(view.rule.state, api::RuleState::Draft);
        let request = api::RuleChangeRequest {
            resource: api::RuleResource::Rule,
            candidate: api::Artifact {
                id: api::Name::new(id.as_str()).unwrap(),
                digest: view.view,
            },
            change: api::RuleChange::Send { version },
        };
        book.record(&writing, "supervisor", &request, T0).unwrap();
    }
}

#[test]
fn five_asked_rules_fire_on_the_simulator_after_review() {
    let dir = tempfile::tempdir().unwrap();
    let config = config(dir.path());
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    approved(&config, &runtime);
    raw_log(&config, vec![snapshot()]);
    let mut host = runtime
        .block_on(Running::open(&config, &owners(), Settings::shipped()))
        .unwrap();
    for (i, value) in [20, 90, 95, 30, 100, 10].into_iter().enumerate() {
        let at = T0 + (i as i64 + 1) * 1000;
        raw_log(&config, vec![reading(at, value)]);
        runtime.block_on(host.step(at)).unwrap();
    }
    runtime.block_on(host.close()).unwrap();
    let records = results(&config);
    for case in examples() {
        assert!(
            records.contains(&format!("{}:True", case.id)),
            "{}: {records:?}",
            case.id
        );
    }
}
