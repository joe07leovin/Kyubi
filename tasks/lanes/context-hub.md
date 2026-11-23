# Context hub: the one writer of the model, fed by evidence
Status: BUILT 2026-11-23, waiting for review (owner-approved concept via the reviewer: the
context engine is the ontology hub and the single owner; producers only submit evidence)

Branch: main-work/context-hub, from origin/main. Backend only. Never push to main.

## Target
An Evidence contract (subject, claim, value, source, weight, reasons, at, by); the hub
(`kyubi-context-hub`, an engine library depending on contracts only) folds evidence per
subject and claim into one decision with its why, sends close calls to a person, lets a
person's confirmation win, seals evidence and changed decisions, and rebuilds the same model
from its sealed log. Producers submit through a port, wired by adapters at the composition
root. Look ops `why {subject}` and `evidence_conflicts`.

## Design (decisions, the safer option)
| # | Decision |
|---|---|
| 1 | The contract lives in kyubi-context-contract (`evidence`): `ContextEvidence` and `ContextDecision` as named kinds owned there, and the `EvidencePort` trait. |
| 2 | Per subject and claim the hub keeps each source's latest claim; a value's score is the sum of its sources' weights times the setting for that source; the leader decides; a runner-up at `conflict_ratio` of the leader or more is a conflict for a person. A person's claim is not weighed: it wins, and no producer moves it again. |
| 3 | Folding one piece of evidence costs one step plus one per source, whatever the hub holds (counted, `work`). The same claim again changes and seals nothing. |
| 4 | Decisions are derived, never read back: replay folds the sealed evidence again; the last sealed decision of each subject equals the rebuilt one (tested at 100,000 subjects). |
| 5 | The hub's log is its own (`context-hub` beside the state store, a derived log). A person's confirmations are sealed with who when a mapping change is applied; the producers are caught up through their adapters when the hub is asked (`why`, `evidence_conflicts`): the naming pattern's guesses, the maths profiler's proposals for the tags at the head of the list, the document engine's findings, learning's relations. Unchanged claims seal nothing. When those engines publish on the bus, the same adapters take their results as they come. |
| 6 | The hub writes no mapping yet: the mapping stays the model's store, written by a person's reviewed change; the hub records and decides. Moving placements to be written only from the hub's decisions is the next step (it changes the mapping's write path, a brief of its own). |

## Result
| Piece | Proof | Commit |
| --- | --- | --- |
| Evidence contract, hub (settings, fold, why, conflicts, replay), Look `why` / `evidence_conflicts`, composition-root adapters and wiring | context-contract evidence round trip and bounds; hub 4 ok (agreeing sources decide, a close call is a conflict, a person wins and stays, same claim seals nothing; hostile: NaN, infinity, negative, huge and too many reasons, control characters, 1 MB value, empty subject, a person's claim without a person, an unknown source code, a full hub; 100,000 subjects × 5 sources within `submissions × 6` steps and replayed decision for decision); role-screen `the_context_hub_takes_the_patterns_guess_then_a_persons_confirmation_wins_and_survives_a_restart`, adapters test; architecture (engine library, no engine dependency) | this |

| More tests (reviewer 2026-11-23): folding rules one by one (agreeing sources add up with the why; a runner-up at the setting is a conflict, below it the heaviest wins; the ratio and the source weights are the settings'; ties break the same way every time), a person wins and no machine evidence moves it, also after a replay; hostile evidence refused with plain errors (NaN, negative, oversized or too many reasons, control characters, a person's claim without a person, an unknown source in settings and in a record); replay byte-identical (2,000 subjects, sources changing their minds, read back from bytes, grouped by subject); `why` lists every source's evidence in order; conflicts page in order within the asked size; each producer's adapter (syntax, maths, documents, learning) reaches the hub and is sealed | hub folding 7 ok; role-screen `every_producers_evidence_reaches_the_hub_through_its_adapter_and_is_sealed` | tests |

## Not covered yet
- Placements written from the hub's decisions (design 6); Decisions screen listing the conflicts (web).
- Producers caught up on request, not as they publish (design 5); learning's relations carry a fixed confidence word until packs say how sure they are.
