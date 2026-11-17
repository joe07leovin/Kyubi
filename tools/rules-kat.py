import struct,runpy
from pathlib import Path
# Independently assemble canonical storage bytes with Python's big-endian primitives.
# The record field table is transcribed from specification v1.4 section 8.
def u(n):return struct.pack('>Q',n)
def t(s):b=s.encode();return u(len(b))+b
h=bytes([7])*32
log=t('box')+bytes([1]);ref=log+u(2)
def pair(r,b):return r,b
samples={
'i64':pair('-2',struct.pack('>q',-2)), 'u64':pair('2',u(2)), 'u32':pair('2',struct.pack('>I',2)), 'bool':pair('true',b'\1'),
'String':pair('"x".into()',t('x')), 'Hash32':pair('h()',h), 'Option<Hash32>':pair('Some(h())',b'\1'+h), 'Option<u64>':pair('Some(2)',b'\1'+u(2)), 'Option<String>':pair('Some("x".into())',b'\1'+t('x')),
'SiteId':pair('r::SiteId::new("site").expect("fixture site")',t('site')), 'RuleId':pair('r::RuleId::new("rule").expect("fixture rule")',t('rule')),
'InstanceKey':pair('r::InstanceKey::Thing("*".into())',b'\1'+t('*')), 'WindowKey':pair('r::WindowKey::Span(-2, 3)',b'\1'+struct.pack('>qq',-2,3)), 'RecordRef':pair('reference()',ref),
'Value':pair('r::Value::Integer(9007199254740993, "1".into())',b'\4'+struct.pack('>q',9007199254740993)+t('1')),
'Bytes':pair('r::Bytes(b"{}".to_vec())',u(2)+b'{}'),
'Vec<Position>':pair('vec![r::Position { log: reference().log, seq: 0 }]',u(1)+log+u(0)),
'Vec<AsOf>':pair('vec![r::AsOf { name:"context".into(), reference:reference() }]',u(1)+t('context')+ref),
'Vec<InputLineage>':pair('vec![r::InputLineage {name:"input".into(), log:reference().log,first_seq:1,last_seq:2,count:2,time_source:r::TimeSource::Mixed,digest:h()}]',u(1)+t('input')+log+u(1)+u(2)+u(2)+b'\4'+h),
'Vec<Decision>':pair('vec![r::Decision{name:"condition".into(),truth:r::Truth::Unknown}]',u(1)+t('condition')+b'\3'),
'Vec<Setting>':pair('vec![r::Setting{name:"threshold".into(),value:r::Value::Bool(true),effective_from:-2}]',u(1)+t('threshold')+b'\2\1'+struct.pack('>q',-2)),
'Vec<Unit>':pair('vec![r::Unit{code:"1".into(),dimension:"ratio".into(),factor:r::Finite::new(1.0).expect("finite fixture"),offset:r::Finite::new(-0.0).expect("finite fixture"),aliases:vec!["ratio".into()]}]',u(1)+t('1')+t('ratio')+struct.pack('>dd',1,0)+u(1)+t('ratio')),
'Vec<AttributeUnit>':pair('vec![r::AttributeUnit{kind:"kind".into(),attribute:"attribute".into(),unit:"1".into()}]',u(1)+t('kind')+t('attribute')+t('1')),
'Vec<KindValue>':pair('vec![r::KindValue{kind:"kind".into(),attribute:"attribute".into(),value:r::Value::Text("text".into())}]',u(1)+t('kind')+t('attribute')+b'\5'+t('text')),
'Vec<StateMap>':pair('vec![r::StateMap{kind:"kind".into(),measure:"measure".into(),raw:"raw".into(),state:"state".into()}]',u(1)+t('kind')+t('measure')+t('raw')+t('state')),
}
for name,variant in [('ResultTruth','Unknown'),('Quality','Uncertain'),('SkipReason','OutsideBinding'),('HealthState','Refused'),('IncidentKind','Confirmed'),('BudgetScope','Site')]:
 samples[name]=pair(f'r::{name}::{variant}',bytes([{'Unknown':3,'Uncertain':2,'OutsideBinding':4,'Refused':4,'Confirmed':3,'Site':3}[variant]]))
# Reuse only the transcribed field descriptions, never the Rust encoder.
from pathlib import Path
records={
'Tick':'event_time:i64 positions:Vec<Position>',
'RuleResult':'site:SiteId rule_id:RuleId rule_def:Hash32 binding_def:Hash32 instance:InstanceKey window:WindowKey event_time:i64 result_key:Hash32 revision:u32 final_result:bool truth:ResultTruth value:Value complete:bool quality:Quality as_of:Vec<AsOf> inputs:Vec<InputLineage> decided:Vec<Decision> supersedes:Option<Hash32>',
'RuleSkip':'site:SiteId rule_id:RuleId rule_def:Hash32 instance:InstanceKey window:WindowKey reading:RecordRef reason:SkipReason',
'RuleHealth':'site:SiteId rule_id:RuleId instance:InstanceKey state:HealthState since:i64 detail:String',
'IncidentEvent':'incident_key:Hash32 site:SiteId rule_id:RuleId instance:InstanceKey event:IncidentKind result_key:Hash32 result_revision:u32',
'ActionRequest':'action_id:Hash32 site:SiteId incident_key:Hash32 action:String step:u32 of_action:Option<Hash32> principal:String policy:Hash32 target_scope:String target_instance:String target_entity_kind:String target_external_id:Option<String> expected_revision:Option<u64> operation:String parameters:Bytes valid_until_event:i64 valid_until_wall:i64',
'ActionRetraction':'action_id:Hash32 reason:String result_key:Hash32',
'BudgetSummary':'site:SiteId scope:BudgetScope scope_name:String from:i64 to:i64 suppressed:u64 first_action:Hash32 last_action:Hash32',
'RuleCheckpoint':'rule_id:RuleId rule_def:Hash32 binding_def:Hash32 positions:Vec<Position> as_of:Vec<AsOf> state_format:u32 state:Bytes state_digest:Hash32',
'RuleDefinition':'rule_id:RuleId version:u32 previous:Option<Hash32> canonical:Bytes def_hash:Hash32 tests_digest:Hash32 author:String reason:String',
'BindingDefinition':'site:SiteId rule_id:RuleId version:u32 previous:Option<Hash32> canonical:Bytes def_hash:Hash32 author:String reason:String',
'SettingsRevision':'site:SiteId previous:Option<Hash32> entries:Vec<Setting> digest:Hash32 author:String reason:String',
'RulesPackRevision':'edition:String previous:Option<Hash32> units:Vec<Unit> attribute_units:Vec<AttributeUnit> kind_values:Vec<KindValue> state_maps:Vec<StateMap> digest:Hash32',
}

out=Path('crates/kyubi-core/tests/rules_known_answers.rs')
text='//! Independent Python big-endian known answers for every frozen record.\n#![expect(\n    clippy::expect_used,\n    reason = "known-answer fixtures fail with a named cause"\n)]\nuse kyubi_core::{Chain, EdgeId, Envelope, Hash32, LogId, RecordRef, SeqId, rules as r};\nfn h() -> Hash32 {\n    Hash32::from_bytes([7; 32])\n}\nfn reference() -> RecordRef {\n    RecordRef {\n        log: LogId::raw(EdgeId::new("box").expect("fixture edge")),\n        seq: SeqId::new(2).expect("fixture seq"),\n    }\n}\nfn verify(record: r::RulesRecord, hex: &str) {\n    let expected: Vec<u8> = hex\n        .trim()\n        .as_bytes()\n        .as_chunks::<2>()\n        .0\n        .iter()\n        .map(|pair| {\n            u8::from_str_radix(std::str::from_utf8(pair).expect("hex ASCII"), 16).expect("hex byte")\n        })\n        .collect();\n    if let r::RulesRecord::RuleResult(result) = &record {\n        let mut revised = result.clone();\n        revised.revision += 1;\n        revised.supersedes = Some(h());\n        assert_eq!(revised.result_key, result.result_key);\n        assert_eq!(revised.revision, result.revision + 1);\n        r::RulesRecord::RuleResult(revised).validate().expect("superseding metadata");\n    }\n    if let r::RulesRecord::ActionRequest(action) = &record {\n        let mut malformed = action.clone();\n        malformed.parameters = r::Bytes(b"not JSON".to_vec());\n        let cause = r::RulesRecord::ActionRequest(malformed).validate().expect_err("malformed JSON");\n        assert!(std::error::Error::source(&cause).is_some());\n        let mut oversized = action.clone();\n        oversized.parameters = r::Bytes(vec![b\' \'; r::MAX_PARAMETERS_BYTES + 1]);\n        assert!(r::RulesRecord::ActionRequest(oversized).validate().is_err());\n    }\n    let mut chain = Chain::new(LogId {\n        edge: reference().log.edge,\n        kind: record.log_kind(),\n    });\n    let envelope = chain\n        .append(record.into_record().expect("valid fixture"))\n        .expect("correct log");\n    let bytes = envelope.to_bytes();\n    assert_eq!(&bytes[40..bytes.len() - 32], expected);\n    assert_eq!(Envelope::decode(&bytes).expect("round trip"), envelope);\n    for end in 0..bytes.len() {\n        assert!(Envelope::decode(&bytes[..end]).is_err());\n    }\n}\n'
fixtures=Path('fixtures/rules');fixtures.mkdir(exist_ok=True)
for i,(name,fields) in enumerate(records.items(),18):
 fields=[x.split(':') for x in fields.split()];parts=[samples[ty] for _,ty in fields];body=bytes([i])+b''.join(b for _,b in parts)
 (fixtures/f'{name}.hex').write_text(body.hex()+'\n')
 text+=f'#[test]\nfn {name.lower()}_known_answer() {{\nverify(r::RulesRecord::{name}(r::{name}{{'+','.join(f'{field}:{sample[0]}' for (field,_),sample in zip(fields,parts))+'}),include_str!("../../../fixtures/rules/'+name+'.hex"));\n}\n'
if "--rust" in __import__("sys").argv:
    out.write_text(text)
