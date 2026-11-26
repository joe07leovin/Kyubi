import struct
from pathlib import Path
# Independently assemble canonical storage bytes with Python's big-endian primitives.
# The record field table is transcribed from specification v1.4 section 8.
def u(n):return struct.pack('>Q',n)
def t(s):b=s.encode();return u(len(b))+b
def pair(r,b):return r,b
samples={}
for name,variant in [('ResultTruth','Unknown'),('Quality','Uncertain'),('SkipReason','OutsideBinding'),('HealthState','Refused'),('IncidentKind','Confirmed'),('BudgetScope','Site')]:
 samples[name]=pair(f'r::{name}::{variant}',bytes([{'Unknown':3,'Uncertain':2,'OutsideBinding':4,'Refused':4,'Confirmed':3,'Site':3}[variant]]))
# Reuse only the transcribed field descriptions, never the Rust encoder.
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
# Rule versions, decisions, running state and offers (rules API lane, config/kinds.toml 31-34).
'RuleProposal':'rule_id:RuleId version:u32 canonical:Bytes def_hash:Hash32 asked:String asked_by:String at_ms:i64',
'RuleDecision':'rule_id:RuleId version:u32 approved:bool by:String reason:String at_ms:i64',
'RuleRunState':'rule_id:RuleId running:u32 paused:bool by:String reason:String at_ms:i64',
'RuleOffer':'rule_id:RuleId version:u32 sites:Vec<SiteId> by:String at_ms:i64',
# A rule version's tests (rule tests lane, config/kinds.toml 38: codes 35-37 belong to others).
'RuleTests':'rule_id:RuleId version:u32 canonical:Bytes tests_digest:Hash32 by:String at_ms:i64',
}
# Record codes that do not follow on from 18 in order (config/kinds.toml).
CODES={'RuleTests':38}

out=Path('crates/kyubi-core/tests/rules_known_answers.rs')
text='//! Independent Python big-endian known answers for every frozen record.\n#![expect(\n    clippy::expect_used,\n    reason = "known-answer fixtures fail with a named cause"\n)]\nuse kyubi_core::{Chain, EdgeId, Envelope, Hash32, LogId, RecordRef, SeqId, rules as r};\nfn h() -> Hash32 {\n    Hash32::from_bytes([7; 32])\n}\nfn reference() -> RecordRef {\n    RecordRef {\n        log: LogId::raw(EdgeId::new("box").expect("fixture edge")),\n        seq: SeqId::new(2).expect("fixture seq"),\n    }\n}\nfn verify(record: r::RulesRecord, hex: &str) {\n    let expected: Vec<u8> = hex\n        .trim()\n        .as_bytes()\n        .as_chunks::<2>()\n        .0\n        .iter()\n        .map(|pair| {\n            u8::from_str_radix(std::str::from_utf8(pair).expect("hex ASCII"), 16).expect("hex byte")\n        })\n        .collect();\n    if let r::RulesRecord::RuleResult(result) = &record {\n        let mut revised = result.clone();\n        revised.revision += 1;\n        revised.supersedes = Some(h());\n        assert_eq!(revised.result_key, result.result_key);\n        assert_eq!(revised.revision, result.revision + 1);\n        r::RulesRecord::RuleResult(revised).validate().expect("superseding metadata");\n    }\n    if let r::RulesRecord::ActionRequest(action) = &record {\n        let mut malformed = action.clone();\n        malformed.parameters = r::Bytes(b"not JSON".to_vec());\n        let cause = r::RulesRecord::ActionRequest(malformed).validate().expect_err("malformed JSON");\n        assert!(std::error::Error::source(&cause).is_some());\n        let mut oversized = action.clone();\n        oversized.parameters = r::Bytes(vec![b\' \'; r::MAX_PARAMETERS_BYTES + 1]);\n        assert!(r::RulesRecord::ActionRequest(oversized).validate().is_err());\n    }\n    let mut chain = Chain::new(LogId {\n        edge: reference().log.edge,\n        kind: record.log_kind(),\n    });\n    let envelope = chain\n        .append(record.into_record().expect("valid fixture"))\n        .expect("correct log");\n    let bytes = envelope.to_bytes();\n    assert_eq!(&bytes[40..bytes.len() - 32], expected);\n    assert_eq!(Envelope::decode(&bytes).expect("round trip"), envelope);\n    for end in 0..bytes.len() {\n        assert!(Envelope::decode(&bytes[..end]).is_err());\n    }\n}\n'
# Exercise validation separately from known-answer decoding: both a changed digest and
# changed payload must be rejected for each definition family.
text=text.replace('    let mut chain = Chain::new', """
    for payload in [false, true] {
        let mut bad = record.clone();
        match &mut bad {
            r::RulesRecord::RuleDefinition(v) => if payload { v.canonical.0.push(b' '); } else { v.def_hash = h(); },
            r::RulesRecord::BindingDefinition(v) => if payload { v.canonical.0.push(b' '); } else { v.def_hash = h(); },
            r::RulesRecord::SettingsRevision(v) => if payload { v.entries[0].effective_from += 1; } else { v.digest = h(); },
            r::RulesRecord::RulesPackRevision(v) => if payload { v.units[0].dimension.push('x'); } else { v.digest = h(); },
            _ => continue,
        }
        assert!(matches!(bad.validate(), Err(kyubi_core::ValueError::InvalidRules { reason: r::Refusal::DigestMismatch })));
    }
    let mut chain = Chain::new""")
fixtures=Path('fixtures/rules');fixtures.mkdir(exist_ok=True)
# Distinct values for every same-typed field, including nested payloads.
import hashlib, json, itertools
serial = itertools.count(10)
structures = {
 'Position': 'log:LogId seq:u64',
 'AsOf': 'name:String reference:RecordRef',
 'InputLineage': 'name:String log:LogId first_seq:u64 last_seq:u64 count:u64 time_source:TimeSource digest:Hash32',
 'Decision': 'name:String truth:Truth',
 'Setting': 'name:String value:Value effective_from:i64',
 'Unit': 'code:String dimension:String factor:Finite offset:Finite aliases:Vec<String>',
 'AttributeUnit': 'kind:String attribute:String unit:String',
 'KindValue': 'kind:String attribute:String value:Value',
 'StateMap': 'kind:String measure:String raw:String state:String',
}
def hashed(domain, payload): return hashlib.sha256(t(domain)+payload).digest()
def hash_pair(b): return pair('Hash32::from_bytes(['+','.join(map(str,b))+'])',b)
def sample(ty, field):
 n=next(serial)
 if ty=='Hash32': return hash_pair(hashlib.sha256(str(n).encode()).digest())
 if ty=='String': return pair(json.dumps(field+'-'+str(n))+'.into()', t(field+'-'+str(n)))
 if ty=='i64': return pair(str(-n),struct.pack('>q',-n))
 if ty=='u64': return pair(str(n),u(n))
 if ty=='u32': return pair(str(n),struct.pack('>I',n))
 if ty=='bool': return pair('true' if field=='final_result' else 'false', bytes([field=='final_result']))
 if ty=='Finite': return pair(f'r::Finite::new({n}.25).expect("finite")',struct.pack('>d',n+.25))
 if ty.startswith('Option<'):
  r,b=sample(ty[7:-1],field); return pair('Some('+r+')',b'\1'+b)
 if ty.startswith('Vec<'):
  r,b=sample(ty[4:-1],field); return pair('vec!['+r+']',u(1)+b)
 if ty in ('SiteId','RuleId'):
  text=field.replace('_','-')+'-'+str(n)
  return pair(f'r::{ty}::new("{text}").expect("id")',t(text))
 if ty=='LogId':
  edge='box-'+str(n)
  return pair(f'LogId::raw(EdgeId::new("{edge}").expect("edge"))',t(edge)+b'\1')
 if ty=='RecordRef':
  r,b=sample('LogId','log');return pair(f'RecordRef{{log:{r},seq:SeqId::new({n}).expect("seq")}}',b+u(n))
 if ty=='InstanceKey':return pair(f'r::InstanceKey::Thing("thing-{n}".into())',b'\1'+t('thing-'+str(n)))
 if ty=='WindowKey':return pair(f'r::WindowKey::Span({-n}, {n})',b'\1'+struct.pack('>qq',-n,n))
 if ty=='Value':return pair(f'r::Value::Integer({9007199254740993+n}, "unit-{n}".into())',b'\4'+struct.pack('>q',9007199254740993+n)+t('unit-'+str(n)))
 if ty=='Bytes':
  content=json.dumps({field:n},separators=(',',':'))
  return pair('r::Bytes('+json.dumps(content)+'.as_bytes().to_vec())',t(content))
 if ty in structures:
  parts=[(k,sample(v,k)) for k,v in (f.split(':') for f in structures[ty].split())]
  if ty=='InputLineage':
   # Valid range with distinct first, last and count values.
   parts[2:5]=[(k,pair(str(v),u(v))) for k,v in [('first_seq',n),('last_seq',n+2000),('count',n+1)]]
  return pair(f'r::{ty}{{'+','.join(k+':'+r for k,(r,b) in parts)+'}',b''.join(b for k,(r,b) in parts))
 if ty=='TimeSource':return pair('r::TimeSource::Mixed',b'\4')
 if ty=='Truth':return pair('r::Truth::Unknown',b'\3')
 return samples[ty]
for i,(name,fields) in enumerate(records.items(),18):
 fields=[x.split(':') for x in fields.split()]; parts=[sample(ty,field) for field,ty in fields]
 values=dict(zip((k for k,_ in fields),parts))
 if name in ('RuleDefinition','BindingDefinition','RuleProposal'):
  domain='kyubi.rules.binding/1' if name=='BindingDefinition' else 'kyubi.rules.def/1'
  values['def_hash']=hash_pair(hashed(domain,values['canonical'][1]))
 if name=='RuleTests':
  # A JSON list, as the contract requires; the digest is over its encoded bytes.
  content='[]'
  values['canonical']=pair('r::Bytes('+json.dumps(content)+'.as_bytes().to_vec())',t(content))
  values['tests_digest']=hash_pair(hashed('kyubi.rules.tests/1',values['canonical'][1]))
 if name=='SettingsRevision': values['digest']=hash_pair(hashed('kyubi.rules.settings/1',values['entries'][1]))
 if name=='RulesPackRevision': values['digest']=hash_pair(hashed('kyubi.rules.pack/1',b''.join(values[k][1] for k in ('units','attribute_units','kind_values','state_maps'))))
 parts=[values[k] for k,_ in fields]
 for ty in {ty for _,ty in fields}:
  encoded=[values[k][1] for k,field_type in fields if field_type==ty]
  assert len(encoded)==len(set(encoded)), (name,ty,"same-typed field values must differ")
 body=bytes([CODES.get(name,i)])+b''.join(b for _,b in parts)
 (fixtures/f'{name}.hex').write_text(body.hex()+'\n', newline='\n')
 text+=f'#[test]\nfn {name.lower()}_known_answer() {{\nverify(r::RulesRecord::{name}(r::{name}{{'+','.join(f'{field}:{sample[0]}' for (field,_),sample in zip(fields,parts))+'}),include_str!("../../../fixtures/rules/'+name+'.hex"));\n}\n'
# Identity vectors use only Python hashlib and the independent encoder above.
rule_def=bytes(range(32)); binding_def=bytes(range(32,64))
instance=b'\1'+t('*'); window=b'\1'+struct.pack('>qq',-123,456)
incident=hashed('kyubi.rules.incident/1',t('site-a')+t('rule-b')+instance+window)
result=hashed('kyubi.rules.result/1',t('site-a')+t('rule-b')+rule_def+binding_def+instance+window)
action=hashed('kyubi.rules.action/1',incident+t('notify')+struct.pack('>I',7))
lineage=hashed('kyubi.rules.lineage/1',u(2)+rule_def+binding_def)
vectors=dict(result=result.hex(),incident=incident.hex(),action=action.hex(),lineage=lineage.hex())
(fixtures/'identities.json').write_text(json.dumps(vectors,indent=2)+'\n', newline='\n')
text+='''
#[test]
fn independently_derived_identity_vectors() {
    let expected: serde_json::Value = serde_json::from_str(include_str!("../../../fixtures/rules/identities.json")).expect("vectors");
    let episode = r::Episode { binding: r::BindingId {site:r::SiteId::new("site-a").expect("site"),rule:r::RuleId::new("rule-b").expect("rule")}, instance:r::InstanceKey::Thing("*".into()), window:r::WindowKey::Span(-123,456) };
    let a = Hash32::from_bytes(std::array::from_fn(|i| i as u8));
    let b = Hash32::from_bytes(std::array::from_fn(|i| (i+32) as u8));
    assert_eq!(episode.result_key(&a,&b).to_string(),expected["result"]);
    assert_eq!(episode.incident_key().to_string(),expected["incident"]);
    assert_eq!(r::action_id(&episode.incident_key(),"notify",7).to_string(),expected["action"]);
    assert_eq!(r::lineage_digest(&[a,b]).to_string(),expected["lineage"]);
}
'''
if "--rust" in __import__("sys").argv:
    out.write_text(text, newline='\n')

# `--show Name ...`: print the Rust known-answer tests of those records only.
_argv=__import__("sys").argv
if "--show" in _argv:
    import re
    for wanted in _argv[_argv.index("--show")+1:]:
        found=re.search(r"#\[test\]\nfn "+wanted.lower()+r"_known_answer\(\) \{.*?\n\}\n", text, re.S)
        print(found.group(0) if found else "missing "+wanted)
