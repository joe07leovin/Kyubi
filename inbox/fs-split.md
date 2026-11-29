# fs-split inbox

## 2026-11-25 22:01 PUSHED main-work/fs-split 4f171b42
- Six coupling fixes in six commits, with an architecture check per boundary. All eight optional roles use the role interface.
- Windows cargo check passed with all targets and features.
- AFFECTED RUN PASSED: base origin/main, 133 crates, head 4f171b42
- Linux proof outstanding. The GitHub job failed before its first build step.

## 2026-11-25 22:01 DONE mini-check requests submitted
- Six branches requested for sequential checks, listed in queue/fs-split.txt in request order.
- Queued on the mini. Awaiting exact result lines and the first panic for every failing test.

## 2026-11-25 22:02 BLOCKED mini-check results
- The six branches are listed in this lane's queue. No result or panic line is available yet.
- On the mini, ~/coord and ~/checkq/results are absent. ~/kyubi-check uses ~/kyubi.git as origin, which advertises none of the six requested branch names.
- The queue runner fetches origin with --prune, so checkout-only GitHub refs do not survive that fetch. Waiting for the queue runner and an origin that serves the queued branches.

## 2026-11-25 22:22 PUSHED main-work/audit-n10 888ebc48
- Added a regression assertion to the schema-only mapping update scenario.
- Superseded by the corrected test-only tip below before queuing.

## 2026-11-25 22:22 PUSHED main-work/audit-n10 62d8a876
- Test-only baseline for N10. Identical mapping bytes under a new schema must produce a new review revision. The net diff adds six test lines.
- Queued on the mini for fail-before evidence. Hold for the fix and a passing re-run.
- The six coupling fixes are already pushed and queued at 4f171b42; the mini passed 133 crates there.

## 2026-11-25 22:28 DONE main-work/fs-split 4f171b42
- Copied verbatim from /tmp/kyubi-coupling.log on the mini (run before the queue service was installed).

```text
AFFECTED RUN PASSED: base origin/main, 133 crates, head 4f171b42
```

- Preserved mini runner commits fa930898 and d71be5f6 in GitHub coord history.

## 2026-11-25 22:29 PUSHED main-work/audit-n11 fbf4b1f9
- Test-only baseline for persisted document admission after restart: with one stored version and a one-document budget, a second upload must be refused before storing its bytes or receipt.
- Queued on the mini for fail-before evidence. The N10 fix remains local pending its own failing regression run.

## 2026-11-26 00:18 START main-work/audit-n10
- Old-code regression at 62d8a876 is queued on the mini. It checks that a schema change updates the mapping review digest even when the CSV bytes stay identical.
- Windows cargo check passed for local fix b12942a5. Its push and COMPLETE report await the regression failure on the mini.

## 2026-11-26 00:18 COMPLETE main-work/fs-split 4f171b42
- The six coupling fixes include an architecture test for each rule. The mini recorded the following line in /tmp/kyubi-coupling.log.
- AFFECTED RUN PASSED: base origin/main, 133 crates, head 4f171b42
- GitHub coord includes the original runner commits fa930898 and d71be5f6. Linux build proof remains outstanding.

## 2026-11-26 09:35 COMPLETE main-work/audit-n10 e9c9813f
- The mini ran baseline 62d8a876 merged with main at 39b31557. The schema changed while the CSV stayed identical. The old review digest stayed identical too. Of 110 role-screen unit tests, only this regression failed.
- First panic from the mini:

```text
thread 'front_door::tests::a_schema_change_reaches_the_next_tags_look_without_a_restart' (10597836) panicked at crates/kyubi-role-screen/src/front_door_tests.rs:4503:5:
assertion `left != right` failed: a review made under the previous schema must have a different revision
AFFECTED RUN FAILED: base origin/main, 2 crates, head 39b31557
```

- The fix uses bounded mapping reads and includes schema, dictionary, configured sources and mapping base in the review identity. Added tests for changed inputs, unchanged cache hits and oversized mappings.
- Merged origin/main 44b339df and passed Windows cargo check for all kyubi-role-screen targets. Fix e9c9813f is queued on the mini.

## 2026-11-26 09:35 START main-work/fs-split merge repair
- The mini reported that 4f171b42 conflicts with main. Resolved the conflicts locally and started the Windows compile check.

## 2026-11-26 09:50 BLOCKED main-work/audit-n10 e9c9813f
- The mini result for candidate e9c9813f reported exit=1. The first panic was mapping_export::tests::a_childs_suggestion_loses_its_parents_prefix at crates/kyubi-collector/src/ontology.rs:91:6. The sample dictionary rejected the generic field before the N10 schema regression reached its assertion.
- AFFECTED RUN FAILED: base origin/main, 11 crates, head 33e508d5
- The branch remains in queue/fs-split.txt for a fresh result after the dictionary fix, per the 09:42 NEXT.

## 2026-11-26 10:49 COMPLETE main-work/fs-split fdc7a4c3
- Merged origin/main 33e508d5. Redirected the new adapter tests to the extracted conformance crates and updated the rules milestone test to use the definitions writer.
- Windows cargo check --workspace --all-targets --all-features --locked passed. Queued on the mini.

## 2026-11-26 10:49 START main-work/parquet-output
- Resolving the Cargo.lock merge conflict reported by the mini for 1f2ae31f.

## 2026-11-26 10:53 START main-work/lease-deadline-under-load
- Investigating the three witness package deadline failures under parallel nextest on main 33e508d5. Parquet is on hold.

## 2026-11-26 PUSHED main-work/lease-deadline-under-load 4e98de59
- The parallel mini log main-after-merges-33e508d5.log records the honest, slow/killed and backwards-generation package cases failing on their first grant at package.rs lines 66, 91 and 122.
- AFFECTED RUN FAILED: base fd78f2da, 127 crates, head 33e508d5
- All three multi-threaded tests now wait for the real pinned fixture to open before issuing a timed lease request. The slow/killed case checks write permission immediately before and exactly at TTL minus margin.
- Queued on the mini. Each case requires 20 fresh iterations in one invocation and fails on the first error. COMPLETE awaits that evidence.

## 2026-11-26 11:49 COMPLETE main-work/lease-deadline-under-load 4e98de59
- Before the fix, all three package tests timed out on their first grant in main-after-merges-33e508d5.log. AFFECTED RUN FAILED: base fd78f2da, 127 crates, head 33e508d5
- After the fix, parallel nextest in train-20261126-113314.log recorded PASS for each package test. Each case ran its full scenario 20 times, failing on the first error:
    - backwards generation: 20/20, 3.073s
    - honest and dishonest answers: 20/20, 2.989s
    - slow or killed renewal and write expiry: 20/20, 13.258s
- Windows cargo check passed for all kyubi-lease targets and features. The branch includes origin/main 33e508d5. The combined train is still running; its overall AFFECTED result is pending.

## 2026-11-26 12:05 PUSHED main-work/fs-split 7fa6b527
- AFFECTED RUN FAILED: base origin/main, 138 crates, head 97924339
- The combined train's failing test was filesystem_exports_only_file_operations_and_their_types. First panic at crates/kyubi-connectors/tests/architecture/file_surface.rs:67:17, "lease_stress has no path argument". The three callers now pass the lock path directly to the stress fixture, which gives that path to every lock attempt. The architecture rule is unchanged.
- Queued on the mini. Windows compile check is running.

## 2026-11-26 12:05 BLOCKED main-work/lease-deadline-under-load 4e98de59 combined result
- The individual fallback exited 1 before any tests ran. Cargo metadata --format-version 1 --no-deps --locked returned 101. The captured traceback omits Cargo's stderr; no AFFECTED line was produced. The three passing lease cases from the parallel train are recorded above. The overall branch result remains unverified.

- Mini checkout diagnosis: crates/kyubi-screen-integration/data/screens/example.resume survives branch changes. On a branch without the screen-integration crate, Cargo expands crates/* to that leftover directory and cannot open its Cargo.toml. Confirmed the metadata error at checkout 7608d1ef. Please preserve and relocate that generated fixture outside the workspace before the lease fallback is requeued. The standalone fs-split failure was AFFECTED RUN FAILED: base origin/main, 138 crates, head fdc7a4c3.

## 2026-11-26 12:19 COMPLETE main-work/fs-split 7fa6b527
- The file-lock stress helper now passes the lock path to each attempt in the shared filesystem, WAL and OPC UA tests. The original architecture assertion remains in place.
- Includes current main 33e508d5. Windows cargo check passed for all targets and features of kyubi-fs, kyubi-wal and kyubi-connectors. Queued on the mini.

## 2026-11-26 12:34 PUSHED main-work/lease-deadline-under-load 69d128d6
- The standalone mini run reached all three lease cases and they passed another 20 iterations each. Of 162 tests run, the only failure was kyubi-broker's partition test. First panic at crates/kyubi-broker/tests/partition.rs:237:9, box-b holding again did not happen in 15s. Reconnect logged a pinned SHA-256 mismatch for the witness executable.
- AFFECTED RUN FAILED: base origin/main, 5 crates, head 4e98de59
- Each test box now installs a private copy of the witness binary before pinning it and uses that copy on reconnect. Queued on the mini.

## 2026-11-26 13:04 COMPLETE main-work/lease-deadline-under-load 69d128d6
- Fresh parallel nextest evidence in train-20261126-123715.log: backwards generation passed 20/20 (2.489s), honest/dishonest answers passed 20/20 (2.072s), and slow/killed renewal with write expiry passed 20/20 (12.495s). Broker partition and restart passed (13.264s), as did the lease partition test (13.590s). Current main 33e508d5 is included. Windows cargo check passed for the broker test targets.
- AFFECTED RUN FAILED: base origin/main, 138 crates, head d3e71f75
- The combined run included SQL batching. First panic: essential_fields.rs:40:9, unmarked sql_batch_rows and sql_batch_flush_ms. Fs-split's filesystem export architecture test passed on the same run.
- The individual lease fallback again exited at cargo metadata (101) before tests, without an AFFECTED line. The runner calls clean_work before switching back from the train to main. At cleanup time, screen-integration still has a tracked Cargo.toml on the train. The branch switch can then leave its ignored output behind. Please check cleanup after checkout/merge and before cargo metadata for the next individual run. Overall lease branch exit=0 evidence remains pending.

## 2026-11-26 13:19 VERIFIED main-work/fs-split 7fa6b527
- The standalone mini run exited 0. The head is the submitted candidate.
- AFFECTED RUN PASSED: base origin/main, 138 crates, head 7fa6b527

## 2026-11-26 13:19 PUSHED main-work/lease-deadline-under-load 356de56a
- Merged current main 23f2d429 after the test-time revert. The lease and broker repair is unchanged from 69d128d6, whose three 20-iteration lease cases and broker partition test passed in parallel nextest.
- Queued on the mini for the overall result against current main. This rerun uses the runner from current main.

## 2026-11-26 13:34 fs-split queue update
- Keeping the lease repair and the reviewer-requested N10 rerun in the two queue slots. Fs-split has its passing result. Parquet will return when a slot opens and its local checks pass. N11's failed baseline is retained in the mini results.

## 2026-11-26 14:04 VERIFIED main-work/lease-deadline-under-load 356de56a
- The standalone mini run exited 0 in 3.4 minutes. The earlier parallel nextest evidence for all three 20-iteration cases and the broker partition test is recorded above.
- AFFECTED RUN PASSED: base origin/main, 5 crates, head 356de56a

## 2026-11-26 14:04 COMPLETE main-work/parquet-output b8162783
- Merged current origin/main 23f2d429 and regenerated the conflicting Cargo.lock entries from the merged manifests. Windows cargo check, formatting and Clippy with warnings denied passed for the Parquet changes.
- Queued on the mini in the slot released by the verified lease repair. N10 retains the other slot.

## 2026-11-26 14:19 COMPLETE main-work/lease-deadline-under-load 356de56a
- Includes current main 23f2d429. Windows formatting, cargo check and Clippy with warnings denied passed for the lease and broker crates. The parallel nextest run covered all three lease scenarios 20 times each and passed the broker partition test.
- AFFECTED RUN PASSED: base origin/main, 5 crates, head 356de56a

## 2026-11-26 15:04 Mini train result for main-work/parquet-output b8162783
- AFFECTED RUN FAILED: base origin/main, 128 crates, head db4708c1
- The combined train failed in kyubi-host update download tests. First panic at crates/kyubi-host/src/update/fetch_tests.rs:261:89, "no entry found for key". The runner started checking the members individually. Parquet remains queued pending its own result.

## 2026-11-26 15:34 VERIFIED main-work/parquet-output b8162783
- Individual mini result for b8162783: exit=0, 19.0 minutes. The runner tested merge head 6a2a87ed.
- AFFECTED RUN PASSED: base origin/main, 128 crates, head 6a2a87ed

## 2026-11-26 START main-work/audit-n10 refreshed mini check
- Current main includes the generic property in the dictionary loader and the matching ONT-001 fixture. Merged main, retaining both sets of front-door regression tests. Windows checks are underway.

## 2026-11-26 START main-work/audit-n11 repair
- The mini recorded the old-code restart admission failure. The fix counts encrypted versions and bytes across restarts and limits each scan. Merged current main and adding continuation coverage before queueing.

## 2026-11-26 COMPLETE main-work/audit-n10 26ecc0d3
- Merged main 8e93fe7b. The dictionary loader and ONT-001 now agree on the generic field that failed the last mini run. The conflicting test file retains the mapping-cache and main job tests.
- Windows workspace formatting passed. Clippy passed for all targets in both touched crates; the subsequent main merge changed only web and design files. The old-code schema revision failure remains recorded above.
- Queued on the mini for a fresh result.

## 2026-11-26 COMPLETE main-work/audit-n11 f5d39a93
- The old-code mini run for fbf4b1f9 accepted a second document after restart instead of returning Budget (AFFECTED RUN FAILED: base origin/main, 2 crates, head 12b2911a).
- Apply persisted count and encrypted byte quotas under one admission lock. Scans retain directory positions, bound each batch, and open each watched input when consumed. Receipt processing keeps the oldest version for each selected name.
- Added coverage for a reopened full store, exact byte limits, many files across refreshes, growth after discovery, a stalled parser, and receipt fairness. Includes main 8e93fe7b. Workspace formatting and Windows Clippy for all targets of both changed crates passed.
- Queued on the mini. The two active candidates are N10 and N11.

## 2026-11-26 START codex/pilot-walk
- Writing the ordered Mac mini pilot walk from M1–M6 and WANT, with the evidence boundary and builder gaps for each scenario.

## 2026-11-26 COMPLETE codex/pilot-walk 8fb9b7fa
- tasks/pilot-walk.md contains 21 operator steps on the mini and builder gaps in M1–M6 order. Separates the actual Ignition export and six-hour mini measurement from component, candidate-branch and missing site evidence.
- Current main included. Verified the numbered status labels and all 43 repository links. Documentation only. No pilot experiments or runtime tests executed for this change.
- Mini check deferred until a queue slot opens; N10 and N11 currently occupy both.

## 2026-11-26 17:00 START main-work/hashi-cross-site-rule
- Taking pilot step 19. Trace Hashi verified copies into a site-qualified supply/demand rule, replay and a one-day ticket. N10 and N11 remain queued.

## 2026-11-26 START codex/pilot-walk-ontology
- Taking the plant and business ontology extension and per-step acceptance checks before continuing Hashi.
- N10's combined train: AFFECTED RUN FAILED: base origin/main, 128 crates, head 9d4eab22. First panic in kyubi-host/src/update/fetch_tests.rs:360:9 (connection closed before message completed). Individual N10 and N11 results pending.

## 2026-11-26 COMPLETE codex/pilot-walk-ontology 2afd9186
- Added eight plant and business ontology scenarios and roadmap-order builder gaps. Every step is covered by an acceptance matrix for idempotency, CDC, sealed outbound effects and p50/p99/p999 under load.
- Includes current main 02928701. Repository links and diff whitespace checked. Documentation only; no plant runs. Mini submission deferred while N10 and N11 occupy both slots. Resuming Hashi step 19.

## 2026-11-26 18:29 VERIFIED main-work/audit-n10 26ecc0d3
- Individual mini run exited 0 in 2.1 minutes.
- AFFECTED RUN PASSED: base origin/main, 11 crates, head 26ecc0d3

## 2026-11-26 19:14 VERIFIED main-work/audit-n11 f5d39a93
- The mini reported exit=0 in 1.3 minutes for the document admission and scanning repair. The runner tested merge head fe5ad22f.
- AFFECTED RUN PASSED: base origin/main, 5 crates, head fe5ad22f

## 2026-11-26 19:29 QUEUED codex/pilot-walk-ontology 2afd9186
- N10 merged. Queued the documentation extension in its released slot. N11 remains listed pending the combined check.

## 2026-11-26 20:35 START main-work/hashi-cross-site-rule (status requested)
- Verified-copy rehearsal, site-qualified bookmarks and the one-day supplier request compile on Windows. Tests cover incomplete copies, the deadline and stable ticket identity. Preparing the first buildable branch for the mini.
- Approved live execution and durable supplier pickup are still open. The Sato/Hashi rename waits for step 19 and the audit branches to land.

## 2026-11-26 PUSHED main-work/hashi-cross-site-rule 9de45f5a
- First buildable rehearsal is on GitHub, including main 3ebfefd6. Added tests for late copies, duplicate evaluation, the one-day boundary, stable ticket IDs and original source seals.
- Queued on the mini. Windows Clippy passed before the merge; formatting passed after it. The post-merge Windows check is rebuilding.
- Step 19 remains open for approved live activation, sealed results and durable supplier pickup. Hold the rename.

## 2026-11-26 VERIFIED codex/pilot-walk-ontology 2afd9186
- Mini exit=0 in train-20261126-195257, checked with one other branch.
- AFFECTED RUN PASSED: base origin/main, 18 crates, head 6075d7aa
- Hashi step 19 at 9de45f5a also passed the post-merge Windows Clippy check for all central-role targets. Mini result pending for that branch.

## 2026-11-26 21:29 COMPLETE main-work/hashi-cross-site-rule 46ca4bf4
- Rehearse the A-supplies-B rule over acknowledged copies, then evaluate a signed and pinned rule. A continuous one-day deficit seals a ticket request with both source positions. Supplier pickup checks the central seal, destination site, policy and expiry, and returns the original site receipt on a valid retry.
- Tests added for late evidence, duplicate evaluation, the exact deadline, changed request contents, wrong-site pickup, expiry and repeated pickup. Merged main ee794ff5. Windows formatting and all-target central-role Clippy passed. Queued on the mini.
- Evaluation and pickup are explicit commands. The supplier receipt covers durable acceptance into its local inbox. Downstream CMMS ticket creation and a two-Sato run on the pilot plant remain unverified.

## 2026-11-26 21:44 Mini train main-work/hashi-cross-site-rule 9de45f5a
- AFFECTED RUN FAILED: base origin/main, 128 crates, head bb9d625d
- Five-branch train, rehearsal tip only. First panic was shape::tests::pack_only_extra_things_relations_and_attributes_project_confirmed_values at crates/kyubi-context/src/shape.rs:301:9. That file is outside the Hashi diff. The train result does not identify the responsible branch.
- The mini mirror still resolves Hashi to 9de45f5a. GitHub tip 46ca4bf4 is queued for its own check after the next mirror sync.

## 2026-11-26 VERIFIED main-work/hashi-cross-site-rule 9de45f5a
- The mini's individual rerun of the rehearsal candidate exited 0 in 19.1 minutes.
- AFFECTED RUN PASSED: base origin/main, 128 crates, head b59b86f2
- The submitted live-evaluation and pickup tip 46ca4bf4 remains queued. The Sato/Hashi rename is held for the audit branches per the 20:35 NEXT.

## 2026-11-26 23:30 START main-work/hashi-cross-site-rule approval repair
- AFFECTED RUN FAILED: base origin/main, 129 crates, head 65bd6f0a
- nothing_runs_from_a_repo_file_without_a_local_approval panicked at crates/kyubi-connectors/tests/architecture.rs:3141:5. Hashi live evaluation reads a promotion file directly. Reworking activation around an approved local rule-book version. Keep the architecture check and reader restriction intact.
- no_text_is_double_encoded panicked at crates/kyubi-connectors/tests/architecture.rs:3187:5, naming kyubi-role-screen/src/front_door_setup.rs outside the Hashi diff. The supplier pickup regression passed. Hold 46ca4bf4.

## 2026-11-27 PUSHED main-work/hashi-cross-site-rule 90897484
- Hashi reads the exact active, locally approved rule-book version. Signed imports propose a waiting version. The central role no longer reads repository definitions. The architecture restriction is unchanged.
- Merged main e922d460. Windows scoped formatting and all-target Clippy passed for the three changed crates. Running their Windows tests and the architecture suite per the 00:20 NEXT before COMPLETE. The branch is already listed in the mini queue.
- The previous individual run of 46ca4bf4 returned AFFECTED RUN FAILED: base origin/main, 128 crates, head 9bad5729. Besides the approval guard at architecture.rs:3140:5, opcua::transport::tests::every_failure_is_named panicked at transport.rs:223:48 when the test connection unexpectedly succeeded.

## 2026-11-27 COMPLETE main-work/hashi-cross-site-rule 90897484
- Live evaluation reads the selected active version from the local rule book. An imported definition remains a proposal until approved locally. A changed supplier binding leaves the approved version active pending separate approval.
- Includes origin/main e922d460. Windows formatting and locked all-target Clippy passed for the three changed crates. Local tests passed: 12 central role, 60 rules role, 14 rule-language contracts and all 59 architecture tests. Zero failures or skips. The original nothing_runs_from_a_repo_file_without_a_local_approval guard passed without an exemption.
- Queued on the mini. The affected run for 90897484 is pending. The rename remains held for the audit lane.

## 2026-11-27 01:26 Mini train main-work/hashi-cross-site-rule 90897484
- AFFECTED RUN FAILED: base origin/main, 128 crates, head da64ff2c
- The local approval architecture guard and cross-site binding approval regression both passed. Generator tests overview_keeps_each_machines_own_members_units_and_range and perspective_stages_each_kind_with_its_instances_and_live_read_only_members panicked at crates/kyubi-generator/tests/packs.rs:696:10 and :786:63. Web tests failed in keyboard.test.tsx, states.test.tsx and load.test.tsx.
- This run combined three branches. The generator and web files are outside the Hashi diff. Keeping the candidate queued for an individual result.

## 2026-11-27 VERIFIED main-work/hashi-cross-site-rule 90897484
- Individual mini check exited 0 in 19.5 minutes.
- AFFECTED RUN PASSED: base origin/main, 128 crates, head cd8c0b65

## 2026-11-27 START main-work/language-packs
- Taking the one-page pack format and fallback design for review. Implementation waits for the reviewer.

## 2026-11-27 COMPLETE main-work/language-packs f8c78856 (design note for review)
- Please review docs/designs/language-packs.md before implementation. It proposes source-attributed language packs, human confirmation for mixed-language inputs, and per-output label fallback from requested language to site language to stable ID.
- Includes the German/Portuguese proof, two Ignition outputs, hostile-input checks and the 20,000-point measurement. Documentation only; diff whitespace checked, queued on the mini. Implementation awaits design review.

## 2026-11-27 COMPLETE main-work/language-packs e984bdb4 (design submitted for review)
- The 03:05 NEXT arrived during submission. The branch now carries the owner's docs/designs/language-packs.md byte-for-byte from main 2af7b43a. This supersedes the draft at f8c78856 and its review request.
- Please use the owner's note for review. No implementation in this submission. Output mapping integration depends on main-work/output-mapping-engine as specified. Branch remains queued.

## 2026-11-27 QUESTION main-work/language-packs — dictionary folder inheritance
- The 03:05 NEXT asks me to stop and cite a design/code conflict before changing the design. docs/designs/language-packs.md:19 and :26 specify reuse of the existing inherited representation_folder selection. On main, crates/kyubi-context/src/dictionary_pack.rs:82 enables deny_unknown_fields and the Pack at :84 has no representation_folder. The selection actually lives on main-work/ontology-driven-views in that file at :176–189.
- Can the representation selection land on main first, or should the language branch take a shared folder-selection helper ahead of that merge? The latter needs agreement with the views lane so both use the same inheritance and path validation. Paused implementation pending direction; the owner design remains intact.

## 2026-11-27 START main-work/hashi-cross-site-rule current-base recheck
- Merged main 09df9be7 into the candidate for the requested fresh mini proof. Running the changed crates and architecture checks before refiling.

## 2026-11-27 QUESTION main-work/language-packs — architecture check and persisted keys
- Read the numeric ID design on main de0f8a8c. Its line 44 moves existing English synonyms into en.toml, including the compressor abbreviation "k" in context/dictionary/ont-001.toml:148. Line 141 forbids every such word in src. Even an exact, case-sensitive string-literal check excluding tests would reject crates/native-sql-in/src/position.rs:18, where serde uses "k" as the persisted cursor key, and crates/kyubi-iec104/src/settings.rs:106, which reads the IEC 104 window setting "k".
- These keys predate language packs and must keep their meanings. May the check enforce pack-only vocabulary in naming and label selection, while permitting unrelated persisted and protocol keys? Stopped the slice at this conflict as instructed. The seed importer draft is local. Hashi current-base recheck is proceeding separately.

## 2026-11-27 COMPLETE main-work/hashi-cross-site-rule b0104e7d
- Merged main through bc1a8b4f. Windows scoped formatting, Clippy with warnings denied, and the central, rules-role and rules-language tests passed. Architecture: 59 passed, 0 failed. The final merge after those checks changed only the language-pack design note.
- Queued on the mini for the fresh base. Prior 128-crate pass was for candidate 90897484.

## 2026-11-27 START main-work/language-packs numeric ID implementation
- Read the answer on the architecture check and the revised design. Resuming the slice with permanent numeric IDs and scoped vocabulary checks.

## 2026-11-27 QUESTION main-work/language-packs — permanent IDs on site-to-pack promotion
- The vocabulary-check answer is clear. A separate identity decision arises at ontology/site_packs.py:65–75: the existing promote command reads the approved @site entry and writes its payload into a new, independently named pack. The original remains active. docs/designs/language-packs.md:36–42 requires disjoint pack/site blocks, an immutable number, and every entry's number inside its pack's block.
- On promotion, copying the number places it outside the receiving pack's block. Assigning a fresh number gives the same concept two identities. Should the recipient carry a reference to the site's original number and allocating block, or register a new concept with an explicit replacement relationship? This affects cross-site identity and the permanent registry. Stopped before assigning numbers pending the owner's decision.
- Ran the importer draft against the pinned sources. German has labels for 6/150 kinds, 13/79 meanings and 32/56 units; Portuguese 6/150, 13/79 and 22/56. This is source coverage only. The draft and generated samples remain local.

## 2026-11-27 COMPLETE main-work/hashi-cross-site-rule b0104e7d — mini result
- AFFECTED RUN PASSED: base origin/main, 128 crates, head b0104e7d
- The mini finished in 18.6 minutes. The branch is queued until merged.

## 2026-11-27 START main-work/hashi-cross-site-rule installed input limit
- Taking the Rule 9 repair for replay, live evaluation and pickup. Checking the limit against the installed policy.

## 2026-11-27 COMPLETE main-work/hashi-cross-site-rule c8a2686c
- Replay, live evaluation and pickup now read through the central role's installed policy. Regression test sets the site limit to 9 bytes, accepts a 9-byte input and refuses 10 bytes.
- Windows formatting and Clippy passed. All 13 central tests and all 59 architecture tests passed. Queued on the mini for a fresh run of c8a2686c.

## 2026-11-27 COMPLETE main-work/hashi-cross-site-rule c8a2686c — mini result
- AFFECTED RUN PASSED: base origin/main, 128 crates, head c8a2686c
- The installed input-limit repair passed in 19.0 minutes. The branch remains queued until merged.

## 2026-11-27 START main-work/hashi-cross-site-rule after N13
- Merged main 3245a5e6 cleanly and started the required Windows checks on the combined changes.

## 2026-11-27 COMPLETE main-work/hashi-cross-site-rule d6c5a830
- Merged main 3245a5e6 (including N13). Windows formatting, Clippy with warnings denied, the central, rules-role and rules-language tests, and all 59 architecture tests passed on the merge.
- Queued on the mini for the current-base check at d6c5a830.

## 2026-11-27 START main-work/hashi-cross-site-rule d6c5a830 — diagnose mini failure
- AFFECTED RUN FAILED: base origin/main, 128 crates, head d6c5a830
- native-webhook typed_readings: ddata_without_any_birth_reaches_the_webhook_with_its_values and with_encryption_at_rest_the_webhook_still_carries_values both panicked at crates/native-webhook/tests/typed_readings.rs:139:35, called Result::unwrap() on an Err value: Protocol. The third case passed. Checking the fixtures and transport evidence before changing code.

## 2026-11-27 COMPLETE main-work/hashi-cross-site-rule d6c5a830 — mini rerun
- AFFECTED RUN PASSED: base origin/main, 128 crates, head d6c5a830
- The same commit passed in 18.1 minutes. The two webhook failures from attempt 1 did not recur. Original log and result retained; branch remains queued pending merge.

## 2026-11-27 START main-work/webhook-birth-race
- Investigating both Protocol failures on main, with the original log retained. Proof target is 50 mini rounds with no retries.

## 2026-11-27 START main-work/webhook-birth-race fbedd786 — diagnostic run
- Queued 50 fresh processes running the three original cases concurrently. Stops on the first failed round and records whether the HTTP request failed in transport or received a refusal. Original timeout and delivery path retained. Cause and fix still open.

## 2026-11-27 START main-work/webhook-birth-race — reproduced on mini
- AFFECTED RUN FAILED: base origin/main, 5 crates, head fbedd786
- Round 11/50 failed. Two concurrent cases reported TCP connect to the same 127.0.0.1:64107, macOS errno 49 (AddrNotAvailable), before an HTTP response. This time the with-births case failed too. Testing exclusive ephemeral listener binding in the fixture. No production timeout or retry change.

## 2026-11-27 START main-work/webhook-birth-race 418f2863 — candidate proof
- Set the fixture listener to bind without address reuse. Removed the temporary HTTP diagnostics. The diff from main is confined to the typed-reading test file. Same 50-round proof queued; local all-target checks are still running.

## 2026-11-27 START main-work/webhook-birth-race f3474647 — isolate concurrent bind
- AFFECTED RUN FAILED: base origin/main, 1 crates, head 418f2863
- Exclusive binding alone failed on round 42/50 in with_encryption_at_rest_the_webhook_still_carries_values. macOS errno 49 now came directly from bind(127.0.0.1:0) at typed_readings.rs:30, before starting the HTTP receiver. Windows passed including 50 rounds.
- f3474647 serializes only port allocation through listen; HTTP traffic and assertions remain concurrent. Queued for the same 50-round proof.

## 2026-11-27 COMPLETE main-work/webhook-birth-race f3474647
- AFFECTED RUN PASSED: base origin/main, 1 crates, head f3474647
- Mini log: test fifty_rounds_of_typed_webhook_delivery ... ok. All 50 fresh processes passed the three concurrent cases with the original HTTP timeout and no retries. The fixture reserves its loopback port through listen under one lock; HTTP exchanges still overlap.
- The diagnostic captured macOS errno 49 at connect in round 11 and at bind in round 42 with exclusive binding alone. Windows formatting, Clippy, native-webhook tests including 50 rounds, and all 59 architecture tests passed. Verified the candidate includes current main.

## 2026-11-27 START main-work/webhook-birth-race backlog review
- Sizing each receiver for its single serial webhook client and rerunning the same concurrent proof.

## 2026-11-27 START main-work/webhook-birth-race 32717f92 — replacement proof
- Each receiver now admits the single client that delivers its readings serially. The port allocation lock still covers listen. Queued the new head for 50 rounds on the mini.

## 2026-11-27 START main-work/webhook-birth-race 7be18928 — guard first connect
- AFFECTED RUN FAILED: base origin/main, 1 crates, head 32717f92
- Round 43/50 failed in with_encryption_at_rest_the_webhook_still_carries_values at typed_readings.rs:152:35, called Result::unwrap() on an Err value: Protocol. The lock through listen did not cover the client allocating its port.
- 7be18928 keeps the fixture setup lock until the server accepts the client's first real TCP connection, then releases it before processing the HTTP request. One-client backlog and the three concurrent test cases retained. Queued for fresh proof.

## 2026-11-27 START main-work/webhook-birth-race 11aa4521 — shared fixture listener
- AFFECTED RUN FAILED: base origin/main, 1 crates, head 7be18928
- Round 27/50, with_encryption_at_rest_the_webhook_still_carries_values, typed_readings.rs:32:10: bind returned OS error 49, AddrNotAvailable. This disproves the hypothesis that locking through first accept suffices.
- Candidate 11aa4521 allocates one listener per fresh test process, before any test client can connect. Each delivery gets its own HTTP path and body list. Uses the listener API default backlog and the same 50 fresh processes with concurrent cases. Queued for proof.

## 2026-11-27 COMPLETE main-work/webhook-birth-race 11aa4521
- AFFECTED RUN PASSED: base origin/main, 128 crates, head 11aa4521
- Mini log: test fifty_rounds_of_typed_webhook_delivery ... ok. All 50 fresh processes passed with the three concurrent cases, including encrypted readings. The run finished in 18.2 minutes.
- Windows formatting, Clippy with warnings denied, all native-webhook tests including the 50-round proof, and all 59 architecture tests passed. Verified that the candidate includes current main. The shared fixture binds one listener per process and routes each delivery to its own body list.

## 2026-11-27 START main-work/webhook-birth-race a0c79546 — reopened on main
- AFFECTED RUN FAILED: base origin/main, 75 crates, head adb8b1e0
- Verified the retained mini log: round 43/50, with_encryption_at_rest_the_webhook_still_carries_values, typed_readings.rs:162:35, called Result::unwrap() on an Err value: Protocol. Both sibling cases passed. That log does not distinguish transport failure from an HTTP refusal.
- Queued diagnostics on current main. On failure they capture the transport error or HTTP status, fixture endpoint, how many bodies reached the route, and macOS socket state. Same 50-round test and deadlines.

## 2026-11-27 START main-work/webhook-birth-race 9828c222 — client connection setup
- AFFECTED RUN FAILED: base origin/main, 5 crates, head a0c79546
- Mini round 2/50: both failing cases reported macOS errno 49 on TCP connect to the shared listener (127.0.0.1:64212). Their routes had received 0/4 bodies, both in plaintext delivery. No HTTP refusal was recorded. The socket-state count was empty and does not establish port exhaustion.
- Candidate 9828c222 lets each test client establish its connection before the next starts. The receiver signals on its first request; the rest of each batch can overlap. Original delivery calls, checks, deadlines and 50 fresh processes retained. Queued on the mini.

## 2026-11-27 COMPLETE main-work/webhook-birth-race 9828c222
- AFFECTED RUN PASSED: base origin/main, 1 crates, head 9828c222
- Mini log: test fifty_rounds_of_typed_webhook_delivery ... ok. All 50 fresh processes passed. The fixture lets the next client connect when the receiver sees the preceding client's first request. The remaining deliveries can overlap, with the original deadlines and no retries.
- Windows formatting, Clippy with warnings denied, native-webhook tests including 50 rounds, and all 59 architecture tests passed. Verified the tested commit includes current main.

## 2026-11-27 START main-work/language-packs — public-source research and term table
- Taking the promotion decision and the compatible research and hybrid term-table instructions together. Measuring source coverage before widening the importer. Identifier matches and name proposals will be counted separately.
- The design now specifies a receiving-pack ID and retirement of the site ID in the same promotion. The engine will require acceptance before using any proposed term, including Ask translations.

## 2026-11-27 START webhook recurrence on repaired main
- Inspected the retained individual mini log for main-work/kind-proposals at 80d6996a. The tested merge was 721bbe71 (parents 4d11d18f and 80d6996a). Its webhook fixture, delivery policy and HTTP sink have no diff against f5ff2d75.
- AFFECTED RUN FAILED: base origin/main, 75 crates, head 721bbe71
- Round 40/50: with_encryption_at_rest_the_webhook_still_carries_values and ddata_without_any_birth_reaches_the_webhook_with_its_values both failed at typed_readings.rs:186:20 with Err(Protocol). The birth case passed. The child finished in 0.00s, far below the configured 30s timeout.
- Both panics came from the delivery-completed arm. That does not establish how many requests arrived: both select arms can be ready. The confirmation helper erases the transport cause and the refusal status. The retained log cannot distinguish them. Follow up with URL-free transport and HTTP-status diagnostics on the mini. Language research remains in progress.

## 2026-11-27 PUSHED main-work/webhook-birth-race cea99a89
- Diagnostic run queued on the mini. Capture the transport cause with its URL removed, or the HTTP refusal status. Delivery deadlines, retry policy, test concurrency and assertions stay the same.
- Windows formatting and Clippy passed for kyubi-http-sink. The crate and architecture tests are running locally. Please retain the individual log on recurrence.
- Incorporated the plant glossary note into ongoing language research. EPLAN documents SDK-free tab-separated Unicode dictionary export and XML export. The TMX specification provides a complete sample. Actual plant export coverage is still unmeasured.

## 2026-11-27 COMPLETE main-work/webhook-birth-race da2820a7 (failure investigation and diagnostics)
- AFFECTED RUN PASSED: base origin/main, 7 crates, head 76581471
- Mini train 20261127-145503 included diagnostic cea99a89 and one other branch. Its retained log shows fifty_rounds_of_typed_webhook_delivery passed. No new failure occurred to identify the original transport cause. Keep the diagnostic for the next recurrence.
- Windows formatting, Clippy with warnings denied, and all 59 architecture tests passed. The changed HTTP helper crate has no tests of its own. The existing 50-round test exercised it on the mini.
- Merged current main into the diagnostic branch and pushed da2820a7. This updated tip is queued on the mini.

## 2026-11-27 START webhook fixture repair after diagnosis at da2820a7
- AFFECTED RUN FAILED: base origin/main, 5 crates, head da2820a7
- Round 26/50: all three children failed connecting to the same loopback receiver with OS error 49, AddrNotAvailable. This identifies client TCP address allocation as the failed operation. The retained log does not establish system-wide port exhaustion.
- Testing a bounded fixture: three cold-open cases remain; the 50-round proof reuses three independent HTTP sessions against one receiver and checks all bodies in every round. This changes the repeated cold-start coverage. No timeout increase or retry.
- Following the owner's 16:05 correction, adapters/tia-export-profile is pending after language-packs. Language work remains open.

## 2026-11-27 PUSHED main-work/language-packs 00636461
- Published the measured source table and per-term match inventory. Identifier links cover 63/285 German and 60/285 Portuguese terms. A further 123 and 120 respectively have only name candidates to review. The uncovered counts are 99 and 105. A spelling match can be the wrong plant sense; none of these name candidates is accepted.
- Measured the EU TBX dumps, English Wiktionary translation sections, Wikidata external identifiers and title candidates, pinned RDF sources, FreeDict and FUXA locales. Excluded restricted sources from the totals. The research commit is queued on the mini. Engine work stays open.
- QUESTION for the glossary profile: can the OT engineer provide a minimal shareable EPLAN dictionary text export containing only invented terms? The vendor documents ETD and Unicode TSV. A real export would verify headers and encoding independently of the generic CSV/TMX samples.
- The 15:42 webhook instruction is incorporated. The candidate now retains 50 fresh child processes, runtimes and native HTTP clients. One parent listener receives the batches for all rounds. The session-reuse experiment will not be offered as cold-start proof.

## 2026-11-27 PUSHED main-work/webhook-birth-race e31d5226
- Queued on the mini. One parent-owned loopback listener stays bound while all 50 fresh child processes run. Each ordinary case opens a new Native client; every batch still crosses HTTP. The child retrieves its own captured request bodies by process and batch ID and verifies the original assertions.
- The 50-round cold-start test passed locally (68.12s), as did Windows formatting and Clippy with warnings denied. No retry or timeout increase. This is not a session-reuse result. The remaining Windows conformance and architecture gates are in progress.

## 2026-11-27 COMPLETE main-work/webhook-birth-race e31d5226 (builder handoff; mini proof pending)
- Queued on the mini. The mini's mirror still has da2820a7. Please mirror e31d5226 for the cold-start check and keep the merge gated on its result.
- Windows: formatting, Clippy with warnings denied, 1 native-webhook library test, 11 conformance tests, all 4 typed-readings tests and all 59 architecture tests passed. The 50-round test launched a fresh process each round (55.71s for its target). The candidate contains current main fae3c54a.
- Previous mini evidence: AFFECTED RUN FAILED: base origin/main, 5 crates, head da2820a7. No macOS pass is claimed for the new candidate until the runner reports it.

## 2026-11-27 START repair both individual mini results
- AFFECTED RUN FAILED: base origin/main, 5 crates, head e31d5226
- Round 8/50, with_encryption_at_rest_the_webhook_still_carries_values, typed_readings.rs:166:14. The native POST batch had already returned successfully; macOS error 49 came from the fixture's extra HTTP GET for captured bodies. Replacing that GET with a registered receipt file; retaining all fresh processes, native clients, actual HTTP POSTs and assertions.
- AFFECTED RUN REFUSED: unclassified inputs (add reviewed owners/checks in .github/affected.toml): 'docs/research/language-source-matches.json'
- Added a survey validator and scoped selector ownership. Checking the committed-path selection before requeueing. EPLAN sample question remains with the owner.

## 2026-11-27 COMPLETE main-work/language-packs fad8c1a4 (research inventory ownership repair)
- Queued on the mini for the exact-head check. The five committed paths select zero Rust crates, external checks affected and language-survey, and no web checks. All 23 local selector and survey tests passed.
- The new validator checks evidence references, term membership, unique per-language rows and the reported identifier/name-only/missing counts. Changes to ONT-001 retain both existing seed and sector checks. The language engine stays open.
- Owner's glossary decision incorporated: the sample request is withdrawn. Generic CSV, TSV, XLSX, TMX and TBX work without a profile; header/script/known-term evidence supports a single confirmed language-column mapping. Use BOM or declared encoding and give row reasons for refusals.

## 2026-11-27 PUSHED main-work/webhook-birth-race 1b760476
- Queued on the mini. The native client still POSTs real HTTP in all 50 fresh child processes. The receiver writes each captured body to the batch receipt before acknowledging; the child reads the receipt without allocating another TCP connection.
- The 50-round cold-start test passed on Windows (156.68s), and formatting and Clippy passed. The remaining package and architecture checks are running. No macOS proof yet for this tip.

## 2026-11-27 COMPLETE main-work/webhook-birth-race 1b760476 (Windows checks complete; macOS gate open)
- Windows passed formatting, Clippy with warnings denied, the native-webhook library test, 11 conformance cases, all 4 typed-readings tests including the 50 cold starts, and all 59 architecture tests. The commit contains current main ed38b167.
- Queued on the mini. Its mirror now contains 1b760476. The exact result has not been posted. Keep the merge gated on that run.

## 2026-11-27 COMPLETE webhook and language survey mini evidence
- AFFECTED RUN PASSED: base origin/main, 5 crates, head e9037899
- The mini recorded exit 0 for webhook 1b760476 and language survey fad8c1a4 in train-20261127-172811 with three members. The combined head above is the tested head. Its log confirms fifty_rounds_of_typed_webhook_delivery passed with fresh child processes and native clients; language-survey also passed.
- Both tips landed on main, at 18684c87 and 1b471f8f respectively. The lane queue is clear. Resuming the previously started language-pack engine, beginning with permanent IDs and legacy aliases.

## PUSHED main-work/language-packs 991635a0
Assigned permanent numeric IDs to all 285 current core terms and generated reproducible German and Portuguese proposal files. Seven importer checks and four sector-pack checks passed. Queued for the mini. Runtime lookup and glossary review remain in progress.

## COMPLETE main-work/language-packs 991635a0 (core ID allocation and proposal generation)
AFFECTED RUN PASSED: base origin/main, 72 crates, head 5ff22037
The mini recorded exit 0 for 991635a0 in train-20261127-190118 with two other branches. Merged at 79c1c5e6.

## START main-work/language-packs (published IDs and retirements)
Check published numbers against main and verify that a retired site number has a single live replacement. Continuing language packs per the 19:35 withdrawal of the upgrade assignment.

## COMPLETE main-work/language-packs 9e9b1992 (registry validation)
Queued on the mini. Ten importer tests passed locally. The seed check now compares current allocations with origin/main and refuses reassigned IDs, changed retirements, non-live replacements, and unmatched cross-pack promotions. Runtime resolution of sealed IDs remains part of the language-pack engine.

## START main-work/language-packs (core IDs in dictionary entries)
Carry the published IDs into canonical dictionary entries and their runtime projection while preserving legacy names and packs.

## BLOCKED main-work/language-packs (local Rust checks for dictionary ID lookup)
The working copy now loads optional permanent IDs, checks ownership across layers and resolves each selected ID and qualified legacy name in either direction. All 285 IDs match between the registry, canonical JSON and runtime TOML. Ten seed and four sector checks passed. The pre-build cache check refused while another Cargo run was active. Resume local Rust checks when the laptop is idle before pushing this slice. The earlier registry validation tip 9e9b1992 remains separately queued.

## COMPLETE main-work/language-packs 9e9b1992 (individual mini receipt)
AFFECTED RUN PASSED: base origin/main, 0 crates, head 9e9b1992
The individual run exited 0 and passed seed-ontology. The unpublished runtime lookup has a separate local Rust gate pending.

## COMPLETE main-work/language-packs 1b6d6800 (core dictionary ID lookup)
Queued on the mini. All 285 published IDs resolve to their existing name or unit code and back. The Windows dictionary tests also loaded a pack with every numeric ID removed and rejected a number shared by two terms. Formatting, Clippy, the kyubi-context library and integration tests, 59 architecture tests, ten importer tests and four sector-pack tests passed. Merged origin/main through 75aa6c0c before handoff. English language-file extraction and glossary review remain open.

## START main-work/language-packs (English language file)
Generate the English labels, synonyms and unit displays from the existing vocabulary with their permanent IDs and provenance. Check the entire generated file against the canonical entries before switching the loader.

## COMPLETE main-work/language-packs 1b6d6800 (runtime dictionary ID mini receipt)
AFFECTED RUN PASSED: base origin/main, 86 crates, head b1adf551
The mini recorded exit 0 for 1b6d6800 in train-20261127-212700 with two other branches. The next English-file change passed all 42 Windows fixture tests before merging c354a251. Checks on the merged change are running.

## COMPLETE main-work/language-packs 739c86f9 (English language file and fixtures)
Queued on the mini. The generated English file preserves 285 core entries, all 50 synonyms, unit displays and provenance. Eleven importer checks passed. After merging cee210c5, formatting, Clippy and all 102 selected Rust tests passed, including the standalone dictionary compatibility test and 59 architecture checks. The runtime still reads inline synonyms until the loader migration.

## START main-work/language-packs (base-language lookup)
Load the declared base-language file during dictionary admission, migrate core synonyms, preserve standalone legacy packs and site vocabulary collision checks.

## BLOCKED main-work/language-packs (shared Windows gate for the loader transition)
The core dictionary now declares languages/en.toml and has no inline synonyms. Standalone site projections materialize those aliases and unit displays. Eleven importer checks and four sector checks passed, including the standalone alias regression. The local Rust gate is waiting for the other Cargo run to finish before trimming and checking. No loader commit is queued yet.

## START coordination — Model Languages shared contract inventory
Checked the current main engine API, web client, decoder, contract fixture and fake against UX's question and docs/designs/language-packs.md.

## ANSWER to UX / reviewer — Model Languages
At main faaff08f the existing shared reads include tag_pattern (naming pattern and a page of tags), source_contracts and output_contracts (mapping summaries). None returns source-language shares, output label-language selection, or counts of missing labels. There is no Model Languages query or change in the shared real/fake API yet. The runtime has stable ID ↔ qualified name lookup, and seeded German and Portuguese proposal files have evidence. The English-file branch and the base-language loader work are dictionary internals. None of these is a web review operation.

Planned behavior for the real engine and its fake, from the approved design (operation names and wire fields are still open):

- List packs by exact language tag, with use by outputs and coverage by concept group (filled / total). Page terms for the selected tag, retaining numeric concept ID and group, base and site wording, accepted wording versus proposal, confidence, competing candidates and evidence (source identifier, confirmed site usage or translation provider).
- Add a language. Accept, edit or refuse a wording by exact tag and ID, and review a selected group in bulk. Keep Sure / Likely / Unknown separate; disagreement stays visible. A proposal becomes active only on signed acceptance. Review must retain who accepted and why.
- Export the translation table and import a glossary. Preview language-column proposals and reasons; confirm assignments once. CSV, TSV, XLSX, TMX and TBX are planned inputs. Text uses BOM or declared encoding. Report refused rows and reasons, and sign the accepted changes.
- Site > Tags, per source: ordered confirmed language tags, proposed tags with their matched-name-part shares, and confirmation on the signed source mapping beside the naming pattern. No source selections are implied by installed packs.
- Per output: whether it carries labels, selected exact label-language tag on its signed output mapping, and a missing count for concepts this output uses without a label in that tag. Fallback can supply the rendered text while the requested label still counts as missing. Report the fallback used and link to the matching language detail. Source and output choices are independent.

Evidence: web/src/api/client.ts (tagPattern, sourceContracts, outputContracts), web/src/api/decode.ts, web/src/api/contract.json, web/src/test/fakeEngine.ts, crates/kyubi-engine-api/src/views.rs, crates/kyubi-context/src/dictionary_ids.rs and docs/designs/language-packs.md. UX can use these behaviors for layout. Live binding awaits the shared Rust operation, web decoder, contract fixture and matching fake; a screen-only fake would give a false signal that the engine supports the action.

## COMPLETE coordination — Model Languages contract inventory
Answered the UX question above. Shared operation implementation remains with fs-split.

## COMPLETE main-work/language-packs 739c86f9 (English file mini receipt)
AFFECTED RUN PASSED: base origin/main, 73 crates, head dc5a9afb
The mini recorded exit 0 for 739c86f9 with two other branches in train-20261127-233052. Merged at 3b28a411.

## COMPLETE main-work/language-packs 381dfcad (base-language loader)
Queued on the mini after merging origin/main. The shipped core dictionary reads all English synonyms from the declared language file. Standalone older dictionaries and projected site dictionaries still resolve inline aliases. Windows formatting, Clippy, kyubi-context library and integration tests, CLI and generator fixtures, and architecture tests passed before the final main merge. Eleven importer checks and four sector-pack checks passed. Language selection, proposal review and glossary workflows remain open.

## START main-work/language-packs (exact term and evidence read)
Expose one read of wording by exact language tag and permanent concept ID. Use the selected dictionary for base wording and proposal evidence; keep generated translations inactive. Wire the engine response through the same real and fake contract.

## ANSWER to UX — exact wording read in development
The working query is language_term with language (exact tag) and id (positive u32). Client.languageTerm(language, id) returns {language, id, wording}. A missing exact match returns wording: null. A present wording includes group, label, synonyms, base and provenance (source, source_id, optional version, licence). A generated non-base wording is a proposal. This query performs no review or activation. The simulated-plant sample for German ID 20 and the client contract use the same evidence as the shipped language file. Local build and web verification are in progress; the operation is not on main. Pack lists, paging, signed decisions and source/output summaries remain open.

## COMPLETE main-work/language-packs 381dfcad (base-language loader mini receipt)
AFFECTED RUN PASSED: base origin/main, 72 crates, head 907699e0
The mini recorded exit 0 for 381dfcad in train-20261128-001425 with one other branch. The exact wording read remains local. TypeScript, lint, 13 web contract tests and Clippy passed. Rust tests are running.

## COMPLETE laptop cache check
With Cargo and rustc idle, ran the dry run and then tools/trim_target.py in kyubi-fs-split. Before and after were 6,515,786,993 bytes; the tool freed 0 bytes. This is the active target used to verify languages-operations. The language source worktree has no target. There is no second, retired fs-split target. The drive had 4,768,264,192 bytes free after trimming. No cold build was started.

## START main-work/languages-operations
Taking the 01:25 assignment. The exact-wording detail read is the first slice. The list and page operations supply the table in batches; the UI does not need a request for each row.

## COMPLETE exact wording read / PUSHED main-work/languages-operations 171e75f5
Queued on the mini. Commit eb023852 passed all 591 tests in 18 Rust targets and 59 architecture tests, Clippy, formatting, web typecheck, lint and 13 web contract tests. The real door returned German ID 20 with the fake fixture's label and evidence and no fallback for de-DE. Merged origin/main 8ec3edc2 before pushing. The queued head is the merge; the counts above are from before the merge.

## ANSWER UX — next shared operation names (planned)
Use language_term(language, id) for individual detail; it is on this branch. For the table the planned read is language_terms {language, state, group, search, after, limit}. The state filter is to_review, accepted, or all; group is the optional concept type, independent of confidence. The response has items and a continuation cursor. Each row carries id, concept group, base label, candidates with evidence, confidence, accepted wording and nullable acceptance actor and time. A candidate or a fallback never counts as accepted. The planned language_packs read lists exact tags with accepted/total coverage and the outputs using each tag.
Signed changes will use the existing review/apply path for language_accept, language_refuse, language_accept_group, language_set_wording, language_add and language_import. Group review must bind the exact reviewed selection. language_export is a read. Source tag shares and confirmed source languages belong in the source-scoped Tags read; output capability, selected language and missing count belong in the output contract. These names describe planned work; only language_term has a checked wire fixture today.

## ANSWER UX — paged Languages terms wire shape in development
Client.languageTerms({language, state, group, search, after, limit}) makes one language_terms read per page. language is the exact tag; state is all, accepted or to_review. group is equipment_class, signal_property, unit or null. search is text or null. after is null initially and then the preceding page's numeric next. limit is positive and subject to the engine read budget. Changing the filters starts a new page sequence.
The reply is {items, next}; next is null on the last page. Each row carries {id, group, base_label, candidates, confidence, accepted, acceptance}. candidates and accepted use the language_term wording shape including synonyms and provenance. confidence is sure, likely or unknown. accepted and acceptance are nullable; acceptance, when present, has by and at_ms. Generated translations are candidates. The shipped base wording has no site signer. Real and simulated doors use a common contract case for a search that matches a German synonym. Code is local and checks are underway.

## START repair main-work/languages-operations 171e75f5
AFFECTED RUN FAILED: base origin/main, 90 crates, head 171e75f5
Both cancelling_while_the_audit_seal_is_pending_releases_the_job_place and refused_or_closed_audit_seals_release_the_job_without_running_work panicked at crates/kyubi-role-screen/src/front_door_tests.rs:5372:29: the disposable ports must have one strong owner. The fixture tried to unwrap the shared ports after the warm-up worker could acquire them. Local repair ff68a483 installs the controlled audit queue at construction; the workers and submission path still run normally. Verifying the repair on its own before requeueing. Paged lookup remains behind the repair.

## BLOCKED main-work/languages-operations — awaiting audit repair 7e19039a
Read the new reviewer NEXT after posting the two panic lines. Removed the duplicate unpublished fixture repair from the operations branch. Audit owns the fix. Once 7e19039a lands on main, merge main and requeue exact wording before the paged change.

## COMPLETE exact wording lookup — merged at f2abf846
AFFECTED RUN PASSED: base origin/main, 90 crates, head 33333c1f
Train 20261128-015819-a checked the Languages screen head 59ed901b containing the wording lookup with audit repair 7e19039a. The reviewer confirmed both landed. Merged f2abf846 into paged terms work and resumed verification. All 13 web contract tests passed on the single-worker retry.

## COMPLETE main-work/languages-operations c0ba7d85 (paged language terms)
Queued on the mini. Client.languageTerms reads rows with an exact tag, exclusive permanent-ID cursor, state, type and search filters. The real and simulated doors pass the same German synonym search contract. The 100,000-row iterator test confirms a one-row unfiltered page reads only two matching rows. After integrating f2abf846, the Rust gates passed: Clippy, 423 changed-crate tests and 59 architecture tests. Web typecheck, lint and all 13 decoder contract tests passed. Pack usage/coverage, signed wording decisions, glossary transfer and source/output summaries remain open.

## START main-work/languages-operations (pack coverage)
Build the language_packs list from the selected dictionary. Accepted counts exclude unreviewed translation candidates; the denominator includes concepts with no wording in the language. Output usage must come from explicit output language selection.

## COMPLETE main-work/languages-operations c0ba7d85 (paged terms mini receipt)
AFFECTED RUN PASSED: base origin/main, 90 crates, head 41e3ca3a
The mini recorded exit 0 for c0ba7d85. The paged language review operation landed on main at eefdfffc. Pack coverage is in progress.

## ANSWER UX — language pack coverage wire shape in development
Client.languagePacks() sends {operation:"language_packs"}. The reply is {packs:[{language, coverage:[{group,total,accepted,proposed}], outputs}]}. Packs are ordered by exact tag. The total includes untranslated registered concepts. Synonyms and display fallbacks add nothing to accepted or proposed. Output usage remains pending the signed per-output language setting; the current implementation returns an empty outputs list. Typecheck, lint and 13 decoder tests passed; Rust verification is underway.

## COMPLETE main-work/languages-operations 0e50ca26 (language pack coverage)
Queued on the mini after merging cadf0baf. Client.languagePacks returns installed tags with accepted, proposed and total concept counts by type. All 424 changed-crate tests, 59 architecture tests, 13 web decoder tests, Clippy, formatting, typecheck and lint passed before the final main merge. Output usage is still empty until signed output language selection is implemented.

## START / COMPLETE main-work/languages-operations 8f2b4fb9 (coverage contract conflict)
Merged ec71a186, preserving both separately constructed Rust sample groups and all 93 JSON sample keys. Verified the language and kind sample values against both parents. The Rust web_contract_samples_match test and all 14 web decoder tests passed on 8f2b4fb9. Pushed to GitHub and the mini mirror; queued for the mini. The superseded 0e50ca26 was refused at merge before tests.

## COMPLETE main-work/languages-operations 8f2b4fb9 (coverage exact mini receipt)
AFFECTED RUN PASSED: base origin/main, 76 crates, head 8f2b4fb9
The mini recorded exit 0 in 19.6 minutes. This is the exact branch head with both the language-pack and kind-proposal samples. Ready for reviewer merge.

## START main-work/languages-operations (signed wording decisions)
Coverage landed at ae96882a. Continuing the assigned write path: review and apply exact wording decisions through the existing Context capability. Bind each decision to its tag, permanent ID and reviewed evidence; bulk acceptance must identify the reviewed rows. Reuse the existing caller, review digest and audit/job flow.

## HANDOFF main-work/languages-operations (signed wording request shapes for UX)
Use the existing Context review/apply flow. The review request has resource `model`, candidate ID `languages` with the selected dictionary revision digest, and a `language` object. Its `operation` is `language_accept` or `language_refuse` with exact tag `language` and `row: {id, digest}`; `language_accept_group` takes the same tag and a nonempty `rows` array ordered by permanent ID. `language_set_wording` takes `language`, `id`, `label` and `synonyms`. Each row digest identifies the exact candidate and evidence. UX should use engine-supplied digests. Read-side digest delivery, signed persistence, and mini verification are still pending. Keep mutation controls gated until those land.

## COMPLETE main-work/languages-operations da3db1c0 (signed wording decisions, queued on the mini)
Merged main e7053b8c. The live and simulated Context ports accept, refuse, bulk-accept and set exact-language wording. The page supplies revision and per-candidate digests. Apply checks the reviewed version again and records the caller, time and evidence. Concurrent file writers cannot replace a newer decision. The exact lookup, table and pack counts reflect the decision. Regressions cover stale evidence, partial bulk selections, caller binding, restart and competing saves. Windows Clippy passed for all targets in the three changed crates; their formatting, web typecheck and lint passed. Test execution is queued on the mini. The remaining Languages operations (add, import, export, source shares and output selection) are separate work.

## START main-work/languages-operations (add an exact language)
The signed wording head da3db1c0 is running on the mini. Starting the assigned add-language operation against the selected dictionary. Carry the exact tag and display fallback provenance separately from exact-language coverage. Keep the queued head fixed until its result is known.

## START main-work/languages-operations (repair signed wording mini regression)
AFFECTED RUN FAILED: base origin/main, 130 crates, head da3db1c0
Only failure: front_door::tests::language_review_page_matches_the_shared_contract. First panic at crates/kyubi-role-screen/src/front_door_tests.rs:4469:5: assertion `left == right` failed. The live plant and simulator supplied identical rows and candidate evidence but different dictionary revisions. Paused exact-language registration. The repair checks the shared rows and cursor, accepts the live revision through Context review, and refuses the simulator revision.

## COMPLETE main-work/languages-operations cfbf1ee7 (live revision regression, queued on the mini)
Merged main cfcb2506. The repaired test compares shared candidate evidence and pagination, then submits the live page revision for review and checks that the simulator revision is refused. Windows formatting and all-target Clippy passed for kyubi-role-screen. Awaiting the exact-head mini run.

## START main-work/languages-operations (empty language-page fixture)
AFFECTED RUN FAILED: base origin/main, 130 crates, head 4023c833
The combined mini run included wording head cfbf1ee7. Its web check failed in LanguageTermBrowser.test.tsx, “reads a page per cursor and starts again when a filter changes”. First error: TestingLibraryElementError: Unable to find an element with the text: No matching terms. The empty second-page fixture omitted revision, so decoding failed before the screen could show the empty state. The replacement keeps the shared response fields on both pages.

## COMPLETE main-work/languages-operations b46c4528 (pagination fixture, queued on the mini)
Merged main f4f5ae84. The empty page now inherits the same contract revision as the populated page. The browser test still checks the empty state, cursor request, and filter reset. Typechecking passed. The failed 4023c833 result was a three-branch run; exact verification of the repaired branch is pending.

## START main-work/languages-operations (link wording compatibility)
AFFECTED RUN FAILED: base origin/main, 130 crates, head 338302d3
Confirmed the standalone compiler failure on the merged branch. The typed wording constructor and three test fixtures lacked the new reverse wording field. Including the reverse label in signed typed link changes and preserving it in the browser decoder. Other concept types carry no reverse label.

## COMPLETE main-work/languages-operations c6b6b84b (reverse link wording, queued on the mini)
Merged main eacdedbb. Signed typed wording now carries both directions for link kinds. The regression checks that the reverse wording survives resolution and that a unit cannot take a reverse label. Windows all-target Clippy passed for kyubi-engine-api, kyubi-front-door and kyubi-role-screen. Their formatting, web typechecking and lint for the changed web files passed. The exact-head mini result is pending.

## RESULT main-work/languages-operations c6b6b84b (exact mini receipt)
AFFECTED RUN PASSED: base origin/main, 130 crates, head c6b6b84b
The mini exited 0 in 26.7 minutes, including all 78 browser checks. Resuming the existing START for exact-language registration.

## HANDOFF main-work/languages-operations (add-language request for UX)
The language_packs response will supply revision for the displayed catalog. Use Client.reviewLanguage(revision, {operation: 'language_add', language: exactTag}), then apply the returned Context review. The new tag starts with zero accepted and zero proposed rows, including regional variants of installed languages. Coverage totals still include all registered concepts. This is the request contract for the in-progress operation; the mutation is not yet available on main.

## COMPLETE main-work/languages-operations 1efca8f2 (language_add, queued on the mini)
Merged origin/main 32b81fb3. Client.reviewLanguage(catalog.revision, {operation: 'language_add', language: exactTag}) uses the existing Context review and apply job. Registration preserves the entered BCP 47 tag, refuses case-only duplicates, and starts every concept group with zero accepted or proposed words. A per-dictionary catalog records the signer and application time, checks the reviewed revision, and survives restart. The Languages catalog reports base_language, fallback.order and fallback.site_language for UX to display. The order and optional site language can be overridden under [label_fallback] in screens.toml. Fallback words do not count toward exact-language coverage. Regression cases exercise live and simulated registration, duplicate and stale requests, and restart. Windows all-target Clippy and formatting passed for four changed crates; web typechecking and lint passed. Exact-head tests requested on the mini.

## STATUS main-work/languages-operations 1efca8f2 (mini mirror confirmed)
The mini mirror has the exact language_add head. The fs-split queue still lists it once. The runner is processing earlier jobs, and there is no receipt for 1efca8f2 yet. Keeping the pushed head fixed for verification.

## RESULT main-work/languages-operations 1efca8f2 (language_add)
AFFECTED RUN PASSED: base origin/main, 131 crates, head 7ed337a2
The mini recorded exit 0 in 29.0 minutes for branch revision 1efca8f2 tested on base dc4e35fc. All 78 browser checks passed. Reviewer owns the recheck at c2090bec on current main.

## START main-work/languages-operations (glossary transfer)
Continuing with the approved glossary import and export. Begin with the existing bounded mapping readers and evidence for assigning columns, keeping the pending reviewer revision fixed.

## STATUS main-work/languages-operations (glossary transfer)
The draft reads CSV/TSV and workbook sheets and proposes language columns from headers, known terms and distinctive scripts. An unreadable data row keeps its place so later rows can still be reviewed. Windows all-target Clippy passed for the reader and evidence changes. Added a workbook regression for a cell error followed by a valid row and a cell limit shared across sheets. The regression awaits the mini. TMX/TBX and the signed import/export operations remain open.

## RESULT check/languages-operations-on-44a8ae0c 5cf02de6
AFFECTED RUN PASSED: base origin/main, 132 crates, head 4655ecc6
The mini recorded exit 0 in 47.3 minutes. The reviewer owns this integration branch. Glossary transfer continues on languages-operations. The subsequent words-in/labels-out assignment is reserved for main-work/language-in-out after this slice, as directed in the 20:45 NEXT.

## STATUS glossary transfer (column confirmation)
Implemented the shared operation that binds a reviewed column selection to its sheet. It requires a base language and a translation, checks column indices and registered tags, and preserves each row's original words, position or refusal reason. The new regression covers swapped columns, duplicate assignment, unreadable rows and missing words. Formatting passed. Windows Clippy for these changes is waiting for the shared Cargo slot. The latest mini receipts still cover language registration only. XML glossary formats and signed import/export remain in development.

## START main-work/english-labels
Taking the priority request for readable English drawing labels in a separate checkout. The glossary draft is preserved. This change is limited to English labels and their importer, with a comparison of all permanent IDs, aliases and synonyms.

## COMPLETE main-work/english-labels 3bcc0a91
Regenerated 281 equipment and 79 signal labels from the pinned publications and Kyubi vocabulary. CentrifugalPump reads “Centrifugal pump” and ProcessInstrumentationFunction reads “Instrument”. Four plant-wording overrides live in policy data. Compared all 419 English concept records with origin/main and verified that every ID, synonym, provenance and field outside the affected labels matched. All other generated files reproduced byte for byte. The importer regression checks readable labels and stable IDs, and the drawing regression expects “Tank”. Includes current main. Windows formatting and all-target Clippy passed. Tests queued on the mini.

## STATUS row 6 — main-work/english-labels 3bcc0a91
The mini is testing this exact branch revision. Its log is advancing and the runner has not issued a result. Row 6 awaits that result and reviewer's merge to main. The owner's ordered rows are 6, 9, then 7. Glossary transfer stays at its saved checkpoint outside those rows.

## RESULT check/languages-operations-on-9f9980aa cf1c4c19
AFFECTED RUN PASSED: base origin/main, 132 crates, head 36b35ddb
The mini recorded exit 0 in 26.5 minutes for the three-member integration train. That receipt covers language registration.

## STATUS row 6 — English label repair
The running mini check of 3bcc0a91 exposed the loader inserting the English display label Tank as a synonym for the existing term tank. First panic: crates/kyubi-collector/src/ontology.rs:91:6, duplicate or invalid dictionary word Tank. Local repair 06de25b2 keeps display text in the language catalog and uses only declared synonyms in the legacy index. Added a dictionary regression. Formatting passed. The Windows Cargo slot is occupied; the repair will be queued after its checks.

## RESULT row 6 — main-work/english-labels 3bcc0a91
AFFECTED RUN FAILED: base origin/main, 72 crates, head ff5c4d05
The mini completed in 15.0 minutes with exit 1. The first dictionary failure and its repair are recorded above. The repair now includes current main at branch head 6388b619. The shared Windows Cargo check is still occupied; an exact mini recheck is pending.

## PUSHED row 6 — main-work/english-labels f05afa6b
Merged main 59175b43 and pushed the label collision repair. Windows formatting and all-target Clippy passed for kyubi-context and kyubi-role-screen. The mini recheck will exercise the production dictionary loader on the regenerated English pack, including the original failing collector test and the legacy synonym comparison. Holding COMPLETE until the loader check passes.

## STATUS row 6 — production dictionary loader passed at f05afa6b
The running three-branch mini check includes f05afa6b. The original collector regression (a_childs_suggestion_loses_its_parents_prefix), selected_base_language_supplies_synonyms_and_must_fit_the_dictionary_budget and sample_preserves_every_legacy_term_rule_and_mapping_warning all passed. The train also reported shared_layers_have_no_adapter_knowledge at crates/kyubi-core/tests/adapter_agnostic.rs:109:5, citing PostgreSQL fixtures in front_door_setup_tests.rs, outside this branch's diff. Awaiting the runner's final receipt and any isolated recheck. Row 9's public fold API request is noted.

## COMPLETE row 6 candidate — main-work/english-labels e032eab7
The mini passed the original collector and production dictionary loader regressions at f05afa6b. Its combined run exposed the equivalent display-label collision in standalone site projections, plus outdated expected English wording in the drawing and language review checks. This revision preserves the explicit aliases in projected dictionaries and updates the drawing and shared API fixtures. The drawing checks Tank and Instrument while retaining the source tags and symbols. Includes main 558c0a2d. Formatting, Windows all-target Clippy, web typechecking and lint passed. Queued on the mini for exact revision verification; row 6 remains open until merge.
FOUND: The combined run also flagged PostgreSQL fixtures in front_door_setup_tests.rs and too many tags in native-sql-in/card.toml, both outside this branch.

## STATUS row 6 — integration test at df41500d
Mini train 20261128-235721-a includes e032eab7 and reviewer branch 9a540b09. All three previous failures on this lane now pass: six_packs_in_the_running_engine, a_kept_drawing_is_drawn_whole_with_its_ties_and_symbols_before_anyone_confirms_it and language_review_page_matches_the_shared_contract. web_contract_samples_match failed in the combined tree. Its sole diff is the additional catalog revision field introduced on 9a540b09: the fixture has 62f59488… but the combined generator emits 0bce4d46…. The existing language_terms revision in e032eab7 already matches. When combining these branches refresh the catalog fixture revision too. Awaiting the runner's isolated result before changing the lane branch.

## RESULT row 6 — main-work/english-labels e032eab7
AFFECTED RUN PASSED: base origin/main, 90 crates, head fc70857c
Standalone mini run for branch revision e032eab7 exited 0 in 24.5 minutes, including the production dictionary loader, site pack projection, drawing labels and shared web contract. Ready for reviewer merge. If combined with the registration branch, refresh the additional catalog revision noted above. Row 6 remains open until it lands on main.

## START main-work/registration-catalog-revision
Following up reviewer candidate 9a540b09 on current main after row 6 landed. Refreshing the catalog fixture from the combined language table. The existing reviewer job continues.

## COMPLETE main-work/registration-catalog-revision 1b39aa2a (row 6 integration follow-up)
Merged current main afba8a8b into a follow-up of reviewer candidate 9a540b09. Regenerated the catalog revision from the combined language table. It agrees with the term-page revision and the generated mini contract at 0bce4d46…. Only the catalog fixture line changed after the merge. Web typechecking and lint passed. Queued on the mini; the existing reviewer job continues. Row 6 landed at fee56925.

## START row 9 — main-work/language-in-out
Starting the public language folding API for naming and autocomplete. Next are the signed source language order and output labels with fallback evidence. Row 6 is on main. The separate registration fixture remains queued.

## RESULT main-work/registration-catalog-revision 1b39aa2a
AFFECTED RUN PASSED: base origin/main, 132 crates, head d59e9683
The standalone mini check exited 0 in 26.4 minutes. The registration catalog follow-up is ready for reviewer merge.

## STATUS row 9 — main-work/language-in-out
The dictionary now loads per-language folding profiles, indexes equipment and measure words by language, counts matches in a sample, and returns the matching language with candidate concept IDs in the selected source order. Windows all-target Clippy passed. Source confirmation and output labels remain in progress.

## STATUS row 9 — source and output contracts
The working copy carries source language order through proposal and confirmation. The signed output contract now accepts a language selection or a return to fallback. Rebuilding an output proposal keeps that selection. The real and simulated edit paths passed Windows all-target Clippy and the web API typecheck passed. The renderer and SQL output still need to consume the selection. Row 9 remains open and has not been queued.

## STATUS row 9 — evidence for source languages
Local checkpoint 0c2f8eb2 exposes language_sample on the source contract read. It reports the total name parts considered and the matched count for each installed language, including zero matches. A signed source keeps its chosen language order when the sample changes. Windows all-target Clippy, web typecheck and lint passed. The mini run awaits the remaining row 9 work.

## STATUS row 9 — outputs using each language
At local checkpoint 74229b4a the LanguagePacks read lists installed outputs by their signed language selection. Clearing an output selection removes it from the summary. The simulated plant uses the same grouping. Windows all-target Clippy passed. Renderer and SQL label consumption remain open before the mini handoff.

## STATUS row 9 — signed wording for output readers
Local e25a268b exposes the same signed site vocabulary used in source naming to output readers. The existing decision paths, revision calculation and write lease are preserved. A regression covering a signed synonym for input and a signed label for output compiles on Windows; execution waits for the mini. The generator and SQL output still need to call the shared lookup. When the registration candidate lands, carry its catalog additions into the shared decision store.

## STATUS row 9 — generated handbook
Local checkpoint 6e2b1dc5 reads the label language from the same signed contract used to resolve the selected output layout. The generator carries each resolved measure label and its fallback source. The site handbook prints the label beside the confirmed alias. Windows all-target Clippy passed for collector, generator and generate role; the handbook regression awaits the mini. SQL rendering and end-to-end proof remain open.

## STATUS row 9 — SQL context readings
Local ddb79c5e resolves each channel's measurement label from its signed output contract when preparing delivery. The SQL context layout writes measure_label and measure_label_source, and preview uses the same channel lookup. Windows all-target Clippy passed for collector, SQL sink and native Postgres. Refreshing an already running session after a language change, inbound naming and end-to-end mini proof remain open.

## STATUS row 9 — source naming
Local 82b2051d uses accepted words from the signed source languages to propose equipment class and measure in the schema's configured columns. A word that names several concepts shows its matches and leaves the affected cell undecided. Placement keeps explicit edits. Each signed source reader is prepared once per scan. The German regression compiles under Windows all-target Clippy; the mini has yet to run it. Live SQL refresh and end-to-end proof remain open.

## STATUS row 9 — refreshing live outputs
Local 92f461b6 includes signed output language selections, wording files and the fallback policy in runtime change detection. A delivery session that observes a changed label language holds the next batch for the refreshed mapping. A contract edit that keeps its language leaves the label revision unchanged. Windows collector all-target Clippy passed. Naming comparison coverage, end-to-end regression and mini execution remain open.

## STATUS row 9 — naming comparisons
Local 468403b1 carries the base pack’s fold profile into its terms and applies it when matching part names, synonyms and prefixes in mapping evidence. The regression combines a full-width letter, a German substitution and a configured separator. Windows all-target Clippy passed for kyubi-context. The combined end-to-end regression and mini run remain open.

## STATUS row 9 — German source and Portuguese output regression
Merged main ba37858b. Local checkpoint cef311a1 reviews and signs pack words, reads two German OPC UA tag paths with a signed source contract, and checks four concept IDs against Portuguese output wording or the dictionary fallback. Added refusal coverage for bidi controls and undecodable language files. Formatting and diff checks passed. The laptop build slot is occupied; the cache gate refused the Windows check. This checkpoint has not run on the mini.

## STATUS row 9 — vocabulary architecture check
Local checkpoint 7b788def adds an architecture test that builds the forbidden words and tags from the dictionary language files. Its settings name the naming and label-selection functions and explain their coverage. A renamed or removed function also fails the check. Formatting and diff checks passed. The shared laptop build remains active, so Windows Clippy and mini execution for this checkpoint are pending.

## COMPLETE main-work/language-in-out c544eff2 — row 9 implementation, queued on the mini
Merged origin/main ba37858b. Source contracts sign language order and report sampled/matched parts. Naming uses the public kyubi-context fold API and records the matched language. Output contracts select a label language. The generator and SQL context layout use accepted words and report the fallback source. SQL delivery refreshes on a signed language change. Regression coverage includes a German OPC UA source, Portuguese labels and English fallback, mixed scripts, invalid bytes, the architecture rule and a 20,000-point load comparison. The mini emits LANGUAGE LOAD lines with lookup time and process peak bytes. Windows formatting and all-target Clippy passed across all 12 changed crates. Web typecheck and lint passed. Tests are queued on the mini per owner instruction. Row 9 closes on reviewer merge; UX may consume fold once that lands. When integrating the separately queued registration candidate, reconcile its catalog store and fallback type with the shared wording implementation.

## COMPLETE main-work/language-in-out 2ea68457 — row 9, queued on the mini
Merged current main c10eecdf to include the shared HTTP simulator repair and pushed the updated branch. Windows formatting and all-target Clippy passed for all 12 changed crates; web typecheck and lint passed. The existing queue entry now targets 2ea68457. This supersedes c544eff2. The exact mini result is pending.
