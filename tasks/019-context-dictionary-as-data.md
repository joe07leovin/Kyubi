# 019 — Context: the dictionary as data, and the sort of a signal
Status: DONE

## Brief
Goal: WANT 2a3a3b, whole item. What a kind of machine is and has stops being one built-in file
and becomes packs, written as plain sentences; a setpoint is told apart from a reading.
Change:
1. Dictionary packs are data files in context/dictionary, selected in config like schema and
   naming packs. ontology/ont-001.json becomes the shipped sample pack; the loader in kyubi-bin
   and the types in kyubi-context read packs, not that file. No pack: no hints, no error.
2. One sentence grammar, every word from a table in the pack (so another language is another
   table): `<kind> <verb> <what> [if it has <part or measure>]`, `<kind> is a <kind>`,
   `<kind> has part <kind>`. Verbs: must have / usually has / can have / must not have.
   What: a measure, optionally with its sort, or `one of` several. Today's must_have,
   can_have, cannot_have and parts fields are rewritten as such sentences.
3. Packs layer (shipped, then a company's). A child adds and never contradicts; a pack that
   contradicts is refused, naming both sentences and their files.
4. Sort is its own schema field beside the measure (reading, setpoint, state, alarm; the list
   is the pack's). Schema packs declare the column; the words that reveal it (SP, SV, PV, CMD,
   ALM ...) come from naming packs, per style. `TK201_LVL_SP` gives measure level, sort
   setpoint; a name with no such word leaves sort unsure, never guessed.
5. ContextResolver (kyubi-core, neutral types only) answers: what a kind is expected to have,
   and a point's kind, measure and sort each with sure / unsure. Mapping checks use it; rules
   will. A caller cannot get a sort for a point whose sort is unsure.
6. Bench: world and style files state the sort truth, independent of every pack; score.toml
   scores sort on its own (right / wrong / unsure); baseline and gap list regenerated; the
   study / unseen split and its rules stay. The 013 draft dictionary becomes a DRAFT pack.
7. Carried from 018: the version refusal says its range in plain words, not Rust notation.
Reuse (rules.md 11): the pack loading in pack_files.rs and naming_pack.rs; the existing checks
in mapping_ontology.rs; no second loader, parser family or checker.
Don't: any kind, verb, sort word or letter in shared code (rules.md 10); learned models; the
edition lock or signing (2a3a4); names from files (2a3a3c); rules engine; adapters; tasks/lanes.
Check (rules.md env vars; no Docker needed):
- `python tools/build_setup.py -- cargo fmt --check`; clippy -D warnings on the workspace
- `cargo test -p kyubi-context -p kyubi-context-bench -p kyubi-core -p kyubi-bin
  -p kyubi-mapping-xlsx -p kyubi-mapping-csv -p kyubi-mqtt`, including: the sample pack gives the
  same mapping warnings as ont-001.json did; a contradicting child is refused; an empty pack
  set works; a second-language verb table parses the same sentences; unsure sort is unsure
- With the shipped packs, every existing column keeps its values (goldens differ only by the
  new sort column); study and unseen right / wrong for the existing fields do not get worse
- Bench prints sort right / wrong / unsure for shipped, draft and empty; empty has 0 right
- `cargo test -p kyubi-core --test adapter_agnostic` passes
- Tutorial (rules.md 12): docs/tutorials/019-dictionary.md — add one sentence to a company pack,
  see the new hint; add a contradicting one, see it refused; see a setpoint told from a reading

## Result
Commit: `task-019-dictionary-r1` (this review-fix commit; original implementation remains `task-019-dictionary-packs`).
Changed: removed both signal_sort source_pattern rules from the shipped industrial pack; scanned every shipped/draft naming pack and found no remaining sort-by-pattern rule. Sort still comes only from whole revealing words.
Regression: controller/transmitter names Plant_FIC-101, Plant_LT-201, Plant_TIC-301 and Plant_PT-401 stay unsure with shipped plus draft naming packs.
Baseline: regenerated context/bench/baseline.json and gaps.txt using the existing baseline command in disposable generated state; every non-sort field/profile/role is unchanged.
Counts (right / wrong / unsure): shipped and draft study sort 815 / 6 / 287; unseen 77 / 78 / 319. Empty stays 0 / 0 / 1108 study and 0 / 0 / 474 unseen.
Remaining limitation: unseen wrong (78) is still higher than study wrong (6). With all sort patterns absent, those remaining decisions come from the unchanged whole-word rules, whose meaning does not generalize reliably across naming styles. Unseen tags were not inspected and packs were not tuned to them.
Checks: pinned Windows preflight, fmt --check and affected context/context-bench all-target Clippy -D warnings PASS; both crate suites PASS; targeted no-sort-word regression PASS. Logs: %TEMP%/kyubi-019-r1-*.log.
Tutorial: existing docs/tutorials/019-dictionary.md still describes SP/PV/unsure correctly; this correction adds no new operator workflow. No 020 business code, protected state, owner scripts or other fields changed.

## Review
Verdict: REDO (r1). Commit 0bea7c7. Run here: fmt, workspace clippy, 960 tests (0 failed, with
020 in the tree), adapter_agnostic. Tutorial followed as written: all three parts matched.
Reviewer-held exam, older fields: shipped 826/35/1613 and draft 908/35/1531, unchanged from 013;
study and unseen older fields unchanged. Whole-word and case handling are right: SPEED, DISPLAY,
SETUP, RESET, VALUES, ALARMS and LVLSP stay unsure; sp / Sp / pv / ALM / CMD are found.
Fixes:
1. Sort is guessed with no revealing word. The two `source_pattern` rules in
   context/naming/industrial.toml turn any `..IC-nnn` tag into setpoint and any `..T-nnn` into
   reading (`Plant_FIC-101` -> setpoint). On unseen names that gives 77 right / 78 wrong; the Brief
   says such a name is unsure, never guessed. Remove sort-by-pattern from every pack (shipped and
   draft); sort comes only from a whole revealing word.
2. After 1, regenerate the baseline. Unseen sort wrong must be no higher than study sort wrong;
   if it is, report the counts and the cause without reading unseen tags. Add a test that a
   controller or transmitter tag with no sort word is unsure.
Order: do this before 021 (its Brief says so); own commit; set BUILT.

Verdict: DONE (r2). Commit 9a4644e. Both sort-by-pattern rules are gone and no pack has another.
Run here through tools/build_setup.py: kyubi-context and kyubi-context-bench, 183 tests, 0
failed, including the new test (Plant_FIC-101, LT-201, TIC-301, PT-401 stay unsure). The change
is pack data and one test; the full run of r1 stands for the rest.
Sort (right / wrong / unsure): study 815 / 6 / 287, unseen 77 / 78 / 319. Unseen wrong did not
move, so r1's cause was wrong: the patterns only added study rights. Reviewer looked at the
unseen world (the builder did not): it names two measures "fault" and "setpoint" and gives them
a sort at random, written as a made-up word no pack can know. A tag called "setpoint" whose true
sort is "alarm" has no revealing word for alarm; reading it as setpoint is what the Brief asks.
The 78 are that collision, not a guess. Accepted.
Carried: a word used as the measure should not also decide the sort when the two disagree at a
site; that is settled per site by confirm / correct counts (WANT 2a3a4b). The unseen set should
gain sort words a real plant would use, or its sort score says little (next bench change).
Not exercised: Linux.
