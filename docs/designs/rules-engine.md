# Rules engine: specification v1.4

Status: draft for the owner's review, 2026-11-17. Nothing is built from this until the owner
has read it. It replaces the earlier rules-engine design page. Sources: ADR 0040 (decisions 2,
3, 9 to 17, amended in section 17), WANT 2b, 2a3a3b, 5; the owner's decisions of 2026-11-16/17;
four independent design reviews (20, 14, 13 and 12 findings) and a final three-way
cross-examination (scenarios, existing code, later pieces: 21 findings that would have changed
frozen parts, all answered in v1.4; the rest are listed per piece in section 18); research on
current tools and standards (ISA-18.2 / IEC 62682, EEMUA 191, OPC UA Part 9, ISO 22400-2,
ISA-88/95, 21 CFR Part 11 / Annex 11 / GAMP 5 / ALCOA+, IEC 62443).

Everything in sections 2 to 9 is frozen by piece 1A0: it is hashed into sealed records, log
genesis or stored rule files, so later pieces may only add, never change it. Later pieces add
new record kinds (listed as "added by" in section 8); adding a kind never changes an old one.

The raw log is not touched: no new record kind is written to it, so collection, every existing
destination and rolling back the Kyubi binary are unaffected by the rules engine.

## 0. What this is, and what it deliberately is not

One engine for conditions, KPIs, alarms and actions, written by meaning against the plant
model, stored as reviewable files, run continuously at the plant, replayable, and safe.

Built on purpose, because current tools lack it (research, section E):
- one rule serves every matching thing and survives tag renames (bound to the model, not tags);
- plain files with semantic diff, signed approval and per-site pinning;
- replay of the sealed log gates activation ("would have fired 14 times last month");
- declared data-quality policy per input, carried into every result;
- "why did this fire": every result links to its sealed inputs, rule version and states;
- an ISA-18.2 / OPC UA alarm state model and EEMUA alarm KPIs built in;
- ISO 22400 KPIs as one versioned definition with explicit site overrides;
- late data supersedes with lineage, never silently dropped or deleted;
- closed-loop actions that are never sent twice, expire, and obey a write policy.

Deliberately not built: a canvas of wired stages; user-written code operators (scripts, WASM)
as the authoring path; logic addressed to tags or topics; silent late-data drops; separate
products for alarms, KPIs and analytics. People say a sentence; Ask drafts the rule; Kyubi
checks it, shows its replay, and a person signs.

## 1. Concepts

- **Rule**: one file. Runs continuously while active, woken by events and by sealed time.
- **Instance**: one evaluation unit. `for each pump` gives one instance per pump; `across`
  gives one instance for the whole selection. Each instance has its own state and incidents.
- **Input**: a measure of a thing, by meaning, with its own data-quality policy; or another
  rule's result: `of: { result: "<rule id>", instance: "this" }`, where instance is `this`
  (the same thing), a path from this (`this.line`), or `all` (the set, for `across`). Rules
  chain through results; the graph must be acyclic; a chained input reads the latest revision
  and follows its provisional/final state.
- **Window**: a span of event time over which functions aggregate.
- **Condition**: three-valued logic: true, false or unknown. Unknown never fires anything.
- **Result**: each rule produces exactly one named result of one kind (value, flag, event or,
  from 1B, alarm), with quality and lineage. Same inputs always give the same result
  (deterministic), and each result is sealed once (exactly once). A calculation with several
  outputs is several small rules chained through their results (OEE = four rules), so each part
  is reusable (availability also feeds MTBF) and testable on its own.
- **Alarm**: a result with the ISA-18.2 state model (section 6).
- **Incident**: one continuous episode of a condition for one instance (enter to exit).
- **Action**: a sealed request to notify, message, create or update a ticket, or ask for a
  setpoint; carried out by Kokonoe or the command gateway, never by the engine.

## 2. Files

### 2.1 The rule file

One strict-YAML file per rule, `rules/<id>.yaml`, schema `kyubi.rule/v1` (a JSON Schema
published with the product). Keys appear in the order below; unknown keys are refused; reserved
keys (marked R) are accepted only in the shape given and refused until their piece exists.

```yaml
schema: "kyubi.rule/v1"
id: "agitator-line1-output"           # file name; stable for life; at most 48, rules as EdgeId
version: 4                            # bumped on every signed change
about: "Line 1 output below its floor while AG-101 runs at speed and seal pressure"
rationale:                            # ISA-18.2 rationalization; required for alarms
  cause: "..."
  consequence: "..."
  response: "..."
owner: "role:process-engineer"
audience: "position:line-1-console"   # who receives it; EEMUA KPIs are per position

scope:
  for_each: { kind: "agitator", where: "this.line == binding.line" }   # or across: {...}

inputs:
  speed:   { of: "this", measure: "speed", sort: "reading", unit: "/min",
             quality: "good", hold_up_to: "10s" }
  seal:    { of: "this", path: ["has part", "seal"], measure: "pressure", sort: "reading", unit: "atm",
             quality: "good", hold_up_to: "10s" }
  temp:    { of: "this", measure: "temperature", sort: "reading", unit: "Cel",
             quality: "good_or_uncertain", hold_up_to: "60s" }
  output:  { of: "binding.line", measure: "output rate", sort: "reading", unit: "kg/h",
             quality: "good", hold_up_to: "60s" }

let:
  at_speed: "within(speed, binding.speed_target, settings.speed_tolerance)"
  at_seal:  "within(seal, binding.seal_target, settings.seal_tolerance)"
  warm:     "not(temp < settings.min_temperature)"
  running:  "held(at_speed and at_seal and warm, 5m)"   # true only after 5 min unbroken
  low_out:  "mean(output, window.check) < this.line.output_floor"

windows:
  check: { span: "15m", ends_at: "tick 1m" }   # aligned to the minute, not to every reading

when:                                    # triggers only wake evaluation (combined with OR)
  - { on_change: ["speed", "seal", "temp"] }
  - { every: "1m" }
late_up_to: "10m"                         # with act: final, a ticket comes at most 10 min late

result:                                  # exactly one result per rule
  name: "line output low"
  kind: "flag"                            # in 1B: "alarm", with on_delay/off_delay and states
  condition: "running and low_out"
  value: "mean(output, window.check)"     # carried with the flag for the ticket text

actions:
  - { name: "ticket", on: "enter",
      act: "final",                        # final (default) | early (with retraction)
      do: { create_ticket: { target: "cmms",
                              text: "Line 1 output {value} below floor while {this.name} running" } },
      cooldown: "8h", valid_for: "4h" }      # check: valid_for >= late_up_to when act is final
  - { name: "close note", on: "exit",
      do: { update_ticket: { target: "cmms", of_action: "ticket", text: "Recovered" } } }

tests: "rules/agitator-line1-output.test.yaml"   # required; run at every check
```

Keys reserved by 1A0, accepted only in this shape and refused "not in this version" until their
piece (the JSON Schema lists them with their shapes):

| Key | Shape | Piece |
|---|---|---|
| `result.kind: alarm`, `result.alarm` | `{ priority, on_delay, off_delay, suppress_when, shelve_max }` | 1B |
| `result.kind: expectation` | `{ expect: <condition>, within: <duration> }` | 1B |
| `when[].sequence` | `{ then: [A, B], within }`, `{ times: N, of: A, within }`, `{ absent: B, after: A, within }` | 1B |
| `when[].hysteresis` | `{ on: <expr>, off: <expr> }` | 1A1 |
| `windows.<w>.ends_at` | `trigger`, `tick <d>`, `calendar <period>`, `batch`, `event <name>` | tick: 1A1; others 1B |
| `actions[].escalate` | `[ { after: <duration>, unless: acknowledged, do: {...} } ]` | 1B and 2 |
| `carry_over` | `true` or `false` | 3 |
| `inputs.<n>.counter` | `{ max: <quantity>, reset_threshold: <quantity> }` | 1A1 |
| `when[].on_change` deadband | `{ on_change: [names], deadband: { <name>: <quantity> } }` | 1A1 |
| `when[].on_rise`, `when[].on_fall` | `<condition>` | 1A1 |
| `when[].at` | `<calendar time>` | 1B |
| `windows.<w>.ends_at: count <N>` | subgroup of N readings (SPC) | 1B |
| `result.hysteresis` | `{ on: <expr>, off: <expr> }` | 1B |
| `audience` from binding | `"binding.<name>"` | 1B |
| `extends` | `"<rule id>"` (a site override of a shared KPI, own rule id) | 3 |
| `inputs.<n>.of.lookup` | `{ kind, key, at }` | 1C |
| `scope.path` across sites | `["supplies"]` | 4 |

Actions are refused on a rule whose result kind is `value` (a value has no incident). All
actions of one rule must use the same `act` (early or final); mixing is refused at check.

### 2.2 The per-site binding file

`rules/<id>.<site>.bind.yaml` supplies everything site-specific (a `{ thing: "<name>" }` is
resolved to that thing's stable id, so `this.line == binding.line` compares ids; a quantity
literal is "<number> <UCUM code>"), so the rule file is identical
at every site: place names, targets, per-site settings. A rule with no binding at a site does
not run there.

```yaml
schema: "kyubi.binding/v1"
rule: "agitator-line1-output"
site: "plant-a"                          # the site id (section 4.8), not free text
version: 2                               # bumped on every signed change
binding: { line: { thing: "line 1" }, speed_target: "200 /min", seal_target: "20 atm" }
```

### 2.3 Settings and thing attributes

- `settings.<name>`: site settings, effective-dated (section 4.7).
- `this.<attribute>` and relations (`this.line.output_floor`): attributes from the model, so
  per-thing limits (a tank's high limit, a machine's ideal rate, a product's LSL/USL) live in
  the model, not in rules. Lookup order: thing, then its kind, then product or recipe in force,
  then site setting; a missing value makes the expression unknown, never zero. Attribute values
keep the storage types the snapshot already uses (`Definition.attributes`, e.g. `float`, `text`)
and thing references stay in `Definition.references`. The unit of a numeric attribute is in the
rules pack (4.12), not in the context pack, so no snapshot field, record encoding,
context-rows version, pack loader or destination changes. Values per kind and the state
map (raw value -> running / down / changeover) are also in the rules pack; each pack change is
sealed in full as a RulesPackRevision (section 8), so replay reads the pack as it was. Product or recipe in force is a
business lookup (piece 1C); until then the lookup skips that step.

### 2.3a The settings file

`settings/<site>.yaml`, schema `kyubi.settings/v1`: `name: { value: "<quantity or text>",
effective_from: "<time>" }`. Each entry has its own effective time, so a change for today and
one for next month can be signed together. Each signed change is sealed as a SettingsRevision
with every entry in full (section 8), so replay reads old values, not only a digest.

### 2.4 Tests beside the rule

`rules/<id>.test.yaml`: named cases of input series and expected results and actions (like
Redpanda Connect unit tests). Check runs them; a rule without passing tests cannot be signed.

### 2.5 Readable text view

A text form (`rule ... take ... let ... when ... result ... do ...`) is rendered from the YAML and
parsed back; canonical YAML -> text -> canonical YAML is byte-identical. Canonical YAML has
fixed key order, quoting and spacing and no comments; comments are not part of a rule (use
`about` and `rationale`). Key order at every level is the order of the published JSON
Schema's properties (input order is free; the canonical writer reorders explicitly, never by
relying on a library's map order). Numbers: an integer field accepts only integer text
(`4`, never `4.0`) and is written in shortest decimal form; quantities are written as the
canonical text of their value and UCUM code. Each duration has one spelling (`s`, `m`, `h`,
`d`). An empty list or map is written as absent. It never writes a key that is absent or has
its default value, and
every key added later is optional with absence meaning the old behaviour, so adding a key to
the language never changes the hash of an existing rule. It is what people and Ask read.

Hashes of definitions: def_hash = H("kyubi.rules.def/1", canonical bytes); binding def_hash =
H("kyubi.rules.binding/1", canonical bytes); tests digest = H("kyubi.rules.tests/1", canonical
test file bytes); settings digest = H("kyubi.rules.settings/1", the entries as encoded); rules pack digest =
H("kyubi.rules.pack/1", the units, attribute_units, kind_values and state_maps lists as
encoded). A u64 count precedes every list inside a digest, as in records. A definition
record whose stored hash or digest does not match its own bytes is refused on validate.
Signatures (piece 3) cover these hashes.

## 3. Selectors, scope and paths

- `for_each: { kind, where }` gives one instance per matching thing; the instance key is the
  thing's stable id. `across: { kind, where }` gives one instance; aggregates run over the set.
- Set aggregation and time aggregation are separate: `sum(over: things, of: delta(good, shift))`.
- Paths follow model relations inside one site: `["has part", "seal"]`, `["is in", "line"]`.
  Cross-site paths (`["supplies"]` between sites) are parsed from 1A0 and refused until piece 4.
- Membership is resolved as of event time (section 4.7). A thing mapped later joins as an event
  inside the run: its instance starts with empty state; nothing is re-planned.

## 4. Semantics

### 4.1 Event time
Event time of a reading = its source time (`t_origin`) when present and within
`settings.max_source_skew` of its receive time (`t_wall`); otherwise `t_wall`. A backfill
reading (it fills a gap) uses `t_origin` bounded by the gap's last-seen and detected times.
Every result records which was used: origin, wall or backfill-origin. Sealed clock ticks (below) give "now" in event time.

### 4.2 Sealed ticks
The rules engine seals a Tick in the rules log every `settings.tick_interval` (default 1 s),
holding "now" in event time and, for every log it reads (each raw log by its LogId, and the
definitions log), the position it has merged: every record at or below that position was
applied before this tick (0 = none yet; sequences start at 1). Records between two ticks are
applied in each log's order, logs in a fixed order (LogId order). Ticks drive `every`,
`held(...)`, windows and timeouts; replay merges by the same positions, so it is identical to
live. A setting, binding or rule takes effect at the later of its `effective_from` and the tick
that first merged it, so sealing a change "effective yesterday" never makes live and replay
differ. Ticks never enter the raw log, so collection and destinations pay
nothing for them. For a period with no ticks (before the engine ran), replay derives time
deterministically from the readings' event times and marks its results "replayed with derived
time"; time-only triggers (`every`, absence) over such a period are refused, naming the range.

### 4.3 Input values
Each input is sample-and-hold: its value is the last sealed reading, for at most `hold_up_to`;
after that it is unknown. `quality: good` treats Uncertain and Bad as unknown;
`good_or_uncertain` admits Uncertain and marks results uncertain. A reading inside a sealed gap
of its channel is unknown: a gap record has no time bounds, so "inside a gap" means between the
channel's last reading before the gap record and its first reading after it, in log order; a
held value does not carry across that span. Backfill readings that fill the span arrive as late
data (section 4.6) and make it known again.
A frozen sensor (`flatline(x, span, band)`) is a function, not an implicit rule.

### 4.4 Three-valued logic
`and`, `or`, `not`, `xor` follow Kleene logic (unknown and false = false; unknown or true =
true; otherwise unknown). `any of`, `all of`, `none of`, `at least N of` over a set count
unknowns separately and are unknown when the unknowns could change the answer. A trigger fires
only on true. A result is complete when its value was decided by known inputs (an `or` already
true by a known input is complete); it is incomplete when an unknown decided it, and an
incomplete result cannot start an incident. Example A: an unknown temperature makes `running`
unknown, so nothing fires; the engine seals a RuleHealth record "inputs unavailable" for any
instance whose result stays incomplete longer than a setting, so missing data is never silent.

### 4.5 Windows and closing
A window has a span and an end (`trigger`, `tick`, a calendar boundary, a batch or event). It
is closed when the latest sealed tick passes its end plus `late_up_to`. Before that its result
is provisional; at close it is final. A provisional result is sealed only when its value,
completeness or quality changes from the last sealed revision. Results are sealed by
exception (owner, 2026-11-19): a final result equal in truth, value, completeness and quality
to the instance's last sealed result, when that one was final and no other window of the
instance is open, is not sealed again, and a provisional result of a window that closes in
the same tick is not sealed before its final one. A result that opens, confirms or closes an
incident, or that another rule reads, is always sealed. Every checkpoint carries each
instance's last sealed result, so a reader rebuilds every rule's result at every second as
"last value" from a checkpoint and the results after it.

### 4.6 Late data, provisional and final
- A reading arriving before its window closes re-evaluates the window; the new provisional
  result supersedes the old one, naming it.
- After close: no re-evaluation; a skip record names the reading and the rule.
- Actions use final results by default (`act: final`). `act: early` acts on the provisional
  result and, if the final result reverses it, Kyubi seals and carries out a retraction
  ("cancelled: later data showed ..."). Screens show provisional results marked as such.
- Every action request carries `valid_until` (event time + `valid_for`); a request whose time
  has passed when it would be carried out is sealed as "skipped: too old", never sent. A rule
  catching up after downtime therefore never floods a CMMS with stale requests.

### 4.7 As of event time
Selectors, settings, the site calendar and model attributes are read as they were at the
reading's event time, from sealed context snapshots and effective-dated settings records.
Replay over 30 days uses each day's model and settings, so it gives what live gave.
Replay and rehearsal never write to the rules log: their results go to a rehearsal report
(and, from piece 3, RehearsalEvidence in the definitions log), so a draft can never share keys
with the live rule.

### 4.8 Identity and exactly once
- **Site id**: set once at commissioning, at most 32 characters, the same character rules as
  EdgeId (lower-case letters, digits and inner hyphens), the same on every box of a site. It lives in a separate file `site.toml` (old binaries never read it; `[edge]`
  in channels.toml refuses unknown keys, so it must not go there).
- **Log reference** (LogRef): edge id text, log kind u8, sequence u64. Every input, trigger and
  position names its log this way, so two boxes of one site, Nexo with many edges, and a
  separate business log are all named exactly.
- **Instance key** (tagged): 1 thing (thing id text) or 2 across (no value). A thing can never
  collide with `across`.
- **Window key** (tagged): 1 span (start, end); 2 trigger (LogRef); 3 batch (system text,
  kind text, batch id text, step optional text: the neutral business reference, so a re-sent,
  corrected or confirmed batch keeps its key and ISA-88 steps have their own); 4 calendar
  (calendar id text, stable period id text). The calendar revision is not in the key: a
  calendar correction is a later revision of the same result, which names the revision in
  `as_of`. 1A1 uses span and trigger; the others are frozen now for 1B.
- **Binding id** = (site id, rule id). There is one binding per rule per site; its versions
  change, its id does not.
- **Result key** = H("kyubi.rules.result/1", site id, rule id, rule def hash, binding def hash,
  instance key, window key). The definition hashes are in it, so two versions never collide.
  Each sealed result also carries a revision (1, 2, ...) and a final flag; a superseding result
  has the same key and the next revision.
- **Incident key** = H("kyubi.rules.incident/1", site id, rule id, instance key, window key of
  the result that opened it). No definition hash, so an edit does not open a second incident.
  The opening result is the first final true result (`act: final`) or the first provisional
  true result (`act: early`). An IncidentEvent "confirmed" or "retracted" later names the same
  key. One episode always has one key.
- **Action id** = H("kyubi.rules.action/1", incident key, action name, step), step 0 for the
  action and 1, 2, ... for escalation steps; 64 hex characters (fits CommandId).
- **H** is SHA-256 over the canonical encoder's bytes of its arguments in the order written,
  starting with the domain tag as encoder text (length-prefixed), so no two kinds of key can
  ever share bytes.

### 4.9 State and checkpoints
State per instance is bounded: windows, held-since, counts, last values, cool-down clocks.
Every `settings.checkpoint_interval` the engine seals a checkpoint: rule hash and version, raw
log position, rules log position, context edition and settings revision in force, and the
state with its state-format number, capped by `settings.checkpoint_bytes` (a rule whose state would exceed it is refused at
check). One restart rule: load the last checkpoint, re-read the raw log after its position, and
skip sealing any result or action whose key and revision is already at or below the rules log
head. If the engine does not know a checkpoint's state format (after an upgrade), it starts
that rule from the raw log at the checkpoint position minus the longest window plus lateness,
which is bounded. Target: back to live within 60 s at 20,000 points (a setting the stress test
measures). Check refuses a rule whose
windows x input rate x lateness exceed `settings.rule_state_budget`. A signed edit resets the
rule's window state by default; `carry_over: true` keeps compatible state (same windows and
inputs). Open incidents, cool-down clocks and budgets are always kept across an edit, so an
edit never raises a second ticket for an episode already open.

### 4.10 Counters
`delta(counter, window)` handles roll-over at the input's declared maximum and resets (a drop
larger than `reset_threshold` to near zero is a reset, counted from zero); any other decrease
is unknown, not negative production.

### 4.11 Calendars and time zones
Durations (`held(c, 1d)`) are elapsed event time. Calendar windows (`this day`,
`this shift`, `at 06:00`) use the site's time zone and calendar (data, effective-dated), so a
DST day has 23 or 25 hours and a shift crossing midnight is one shift.

### 4.12 Units
A rules pack, a pack kind of its own in its own folder (named in `site.toml`, read only by the
rules engine, so no existing pack loader or context record changes), holds: the unit
catalogue keyed by UCUM codes (as the mapping already stores `uom_ucum`), each unit with its
dimension and factor; display names and aliases ("rpm" -> "/min"); the unit of each numeric
attribute per kind; per-kind attribute values; and the state maps. Dimensions are an open list
(length, mass, currency, items, ...); annotated units such as `{EUR}` or `{bottles}` are
incompatible with each other unless the pack states a conversion, so EUR never silently
equals USD. Check
converts compatible units (atm vs bar) and refuses incompatible ones (bar + Cel) or unknown
codes. Each input declares the unit the rule expects; the model's unit is converted. Inputs
declare `sort` (default `reading`), so a rule never binds to a setpoint by accident, and no
rule attaches to a point whose sort is unsure (WANT 2a3a3b).

### 4.13 Determinism
Floating-point aggregates sum in log order (by sequence), so live, replay and recovery are
bit-identical. Expressions cannot read the wall clock, files, the network or randomness.

## 5. Functions

| Group | Functions |
|---|---|
| Value | within(x, target, tol), deadband_changed(x, band), last, previous, age |
| Window | sum, mean, min, max, count, first, last, stddev, percentile(p), range |
| Time-weighted | time_weighted_mean, integral (totaliser) |
| States | time_in(state), count_of(state), transitions(a, b), mean_time_between(state), mean_time_in(state) |
| Counters | delta, rate |
| Change | rate_of_change, deviation_from(setpoint), flatline(x, span, band) |
| Statistics | cp, cpk (LSL/USL from model or product), control-chart rules (Western Electric/Nelson, with subgroup size and baseline from settings or a named baseline period) |
| Business | lookup(kind, key, at) for orders, deliveries, batches |
| Sets | sum/mean/min/max/count over things, any/all/none/at least N |

State codes (which raw value means "running", "down", "changeover") come from a state map in
the model (data), so availability, MTBF and MTTR mean the same on every machine.

## 6. Triggers, alarms and the ISA-18.2 state model

Triggers (combined with OR): `on change of X` (with deadband), `on rise of C`, `on fall of C`,
`C held for D` (the rise of `held(C, D)`), `C, N times within D`, `A then B within D`, `A and not B within D` (absence),
`every D`, `at <calendar time>`, plus `hysteresis: {on, off}` on any comparison.

An alarm result follows the OPC UA Part 9 / ISA-18.2 states: normal, active-unacknowledged,
active-acknowledged, cleared-unacknowledged; and, separately tracked, shelved (with expiry),
suppressed by design (`suppress_when`, e.g. line stopped, start-up hold-off), out of service.
Every transition is a sealed record with actor and reason.

Incident events, by result kind:

| Result kind | Enter | Exit |
|---|---|---|
| flag | the first FINAL result with condition true (or provisional, if `act: early`) | the first final result with condition false |
| alarm (1B) | condition true for `on_delay`, then the first final result | condition false for `off_delay`, then the first final result |
| event | each final true result is its own incident, entered and exited at once | |

`on: enter` and `on: exit` actions follow these events; a provisional result never starts an
incident when the action is `act: final`. On- and off-delays and hysteresis
prevent chattering; first-out is recorded when several alarms start from one upset.

Acknowledgement is a sealed record: from a person through the front door (actor), or from a
business system (the CMMS ticket's state observed as a business record). Escalation
(`escalate after D unless acknowledged`) needs it.

Shipped rules compute EEMUA 191 / ISA-18.2 KPIs per audience position: alarms per 10 minutes,
flood periods, chattering, stale (active > 24 h), priority mix, time shelved and out of service.

## 7. Actions

| Action | Carried out by | Rules |
|---|---|---|
| notify, message | Kokonoe (a destination) | at-least-once delivery, deduplicated by action id |
| create_ticket, update_ticket | command gateway, business write package | create-intent shape (no external id yet; the target returns it, sealed); update references the created ticket |
| setpoint request | command gateway | write policy: allow-listed target, bounds, rate, two signers or a signed policy, expiry, refused if the machine is in local/manual |

- Piece 1A seals an ActionRequest as an engine-side intent only: principal ("rule <id>
  v<version>"), write-policy digest, target reference, action, parameter bytes, `valid_until`
  in event time and in wall time. Nothing is sent before piece 2.
- Piece 2 owns the gateway changes this needs, which exist nowhere today: a create intent with
  no external id (the target returns it, sealed), a standing approval under a signed write
  policy (today every request needs its own approver), wall-clock expiry from `valid_until`,
  and ledger retention (today 10,000 identities with no eviction, refusing all new commands
  when full).
- Budgets: per rule, per target and per site, each a setting. Over budget, requests are not
  sent and one sealed summary says "N suppressed". Rule requests use their own ledger budget, so
  a busy rule can never lock out a person's command.
- An unclear outcome is never retried; a person is told.

## 8. Records

All records 18 to 31 and the encodings below live in kyubi-core (its Encoder is crate-private
and Record is one closed enum); kyubi-rules-lang and kyubi-rules-engine use them.

Field types use the existing canonical encoder (ADR 0002): u8, u32, u64, i64, hash, bytes,
text. Encoding rules for every record below (known-answer tests in 1A0):
- **Times** are i64 milliseconds since the Unix epoch, UTC, like `TimestampMs` everywhere else.
- **Lists** are a u64 count followed by the items, as context rows already do. Lists keyed by a
  name are sorted bytewise by their key and a duplicate key is refused.
- **Optional** fields and **bools** follow the existing encoder: `option_tag` 0 none / 1 some,
  bool 0 false / 1 true.
- **Enums** are u8 starting at 1; 0 is refused. Adding a value later is allowed (old records
  never contain it).
- **f64** is the u64 of its IEEE-754 bits; NaN and infinities are refused (the evaluator turns
  them into unknown before sealing); -0 is written as +0.
- **Value** (tag u8): 1 unknown; 2 bool; 3 quantity (f64, unit text); 4 integer (i64, unit
  text; counts above 2^53 stay exact); 5 text; 6 thing (thing id text). The unit text is always
  the catalogue's canonical UCUM code (aliases resolved before sealing).
- **LogId** is (edge id text, log kind u8); **LogRef** is (LogId, sequence u64, never 0);
  **Position** is (LogId, sequence u64, 0 = nothing merged yet).
- **InstanceKey** and **WindowKey** as in section 4.8.
- **as_of** is a list of (name text, LogRef), sorted by name: the settings revision, rules pack
  revision, latest context snapshot and (1B) calendar revision in force, by record.
- Record size: a sealed record is at most 16 MiB (frame limit); `settings.checkpoint_bytes`
  must be below it.

Record codes continue the shared record-type namespace (today 1 to 17):

| Code | Record | Log | Fields, in order |
|---|---|---|---|
| 18 | Tick | rules | event_time i64; positions list of Position (sorted by LogId; a duplicate LogId is refused) |
| 19 | RuleResult | rules | site text; rule_id text; rule_def hash; binding_def hash; instance InstanceKey; window WindowKey; event_time i64 (window end, or the trigger's event time); result_key hash; revision u32; final bool; truth u8 (1 false, 2 true, 3 unknown, 4 not a flag); value Value (the value carried, e.g. for ticket text); complete bool; quality u8 (1 good, 2 uncertain); as_of; inputs list of InputLineage; decided list of (name text, truth u8 1 to 3); supersedes optional hash |
| (in 19) | InputLineage | | name text; log LogId; first_seq u64; last_seq u64; count u64; time_source u8 (1 origin, 2 wall, 3 backfill-origin, 4 mixed); digest hash (H("kyubi.rules.lineage/1", the record hashes in merged order)). Sorted by (name, LogId): an input read from several logs has one entry per log |
| 20 | RuleSkip | rules | site text; rule_id text; rule_def hash; instance InstanceKey; window WindowKey; reading LogRef; reason u8 (1 after close, 2 unit refused, 3 quality refused, 4 outside binding) |
| 21 | RuleHealth | rules | site text; rule_id text; instance InstanceKey; state u8 (1 ok, 2 inputs unavailable, 3 lagging, 4 refused); since i64; detail text |
| 22 | IncidentEvent | rules | incident_key hash; site text; rule_id text; instance InstanceKey; event u8 (1 enter, 2 exit, 3 confirmed, 4 retracted); result_key hash; result_revision u32 |
| 23 | ActionRequest | rules | action_id hash; site text; incident_key hash; action text; step u32; of_action optional hash (the create this updates); principal text ("rule <id> v<version>", at most 128, the ActorId limit); policy hash (write-policy digest, as the gateway stores it); target scope text; target instance text; target entity_kind text; target external_id optional text (absent for a create); expected_revision optional u64 (as the business action Revision); operation text; parameters bytes (canonical JSON, at most 1 MiB); valid_until_event i64; valid_until_wall i64 |
| 24 | ActionRetraction | rules | action_id hash; reason text; result_key hash |
| 25 | BudgetSummary | rules | site text; scope u8 (1 rule, 2 target, 3 site); scope_name text; from i64; to i64; suppressed u64; first_action hash; last_action hash |
| 26 | RuleCheckpoint | rules | rule_id text; rule_def hash; binding_def hash; positions list of Position; as_of; state_format u32; state bytes; state_digest hash |
| 27 | RuleDefinition | definitions | rule_id text; version u32; previous optional hash (def_hash it replaces); canonical bytes; def_hash hash; tests_digest hash; author text; reason text |
| 28 | BindingDefinition | definitions | site text; rule_id text; version u32; previous optional hash; canonical bytes; def_hash hash; author text; reason text |
| 29 | SettingsRevision | definitions | site text; previous optional hash; entries list of (name text, Value, effective_from i64); digest hash; author text; reason text |
| 30 | RulesPackRevision | definitions | edition text; previous optional hash; units list of (code text, dimension text, factor f64, offset f64, aliases list of text); attribute_units list of (kind text, attribute text, unit text); kind_values list of (kind text, attribute text, Value); state_maps list of (kind text, measure text, raw text, state text); digest hash |

Codes 31 to 63 are reserved for later kinds, added as new records (nothing above changes):
AlarmTransition, Acknowledgement, Shelve, CalendarRevision (1B); ActionOutcome, WritePolicy
(2); Signature, LifecycleState, Pin, RehearsalEvidence, Bundle, each pointing at a def_hash
(3); cross-site watermark (4); standby takeover (warm-standby piece). The context lane's own
future records take codes 64 and up. Rule ids are at most 48 characters, site ids at most 32.

## 9. Logs and delivery

- Two new log kinds with their own codes in genesis (1A0): **rules** (code 5: the plant's rule
  results, incidents, actions, checkpoints; single writer, the rules engine) and
  **definitions** (code 6: rule and binding definitions, signatures, rehearsal evidence). The
  existing derived log (code 2) stays the cloud's, as documented; nothing at the plant writes it.
- Destinations keep one bookmark per log they read. A destination package receives the rules
  log only if it declares the new capability `rules`; packages
  without it never see that log, so no existing package changes. Its layout then selects record
  kinds; Ticks and checkpoints are not delivered by default.
- Logs 5 and 6 are named `<edge>/rules` and `<edge>/definitions` (the manifest text form),
  with the box's own edge id: each box has its own chain of each; Nexo's definitions log is the
  company master (piece 3 syncs them). They live in their own folders outside `log_dir`, named
  in `site.toml` next to the main config (each WAL folder's manifest ties it to one LogId, and
  an older binary knows no kind 5 or 6). An older
  binary therefore starts on its raw log as before, and the Kyubi binary can be rolled back.
- The capability is declared like `context` today: label `rules-records`, version `1`; the host
  opens the rules LogId for a package only when it is declared. Rollback caveat: an older
  binary does not know the `rules` capability, so a destination whose manifest declares it is
  refused there until its manifest is rolled back too. Status says so by name.
- The definitions log holds rule, binding, settings and rules-pack definitions, and (piece 3)
  their signatures and states.
- Nexo has its own rules log for cross-site rules (piece 4).
- The warm standby is not designed yet; its piece adds a takeover record. Nothing here
  assumes it.

## 10. Rule lifecycle and governance

- Master copy: the definitions log inside Kyubi. Git is synced both ways: every rule, binding
  and test file is exported; a change arriving from Git or a ConfigMap is a proposal that is
  checked, replayed and signed before it runs.
- States: draft -> checked -> replay-only -> signed and active -> retired. Unsigned rules may
  replay; they never act. Signing needs a reason (Part 11: who, what, when, why).
- Diff is semantic ("floor 80 -> 85 on every filler"), not text.
- Per-site pinning: a site runs a named version until it adopts a newer one.
- Activation is gated by passing tests and a shown replay over a chosen period.
- ISO 22400 KPIs ship as named, versioned rule files; a site deviation is an explicit override
  file, never a copy, so cross-site comparisons stay honest.

## 11. Placement

A rule whose inputs and outputs are all at one site runs at that plant. A rule spanning sites
runs in Nexo on verified copies; a window there closes only when every site it needs has
delivered past its end, or after `late_up_to` with the result marked "incomplete: site X".
Actions go back as requests that the plant's box collects. Cloud requests never write directly.

## 12. Limits and performance

Targets: 20,000 points, 1,000 rules, 50,000 values a second at one site; evaluation lag p99
under 250 ms in steady state; restart from checkpoint within a stated time. A trigger index
maps channels to the instances they wake. Expression size and cost, state per rule, actions
per rule and site: all settings, checked when a rule is checked.

## 13. Deployment

The engine runs beside the collector and its local log (single writer of the rules log).
On Kubernetes, in the same pod or with the same persistent volume; with the warm standby, only
the lease holder will run rules and act (defined by the warm-standby piece). Rules arriving from a ConfigMap are proposals.

## 14. Expressions

CEL from a permissively licensed Rust crate that passes the dependency scan, pinned; first
candidate `cel-interpreter` (MIT), to be confirmed in 1A0 by the scan and a determinism test. Kyubi
adds its own type, unit and cost checker in front of it (CEL crates do not check units or
cost) and evaluates with three-valued semantics (section 4.4), not CEL's error absorption.
If no crate meets this, a small expression language of our own with the same syntax is the
fallback; the file format does not change either way.

## 15. Worked examples

- **A (owner's agitator rule)**: section 2.1 in full: one rule for every agitator, site names
  in the binding file, `within` for "about 200 rpm", seal pressure through `has part`, `not` on
  temperature with unknown handled, line output averaged over a 15-minute window ending at the
  trigger, a ticket on final results at most once per 8 hours, a close note on exit.
- **OEE (ISO 22400)**: four chained rules, each `for_each: line`: availability =
  time_in(running) / planned time; performance = ideal rate (model) x (good + reject) / time_in(running)
  (it computes run time itself; availability's ratio does not give it); quality = good / (good + reject) with `delta` on counters; oee = the product of the
  three results. A fifth rule takes `oee` and raises the flag "below floor for a day".
- **B (cross-site, piece 4)**: `for_each: site`, path `["supplies"]`, an expectation result
  "site B should follow" that is later confirmed or missed (absence trigger), a ticket at site
  A after one day.

## 16. Pieces

| Piece | Builds | Freezes |
|---|---|---|
| 1A0 | contracts only: log kinds 5 and 6, the f64 and Value encodings, every record of section 8 with known-answer tests, site id, window key and identity functions, rule / binding / settings JSON Schemas with every reserved key, the rules pack (units, attribute units, kind values, state maps), `site.toml`, the `rules` destination capability, CEL crate confirmed | everything hashed or stored |
| 1A1 | the evaluator: three-valued logic, sample-and-hold, quality and gaps, windows and closing, late data, as-of resolution, units, held(), triggers on change/rise/fall/every/hysteresis, for_each/across, core functions (value, window, time-weighted, states, counters, change), replay, checkpoints and restart, crash tests | nothing new |
| 1A2 | destinations' second bookmark on the rules log, example A (flag, sealing its action request) plus four unlike shipped rules proving the engine is generic: energy per unit made (a ratio of two totalisers), maintenance due by running hours (a counter over states), a rate-of-change flag on a temperature, and OEE with a fixed shift setting (one KPI among many, not the headline), the text view, RuleHealth "inputs unavailable", load test at 20,000 points x 1,000 rules, tutorial | nothing new |
| 1B | sequences, N within, absence and expectations, calendars, shifts, DST, batch windows, statistics and control-chart rules, the ISA-18.2 state model and alarm KPIs | nothing new |
| 1C | business lookups, the rest of the starter pack (ISO 22400 and the list in the research) | nothing new |
| 2 | actions carried out: notify, message, tickets (create-intent), setpoints, write policies, budgets, retraction | |
| 3 | lifecycle: definitions log, signing, semantic diff, Git sync, pinning, activation gate | |
| 4 | cross-site rules in Nexo | |
| 5 | Ask drafts rules from sentences, grounded in the model and checked | |

## 17. Changes to earlier decisions this specification makes

- ADR 0040 decision 2 and WANT 2b ("derived record", "one crate", "rule as a Git file"):
  results are records in the plant's rules log (kind 5), not the cloud's derived log; two
  crates (kyubi-rules-lang, kyubi-rules-engine); the definitions log is the master and Git is
  synced both ways (WANT amended 2026-11-17).
- ADR 0040 decision 14 (the runtime seals ticks): the rules engine seals ticks in its own log.
- ADR 0040 decisions 5 and 7 (two signers per write): a rule's actions run under a write
  policy signed once by two people; each request is not signed again (piece 2).

- ADR 0040 decision 16: result keys include the rule and binding definition hashes; incident
  and action keys do not, so an edit never raises a second ticket (section 4.8).
- ADR 0040 decision 11 and WANT 2b ("one result per rule") are kept: exactly one result per
  rule; several outputs are several chained rules (owner, 2026-11-17).
- WANT 2b ("no rule keeps its own state"): rules keep bounded state, sealed as checkpoints in the
  rules log, so state is still sealed records. Needs the owner's WANT edit.
- WANT 2a3a4 / 2b (Git as a read-only export): Git is synced both ways; a change from Git is a
  proposal. Needs the owner's WANT edit.
- Ontology and knowledge graph: rules do not get a learning flow of their own. Rule outcomes
  (inputs unavailable on things of a kind, measures never present, expectations confirmed or
  missed) are counted as evidence in the existing evidence-and-weights mechanism (WANT 2a3a4b),
  which already turns variance into proposals for the next edition.

## 18. Open points for later pieces (none changes anything frozen)

Answered in the brief of the piece named; listed so none is forgotten.

- 1A1: held() over unknown and gaps (unknown, never a reset to false); open incident with
  incomplete results stays open and RuleHealth reports it; sample-and-hold and sums by event
  time, ties by merged order; event time of instantaneous terms in a window = window end; the
  restart dedupe rule for every rules-log record; valid_until_wall = event time + valid_for
  mapped to wall time, never sealing time; empty windows (count 0, sum 0, mean/min/max
  unknown) and sealing only on change; tick alignment to UTC epoch; ticks during downtime;
  settings in a window read at each reading's event time; downstream rules close only after
  upstream is final; one window key across a chain (OEE); `across` aggregates with unknown
  members are incomplete and name them in RuleHealth; on an edit, open windows of the old
  version are sealed final as "closed by edit"; action renames refused while an incident is
  open; cooldown scope (rule, instance) and its sealed trace; which box of a site runs rules
  (one, until the warm-standby piece).
- 1B: alarm first-out groups, deadband, latching, severity mapping; shelving per instance;
  AlarmTransition carries the audience; expectation "missed" event; result selectors over many
  rules for alarm KPIs and shift handover; changeover as planned or unplanned (a setting);
  shifts in local time with DST.
- 1C: products, lots and orders as instances (InstanceKey tag 3); time-valued results (Value
  tag 7).
- 2: WritePolicy record; retraction CommandId = H("kyubi.rules.retract/1", action id); exit
  actions of suppressed incidents; budget periods; per-target budgets shared across sites
  (Nexo); `target` resolved through the binding.
- 3: Signature with Part 11 meaning, signer and time; RehearsalEvidence; Pin and Bundle; Git
  comments policy; `extends` for overrides; which version replay uses per period.
- 4: InstanceKey tag for (site, thing); Nexo's own site id and bindings; watermarks instead of
  per-second ticks; "incomplete: site X" field.
- Warm standby: takeover record with fencing of diverging revisions.
