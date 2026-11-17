# Rules engine, first piece: rules that read meaning, run on sealed data, and replay the same
Status: BRIEF

Branch: main-work/rules-engine, from origin/main. One commit per part. Never push to main.
Prompt: `Read rules.md and tasks/lanes/rules-engine.md and build it.`

## Brief
Goal: WANT 2b and docs/adr/0040 (decisions 2, 3, 9 to 17 are already decided: read them
first and follow them). Owner, 2026-11-16: "We need to start the rules engine." The target
the design must serve (owner's example): "if site A's OEE or OTIF stays down for more than a
day, raise a ticket, and expect site B, which A supplies, to follow".
Covers, single site: the rule language, parse, resolve, check, plan, the engine loop as a
log reader with its own position, derived values and flags sealed as records, sealed clock
ticks, event-time windows with a lateness limit, replay with outputs off, the rule graph.
Does not cover: writes or action intents (the command gateway and signing come next),
cross-site rules (they need Nexo), Ask, signing of rules, the web screen.
Build on: docs/designs/rules-engine.md (the technical design: read it first); ADR 0040; the generic context shape now on main (kinds, relations, attributes via
ContextResolver: rules name things by meaning, never raw tags); the egress host as the model
of a log reader with a bookmark; kyubi-core's record and derived-record types; the stress
tool for the load cases.
Change:
1. One crate, kyubi-rules. The rule language: `when` (a change, a condition held for a
   duration, a schedule), `take` (names from the model: kinds, relations, measures, e.g.
   "every pump on line 2: outlet pressure"), `do` (a CEL expression: deterministic, no I/O,
   always ends; pick a permissively licensed CEL crate and say why), `result` (a named value
   or a flag). Rules are files; decide and document their layout.
2. parse -> resolve (names to channels through ContextResolver; a name that matches nothing
   is an error naming it) -> check (units, types, acyclic graph) -> plan (trigger index,
   windows, compiled expressions, a rule hash).
3. The engine reads sealed records from its own bookmark, runs rules in dependency order,
   and seals each result as a derived record carrying rule id, version and the positions of
   its inputs. Exactly one result per trigger, also after a crash (decision 16). It never
   slows collection; its lag shows in status.
4. Time from records only: sealed clock ticks drive schedules and durations ("for more than
   a day"); late readings within the lateness limit re-evaluate and seal a correction that
   names what it supersedes; later ones are recorded as skipped.
5. Replay: a rule runs over a stored range with outputs off and gives the same results as
   live. A command shows what a rule would have produced over the last N days.
6. Shipped example rules as data: OEE from machine state, good count and reject count
   (availability x performance x quality) as a named value; "OEE below a set level for more
   than one day" as a flag. Tutorial docs/tutorials/rules-engine.md with a simulator.
What breaks (each needs a test):
- load: 2,000 points changing fast, 50 rules: lag stays bounded, nothing skipped.
- kill: the engine killed many times: each trigger has exactly one result.
- late data: backfilled readings inside and outside the lateness limit.
- hostile: a rule with a cycle, an endless or huge expression, a name that matches nothing,
  a unit mismatch: each refused at check with the cause.
- a month: windows and state are bounded per rule; nothing grows without a limit.
Settings, not code: lateness limits, tick interval, OEE levels, every threshold.
Code rules: as in tasks/lanes/nexo-link.md (typed errors with causes, #[expect] with reasons,
Debug, # Errors docs, no blocking work on async workers, one injected clock, one public path).
Don't: read the wall clock in rule logic; write to any machine or business system; name a
vendor or a fixed kind in shared code; add a pipeline editor.
Check: python tools/build_setup.py -- cargo fmt --check; clippy -D warnings;
`cargo test --workspace` (name every test your storage refuses); the tutorial.

## Added 2026-11-17 (owner): every rule is stored as YAML, for Git sync
- The stored, versioned, synced form of a rule is one YAML file per rule, under a published
  schema, so standard Git and GitOps tools can diff, review and sync rules. People still never
  write YAML by hand: Ask and the editor produce it.
- Strict YAML only: no anchors or aliases, no tags, strings quoted, no implicit types (no
  "yes" becoming true, no "1.10" becoming 1.1), keys in a fixed order. Anything else is
  refused with the cause.
- The readable rule language (when / take / let / result / request) is a view of the same
  rule: parse(text) and render(YAML) round-trip exactly; a test proves it for every shipped
  rule and for generated rules.
- What is signed and hashed is the canonical form of the parsed rule (normalised YAML bytes),
  so two files that mean the same rule have the same fingerprint, and a reformatted file is
  not a new rule.
- Kubernetes friendly: rules can be delivered as files from a ConfigMap or a Git repository
  that the site pulls; a rule from Git is still checked and must be signed before it runs.

## Consolidated 2026-11-17 (reviewer, after the owner's questions): these replace any earlier wording
1. Sections of a rule: `rule` (id, version), `about` (one plain sentence), `take` (inputs),
   `let` (CEL formulas; this replaces `do` above), `when` (trigger), `result` (value, flag or
   event), `request` (reserved in the schema now, refused in this piece: writes come later).
2. Selectors by meaning: `every <kind> [on|in <place>] [where <CEL condition>]`, `one <kind>
   "<name>"`, and relations from the model (for example "the sites that A supplies", which is
   parsed and refused in this piece as cross-site). A measure may name its sort (reading,
   setpoint). Units travel with values; a unit mismatch is refused at check.
3. Triggers: `on change of <name>`, `<CEL condition> held for <duration>`, `every <duration>`,
   `late up to <duration>`. Thresholds are `settings.<name>`, never numbers written in a rule.
4. Files: one strict-YAML file per rule, named by the rule id (`rules/<id>.yaml`), the same
   file in every environment and at every site, so one rule can be promoted from test to
   production or rolled back on its own. Never several rules in one file.
5. Results are sealed records like any reading: every destination can receive them through
   its normal bookmark with no extra code. Rules do not care which source a value came from
   (OPC UA, Modbus, SAP...): they read the model.
6. Where a rule runs is derived from its inputs and not written in the file; this piece runs
   single-site rules only.
7. Generic and reusable: no kind, vendor or tag in the engine's code; the engine is a library
   fed through sockets (log reader, clock, settings) so the plant, Nexo, tests and replay use
   the same code. The CEL crate must pass `python tools/checks.py security` (rules.md 15).

## Added 2026-11-17 (owner): every common manufacturing formula, not only OEE
8. Build the whole function set in docs/designs/rules-engine.md section 2b (window
   aggregates, time-weighted and integral, state times and MTBF/MTTR, counters with reset and
   roll-over, rate and deviation, Cp/Cpk and control-chart rules, business-record lookup by
   key and time) with windows from a site calendar (data), units carried through.
9. Ship the starter pack of section 2b as rule files (data), each with a hand-worked example
   as its test. OEE is one of them, not the only one.
What breaks, added: a counter that resets or rolls over mid-window; a state that never
changes in a window; an empty window; a percentile of one value; Cpk with zero spread; a
business lookup with no matching record. Each gives a defined result or a recorded "no
value", never a crash or a made-up number.

## Added 2026-11-17 (owner): triggers, logic and actions, not only formulas
10. Build design section 2c fully: and, or, not, xor, any/all/none/at least N of; triggers on
    change, on rise, on fall, held for, N times within, A then B within, hysteresis, every, at
    calendar time, late up to; several triggers per rule.
11. Actions in the file format now (so files never change later): on enter / on exit,
    if-then-else, several actions per rule, escalate after D unless acknowledged, at most once
    per D, chaining through the graph. This piece seals each action as a request with its
    identity and carries none out (piece 2 does).
What breaks, added: a flapping signal with and without hysteresis (no chattering results);
"A then B" with B arriving late; "N times within D" across a restart; an action whose
cool-down spans a crash (still at most once); xor and at-least-N truth tables, each tested.

## Added 2026-11-17 (owner's example; ship it as a rule file with a test)
"When the agitator is at 200 rpm and the seal is at 20 atm and the temperature is not below
15, check line 1 output; if the output is below the set limit, raise a ticket in the CMMS."
- Conditions: speed about 200 rpm and seal pressure about 20 atm (tolerance bands are
  settings) and not (temperature < 15 degC), held for a set time.
- Check: line 1 output averaged over a window, compared with settings.line1_output_floor.
- Action: if below, a request "ticket to cmms" (sealed, not carried out in this piece), at most
  once per a set period; on exit, a close note request.
- Tests: each condition alone false gives no request; all true and output above the floor
  gives none; all true and output below gives exactly one; a blip shorter than the hold time
  gives none; units (rpm, atm, degC) are checked; a crash mid-way gives still exactly one.

## Result
