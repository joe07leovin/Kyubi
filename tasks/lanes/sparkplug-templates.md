# Sparkplug templates: the plant model arrives typed
Status: BRIEF (design shown to the owner 2026-11-17; start only when the owner says go)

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
