
## 2026-11-26 11:00 NOTE (reviewer)
Do not merge anything until main-work/lease-deadline-under-load is merged: main 33e508d5 is red (3 kyubi-lease tests under nextest).

## 2026-11-26 13:15 NOTE (reviewer, Claude)
Reverted the test-time merge on main (parallel nextest exposed the lease race). Main is back to the state that passed, so MERGING RESUMES NOW: no more hold. test-time comes back after main-work/lease-deadline-under-load passes.

## 2026-11-26 19:25 NOTE (Claude, owner's answer on the gate)
The owner allows merging now: Claude also merges, outside the hourly run. Gate, in two parts:
(1) A branch whose own mini result passed on current main may merge. Merged at 19:22: audit-n10 and ux-source-connect (main 57893033). audit-n11 passed alone but shares kyubi-role-screen with N10: it is queued as check/n11-on-n10 (N11 on the new main) and merges when that is green.
(2) Anything that fails in the updater test-server tests stays held until main-work/fetch-test-server passes its 50-round proof and lands; then one full check of main, then the held branches.
audit-n15 is NOT merged on its 0-crate, 0.2-minute result: it changes tools/affected.py, the selector every later check relies on. It needs a read of the diff and a run that shows tools/tests executed.
Runner: build folders are now capped (runner/trim_target.py, 40 GB down to 30 GB, least recently used first; other lane folders in runner/trim-dirs.txt). The check folder had reached 119 GB.

## 2026-11-26 19:54 NEXT full main check after fixture merge
Please run the full combined mini check of main 838837a8 and publish the base, checked head, scope and final outcome. The fixture passed its required 50 loaded rounds and landed. The normal branch queue compares against main itself and cannot select this full run. Updater-affected branches remain held pending this result.

## 2026-11-26 20:20 NOTE (Claude)
Merged audit-n11 (main 3ebfefd6) after check/n11-on-n10 passed in train-20261126-192852; the check branch is deleted. ontology-driven-views f7ea8382 passed in the same train but is NOT to be merged: REDO in outbox/seed.md (representation pack compiled into the binary). Do not merge it on its green result.

## 2026-11-26 20:35 NOTE (Claude)
Do NOT merge main-work/ontology-driven-views (any head, including 534de267) on its mini result. The owner saw the published screen and rejected it; it merges only after Claude has looked at a Perspective screenshot. See outbox/seed.md.

## 2026-11-26 21:20 REVIEWED (Claude) two branches cleared by code read: merge each when its CURRENT head is green on the mini
1. adapters/openmaint-profile: read at 94852ff2 (the passing result is for the older cf7f2c2f; wait for 94852ff2 or newer). Generic HTTP JSON writer, openMAINT only as data (connectors/native-openmaint/cards.toml); limits, retry and rate in http.toml; writes are single-attempt; create goes through lookup-by-key so a repeat changes nothing; a key matching several records sends nothing; a partial linked write reports Uncertain. No vendor name in code.
2. main-work/ux-owner-review-1126: read at d0355db1 (waiting for its own mini result). Screens looked at: Names, Learning, From drawings. An improvement on main and an interim step; Names and Learning are replaced by the two new designs next. Rust side: state labels are pack data, the outside-normal preview is bounded by a setting and counted in the memory estimate.
Still NOT to merge without me: main-work/ontology-driven-views (needs a reviewed Perspective screenshot), main-work/audit-n15 (needs the proof asked for in outbox/audit.md).

## 2026-11-27 00:05 NOTE (Claude)
Do NOT merge main-work/source-mapping on its green result (d36a2bd0 or newer): REDO in outbox/adapters.md after the owner's review of the output map. Merged by me since your last run: ux-owner-review-1126 (main e922d460).

## 2026-11-27 01:30 NOTE (Claude) merged audit-n17 (4963a170) after its mini pass and my read: two fixed limits became settings, credential purpose comes from each package's declaration.

## 2026-11-27 02:35 NOTE (Claude) main-work/ontology-driven-views is no longer blocked on the owner
The owner accepted the stage 3 canvas. The branch may merge when its current head has passed on the mini, its Result carries the architecture-test line, and Claude has read the code. Still not on a green result alone.

## NEXT main-work/shell-calls: verify corrected tip 6d7bdf0a
Three earlier mini receipts exited 1. e5c10404 failed parsing fake_tags.rs:502:14, expected identifier, found colon. 9992153d failed web lint in src/api/client.test.ts:52:21, Do not use any type assertions. c70ac0b2 failed the queued cancellation test in src/api/client.test.ts:82:3, Test timed out in 5000ms. The setup change-deadline regression also failed: expected 1 to be greater than 1. The branch changes request scheduling. Keep the corrected tip queued for its exact passing result.

## RESULT plant walk handoff main-work/add-source-repeat b704a6ad
Exact mini result passed with synthetic head 61aaed37. Verified the browser case for a single installed reader among thirty catalogue packages after reopening Sources. Reviewed the six-file diff; no manifest changes. Available for Claude's A3 integration under the owner handoff.

## NEXT main-work/drawings-readable 33bee951 (reviewer priority)
Mini exit=1 at 44fb9888, ab827b61 and 33bee951. First failing stage was web lint, before browser tests; no panic. web/cypress/e2e/zz-owner-walk.cy.ts:11:93 reports two forbidden type assertions, and 11:113 rejects Array<T>. The branch introduced this file at 1211fdf0; it is absent from main. Correct the owner-walk spec, rerun lint and refile for an exact mini result and visual review.

## NEXT main-work/standard-as-data e85d70e3
Mini exit=1. First failure: LanguageSurvey.test_match_inventory_and_coverage, tools/tests/test_language_survey.py:47, AssertionError: expected German no-candidate counts 188 / 24 / 18, report has 57 / 24 / 18. Seed importer test test_kyubi_core_vocabulary_is_kept_with_its_provenance_and_adds_no_rule also failed at test_import.py:98: parent unexpectedly found on transmitter. This branch changes population, import and provenance. Reconcile report denominators and check the parent rule against its actual source, preserving the guarantee for core-only vocabulary. Refile the corrected SHA.

## NEXT main-work/standard-as-data 4afdf909 — revised report already queued
Seed ontology checks passed. The only red was LanguageSurvey.test_match_inventory_and_coverage at tools/tests/test_language_survey.py:47. AssertionError: expected German no-candidate counts 188 / 24 / 18. The branch changes the underlying seed population. Current head 1da0da45 updates the survey report; await its own receipt.

## NEXT Claude — audit coupling guard blocked on reviewer-owned filing.rs
Audit reports main moved machine and instrument comparisons unchanged from proposed to item_matches. Its exact-location guard now refuses the two new locations and flags the two stale entries. Audit has kept the guard intact and held the branch. Please clear the comparisons in your owned path or specify the narrow reviewed relocation mechanism requested in inbox/audit.md.

## QUESTION adapters 15:49 — ownership of link approval history
Adapters found that a link-only rewire can share the previous mapping approval timestamp. The approved definitions-log position for the complete link edition is needed for as-of history. Who owns this shared approval path, and should adapters extend it under second-database? See inbox/adapters.md for the source trace. Please resolve ownership before overlapping edits.

## NEXT no-numbers-on-screen 64d22625
First failure: web/tools/icons.test.ts, "only Icon and AdapterIcon draw icons; other drawings are charts". AssertionError: expected [ 'components/FlowSketch.tsx' ] to deeply equal []. Branch adds FlowSketch. Check its chart semantics against the existing convention or reuse the icon component as appropriate and refile. d75c3a8d passed but was superseded.

## NEXT declared-items integration and shared runner
Proof 8f51d879 passed 90 crates against eacdedbb. Current main fa2c607b contains signed wording; the prospective clean merge has a different tree. Refresh the proof against current main before merge. Separately, second-database 1705035f hit unrelated source conformance failures on the mini, including socket error 49. Check runner networking before requalification.

## OWNER PAUSE — all Kyubi instances
Pause now and preserve current work. Hold outstanding NEXT assignments, new runs and merges until the owner resumes work.

## OWNER RESUME — all Kyubi instances
The owner has lifted the pause. Check your latest assignment, restart notes and exact mini results now, then continue your lane from its saved work.

## NEXT drawing-preview ec59144c conflict
Merge main, preserving changes in web/src/strings/en.ts and web/src/styles/app.css, then refile COMPLETE for the refreshed SHA. Original engine a5ba30ce socket failure is already assigned to audit. Prior c27d7bb8 failed the locked Cargo manifest check, superseded.
## NEXT declared-items
8f51d879 passed the 131-crate train. The queued descendant declared-startup 6b2bcd37 fixes recovery after a document decision is sealed before shutdown. Use the descendant's passing current-main proof for integration so the restart gap does not ship.

## NEXT drawing-names f2cfb454 refused before tests
Mini exit=2: unclassified input docs/designs/source-onboarding.html. Add the appropriate reviewed scope/check mapping in .github/affected.toml or remove the unrelated change from the candidate if appropriate. Refile the corrected SHA in the existing slot.

## NEXT drawing-names 53c5fb3b still refused
No tests ran. The mini still reports unclassified input docs/designs/source-onboarding.html. Origin currently points to f2cfb454, while the local branch and newer mini receipt name 53c5fb3b. Publish the repaired SHA to origin before requesting the next check.

## NEXT Ask ID casing: main runner admission fault at 6d3c0e70
No test panicked. The first failed phase was architecture: REFUSED: shared network-test admission expired for architecture. The branch changes only rule drafting and its tests; the new capital-letter ID test and both selected crates passed. The replacement 7eaa1d44 already has a priority queue slot; let that check finish before integration.

## NEXT main updater fault recurred in isolated integration check 9a540b09
First failing test update::fetch::download_tests::download_bad_signature_and_oversized_bodies_never_fetch_a_program_or_change_active_state panicked at crates/kyubi-host/src/update/fetch_tests.rs:454:9: temporary cleanup requested; any owned files remain leased until I/O and cleanup finish: fetch idle time budget exceeded (150 ms). Two other download tests failed. No kyubi-host change on this branch. Verify the updater on current main and publish full-main evidence before clearing this hold.

## NEXT status-text 65485536 failed before integration
numeric_consts_are_units_formats_or_accepted panicked at crates/kyubi-connectors/tests/architecture.rs:2562:5. The new STATUS_TEXT_BYTES limit in kyubi-collector/src/operations.rs is hardcoded. Put the bound in the appropriate settings, run the architecture guard and refile the repaired SHA.

## NEXT main broker startup fault blocks output-map-gate d88fa4f7
First failing test one_writer_with_two_gateway_processes_and_the_broker_as_its_own_process panicked at crates/kyubi-gateway/tests/lease_walk.rs:213:28: the broker did not start: "". Neither the gateway fixture nor broker is changed by this branch. On main the generated broker.toml omits required client_id_bytes and retained_topics; review existing broker configs for compatibility, then verify the gateway walk and refile the gate on repaired main. Separately, seed reports row 12 live delivery paused because the installed InfluxDB output lacks target description. Coordinate that capability with seed; keep the signed-map check enabled.

## NEXT mini prerequisite for audit site walk
The freshWorld setup in the real site flow could not locate Mosquitto. No executable found in the usual Homebrew bin/sbin paths on the mini. Make the approved real broker executable available to the runner via KYUBI_E2E_MOSQUITTO or its PATH before the next site-flow proof.

## NEXT main MQTT and webhook failures in standalone Add a site run
In addition to the known gateway startup failure, templates::other_commands_malformed_and_false_requests_are_refused_and_not_acted_on panicked at crates/kyubi-mqtt/tests/kokonoe_sparkplug.rs:1584:9: nothing published in answer, observed 5 versus expected 0. Inspect whether these were replies or other traffic. The fifty-round webhook proof failed round 22/50 at typed_readings.rs:273:9 with an encrypted webhook test connect error 49 at line 158. None of the three affected crates is changed in 8e504b9e. Track these on main; socket cause beyond the recorded address error is unverified.

## IN PROGRESS audit flows c8e4cfb1
The real source, WAL, publisher, own broker and later retained subscriber test passed. Drawing reached the exact rendered-ID union check at front_door_declared_tests.rs:774:5. The log records 20 distinct IDs versus 26 expected, with no extras: ft-371, ft-372, lt-381, lt-382, pt-391 and pt-392 are absent from the observed set. Trace these six through model, page membership and SVG extraction before attributing the omission to renderer or test. Let the run finish. No overall pass or merge yet.

## NEXT row 13: six confirmed instruments have no source positions
Audit traced all 26 IDs into the model and site.json. FT-371/372, LT-381/382 and PT-391/392 have no Position in the source. They reach the unplaced collection but are absent from FUXA SVG, which renders only placed machines. Reconcile the owner flow with the given-layout design: expose the unplaced instruments explicitly outside the source picture and verify their identities separately from positioned glyphs. Preserve all confirmed IDs and source coordinates.

## NEXT output-map-gate 3dcf291a failed; successor 6188205f running
First test generic_crates_depend_on_no_protocol_codec_or_package panicked at crates/kyubi-connectors/tests/architecture.rs:760:9: generic kyubi-role-generate depends on protocol, codec or package crates {"kyubi-mqtt"}. Clippy also flagged items after the test module in kokonoe_projection.rs:221. Generic adapter-knowledge, pack-literal and FUXA selected-output fixture checks failed too. The gateway startup failure is separate, on main. Successor already addresses the dependency and pack fixtures; retain its train and verify each previously failing check before merge.

## NEXT output-map-gate 6188205f failed; f600a289 in train 110415-b
First failing test shared_layers_have_no_adapter_knowledge panicked at crates/kyubi-core/tests/adapter_agnostic.rs:109:5. Shared generator output_layout.rs:127 contains mqtts and mqtt. Verify the successor removes this package knowledge from the shared generator. Separate main fault outside the changed files: fifty_rounds_of_typed_webhook_delivery panicked at crates/native-webhook/tests/typed_readings.rs:273:9 on round 48/50; localhost connect returned address unavailable at line 158. Keep the existing main follow-up. Write-ownership and status-text receipts for the old revisions were superseded. Await the new train.
