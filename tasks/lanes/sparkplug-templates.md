# Sparkplug templates: the plant model arrives typed
Status: BUILT (review 1 fixes in Result 2)

Branch: main-work/sparkplug-templates, from origin/main. One commit per part. Never push to main.
Prompt: `Read rules.md and tasks/lanes/sparkplug-templates.md on branch main-work/sparkplug-templates, then build it.`

## Brief
Goal: roadmap lane C, first step of the ready-made SCADA package. Today the Sparkplug B
destination (crates/kyubi-mqtt/src/kokonoe_sparkplug.rs) publishes one device per owning thing
with flat metrics. Add a layout setting `shape = "flat" | "templates"` (flat stays the default
and byte-identical): with templates, each kind in the site's context model becomes a Sparkplug
Template definition, and each thing of that kind is published as an instance of it, so a host
such as Ignition's MQTT Engine creates typed tags (UDTs) with no hand work.
Design:
- NBIRTH carries one Template definition per kind that has at least one mapped thing
  (`is_definition = true`, name = the kind's name from the model, `version` = a digest of the
  kind's measures so a changed kind is a new version). Members = the kind's measures that are
  mapped anywhere at the site: name, Sparkplug datatype from the measure's type, properties
  `engUnit` (the UCUM code and its display name), `engLow`/`engHigh` from the model's limits
  when known, `Documentation` from the measure's meaning. Nothing per vendor or per kind in code.
- DBIRTH per thing (device id as today, from the thing's path in the model): one metric of
  type Template referencing its kind's definition, every member's current value (null with bad
  quality when unknown, as today); a member the thing does not have is omitted, never zero.
- DDATA: only the members that changed, inside the template instance, with aliases as today;
  gaps as today (`is_null`, quality bad, never the last value); historical flag as today.
- A new kind, a new measure on a kind, or a thing changing kind: sealed in the mapping as
  today, then a rebirth (NBIRTH with the new definitions, all DBIRTHs). Rebirths are paced by
  a setting so a burst of mapping changes gives one rebirth, not many.
- Names: escaping and refusals as today; a kind or member name that cannot be folded is
  refused at layout time with the name, never silently changed.
Does not cover: OPC UA server; UNS topic layout; commands (Sparkplug commands stay off, ADR
0012); Ignition-specific files.
Build on: kokonoe_sparkplug.rs (SparkplugFace, birth/data, aliases, bdSeq), sparkplug_proto.rs,
the context model (kinds, measures, limits, units), tools/kokonoe-sparkplug-check (decoder),
the shared destination contract.
What breaks (each needs a test):
- correctness: decode every message with tools/kokonoe-sparkplug-check and an independent
  decoder (Eclipse Tahu's protobuf); templates and instances follow Sparkplug B 3.0 (definition
  before use, instance references an existing definition, member types match).
- flat stays byte-identical: the existing Sparkplug tests and the shared contract pass unchanged.
- load: 20,000 points over 500 things of 20 kinds: NBIRTH and DBIRTH sizes against the broker's
  limit (a setting; refuse at layout time if a birth would exceed it, naming the kind); DDATA
  rate at the stress tool's rate.
- change: a measure added to a kind mid-run gives exactly one rebirth after the pacing window;
  hosts that missed it get it on a rebirth request.
- crash and outage: the shared contract (kills, broker down, restart) passes with templates on.
- hostile: kind and member names with `/`, `+`, `#`, very long names, 10,000 members on one
  kind: refused at layout time with the cause.
Proof on a real host: the reviewer checks on an Ignition trial with MQTT Engine that the
templates appear as UDTs and things as UDT instances; write in Result what you expect it to
show, step by step, in docs/tutorials/sparkplug-templates.md.
Code rules: typed errors with causes; `#[expect(..., reason)]`; Debug; `# Errors` docs; no
blocking on async workers; no kind, vendor or tag names in code.
Check: fmt; clippy -D warnings; `cargo test --workspace` (name every test your storage
refuses); the decoder check.

## Result
Commit: this one. Changed: kokonoe_template.rs (model: kinds, members, refusals); face/proto/publisher take shape from
the layout's new [sparkplug] section (shipped shape = "flat"); context types/attributes and property names are layout data;
templates on = transport packet budget follows max_birth_bytes; check.py checks templates and reads a --file transcript.
Check (Linux container, not the Windows laptop): fmt pass; clippy -D warnings kyubi-mqtt pass; cargo test -p kyubi-mqtt 165/165
(pinned flat hex and goldens unchanged); -p kyubi-sink-process pass; check.py --file --expect-templates 0 failures, and fails
on a transcript with definitions removed. cargo test --workspace NOT run: 4.5 GB free disk, a full build does not fit.
Tutorial: docs/tutorials/sparkplug-templates.md (Ignition steps there are what I expect; not checked on a real host).
Load/security: 20,000 pts/500 things/20 kinds: NBIRTH 25.7 KB, largest DBIRTH 3.4 KB, DDATA ~27k/s debug, asserted >= 20k
(load_20000_...); birth over limit refused naming kind (same test); /,+,#, control, long, unfoldable names and 10,000
members refused with cause (hostile_..., ten_thousand_...); type conflict refused (one_member_...); kill/broker down/restart
lose nothing (kill_broker_down_...); shared delivery+context contracts pass with templates on (installed_sparkplug_contracts_
pass_with_templates_on); burst of changes = one rebirth after pace, reconnect carries it (a_measure_added_...); a bad model
mid-run keeps the born templates, logged once. Flat byte-identical (flat_shape_ignores_...).
Problems: host rebirth requests still ignored (ADR 0012), so "missed" hosts get it at the next connect. Shipped packs project
no limits, unit display or meaning, so engLow/engHigh/Documentation appear only if a pack adds those attributes. In templates
the point identity property sits on the member inside the instance, not the top-level metric.

## Review 1 (2026-11-17, reading the branch; the laptop run follows the fixes)

Good: the shape is right (definitions per kind, instances per thing, flat byte-identical,
refusals, one paced rebirth, contracts with templates on). Your two concerns are real; fix
both, because "it arrives typed in Ignition with no hand work" is the point of this piece:

1. Rebirth requests. ADR 0042 replaced 0012's "NCMD is never subscribed": standard Sparkplug
   commands are accepted. Handle `Node Control/Rebirth` on NCMD: republish NBIRTH and every
   DBIRTH, paced by the same setting, and record each request in status (who, when). Nothing
   else on NCMD/DCMD is acted on in this piece (writes stay with the gateway); refuse and log
   any other metric once. Test: a host that connects after the births sends a rebirth request
   and receives the templates; a flood of requests gives paced rebirths.
2. Units, limits and meaning come from the mapping, not only from pack attributes: each mapped
   point already carries `uom_ucum` and an engineering range (kyubi-context context_mapping.rs,
   EngineeringRange). Put `engUnit` and `engLow`/`engHigh` on each instance member from that
   point's mapping (Sparkplug allows properties on instance members), and on the definition only
   when every thing of the kind agrees. `Documentation` = the measure's dictionary label and its
   meaning when known. Test with the shipped packs: the 20,000-point model shows units on members.

The reviewer runs `cargo test --workspace`, the smoke set and an Ignition trial (MQTT Engine)
after these fixes; merge origin/main first.

## Result 2 (review 1 fixes; origin/main merged first, one conflict in layout.rs)
1. Rebirth requests: the transport port gains `set_subscriptions` and `try_next_message` (defaults do nothing);
the MQTT transport subscribes NCMD and DCMD/+ on every connect, inbound queue bounded by `request_capacity`, a full
queue drops and logs (powers of two). `Node Control/Rebirth` true on NCMD = NBIRTH + every DBIRTH, same bdSeq, no
sooner than `rebirth_pace_ms` after the last birth, in both shapes. Anything else (DCMD, other metric, false,
undecodable, 1 MB junk) is refused, logged once per cause, nothing published. Each request is kept in
`<position>.rebirths` (newest `rebirth_requests_kept`, layout; written off the async worker): when read, host
timestamp, uuid. Not in `kyubi status`: no package-to-host status channel exists; MQTT 3.1.1 names no sender.
Tests: a_host_that_connects_after_the_births_..., a_rebirth_request_is_answered_in_the_flat_shape_too,
a_flood_of_rebirth_requests_... (3280 requests/600 ms -> 6 rebirths, record bounded at 5), other_commands_...,
transport subscriptions_are_made_on_connect_and_received_messages_are_bounded (500 sent, held to 64).
2. Units/limits/meaning from the mapping: `ChannelMapping.measure` (confirmed, from the check);
kyubi_context::engineering::row_fields puts unit code (UCUM else written), dictionary display, range low/high and
"Label: meaning" on each mapping row (kyubi-bin composition root); the package reads them per channel. Members get
their own engUnit/engLow/engHigh/Documentation; definitions only what every thing of the kind agrees on. The pack
attributes for these are gone from the layout. Test: the_shipped_packs_give_units_... (isa95 + ONT-001 through the
mapping check; 20,000 members carry all four).
Check (Linux): fmt; clippy -D warnings on kyubi-context, kyubi-mqtt, kyubi-bin (all targets); tests kyubi-mqtt (all,
21 Sparkplug), kyubi-context (all), kyubi-bin run_kokonoe: pass; check.py --file --expect-templates 0 failures
(NCMD/DCMD on the tree now counted as host commands). cargo test --workspace not run here (4.2 GB disk free).


## Live trial on the Mac mini, 2026-11-26

The native Kyubi Sparkplug publisher accepted a synthetic tank context snapshot through sequence 1. An independent MQTT 3.1.1 subscriber listened on `spBv1.0/KyubiProof/+/SeedUDT/#` before startup. It decoded the following births from two successive publisher processes sharing the same destination state.

| Publisher PID | NBIRTH bdSeq | Definition | DBIRTH device | Instance template reference |
| --- | ---: | --- | --- | --- |
| 16589 | 3 | `_types_/tank`, definition flag true | `proof-tank01` | `tank`, definition flag false |
| 24328 | 4 | `_types_/tank`, definition flag true | `proof-tank01` | `tank`, definition flag false |

In both sessions the definition and instance carried member `level`, `engUnit` = `metre (m)`, and `Documentation` = `Level: liquid height above the vessel base.`. Each session ended with NDEATH carrying its matching bdSeq. The restart exercised the Kyubi destination process. The Gateway and broker stayed running.

**Gateway readback complete.** Ignition returned HTTP 200 for five scoped exports using `GET /data/api/v1/tags/export` with `provider=MQTT Engine`, `type=json` and a provider-relative `path`. In the Gateway's own tag tree:

- `_types_/tank` is a `UdtType`. Its `level` member is a `Float8` with `engUnit` equal to `metre (m)` and documentation equal to `Level: liquid height above the vessel base.`.
- `Edge Nodes/KyubiProof/SeedUDT/proof-tank01/tank` is a `UdtInstance` with `typeId=tank`. Its export includes the `level` member. The unit and documentation are defined on the linked type.
- MQTT Engine recorded `bdSeq=4`, matching the second publisher process above. Both the node and device birth counters reached 3.

[Five scoped MQTT Engine exports](sparkplug-templates-ignition.json)
