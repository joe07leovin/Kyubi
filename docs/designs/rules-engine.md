# Rules engine: specification v1.1

Status: draft for the owner's review, 2026-11-17. Nothing is built from this until the owner
has read it. It replaces the earlier rules-engine design page. Sources: ADR 0040 (decisions 2,
3, 9 to 17, amended in section 17), WANT 2b, 2a3a3b, 5; the owner's decisions of 2026-11-16/17;
two independent design reviews (20 and 14 findings; v1.1 answers the second); research on
current tools and standards (ISA-18.2 / IEC 62682, EEMUA 191, OPC UA Part 9, ISO 22400-2,
ISA-88/95, 21 CFR Part 11 / Annex 11 / GAMP 5 / ALCOA+, IEC 62443).

Everything in sections 2 to 9 is frozen by piece 1A0: it is hashed into sealed records, log
genesis or stored rule files, so later pieces may only add, never change it.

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
  rule's result: `of: { result: "<rule id>" }` (rules chain through results; the graph must be
  acyclic).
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
id: "agitator-line1-output"           # file name; stable for life
version: 4                            # bumped on every signed change
about: "Line 1 output below its floor while AG-101 runs at speed and seal pressure"
rationale:                            # ISA-18.2 rationalization; required for alarms
  cause: "..."
  consequence: "..."
  response: "..."
owner: "role:process-engineer"
audience: "position:line-1-console"   # who receives it; EEMUA KPIs are per position
priority: "medium"                    # low | medium | high | urgent (alarm rules)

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
  check: { span: "15m", ends_at: "trigger" }

when:                                    # triggers only wake evaluation (combined with OR)
  - { on_change: ["speed", "seal", "temp"] }
  - { every: "1m" }
late_up_to: "2h"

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

### 2.2 The per-site binding file

`rules/<id>.<site>.bind.yaml` supplies everything site-specific (a `{ thing: "<name>" }` is
resolved to that thing's stable id, so `this.line == binding.line` compares ids; a quantity
literal is "<number> <UCUM code>"), so the rule file is identical
at every site: place names, targets, per-site settings. A rule with no binding at a site does
not run there.

```yaml
schema: "kyubi.binding/v1"
rule: "agitator-line1-output"
site: "plant-a"
binding: { line: { thing: "line 1" }, speed_target: "200 /min", seal_target: "20 atm" }
```

### 2.3 Settings and thing attributes

- `settings.<name>`: site settings, effective-dated (section 4.7).
- `this.<attribute>` and relations (`this.line.output_floor`): attributes from the model, so
  per-thing limits (a tank's high limit, a machine's ideal rate, a product's LSL/USL) live in
  the model, not in rules. Lookup order: thing, then its kind, then product or recipe in force,
  then site setting; a missing value makes the expression unknown, never zero. Attribute values
are typed quantities (number with a UCUM unit), text or a thing reference; today's snapshot
fields are text, so 1A0 adds a typed attribute encoding. Product or recipe in force is a
business lookup (piece 1C); until then the lookup skips that step.

### 2.4 Tests beside the rule

`rules/<id>.test.yaml`: named cases of input series and expected results and actions (like
Redpanda Connect unit tests). Check runs them; a rule without passing tests cannot be signed.

### 2.5 Readable text view

A text form (`rule ... take ... let ... when ... result ... do ...`) is rendered from the YAML and
parsed back; canonical YAML -> text -> canonical YAML is byte-identical. Canonical YAML has
fixed key order, quoting and spacing and no comments; comments are not part of a rule (use
`about` and `rationale`). It is what people and Ask read.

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
`settings.max_source_skew` of its receive time (`t_wall`); otherwise `t_wall`. Every result
records which was used. Sealed clock ticks (below) give "now" in event time.

### 4.2 Sealed ticks
The collector seals a tick record every `settings.tick_interval` (default 1 s) into the raw
log. Ticks drive `every`, `held(...)`, windows and timeouts, so replay is identical. Ticks and all
rule record kinds are behind a destination capability gate (as `context` is today): a package
that does not declare it never receives them. Logs sealed before ticks existed have no ticks;
replay refuses a range without ticks, naming the range, instead of guessing time.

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
unknown, so nothing fires; a separate shipped rule raises "inputs unavailable" for any rule
whose result stays incomplete longer than a setting, so missing data is never silent.

### 4.5 Windows and closing
A window has a span and an end (`trigger`, `tick`, a calendar boundary, a batch or event). It
is closed when the latest sealed tick passes its end plus `late_up_to`. Before that its result
is provisional; at close it is final.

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

### 4.8 Identity and exactly once
- result key = H(rule id, instance key, window key), where the window key is the
  window's start and end in event time (or the trigger record for edge triggers); each sealed
  result also carries a revision number: provisional 1, 2, ... and final; a superseding result
  has the same key and the next revision, so "which record is current" is never ambiguous
- incident key = H(rule id, instance key, window key of the first FINAL true result), so late
  data that only moves a provisional result cannot create a second incident; with `act: early`
  the early action is keyed on the provisional window key and is retracted if no final incident
  confirms it
- action id = H(incident key, action name, step), step = 0 for the first action and 1, 2, ...
  for each escalation step; SHA-256, 64 hex characters (fits CommandId)
The rule version is recorded in each record but is not part of incident or action identity:
editing a rule does not raise a second ticket for the same incident. Cool-downs and budgets
key on rule id and instance.

### 4.9 State and checkpoints
State per instance is bounded: windows, held-since, counts, last values, cool-down clocks.
Every `settings.checkpoint_interval` the engine seals a checkpoint: rule hash and version, raw
log position, rules log position, context edition and settings revision in force, and the
state, capped by `settings.checkpoint_bytes` (a rule whose state would exceed it is refused at
check). One restart rule: load the last checkpoint, re-read the raw log after its position, and
skip sealing any result or action whose key and revision is already at or below the rules log
head. Target: back to live within 60 s at 20,000 points (a setting the stress test measures). Check refuses a rule whose
windows x input rate x lateness exceed `settings.rule_state_budget`. A signed edit resets the
rule's state by default; `carry_over: true` keeps compatible state (same windows and inputs).

### 4.10 Counters
`delta(counter, window)` handles roll-over at the input's declared maximum and resets (a drop
larger than `reset_threshold` to near zero is a reset, counted from zero); any other decrease
is unknown, not negative production.

### 4.11 Calendars and time zones
Durations (`held(c, 1d)`) are elapsed event time. Calendar windows (`this day`,
`this shift`, `at 06:00`) use the site's time zone and calendar (data, effective-dated), so a
DST day has 23 or 25 hours and a shift crossing midnight is one shift.

### 4.12 Units
A unit catalogue pack keyed by UCUM codes (as the mapping already stores `uom_ucum`) gives each
unit its dimension and factor; display names and aliases ("rpm" -> "/min") are data. Check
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

New record kinds, codes and canonical encodings fixed in 1A0 with known-answer tests:

| Record | Log | Holds |
|---|---|---|
| Tick | raw | event time of "now" |
| SettingsRevision | raw | settings changed, effective-from time, digest (replay reads settings as of) |
| CalendarRevision | raw | site time zone, shift pattern, planned-time calendar, effective-from |
| UnitCatalogueRevision | raw | the unit pack edition in force, effective-from |
| RuleResult | rules | key, revision (provisional n / final), value, quality, lineage |
| RuleSkip | rules | late reading not applied, and why |
| IncidentEvent | rules | enter / exit of an incident (table in section 6) |
| ActionRequest, ActionRetraction | rules | engine-side intents (section 7) |
| ActionOutcome | rules | what the gateway or Kokonoe reported back (piece 2) |
| AlarmTransition, Acknowledgement | rules | ISA-18.2 states (1B; codes reserved in 1A0) |
| BudgetSummary | rules | "N requests suppressed" |
| RuleCheckpoint | rules | section 4.9 |
| RuleDefinition, BindingDefinition, RehearsalEvidence | definitions | rule and binding files, signatures, replay evidence |

The state map (raw value -> running/down/changeover) and typed attributes travel in the context
snapshot records that already exist, with a new typed-attribute field. Digests are SHA-256.

Lineage in each result: rule id, version, instance key, trigger record, event-time source, and
per input the first and last sequence, the count and a digest of the readings used, plus the
truth value of each sub-condition ("why did this fire"), without listing every reading.

## 9. Logs and delivery

- Two new log kinds with their own codes in genesis (1A0): **rules** (code 5: the plant's rule
  results, incidents, actions, checkpoints; single writer, the rules engine) and
  **definitions** (code 6: rule and binding definitions, signatures, rehearsal evidence). The
  existing derived log (code 2) stays the cloud's, as documented; nothing at the plant writes it.
- Destinations keep one bookmark per log they read; a destination's layout selects which
  record kinds of which logs it receives. Ticks and checkpoints are not delivered by default.
- The definitions log holds rule and binding definitions, their signatures and states.
- Nexo has its own rules log for cross-site rules (piece 4).
- With the warm standby, the new active box starts its own rules log chain, recorded as "took
  over from box A at rules record N", exactly as the raw log does; Nexo stitches both.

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
the lease holder runs rules and acts. Rules arriving from a ConfigMap are proposals.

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
  time_in(running) / planned time; performance = ideal rate (model) x (good + reject) / run
  time; quality = good / (good + reject) with `delta` on counters; oee = the product of the
  three results. A fifth rule takes `oee` and raises the flag "below floor for a day".
- **B (cross-site, piece 4)**: `for_each: site`, path `["supplies"]`, an expectation result
  "site B should follow" that is later confirmed or missed (absence trigger), a ticket at site
  A after one day.

## 16. Pieces

| Piece | Builds | Freezes |
|---|---|---|
| 1A0 | contracts only: log kinds 5 and 6, every record encoding of section 8 with known-answer tests, identity functions, rule and binding JSON Schemas with reserved keys, unit catalogue format and pack, typed attributes, tick sealing and the destination capability gate, CEL crate confirmed | everything hashed or stored |
| 1A1 | the evaluator: three-valued logic, sample-and-hold, quality and gaps, windows and closing, late data, as-of resolution, units, held(), triggers on change/rise/fall/every/hysteresis, for_each/across, core functions (value, window, time-weighted, states, counters, change), replay, checkpoints and restart, crash tests | nothing new |
| 1A2 | destinations' second bookmark on the rules log, example A (flag, sealing its action request), OEE with a fixed shift setting, the text view, "inputs unavailable" rule, load test at 20,000 points x 1,000 rules, tutorial | nothing new |
| 1B | sequences, N within, absence and expectations, calendars, shifts, DST, batch windows, statistics and control-chart rules, the ISA-18.2 state model and alarm KPIs | nothing new |
| 1C | business lookups, the rest of the starter pack (ISO 22400 and the list in the research) | nothing new |
| 2 | actions carried out: notify, message, tickets (create-intent), setpoints, write policies, budgets, retraction | |
| 3 | lifecycle: definitions log, signing, semantic diff, Git sync, pinning, activation gate | |
| 4 | cross-site rules in Nexo | |
| 5 | Ask drafts rules from sentences, grounded in the model and checked | |

## 17. Changes to earlier decisions this specification makes

- ADR 0040 decision 16: identity no longer includes the rule version for incidents and actions
  (section 4.8); the version is recorded in each record. Amended in the ADR with this piece.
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
