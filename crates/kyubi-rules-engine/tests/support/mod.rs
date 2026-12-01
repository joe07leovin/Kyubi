#![allow(clippy::expect_used, reason = "fixtures name their failures")]
use kyubi_context_contract::context_rows::{Definition, Snapshot, Thing};
use kyubi_core::{
    ChannelAddress, DeviceId, EdgeId, Hash32, LogId, LogKind, MonoNs, PayloadEncoding, RawReading,
    Record, RunId, SourceChannel, TimestampMs,
};
use kyubi_rules_contract::rules::SiteId;
use kyubi_rules_engine::{
    model::Layout,
    plan::{Plan, Policy},
    runtime::Engine,
};
use kyubi_rules_lang::pack::Pack;
use std::collections::BTreeMap;
pub fn policy() -> Policy {
    Policy {
        document_bytes: 65536,
        expression_depth: 64,
        expression_cost: 100000,
        samples_per_rule: 100000,
        instances_per_rule: 4,
        windows_per_instance: 32,
        rule_state_budget: 8_000_000,
        checkpoint_bytes: 8_000_000,
        checkpoint_interval: 10000,
        tick_interval: 1000,
        max_source_skew: 10000,
        unavailable_after: 2000,
        input_rate: 10,
        input_rates: BTreeMap::new(),
        sample_bytes: 256,
        report_records: 100000,
        input_records_per_tick: 100000,
        output_records_per_tick: 100000,
        rules: 100,
        actions_per_interval: 100,
        action_interval: 60000,
        evaluation_workers: 1,
    }
}
pub fn pack() -> Pack {
    Pack::parse(
        include_bytes!("../../../../rules-packs/default/pack.json"),
        65536,
    )
    .expect("pack")
}
pub fn log(kind: LogKind) -> LogId {
    LogId {
        edge: EdgeId::new("edge-a").expect("edge"),
        kind,
    }
}
pub fn channel() -> SourceChannel {
    SourceChannel {
        device: DeviceId::new("device-a").expect("device"),
        adapter: "simulator".into(),
        address: ChannelAddress::new("value").expect("address"),
        encoding: PayloadEncoding::I64Be,
    }
}
pub fn reading(at: i64, value: i64) -> Record {
    Record::RawPayload(RawReading {
        channel: channel(),
        payload: value.to_be_bytes().to_vec().into(),
        run: RunId::new(1),
        t_wall: TimestampMs::new(at),
        t_origin: Some(TimestampMs::new(at)),
        t_mono: MonoNs::new(0),
        source_id: None,
        source_quality: None,
        late: None,
    })
}
pub fn layout() -> Layout {
    Layout {
        point_entity: "signal".into(),
        owner_field: "owner".into(),
        channel_field: "channel".into(),
        measure_field: "measure".into(),
        sort_field: "sort".into(),
        unit_field: "unit".into(),
        relations: BTreeMap::new(),
    }
}
pub fn snapshot() -> Record {
    let mut snapshot = Snapshot::new("one".into(), 0);
    snapshot
        .schema
        .insert("machine".into(), Definition::default());
    snapshot.schema.insert(
        "signal".into(),
        Definition {
            attributes: [
                ("owner", "text"),
                ("channel", "text"),
                ("measure", "text"),
                ("sort", "text"),
                ("unit", "text"),
            ]
            .into_iter()
            .map(|(a, b)| (a.into(), b.into()))
            .collect(),
            references: [("owner".into(), "machine".into())].into(),
            ..Definition::default()
        },
    );
    snapshot.things.push(Thing {
        entity: "machine".into(),
        id: "machine-a".into(),
        fields: BTreeMap::new(),
    });
    snapshot.things.push(Thing {
        entity: "signal".into(),
        id: "signal-a".into(),
        fields: [
            ("owner".into(), Some("machine-a".into())),
            ("channel".into(), Some(channel().id().to_string())),
            ("measure".into(), Some("quantity".into())),
            ("sort".into(), Some("reading".into())),
            ("unit".into(), Some("1".into())),
        ]
        .into(),
    });
    snapshot.transition(None).expect("valid snapshot");
    Record::of(&snapshot).expect("snapshot seals")
}
pub fn rule() -> String {
    r#"schema: kyubi.rule/v1
id: test-rule
version: 1
about: Fixture
owner: role:test
scope: {for_each: {kind: machine}}
inputs:
  x: {of: this, measure: quantity, unit: '1', quality: good, hold_up_to: 20s}
windows:
  sample: {span: 2s, ends_at: tick 2s}
when: [{on_change: [x]}, {every: 2s}]
late_up_to: 2s
result: {name: high, kind: flag, condition: 'x > 10', value: 'last(x)'}
actions:
  - {name: note, on: enter, do: {notify: {target: console}}, valid_for: 10s}
tests: fixture.test.yaml
"#
    .into()
}
pub fn binding() -> String {
    "schema: kyubi.binding/v1\nrule: test-rule\nsite: site-a\nversion: 1\nbinding: {label: test}\n"
        .into()
}
pub fn engine() -> Engine {
    let p = policy();
    let pack = pack();
    let plan = Plan::check(&rule(), &binding(), &pack, &p, BTreeMap::new()).expect("plan");
    Engine::new(
        SiteId::new("site-a").expect("site"),
        log(LogKind::Rules),
        vec![plan],
        pack,
        p,
        Hash32::from_bytes([0; 32]),
    )
    .expect("engine")
}
