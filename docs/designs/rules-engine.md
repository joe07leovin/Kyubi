# Rules engine: technical design

Status: agreed with the owner 2026-11-16/17. Source decisions: docs/adr/0040 (2, 3, 9 to 17),
WANT 2b. This page is the end state of piece 1 plus what later pieces add; the lane brief
(tasks/lanes/rules-engine.md) says what piece 1 builds.

## 1. What a rule is

A rule turns sealed readings into a sealed result. It names things by meaning (the model),
never by tag; it cannot touch files, the network or the wall clock; it can be wrong, but it
can never slow collection, invent data, or act twice.

## 2. The rule file: one strict-YAML file per rule

`rules/<id>.yaml`, the same file at every site and in every environment, tracked in Git.

```yaml
rule: "line-oee-down"
version: 3
about: "Line 2 OEE below the floor for a day"
take:
  machines: { every: "machine", on: "line 2" }
  good:     { from: "machines", measure: "good count" }
  rejects:  { from: "machines", measure: "reject count" }
  running:  { from: "machines", measure: "state", is: "running" }
  planned:  { one: "line", name: "line 2", measure: "planned time" }
let:
  availability: "running.duration / planned"
  quality: "good.sum / (good.sum + rejects.sum)"
  oee: "availability * performance(machines) * quality"
when:
  condition: "oee < settings.oee_floor"
  held_for: "1d"
  every: "15m"
  late_up_to: "2h"
result:
  flag: "line 2 OEE low"
  value: "oee"
```

Strict YAML: published schema, keys in a fixed order, strings quoted, no anchors, aliases,
tags or implicit types. Anything else is refused with the cause. People never write this by
hand: Ask or the editor produce it.

The readable text form is a view of the same rule and round-trips exactly:

```
rule "line-oee-down" version 3
about "Line 2 OEE below the floor for a day"
take  machines = every machine on line 2
      good = machines: good count   ...
let   oee = availability * performance(machines) * quality
when  oee < settings.oee_floor held for 1d, every 15m, late up to 2h
result flag "line 2 OEE low", value oee
```

### Grammar (text view)

```
rule      := "rule" ID "version" INT about take+ let* when result request?
take      := NAME "=" selector [":" measure]
selector  := "every" KIND [("on"|"in") PLACE] ["where" CEL]
           | "one" KIND STRING
           | relation-path                      (cross-site paths: a later piece)
measure   := MEASURE [SORT]                     (SORT: reading | setpoint | state | alarm)
let       := NAME "=" CEL
when      := trigger ("," trigger)*
trigger   := "on change of" NAME | CEL "held for" DURATION
           | "every" DURATION   | "late up to" DURATION
result    := ("value" | "flag" | "event") STRING ["," "value" NAME]
request   := "request" ACTION "to" TARGET ":" TEMPLATE   (reserved; refused until piece 2)
```

`settings.<name>` reads a site setting; thresholds are never numbers inside a rule.

## 2b. Functions over time: what formulas can use

CEL alone works on single values; manufacturing formulas need history. The engine provides a
fixed, documented function set over a `take` input and a window (`last 1h`, `this shift`,
`since <event>`), each deterministic and bounded:

| Group | Functions |
|---|---|
| Window aggregates | sum, mean, min, max, count, first, last, stddev, percentile(p) |
| Time-weighted | time_weighted_mean, integral (totaliser: flow -> volume, power -> energy) |
| States | time_in(state), count_of(state), transitions(from, to), mean_time_between(state), mean_time_in(state) (MTBF, MTTR) |
| Counters | delta (handles reset and roll-over at a declared maximum), rate |
| Change | rate_of_change, deviation_from(setpoint), held_for(condition) |
| Statistics | cp(lsl, usl), cpk(lsl, usl), control-chart rules (Western Electric / Nelson) returning which rule fired |
| Business joins | lookup of business records by key and time (orders, due dates, deliveries) for OTIF and lead time |

Shift and calendar windows come from a site calendar (data). Units follow each function
(integral of m3/h over hours gives m3). Each function has hand-worked tests.

### Starter pack (data, shipped as rule files)

OEE, availability, performance, quality, TEEP, MTBF, MTTR, first-pass yield, scrap rate,
throughput, cycle time, takt time, schedule attainment, OTIF, energy per unit, totaliser,
Cpk, control-chart alarm, alarms per hour (ISA-18.2), batch cycle time and batch yield. Each
file has a worked example as its test. Industry packs (food, pharma, water) come later, the
same way the ontology grows.

## 2c. Triggers, logic and actions

A rule is condition logic plus actions, not only a formula.

**Logic.** Conditions combine with `and`, `or`, `not`, `xor` (exactly one of two), and
`any of`, `all of`, `none of`, `at least N of` over a selection ("at least 2 of the 3 pumps
on line 2 are down"). Comparisons on any value, state or setting. Parentheses group.

**Triggers** (one or several per rule, combined with `or`):

| Trigger | Meaning |
|---|---|
| `on change of X` | X changed |
| `on rise of C` / `on fall of C` | condition C became true / became false (edges) |
| `C held for D` | C stayed true for duration D |
| `C, N times within D` | C happened at least N times inside D (counts) |
| `A then B within D` | A happened, and then B within D (sequences) |
| `C with hysteresis` | on above 80, off below 75: no chattering (band is data) |
| `every D` / `at <calendar time>` | schedules from sealed ticks and the site calendar |
| `late up to D` | how long late data still counts |

**Actions** (a rule may have several, each with its own condition):

| Part | Meaning |
|---|---|
| `on enter` / `on exit` | act when the condition starts and again when it clears (raise, then clear) |
| `if <condition> then <action> else <action>` | conditional actions (severity high: ticket; else: notify) |
| several actions | ticket, notification, message to a broker topic, setpoint request: each its own line |
| `escalate after D unless acknowledged` | a further action if nobody acknowledges in time |
| `at most once per D` | cool-down, so one fault does not raise a ticket a minute |
| result feeds another rule | chaining through the rule graph (no loops allowed) |

Every action is a sealed request with an identity (rule, version, trigger, action), so it is
never carried out twice. Actions that touch a machine or a business system go through the
command gateway with signatures and read-back; a notification or broker message goes through
Kokonoe. Piece 1 builds all logic and triggers and defines actions in the file format; it
seals action requests but does not carry them out (piece 2 does).

## 3. From file to running code (all Rust, no LLM)

```
YAML -> parse -> resolve ----------> check -------------> plan ---------------> engine
        tree     names -> channels   units, types,        trigger index,         runs it
                 via Context-        acyclic graph,       windows, compiled
                 Resolver            settings exist       CEL, rule hash
```

- **Resolve:** a selector becomes the set of channels whose mapping says so. A name that
  matches nothing is an error naming it. A new pump mapped later joins the rule on the next
  plan, with no rule edit.
- **Check:** CEL expressions are type-checked; units travel with values (bar + bar is fine,
  bar + degC is refused); the dependency graph of named values must be acyclic; every
  `settings.*` exists; expression size and cost are bounded.
- **Plan:** a trigger index (which channels wake which rules), window definitions, compiled
  expressions, and a fingerprint of the canonical parsed rule. The fingerprint is what is
  signed: reformatting a file does not make a new rule.

## 4. The engine

- **A reader of the sealed log with its own bookmark**, like a Kokonoe destination. It never
  sits in the collection path; if it falls behind it catches up; its lag shows in status.
- **Loop:** for each new sealed record, look up the rules it wakes, update their state, and
  when a trigger fires evaluate in dependency order and seal the result.
- **Results** go to the derived log (`LogKind::Derived`) as records carrying rule id, version,
  trigger record and the positions of every input: a full audit trail. Raw records are never
  changed. Every destination can receive results through its normal bookmark.
- **Exactly once:** a result's identity is rule id + version + triggering record. After a crash
  the engine resumes from its bookmark; re-evaluating a sealed trigger is a no-op.
- **State** (windows, running sums, "held since") is rebuilt from the log on start and bounded
  per rule; there is no second database.

## 5. Time

- **Event time:** windows and durations use each reading's own time.
- **Sealed clock ticks** (the interval is a setting) drive `every` and `held for`, so schedules
  work with no other data and replay is identical. Rule logic never reads the wall clock.
- **Late data:** a reading inside `late up to` re-evaluates its window; the new result is
  sealed as a correction naming the result it supersedes. Later than that: no re-evaluation,
  and the skip is recorded.

## 6. Replay

The same engine runs over a stored range with outputs off: "what would this rule have
produced over the last 30 days?" Same code, same results as live. A change to a rule shows a
before/after replay before it is signed.

## 7. Placement

Derived, not written in the file. A rule whose inputs all come from one site runs at that
plant, so it keeps working if the internet drops. A rule spanning sites runs in Nexo on the
verified copies, waits until every site it needs has delivered past a window's end, and marks
a result "incomplete: site X missing" after the lateness limit. Actions go back down as
requests that a plant's box collects.

## 8. Actions (piece 2)

`request` produces an intent for the command gateway: a signed write policy, read-back, never
sent twice; an unclear result goes to a person. Rules never call a machine or a business
system themselves.

## 9. Safety and code rules

CEL comes from a permissively licensed crate that passes the dependency scan (rules.md 15):
deterministic, no I/O, always terminates; expression size and cost limits are settings.
Hostile input (cycles, huge or endless expressions, unknown names, unit mismatches, bad YAML)
is refused at check with the cause. The crate follows the audit's code rules: typed errors
with causes, `#[expect(reason)]`, Debug, `# Errors` docs, no blocking work on async workers,
one injected clock, one public path per item. No kind, vendor or tag in the code.

## 10. Pieces

1. Single-site rules: language, YAML, parse/resolve/check/plan, engine, ticks, late data,
   replay, the OEE example. (now)
2. Requests through the gateway; ticket writers for business systems.
3. Versions, approvals and signatures inside Kyubi, reached through the front door.
4. Cross-site rules in Nexo. Then the owner's example works end to end.
5. Ask drafts rules from sentences.
