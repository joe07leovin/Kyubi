# Naming from behaviour

Status: design, agreed with the owner step by step on 2026-11-19. Lane brief:
naming-evidence (removed, in git history). Ideas taken (with credit) from the owner's Rosetta document:
the analysis ladder, events as free tests, abstention, binding decay, the unit-ratio signature,
the evidence-strength ladder.

## In one line
Tags whose names say nothing get named from how their values behave, weighed with every other
clue by the engine that already exists, and a person confirms; "unknown" is an honest answer.

```
                       PACKS (data, swappable, none required)
   ontology (measures, machine types) · naming pack · unit pack · pattern pack
                                       | read at start, live swap
SOURCES -> collection (normal, read-only) -> SEALED LOG
                                       | CQRS read side, no second path
PROFILER per tag, constant memory
   floor: min/max, distinct values, rises/resets, change rate, steps, jitter, flat-too-long
   tracking (pack-assigned tags): one-frequency DFT (Goertzel)
   sweep (fast tags, on schedule or on a CUSUM shift): full FFT
                                       | numbers only
CLUE MAKERS (pack rules)
   shape · event (CUSUM onsets, who reacted, order, delay) · group (inside candidate groups
   only) · unit (steady ratio -> a question)
                                       |
WEIGHING (existing evidence engine, new clue types)
   -> proposal: name, machine, measure, confidence, plain "why" -- or Unknown + reason
                                       |
FORM "Tag names" / MODEL screen -> a person confirms, corrects, or is asked "start pump 7?"
   confirmation = sealed record with its evidence kind; corrections teach the weighing
```

## States
- Name: unknown -> proposed -> confirmed (evidence kind) -> to re-confirm (maintenance, drift,
  unit question) -> confirmed; or rejected with a reason.
- Data: every reading kept and sealed whatever the name state; flagged while unconfirmed.

## Evidence kinds, strongest first (order is pack data)
Injected test signal; a start done on request and seen; a passive start seen; a work-order
match; a drawing; two people attesting. A minimum per machine type is a setting.

## Limits stated plainly
- Frequency analysis helps only where samples come fast enough; slow or report-by-exception
  tags get the floor rung only.
- Two identical sensors on one pipe cannot be told apart by behaviour; a drawing or a person
  decides, and Kyubi says so.
- Kyubi never acts on the plant to name a tag; "make it move" asks a person.
