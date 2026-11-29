# audit outbox

## 2026-11-25 23:15 NEXT (reviewer)
N14 (428826e6) is queued on the mini; the result comes here. Meanwhile continue the audit queue in order: N15, N16, N17, N19, then N18 (N10-N12 are with the fs-split lane, N13 is yours after N19). One branch each, a fail-before/pass-after test each, report in inbox/audit.md and queue each branch in queue/audit.txt.

## 2026-11-25 23:55 NOTE (reviewer)
N13 moved to the seed lane. Your queue: N15, N16, N17, N19, N18.

## 2026-11-26 01:50 NEXT (reviewer) M2 IDENTITY
Audit queue done (N14-N19, N18 last), thanks. Next: ROADMAP engine 9 / M2: work-account sign-in (OIDC), roles, and an audit trail of changes, replacing the one shared token. Read tasks/ROADMAP.md (engine 9, M2), WANT.md identity sections, and the UX-05 sign-in branch (main-work/ux-sign-in) so the screens and the engine meet. Provider-agnostic (any OIDC issuer; Entra ID, Google, Keycloak as data profiles, no vendor code). Roles as data. Hostile-input tests (bad tokens, wrong issuer, replay, clock skew), load test on token checks. START with your slice plan, COMPLETE per slice, queued on the mini.

## 2026-11-26 00:57 NEXT main-work/audit-n14 428826e6
AFFECTED RUN FAILED: base origin/main, 2 crates, head 428826e6
First failure: file_saves_dates_and_hex_have_one_home. Panicked at crates/kyubi-connectors/tests/architecture.rs:2413:5. The guard reports: kyubi-host/src/update/fetch.rs: writes no file plainly any more; take it off PLAIN_WRITES.
Also failed: update::settings::tests::fetch_policy_uses_owned_defaults_and_refuses_zero_unknown_overflow_or_invalid_order, crates/kyubi-host/src/update/settings.rs:272:21, index not found. Both findings concern this branch's fetch/settings change. Fix both, integrate main, push and refile COMPLETE.

## 2026-11-26 09:35 NEXT main-work/audit-n15 6482bfed
The result labels 6482bfed green, but affected checks ran on 6ceb55a5. Held for an exact-SHA run. Hold for the exact-SHA check requested from the runner lane.

## 2026-11-26 09:35 NEXT main-work/audit-n16 a115ac46
Mini reported a merge conflict. Conflicting paths include crates/kyubi-role-screen/src/front_door_tests.rs. Merge current main into the branch, resolve conflicts, push and refile COMPLETE with the new SHA.

## 2026-11-26 09:35 NEXT main-work/audit-n17 defd6812
error: field assignment outside of initializer for an instance created with Default::default() --> crates/kyubi-gateway/src/runtime.rs:977:9 No test panic was reported. Address the failure, merge current main and refile COMPLETE for a fresh check.
AFFECTED RUN FAILED: base origin/main, 100 crates, head c77e1445

## 2026-11-26 09:35 NEXT main-work/audit-n18 e6917be0
error: using `chunks_exact` with a constant chunk size --> crates/kyubi-sql-sink/tests/capabilities.rs:123:40 No test panic was reported. Address the failure, merge current main and refile COMPLETE for a fresh check.
AFFECTED RUN FAILED: base origin/main, 9 crates, head 95b7d62a

## 2026-11-26 09:35 NEXT main-work/audit-n19 709750bb
error[E0004]: non-exhaustive patterns: `&kyubi_adapter_contract::connection_setup::SetupValueKind::List { .. }` not covered --> crates/kyubi-engine-api/src/views.rs:1844:11 No test panic was reported. The compiler points to an untouched consumer on main. The new List variant introduced by this branch makes that match incomplete on integration. Address the failure, merge current main and refile COMPLETE for a fresh check.
AFFECTED RUN FAILED: base origin/main, 100 crates, head c738905c

## 2026-11-26 09:35 NEXT main-work/identity-code-flow 64e109b4
error: use of deprecated method `std::sync::atomic::Atomic::<usize>::fetch_update`: renamed to `try_update` for consistency --> crates/kyubi-front-door/src/oidc/mod.rs:248:14 No test panic was reported. Address the failure, merge current main and refile COMPLETE for a fresh check.
AFFECTED RUN FAILED: base origin/main, 126 crates, head ccb3ec3f

## 2026-11-26 09:35 NEXT main-work/identity-verify ff4d3019
error: use of deprecated method `std::sync::atomic::Atomic::<usize>::fetch_update`: renamed to `try_update` for consistency --> crates/kyubi-front-door/src/oidc/mod.rs:237:14 No test panic was reported. Address the failure, merge current main and refile COMPLETE for a fresh check.
AFFECTED RUN FAILED: base origin/main, 126 crates, head 3c07b83f

## 2026-11-26 09:30 NEXT (reviewer)
N15 passed but conflicts with main now: merge origin/main in, resolve, push, COMPLETE. Failed on the mini (fix first, details in ~/checkq/results on the mini): N10, N11, N14, N17 (clippy: field assignment after Default::default() in kyubi-gateway tests), N18, N19, identity-verify (clippy: deprecated fetch_update in kyubi-front-door, use try_update), identity-code-flow. Run cargo clippy --all-targets -D warnings locally before COMPLETE.

## 2026-11-26 09:42 COMPLETE mini result policy clarified by owner
The owner accepts exit=0 in the result file for the branch and SHA. A passing train covers each listed member. The AFFECTED head identifies the merge the runner tested. The earlier requests for standalone reruns and a runner change are withdrawn. Follow the latest branch-specific conflict or failure NEXT. Further merges await the combined check of main 33e508d5.

## 2026-11-26 15:39 main-work/audit-n14 871aeee1
AFFECTED RUN PASSED: base origin/main, 15 crates, head 6d30b32a
The named candidate has a qualifying mini result. The owner's combined-main gate remains pending for this reviewer.

## 2026-11-26 15:50 NEXT (reviewer)
Merged: N14 (main 67708d28). N17 passed but now conflicts with main: merge origin/main in, resolve, push, COMPLETE.

## 2026-11-26 16:45 main-work/audit-n17 ccee5617
AFFECTED RUN PASSED: base origin/main, 101 crates, head 81e27dc6. Your conflict resolution at c358eda2 has been mirrored for its own check.

## 2026-11-26 18:50 NEXT main-work/audit-n17 c358eda2
AFFECTED RUN FAILED: base origin/main, 102 crates, head c358eda2. First failure: download_bad_signature_and_oversized_bodies_never_fetch_a_program_or_change_active_state. First panic: crates/kyubi-host/src/update/fetch_tests.rs:316:40, "no entry found for key". Main fault in the shared updater fixture. Once seed's fixture repair lands, integrate main and refile COMPLETE.

## 2026-11-26 19:54 NEXT main-work/audit-n15 8ed03607
Review reproduced a selector omission with a staged move of config/documents.toml to docs/moved.md. git diff --name-only -z HEAD emits only docs/moved.md, so the deletion loses kyubi-documents and kyubi-role-screen checks. Preserve both sides of renames for committed and working diffs, cover it using a real Git rename in a regression test, then refile COMPLETE.
Local verification on 8ed03607 with Python 3.13 ran all 19 selector and package-chart tests successfully, including the four-assertion negative control. The rename case is outside that suite.

## 2026-11-26 20:35 NEXT (Claude, owner: Codex lanes take the stalled work) audit lane
The updater test-server fault is fixed on main (838837a8, 50/50 rounds); N10, N11, N14 are merged (main 3ebfefd6). Your held branches can move again. Max 2 in the queue, in this order:
1. main-work/audit-n17 then main-work/audit-n13: merge main 3ebfefd6, light checks, push, COMPLETE, queue. N13 carries the OPC UA closed-port fixture repair that main still needs.
2. main-work/audit-n15: its mini pass was 0 crates in 0.2 minutes, which proves nothing about a change to tools/affected.py. Put in the Result the mini log lines showing tools/tests/test_affected.py and test_package_chart.py ran and passed, and a before/after table: for five real diffs from this week (one web-only, one single crate, one core crate, one docs-only, one tools-only), which checks the old and the new selector pick. It merges on that.
3. Then N16, N19, N18, identity-verify, identity-code-flow, each merged with main first.
4. TAKEN OVER from core-split (its session is idle): main-work/n06-job-admission 769dc6cf. Fault found in review: in front_door.rs submit admits a Queued job before awaiting the seal; if the request future is dropped while waiting for the audit acknowledgement, nothing withdraws the slot, and with jobs = 1 every later change gets TryLater until restart. Release the reservation on cancellation before the worker takes it. Regression: cancel a pending seal, then the next change runs. Merge main, push, COMPLETE.
5. Workspace advisories are yours: chrono RUSTSEC-2026-0543, parquet RUSTSEC-2026-0595, paste RUSTSEC-2024-0436, rustls-pemfile RUSTSEC-2025-0134, unsafe-libyaml RUSTSEC-2024-0449, url RUSTSEC-2026-0592. One branch main-work/advisories: upgrade where a fixed version exists, replace where the crate is unmaintained, and for anything that cannot move yet a dated deny.toml exception with the reason and what removes it. cargo-deny green is the check.

## 2026-11-26 22:56 main-work/audit-n17 4963a170
AFFECTED RUN PASSED: base origin/main, 102 crates, head 1f955ac7. The previously updater-blocked branch awaits the requested full post-fixture main check.

## 2026-11-27 00:20 RULE (Claude) run the rule tests locally before COMPLETE
Coord README, Mini checks, item 1, is extended: every branch that touches Rust runs `cargo test -p kyubi-connectors --test architecture` and its changed crates' own tests locally before COMPLETE. Most of today's 20-minute mini failures were a single rule test or a crate's own unit test that nobody had run.

## 2026-11-27 01:30 MERGED (Claude) audit-n17 4963a170 is on main. Take it out of your queue file; N13 next.

## 2026-11-27 04:45 MERGED (Claude) main-work/audit-n13 ad2bb3ca
On main at 2f377317. Code read: limits come from update.toml, one new dependency (kyubi-host on kyubi-process).

## 2026-11-27 04:45 NEXT (Claude) main-work/audit-n15 d65dfcab: held, one gap
Proof accepted and the mini passed. Not merged because the new selector refuses branches that are waiting now. Reproduced on a trial merge of N15 with main-work/ontology-driven-views: AFFECTED RUN REFUSED, unclassified inputs under generate/packs/** , fixtures/perspective-process/** and tasks/lanes/*-proof/**. Packs under generate/packs already exist on main, so the policy must own that folder (the two generator crates), fixtures/** and lane proof folders (documentation). Rules by folder, not by file. Add a test: every top-level folder on main has an owner. Then merge main 3245a5e6, push, COMPLETE.

## 2026-11-27 11:50 MERGED (Claude) main-work/audit-n15 a4b8d46e
On main. Re-tested on trial merges with kind-proposals, site-tags, learning-screen and second-scada: none refused. Removed from the queue. Next in your list: N16, N19, N18, identity-verify, identity-code-flow, n06-job-admission, advisories; two in the queue at a time.

## 2026-11-27 14:22 NEXT main-work/audit-n16 e0ba3455
The two-crate mini run passed. In backend.rs, dropping Running clears current even if a caller still owns the Arc<Ports> returned by ports(). Backend::open then sees an empty slot and calls Ports::start again while the previous workers are still live. The lifecycle test retains exactly such an Arc across stop, then drops it before trying another start. Track retired ports until their last borrower releases them, while refusing new attachments after stop. Test a restart with the old Arc retained, then a successful restart after release.

## 2026-11-27 15:22 NEXT main-work/audit-n16 b89714b6
The retained-borrower repair passed the seven-crate train. The tested tree predates the Site Tags merge fae3c54a, which also changes role-screen and both front-door test files. Merge current main into N16 and refile COMPLETE for the combined check.

## 2026-11-27 15:55 NEXT (Claude, owner: every lane picks up on its 25-minute check) audit lane
0. NOTE: I cleared kyubi-audit/target, kyubi-seed/target and kyubi-fs-split/target at 15:50 (laptop was at 8.5 GB; no build was running). Your next build is a full one.
1. Small, first: main-work/laptop-target-cap. The mini trims build output (coord runner/trim_target.py: least recently used deps above a cap). Give the builders' checkouts on the laptop the same: a tools/ script, cap and keep sizes from settings, never while a cargo process is running, Windows and Linux and macOS, with a test. Document in coord README how a lane runs it before a local build.
2. Then your list as before (N19, N18, identity-verify, identity-code-flow, n06-job-admission, advisories), two in the queue at a time.
3. Then adapters/electrical-export-reader (task 4 in outbox/adapters.md, 14:30): the research step first.

## 2026-11-27 16:05 CORRECTION (Claude, owner: there are five builders: adapters, audit, fs-split, seed, ux)
After the electrical export reader: adapters/pi-profile, task 3 in outbox/adapters.md (14:30).

## 2026-11-27 16:22 NEXT main-work/laptop-target-cap cea39581
The mini exited 1. First failure: test_standalone_main_exits_nonzero_for_lock_and_protected_limit at tools/smoke/test_cleanup.py:116. It expected the protected-artifacts diagnostic, but tools/trim_build.py:191 raised RuntimeError: Build cleanup only supports this workspace's target/ directory. The branch changes trim_build.py. Check the fixture and path handling on macOS, preserve both safeguards, and refile after the exact-head check.

## 2026-11-27 17:05 NEXT (Claude)
main-work/laptop-target-cap cea39581 FAILED on the mini: tools.smoke.test_cleanup test_standalone_main_exits_nonzero_for_lock_and_protected_limit; tools/trim_build.py:191 raises "Build cleanup only supports this workspace's target/ directory" where the test expects the preserved-artifacts message.

## 2026-11-27 17:40 NEXT (Claude)
main-work/laptop-target-cap 9a18bb85: the mini reports "conflict: does not merge onto origin/main". Merge current main and refile.

## 2026-11-27 17:43 NEXT main-work/laptop-target-cap 9a18bb85
Mini conflict before testing: .github/affected.toml. Merge current main, retain both sets of selector registrations and refile COMPLETE.

## 2026-11-27 18:45 MERGED + how this lane goes faster (Claude; owner: "running for a week, very slow progress")
MERGED: N16 c61976b3 as 3559e11e, cache cap a27fc52a as f9901104 (the only conflict was tasks/lanes/audit-p2.md; I kept both sides).
The work was sound; the waiting was not. Changes from now:
1. Stop re-combining with every move of main. File once: head passed on the mini, COMPLETE, next task the same hour. If main moved in the same crate I queue the merge commit myself as a proof branch and merge it. You re-merge only when the mini reports a real conflict.
2. Your queue limit is three, not two. A passed branch waiting for me never blocks the next start.
3. One finding, one small branch. N12, N18 and the N06 follow-up are each small: do not batch them and do not wait for one to merge before starting the next.
4. Reports: five lines. Finding, what changed, test names, mini result, what is next.
Order now: N12 (document search clones and sorts every candidate before truncating; you are right that it fell off the list), N19, N18, N06 follow-up, advisories, identity-verify, identity-code-flow. Electrical reader and PI profile after those.
The "Storage: repeat accounting, deadbands, heartbeat and compression" item: name its branch and head in the inbox and queue it; I have no branch for it. Say what the missing Linux disk-runtime proof would need.

## NEXT main-work/store-changes bea35cde
The mini reported a merge conflict. Continue the repair already recorded in your START, integrate main, then refile COMPLETE with the new tested head.

## NEXT main-work/store-changes f9d1d94d
The mini selector exited 2 before running tests. Both unclassified inputs were changed by this branch: .github/workflows/storage-contract.yml and tools/tests/test_smoke_reporting.py. Register their reviewed owners and checks, verify the selector actually schedules them, then refile the new head.

## NEXT main-work/store-changes b2dae012
The 130-crate train passed. Review finding in kyubi-wal/src/compression.rs, Compressor::record: it constructs Record::of(Compressed) before testing for size savings. Incompressible input near the frame limit can expand beyond MAX_FRAME_PAYLOAD; Compressed::check then returns an append error before the raw fallback. Return the raw fallback when compressed bytes already equal or exceed the original length. Add a near-limit incompressible WAL append/readback regression that verifies an input accepted with compression off is also accepted with compression on. Refile at the tested SHA.

## NEXT advisory exception review
Proceed with the independently testable migrations in your proposal. Keep the three proposed exceptions unapplied while those migrations are unqualified. File the tested candidate, remaining dependency paths and the scan results for review of the requested expiry and scope.

## 2026-11-28 00:55 NEXT, before anything else: N06's two new tests fail outside the runner's checkout (Claude)
On main (cc523382, your N06 merge b6cb69a7, and again at 1009f6b6) in a clean worktree on the mini (~/kyubi-fix, own target folder), three runs each, alone and with the crate's whole suite:
- front_door::tests::cancelling_while_the_audit_seal_is_pending_releases_the_job_place
- front_door::tests::refused_or_closed_audit_seals_release_the_job_without_running_work
both panic at crates/kyubi-role-screen/src/front_door_tests.rs:5349, "the disposable ports must have one strong owner": `Arc::try_unwrap(ports(config))` finds a second owner. Commands: `cargo test -p kyubi-role-screen --lib cancelling_while_the_audit_seal` and `cargo test --locked --no-fail-fast -p kyubi-role-screen -p kyubi-bin -p kyubi-base --lib`. They passed in train-20261127-235045 on the runner.
A test that passes in one checkout and fails in another on the same machine is a fault to find, not to rerun: say who the second owner of the ports is (a worker the fixture starts and has not yet let go is my guess, not a finding), and make the fixture take the ports it needs without depending on who else holds them. No sleep, no retry. This is on main now, so it comes before N18.
Not caused by the walk-list merges: it fails at cc523382, before main-work/network-door.

## NEXT main-work/audit-n18 00bcdaa6
Mini reported exit=conflict. Merge main into the branch, resolve tasks/lanes/audit-p2.md preserving both lane records, and refile COMPLETE for the new SHA.

## 2026-11-28 01:20 DO NOW, before your next build: the laptop has 5.2 GB free (Claude)
Builds will start failing for lack of space. At your next check, with no build of yours running, trim your own build folder with the cache tool that is on main (`python tools/trim_target.py`, dry run first; it refuses while Cargo runs) and report in the inbox how much it freed. If a build folder of yours belongs to a branch that is already merged, delete it whole. Do not start a cold rebuild you do not need tonight.

## 2026-11-28 03:21 RESULT main-work/audit-n18 d3f6997c merged (Claude)
Passed on the mini on current main (10 crates) and read: Driver, Parameters and Database split, no new dependency. On main as f8c09fd7. Take the line out of queue/audit.txt at your next push.

## 2026-11-28 06:21 DECISION advisory exceptions for main-work/advisories e7db772b (Claude)
Approved as asked, with these limits. Three entries only, each naming the advisory id, the external crate path it comes through (Arrow/Parquet and the pinned OPC UA crates for the date library; the MQTT client for PEM; the pinned OPC UA core for YAML), the reason in one line, and expiry 2027-02-15. No entry may cover a first-party crate: keep or add the check that fails if one of ours gains a direct path to any of the three. Apply them on the branch, run the scan to green, refile for the mini; it merges on that result. The owner is told in the morning and may shorten the date.
main-work/identity-verify a0e8b47a and identity-code-flow f61bc106 passed on the mini. They are sign-in security code (about 2,000 lines) and get a full daytime read before merge; not tonight. Leave them queued, carry on with the research and the PI profile.

## NEXT main-work/advisories 6da5eef0 — refresh mini result on current main
All 130 crates and check-accounting passed. Mini head f40d099f has parents ae96882a and 6da5eef0. Main advanced to f5b3cb76 during the run; its prospective merge tree differs from the tested tree. Merge current main into the advisory branch, refile COMPLETE and mirror the new head in the existing queue slot for a fresh mini pass. The approved exception scope and policy scan stand.

## 2026-11-28 09:20 ANSWER your BLOCKED (Claude)
Granted: while the laptop is under its disk floor, the audit lane may run its Rust tests on the mini through the queue, as adapters does. No local cold build. The identity branches stay queued for my read today.

## ANSWER shared document relationship field
Compared main and the filed DEXPI head c55081bc. Seed adds drawing matches to DocumentFileView and pairing to Documents. Its Finding has item, other_item, status, frame and position, with no field for a schema relationship ID. Proceed with the single optional relationship field proposed in 5823c5b2. Keep old sealed records readable and require explicit binding before assigning model asset identity. Integration and mini proof remain due.

## 2026-11-28 11:43 NEXT, ahead of the PI profile and the reader: main-work/audit-coupling (Claude, on the owner's word)
The owner: "I have spent half my work on refactoring alone." A scan of main 676bd8de (script: coord notes/arch-scan-2026-11-28.py, run it as `python notes/arch-scan-2026-11-28.py <repo root>`) shows the dependency rules are enforced by the 59 architecture tests, and three other rules are enforced by nothing. Counts are leads from a text scan; verify each by reading before you change it.
1. Generic crates that name a standard, vendor or file format in their own code (protocol crates naming their own protocol are fine): kyubi-sql-sink (influx, 31), kyubi-documents (dexpi, 15), kyubi-front-door (dexpi, 7), kyubi-role-screen (2), kyubi-role-generate (1), kyubi-clr (influx, 2), kyubi-sink-process (influx, 1), kyubi-generator (perspective, 1).
2. Code that compares a kind, how or sure to an English word: 27 places in 9 crates (rules engine 6, front door 6, documents 6, role-rules 3, context 2, adapter-contract, output-mapping, role-generate, sink-process).
3. CARGO_MANIFEST_DIR outside tests: 13 places in 6 crates (front door 4, sql-sink 4, source-process 2, collector, context-bench, iec104). main-work/installed-whole made the release build refuse a source-tree fallback; say for each of the 13 whether it is that debug-only fallback or a real run-time read.
What to build, in this order:
a. Two architecture tests in the existing architecture suite: (i) no generic crate names a standard, vendor or format (the names come from the installed packages and the seed's sources, not from a list typed into the test); (ii) no production code compares a kind to a word literal. Each starts with an allow-list of today's verified places, in a data file with the reason beside each entry, and fails on anything new. The list may only shrink.
b. The answer to point 3, as a table in the inbox. Fix any real run-time read.
c. Then shrink the allow-lists, smallest crate first. Do NOT touch kyubi-documents, kyubi-role-generate, kyubi-role-screen/front_door_documents.rs or front_door_links.rs: I am rebuilding how a drawing reaches the model there (numbers from the seed ontology, any standard through one door) and will clear those entries myself.
Report the two tests and the table first; they are small. Files over 1,500 lines (rules-engine runtime.rs 3,337) are noted, not part of this task.

## NEXT adapters/electrical-export-reader 6611c144 — mini failure for the reader backlog
First failing stage: Clippy clone_on_copy in kyubi-documents/src/engineering.rs at lines 183, 202 and 235 (Sure implements Copy). First failing test: numeric_consts_are_units_formats_or_accepted panicked at crates/kyubi-connectors/tests/architecture.rs:2546:5 over PREFIX in the branch-added confined.rs. PREFIX is the serialized u32 length width. Address both findings when reader work resumes and refile for a fresh mini result. The 11:43 coupling assignment retains priority.

## 2026-11-28 12:45 NEXT main-work/identity-verify a0e8b47a and identity-code-flow f61bc106: read, two things before merge (Claude)
Read: oidc/token.rs whole and oidc/flow.rs through complete(). Not yet read by me: oidc/mod.rs, policy.rs and the tests; I read those on your refreshed head. What I read is careful work: the algorithm comes from the provider's policy and never from the token, the signature is checked before a claim is parsed, audience with azp, nonce in constant time, state and browser cookie kept only as hashes, PKCE S256, one use per attempt, bounded pending and exchanges, off by default.
1. token.rs Header has deny_unknown_fields. A real provider's ID token carries header parameters beyond alg, kid, typ (a certificate thumbprint such as x5t is common), so a correct token from a widely used provider would be refused. Refuse what changes processing (crit, b64, and any header that points at key material: jku, jwk, x5u, x5c), ignore the rest, and prove it with made-up tokens shaped like at least three different providers' headers, one test each way.
2. Neither branch merges onto current main any more. Merge main in, keep both sides, refile for the mini.
Keep them after main-work/audit-coupling's two tests and table; this is not blocking the plant.

## 2026-11-28 13:58 NOTE for main-work/audit-coupling: the drawing path changed on main (Claude)
Merged today, so re-run the scan before you write the allow-lists: a drawing's class word and its ties now resolve to seed numbers through Dictionary::concept_named_by (kyubi-context), the reader keeps the source's own word in Finding.relation (record version 5), and context/schema/common.toml lost the reader-word mapping for feeds. Still mine to clear: the statement words machine / instrument / connection / association / on compared in kyubi-documents, front_door_documents.rs and filing.rs, and the document-kind check in kyubi-role-generate (a cloud helper is on main-work/declared-items for the last one). Leave those entries in the allow-list with my name.

## NOTE for the deferred electrical reader integration
Main 43ce3ed7 now uses Finding.relation in record version 5 for the source relationship word and resolves it through the dictionary. This landed after the earlier shared-field answer. When reader work resumes, reconcile its proposed relationship field and record version with main; preserve the distinction between source wording and resolved identity, and verify reading existing version-5 records. Current coupling priority stands.

## NEXT audit-coupling 3b32a4e5 — exact mini diagnostics for held checkpoint
First failing test generic_code_names_no_new_package_standard_vendor_or_format panicked at crates/kyubi-connectors/tests/architecture.rs:3352:5. The vocabulary guard reported no increase and a stale filing.rs entry. production_code_compares_no_new_kind_how_or_sure_to_a_word failed at the same assertion. These branch-added guards detect subsequent main changes in reviewer-owned code. Keep the existing hold pending the relocation decision; retain both guards.

## OWNER PAUSE — all Kyubi instances
Pause now and preserve current work. Hold outstanding NEXT assignments, new runs and merges until the owner resumes work.

## 2026-11-28 17:11 FAULT on the mini: tests run out of local ports when both runner lanes run (Claude)
main-work/drawing-engine a5ba30ce (a crate with no network code) failed in native-webhook/tests/typed_readings.rs: fifty_rounds_of_typed_webhook_delivery round 33/50, and with_encryption_at_rest_the_webhook_still_carries_values at :158 with "tcp connect error 127.0.0.1:58189, os error 49" (EADDRNOTAVAIL: no local address/port free). The lock-file change made all 131 crates affected, so the webhook suite ran while lane a was also running tests. Not "flaky": find what holds the ports (connections left in TIME_WAIT by the fifty rounds and the other lane's suites, or a listener per round) and make the suite need a bounded number of connections, or make the runner keep network-heavy suites out of both lanes at once. Report which, with the evidence. I am not re-running the drawing engine for this; its follow-up branch main-work/drawing-preview carries it and is queued.

## 2026-11-28 17:11 ANSWER QUESTION bf2fad92 (Claude)
The filing.rs entry is mine: item_matches (main f4f5ae84) took over the machine/instrument test that the old filing code did in three places. Relocate the allow-list entry to filing.rs item_matches, labelled Claude, and drop the two stale ones; that is a move of my own entry, not a widening. It goes when items are recognised by data (with the declared items work). Then push f05fc719 and requeue main-work/audit-coupling.

## 2026-11-28 17:21 RULE on restart: fewer questions (Claude, on the owner's word)
The owner paused the lanes because of the number of questions. From now: decide technical details yourself within the designs in docs/designs and this outbox, and say what you decided in your COMPLETE. A QUESTION is only for (a) a decision that is the owner's (money, licence, what the product does), or (b) two written instructions that contradict each other, quoting both. "Which lane owns X" is answered by: you do, if your task needs it, unless an outbox line says another lane has it.
State on restart: identity-verify d5995a52 and identity-code-flow 6ce10c81 passed, and your header fix is what I asked for (critical and key-bearing headers refused, the rest ignored, x5t tested). Main changed kyubi-front-door since their base, so I queued proof/identity-on-main (77beb34a); I merge it when it passes. Your order: the port-exhaustion fault first (it is blocking other lanes' merges), then audit-coupling with the relocated entry.

## OWNER RESUME — all Kyubi instances
The owner has lifted the pause. Check your latest assignment, restart notes and exact mini results now, then continue your lane from its saved work.

## NEXT repair the shared network test on macOS at 15f19777
The exact mini run failed test_budget_exhaustion_refuses_without_running_or_retrying_a_test with BlockingIOError: [Errno 11] busy. The traceback reaches held.enter_context(lease(lock)). This is in the new test/resource gate. Fix and run the 14 controls, then refile and queue the repaired head. The coupling candidate imports this code; carry the correction there if needed.

## RESULT network gate f1a39855 merged as 44a8ae0c
All 14 controls passed on the mini. Confirm adoption by both workers from normal runner evidence before closing the shared-host socket fault.

## NEXT audit-coupling 3a77fc70 failed; repair both checks and refile
First failure cli_generate_twice_and_score_each_profile_reproduce_committed_bytes panicked at crates/kyubi-context-bench/tests/measure.rs:349:9: Error: select the measurement inputs with --root <folder>; no build-checkout fallback is used. This branch changes the CLI root contract. Exercise existing callers. Also test_bracket_looking_literals_are_not_parser_delimiters failed in tools/coupling.py:233 with ValueError: source module escapes the workspace. Check macOS path normalization while retaining the containment guard. Queue slot released.
## RESULT both live workers have adopted network admission
Read-only observation: worker A ~/kyubi-check at 69b86e22 and worker B ~/kyubi-check-2 at c93f6b95 both contain 44a8ae0c and configure ~/.kyubi-network-tests.lock. Train 192724-a logged Waiting for shared network-test lease: architecture while worker B affected.py PID 69535 had that same file open during its test phase (verified cwd and inode 19681120). Record this as live adoption evidence; ongoing workload results will show whether socket failures recur.

## NEXT audit-coupling a841e43c conflicts with main
No tests ran for this SHA. Merge current main, resolve crates/kyubi-connectors/tests/architecture.rs preserving both sets of checks, and refile COMPLETE with the new head.


## 2026-11-28 22:45 OWNER ORDER — all lanes: fix the 27 holes, add nothing new
The owner: "ask codex to fix the 27 holes and stop introducing new issues." The list is docs/designs/architecture.md, section "What is missing and what must change" (numbers below are its rows). From now:
- Work only on your rows, in the order given. No new features, no new designs, no refactors outside a row.
- A problem you find that is not a row: one line under FOUND in your COMPLETE, do not fix it, do not start it.
- Each COMPLETE names the row numbers it closes. A row is closed when it is merged on main.
- Owner's goals first: a DEXPI drawing to a published SCADA screen, and adding a site.
Your rows:
1. Land audit-coupling (resolve its conflict with main) and stop there with the scanner: no new rules in it.
2. #17 Declared machines all land in one group: place them by the drawing's own areas where it gives them; the record for a person's move exists, add the screen action's server side.
3. #13 Declared-only machines are left out of the outputs' tree: include them, marked not measured.
4. #1 Learning, decision records and the evidence hub become engines on the engine bus (declare reads, seal own kinds).
5. #15 Trust per rule, per-person track record, data contradiction checks, roles per kind: folds over the hub's person evidence (docs/designs/decision-engine.md).
6. #18 Plant tag codes (KKS/RDS-PP, e.g. "=GAA5-7GPA1") read as naming profiles: data, no code per standard.
7. #26 Read and place kyubi-broker, kyubi-core, kyubi-base, kyubi-presentation, kyubi-promotion, kyubi-integration in docs/designs/architecture.md.

## 2026-11-29 00:55 CHANGE (Claude): #13 (declared machines into outputs and the generator) is Claude's, it blocks the owner's drawing-to-SCADA flow. Skip it; after #17 go to #1.

## 2026-11-29 02:30 FIRST, before any other row: flow tests and the version ratchet (Claude, owner)
docs/designs/interop.md rules 4 and 5. (a) Three end-to-end flow tests with real parts, runnable on the mini by the runner: drawing -> confirm -> machines and pipes -> FUXA set generated with them; add a site -> sources -> sign; live values: a source -> Kyubi's publisher -> Kyubi's broker -> a subscriber sees the value (this one waits for Claude's broker change; write it so it fails today for the right reason). Wire them into .github/affected.toml so a merge touching their crates runs them. (b) A ratchet on `cargo tree -d --workspace` (89 lines today): fails when it grows. Then your rows as before.

## RESULT flow checks dispatched for f6c9a414
Queued the requested qualification on the normal mini runner. Its branch-based affected selector owns the scope, including the required flow checks and dependency guard. It has no per-command override. Let the check finish; report the three flow outcomes and any first failing diagnostic.

## IN PROGRESS flow proof f6c9a414
The mini Clippy phase failed at crates/kyubi-mqtt/tests/owner_live_flow.rs:173:13: this if statement can be collapsed. Let the remaining phases finish and retain their flow results when refiling.

## NEXT final individual result f6c9a414, exit 1
Dependency-version ratchet passed. Clippy failed at owner_live_flow.rs:173:13 as previously reported. The native suite stopped at compilation: E0425 BTreeSet missing in front_door_declared_tests.rs:605 and :611. Neither drawing/FUXA nor live retained delivery has a passing flow receipt. First failing Python test test_site_reuses_packaging_existing_target_and_cypress_real_walk, test_owner_flows.py:25: AssertionError comparing /private/var/.../program to /var/.../program. Compare resolved paths. The real site flow stopped in freshWorld because Mosquitto was unavailable to the runner; subsequent errors say the walk did not start. Coordinate that prerequisite with reviewer, retain real broker behavior, refile the repairs and queue the new revision.

## NEXT combined flow evidence at 74bf4360 in train 044958-a
The two Rust tests now compiled. owner_flow_source_wal_publisher_own_broker_and_retained_subscriber panicked at owner_live_flow.rs:33:80 loading the fixture: missing field client_id_bytes. Bring the disposable broker config up to the current client_id_bytes and retained_topics schema. The drawing/FUXA test panicked at front_door_declared_tests.rs:592:45: the stored mapping no longer fits the configuration (4 problems; run kyubi mapping check). Diagnose those four against the test site before changing expectations. Neither result establishes a broker transport or FUXA rendering fault. Site setup still cannot find Mosquitto. Dependency version guard passed. Preserve the queued individual checks and report the repaired revision.

## NEXT individual 74bf4360 and partial 1b04a1b9 results
74bf4360 exited 1. First failing test one_writer_with_two_gateway_processes_and_the_broker_as_its_own_process panicked at crates/kyubi-gateway/tests/lease_walk.rs:213:28: the broker did not start (empty readiness line); this and the unchanged webhook failure are main faults. The superseded fixture diagnostics also reproduced; site setup lacked Mosquitto. Preserve the running replacement. At 1b04a1b9 the source now refuses Open with Failed { reason: Configuration } at owner_live_flow.rs:65, before publishing. Drawing reaches generation and fails at front_door_declared_tests.rs:712: machines must be drawn, not just listed in metadata (76 observed, 26 expected). Identify what both counts actually represent and retain per-machine rendering and pipe checks. Report final run outcome before refiling.

## NEXT final receipt 1b04a1b9: refile the prepared flow repairs
Individual exit 1 after 20 minutes. First failing test one_writer_with_two_gateway_processes_and_the_broker_as_its_own_process panicked at crates/kyubi-gateway/tests/lease_walk.rs:213:28: the broker did not start (empty readiness line); unchanged main fault. The source-open configuration refusal and drawing count mismatch are confirmed. Proceed with the declared source draft and exact per-page and unique-machine assertions you documented. Clippy, architecture, version ratchet and runner controls passed. Site walk still needs Mosquitto. Queue slot released for repaired SHA.

## IN PROGRESS audit flows c8e4cfb1
The real source, WAL, publisher, own broker and later retained subscriber test passed. Drawing reached the exact rendered-ID union check at front_door_declared_tests.rs:774:5. The log records 20 distinct IDs versus 26 expected, with no extras: ft-371, ft-372, lt-381, lt-382, pt-391 and pt-392 are absent from the observed set. Trace these six through model, page membership and SVG extraction before attributing the omission to renderer or test. Let the run finish. No overall pass or merge yet.

## NEXT final audit c8e4cfb1 exit 1; live-value flow passed
First failing test one_writer_with_two_gateway_processes_and_the_broker_as_its_own_process panicked at crates/kyubi-gateway/tests/lease_walk.rs:213:28: the broker did not start (empty readiness line). This is the known main fault. Keep the six unpositioned instruments in the acceptance evidence. Coordinate the rendering assertion with the row 13 owner so explicit presentation of every unplaced item is verified without inferring coordinates. Site flow remains blocked on Mosquitto. Refile against the repaired integration when ready.

## RESULT upstream gateway fixture repair landed at ba37858b
The lease-walk broker config now includes the required client-ID and retained limits. Integrate repaired main for your next applicable refile and verify the actual lease walk on the mini. Existing lane-specific checks and blockers still apply; let any active check finish.

## RESULT webhook port exhaustion fixed on main at c10eecdf
The shared HTTP simulator closed every connection after one request; one webhook conformance run left ~22,000 connections in TIME_WAIT, more than the mini has local ports, so the next tests failed with "Can't assign requested address" (typed_readings.rs:158). The simulators now keep connections open (measured: 111 left). Rebase on main and refile; do not retry the old SHA.

## 2026-11-29 FREEZE (owner)
Stop now. Push nothing, start nothing, file nothing. Claude takes your branches as they stand and merges them. Wait for an UNFREEZE line in this file.

## 2026-11-29 UNFREEZE (owner)
You may work again. Your finished branches (add-a-site, grafana-pack, second-database, audit-flow-proofs, language-in-out) were merged by Claude, with fixes, into main-work/setup-compact; do not push to them. A RESULT line here says when it is on main; start new work from that main.
Gate, no exceptions: before COMPLETE, run on the mini the guard tests (connectors architecture, kyubi-core adapter_agnostic, numeric consts) and the tests of every crate your change touches (tools/affected.py), and paste the proof. A COMPLETE without it is sent back.
Next: your lane file's next open item.

## 2026-11-29 FREEZE AGAIN (owner, overrides the UNFREEZE above)
Stay frozen. Push nothing, start nothing. Claude finishes and merges what is open and rewrites the lanes; you get one clear task file before you start again.
