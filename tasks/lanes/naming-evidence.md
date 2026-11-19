# Naming from behaviour: value patterns, events, honest answers
Status: BRIEF (owner 2026-11-19, designed step by step with the owner; roadmap engine 3, target
2026-11-26; part of the onboarding proof M0.5)

Branch: main-work/naming-evidence, from main. Push only there.
Prompt: `Read rules.md, docs/designs/naming-evidence.md and tasks/lanes/naming-evidence.md on branch main-work/naming-evidence, then build it.`
Design: docs/designs/naming-evidence.md (the full picture, agreed with the owner).

## Build
1. Profiler: a CQRS read side over the sealed log (no second collection path; the rules
   engine's read-side pattern reused). Per tag, constant memory, budget from settings: floor
   numbers (min, max, distinct-value sketch, rises and resets, change rate, steps, jitter,
   flat-too-long); tracking (one-frequency DFT, Goertzel) and sweep (FFT on a schedule or when
   CUSUM sees a shift) only for the tags the pattern pack assigns those rungs.
2. Onboarding read: normal collection; polled sources may poll faster during onboarding but
   never above the device's read cap (data per device); then back to the normal rate.
3. Clue makers, each pack rules over the profiler's numbers: shape clues; event clues (CUSUM
   onsets, which tags reacted, order and delay); group clues (moves with, same device, address
   block, name stem; compared only inside candidate groups, never all against all); unit clues
   (steady ratio between related tags -> a question, never a change).
4. Weighing: the existing context evidence engine gains these clue types; proposals carry name,
   machine, measure, confidence and a plain "why", or Unknown with its reason (conflicting
   clues, never moved, outside every known range). Never the nearest guess.
5. Two states: name (unknown, proposed, confirmed with its evidence kind, to re-confirm,
   rejected) and data (every reading kept and sealed whatever the name state, flagged while
   unconfirmed). Re-confirm after maintenance on a machine, on drift from its confirmed
   behaviour, and on a unit question. Evidence kinds strongest first (order is pack data;
   minimum per machine type is a setting): injected signal, start done on request and seen,
   passive start seen, work-order match, drawing, two people attesting.
6. "Make it move": the screen can ask a person to start a machine and watches the reaction;
   Kyubi never sends a command.
7. Screens: the Form's Tag names step and the Model screen, one row per tag (tag, proposed name,
   why, confidence, confirm / correct), "confirm all high-confidence in <machine>" as one action,
   under the skill's NOMOS layout rules and the design system (no cards).
8. Packs: pattern pack (shapes, thresholds, rungs, event orders), unit pack (units, conversion
   factors), with the existing ontology and naming packs. NO enum or list of shapes, measures,
   units or event orders in code; an empty pack set runs and answers Unknown.

## Proof (rules 14, 16)
- The plant-shaped recording named against an answer key the reviewer holds (not in the repo);
  report per tag: right, wrong, unknown.
- Planted cases: a tag that never moves (Unknown + "start it?"), a unit error, a stuck sensor,
  two identical sensors ("cannot tell, needs a person"), maintenance -> to re-confirm.
- 20,000 tags inside the memory budget; the poll rate never above the device cap.
- A pack swap changes results without a code change; empty pack set works.
- Hostile values (NaN, infinity, absurd ranges, a flood of tags) refused or flagged, never a crash.
- Rules first: no closed lists, no vendor or protocol words in profiler or clue makers, reuse
  of the evidence engine, pack loading and the read-side pattern; tools/affected.py output.

## Result
