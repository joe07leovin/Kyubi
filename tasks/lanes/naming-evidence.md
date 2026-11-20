# Naming from behaviour: value patterns, events, honest answers
Status: BUILT (brief: owner 2026-11-19, designed step by step with the owner; roadmap engine 3, target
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
Commit: this one (one commit on main-work/naming-evidence). Built in a Linux cloud container, not the laptop.
Changed: new crate kyubi-profiler (floor numbers, one-frequency follow, sweep, shift detector, read side; no new dependency); kyubi-context `behaviour` (pattern and unit packs, clue makers, weighing on the existing Beta weights, name states); kyubi-core + kyubi-source-process (onboarding read rate and a per-device read cap in the source policy); kyubi-engine-api, kyubi-front-door fake, kyubi-bin (profiler fed by the existing log follower, naming view, edits, `kyubi names behaviour [--key]`); web (naming table, Tag names page); packs context/patterns/process.toml (DRAFT, needs a plant engineer) and context/units/common.toml; config/naming-evidence.toml. architecture.rs lists the new crate in NEW; no rule changed.
Check output: `python tools/affected.py` -> `AFFECTED RUN FAILED: base origin/main, 65 crates`: fmt ok, architecture ok, clippy and tests stop at kyubi-kafka's C build (`rdkafka-sys: curl/curl.h: No such file or directory`; the header cannot be installed here). The same steps on the other 64 crates: clippy clean; tests 328 groups ok, 2 failed, both fail the same way without this change (run_kokonoe `collector_delivery_follows...`: `UnsafeStorage filesystem "ntfs"`; parquet_export: `set KYUBI_PARQUET_DUCKDB_PYTHON`). Web: typecheck, lint, 118 tests, build, licences, advisories pass; Cypress did NOT run (binary download refused, 403), so `tools/checks.py web` ends CHECK FAILED and first-slice.cy.ts / review-layout.cy.ts were edited blind. The laptop must run both.
Tutorial: docs/tutorials/naming-evidence.md; steps 1 to 9 run here against the simulator with the stated output (page step driven with a headless browser). docs/tutorials/first-slice.md: two rows updated for the table.
Proof: recording against the reviewer's key: `kyubi names behaviour --key <file>` prints right/wrong/unknown per tag and the totals; not run on a plant recording (none in the repo). Planted cases (crates/kyubi-profiler/tests/naming.rs): never moves -> unknown + "Start it"; unit error -> a question, no change; stuck sensor; two identical sensors -> "a drawing or a person decides"; maintenance and drift -> to re-confirm. 20,000 tags fit the shipped 64 MiB (under 1 KiB a tag); one too many is counted, not held. Pack swap and empty pack set: same file and front_door_tests (swap while running).
Load and security: read side under a source faster than the reader: bounded pages, catches up, all 60,000 readings counted (`the_read_side_profiles_every_sealed_reading...`); log read fails -> error, position unchanged, same page read next (`a_failing_log_read...`); NaN, infinity, 1e300, rubbish payloads, bad quality, tag flood, SQL/path/prompt text in names -> refused or counted, carried as text, never run (`hostile_values_and_names...`, `rubbish_payloads...`, `a_hostile_name_is_text...`, fake-plant test); broken or oversized packs refused at load (`hostile_or_broken_packs...`); a pack that breaks while running is logged once and the old one stays; budget full is logged once. Poll rate never above the cap: pacing tests `onboarding_reads_never_beat_the_device_cap...`, `an_onboarding_connection_still_shares...`.
Problems: (1) No button for "work was done on <machine>": the engine edit exists and is tested, the screen does not offer it. (2) The Form does not exist on this branch; the table is a shared part and `#/setup/tag-names` mounts it without the step list. (3) Onboarding reads are counted per source worker; no end-to-end test drives a real worker through it. (4) A steadily counting tag trips the shift detector all the time, so counters "move together"; (5) drift and unit questions on confirmed names are checked at most every stale period and only for names confirmed with a baseline. (6) The name state lives in extra mapping cells (name_state, name_evidence, ...) inside the stored mapping the sealed mapping change points at, not in a new record type; with no pack a Yes stays byte-identical to a workbook Yes. (7) "Flagged while unconfirmed" is today's unmapped marking, unchanged and not re-tested. (8) affected.py skips the web step when Cargo.toml changes (found, not fixed).

### Fixes before merge (owner 2026-11-20)
1. Counters and the shift detector: a tag whose changes go one way (pack threshold `one_way_share`, 0.95 shipped; zero switches it off) is watched for shifts of its pace, not its level; a wrap is not a shift, and a rise still under way is one shift, not many. Test `steady_counters_never_shift_or_link_and_a_real_start_still_links` (kyubi-profiler): two unrelated counters over twenty minutes, one uneven and wrapping, record no shift and take no machine; a counter that starts and stops with a run signal shifts within 3 s of it and takes its confirmed machine.
2. Onboarding through a real worker: `a_real_worker_reads_faster_while_onboarding_never_above_the_device_cap_then_at_the_normal_rate` (kyubi-source-process, tests/session.rs) drives the real child process through the factory with host controls: onboarding asks 20 ms for four reads against a 150 ms device cap and a 600 ms normal interval; the measured gaps are the cap three times, then the normal interval. Passed three runs in a row.
3. Flagged while unconfirmed: a reading now carries `unconfirmed` (not mapped, or mapped and waiting for a new look); before, a name sent back kept its meaning and nothing marked it, so the earlier "unchanged" claim was wrong. Test `a_name_sent_back_for_a_new_look_keeps_sealing_its_readings_flagged_and_none_is_dropped` (kyubi-bin): unconfirmed -> confirmed -> maintenance, 100 readings in each state; the flag is on, off, on again with the meaning kept; the sealed log holds all 300 once, in order, and verifies; the profiler read all 300. The flag is in the engine's reading view and the web data types only; no screen shows it (redesign pending) and what leaves through outputs is not changed.
Also: the demo door's readings follower now treats the demo plant's tags as configured, as its mapping view already did (needed for test 3). Tutorial re-run: same answers; the simulator counts once per read, so its three counters show a shared change of pace about every 40 s and step 9 now says "within a minute".
Affected run, after the fixes: `python tools/affected.py` -> `AFFECTED RUN FAILED: base origin/main, 65 crates, head b38de6b`: `fmt: ok`, `architecture: ok`, `clippy: FAILED` and `tests: FAILED` at the same place as before (kyubi-kafka's C build, `curl/curl.h: No such file or directory`). The same steps on the other 64 crates: fmt ok, clippy clean, architecture 20 passed, tests 328 groups ok and the same 2 failures as before, both unrelated and failing without this work (`UnsafeStorage filesystem "ntfs"`; `set KYUBI_PARQUET_DUCKDB_PYTHON`). Web after the data-type change: typecheck, lint, 118 tests, build pass; Cypress still not run here. The laptop run is still owed.
