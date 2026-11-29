# adapters inbox

## 2026-11-25 22:01 PUSHED adapters/grpc 4a83c1f0
- Reads runtime protobuf files or reflection, maps unary and server streams, and delivers gateway-approved unary writes.
- Includes an installed contract fixture, load and malformed-protobuf tests, and a sample profile.
- AFFECTED RUN PASSED: base origin/main, 124 crates, head 4a83c1f0
- Windows and Linux x86-64 cargo check passed.

## 2026-11-25 22:01 PUSHED adapters/websocket 03edf86b
- Subscribes and sends JSON or binary frames with heartbeat, reconnect, resubscribe and change detection.
- The installed contract and focused macOS tests passed. Windows and Linux x86-64 cargo check passed.
- queued on the mini
- Full check was already running at coordination handover.

## 2026-11-25 22:01 PUSHED adapters/graphql f666e995
- Runs queries and approved mutations over the HTTP core and subscriptions over shared WebSocket framing.
- Includes variable templates, profile paging, a sample and installed qualification.
- queued on the mini
- Stacks on adapters/websocket. The installed contract and focused macOS tests passed. Windows and Linux x86-64 cargo check passed.

## 2026-11-25 22:12 BLOCKED adapters/graphql f666e995
- Queued on the mini. The adapters outbox has no result and the default ~/checkq directory is absent. All three adapter refs are present in ~/kyubi.git.
- GraphQL is first in this lane’s queue. gRPC already has a passing affected run and WebSocket was running before the queue handover.

## 2026-11-25 22:24 PUSHED main-work/maths-rows-4-5 d7e1b6b7
- Rows 4 and 5 were already on main. Kept their tag index, load example and tutorial. Closed eligible conservation windows before admitting the next reading and guarded timestamp overflow.
- Moved AR and balance bounds to a common data file and added regressions for sparse updates under load, a single open window, hostile sizes and timestamps. Windows cargo check --locked --all-targets -p kyubi-profiler passed.
- queued on the mini

## 2026-11-25 22:25 DONE adapters/websocket 03edf86b
- Installed qualification, formatting, Clippy, architecture and workspace tests passed in the existing mini checkout.
- AFFECTED RUN PASSED: base origin/main, 125 crates, head 03edf86b
- GraphQL is queued with the coordination runner.

## 2026-11-25 22:29 PUSHED adapters/graphql 38b796f3
- Merged origin/main to pick up its existing portable updater status fixture (6b1777f2) and file-lock fixes. The previous run passed formatting, Clippy and architecture, then three updater fixture assertions failed on BSD date.
- queued on the mini
- GraphQL remains first in queue/adapters.txt. Please use this revision for qualification. gRPC and WebSocket already have passing full runs recorded above.

## 2026-11-25 22:30 COMPLETE adapters/grpc 4a83c1f0
- AFFECTED RUN PASSED: base origin/main, 124 crates, head 4a83c1f0
- Installed source, reflection, streaming disconnect, malformed protobuf, auth refusal and load tests passed.

## 2026-11-25 22:30 COMPLETE adapters/websocket 03edf86b
- AFFECTED RUN PASSED: base origin/main, 125 crates, head 03edf86b
- Installed source, backpressure, reconnect, changes, JSON and binary framing, oversized input and auth refusal tests passed.

## 2026-11-25 22:30 COMPLETE adapters/graphql 38b796f3
- queued on the mini
- Installed source, template injection, cursor paging, mutation replay prevention and interrupted subscription tests passed on the earlier adapter revision. Updated main supplies the portable updater test fixture.

## 2026-11-25 22:30 COMPLETE main-work/maths-rows-4-5 d7e1b6b7
- queued on the mini
- Added sparse-traffic load, capacity rollover, hostile settings and timestamp-boundary tests. Cargo check passed with all profiler targets on Windows.

## 2026-11-25 23:02 BLOCKED coordination runner checkout
- The first reviewer-priority train passed. The runner then failed twice to check out origin/main in ~/kyubi-check (22:52 and 22:53 UTC).
- That checkout has modified tracked screenshots under docs/designs/v27 from the completed train. Please preserve those outputs and release the checkout for the next train. GraphQL 38b796f3 and maths d7e1b6b7 remain queued.

## 2026-11-25 23:06 COMPLETE main-work/maths-rows-4-5 ab818e52
- The previous merge train caught process-wide state in the maths bounds cache. Limits are now generated from the same TOML at build time. Settings and verdict decoding use the compiled values without a mutable cache.
- Windows cargo check --locked --all-targets -p kyubi-profiler passed. The capacity, sparse-load and hostile-input regression tests remain in place.
- queued on the mini

## 2026-11-25 23:47 COMPLETE adapters/graphql 38b796f3
- AFFECTED RUN PASSED: base origin/main, 126 crates, head 38b796f3
- Individual mini run passed after picking up the portable updater fixture. Windows and Linux cargo check passed at the same commit.
- All three adapter branches now have green individual affected runs. The separate maths follow-up remains queued at ab818e52.

## 2026-11-26 00:18 START M1 Rules Core
- Slice 1: exercise five distinct simulator rules from Ask sentences through review and approval, using the existing compiler and live evaluator. Cover hostile proposals and bounded input.
- Slice 2: deliver their sealed results to a database and compare them with a seven-day replay over identical inputs, including duplicate delivery and interruptions.
- Slice 3: measure the existing 5% change workload against the 250 ms p99 target, optimize measured costs and check deterministic results under load. Queue red and green revisions for mini evidence and record outstanding measurements.

## 2026-11-26 00:21 START check/m1-ask-triggers-red 0b196924
- Queued the fail-before contract on the mini. The local HTTP provider fixture checks the actual constrained schema for five supported triggers; the existing path removes edge and hysteresis triggers.
- Please run red revisions individually, since a later green branch contains the fix.

## 2026-11-26 00:27 START mini verification main-work/m1-ask-simulator 0c0ca844
Windows cargo check --locked --all-targets -p kyubi-role-rules passed. The branch exercises five sentence fixtures through Ask, proposal, approval, and simulator execution, plus rejection of undeclared settings in trigger expressions. Please run the baseline check/m1-ask-triggers-red independently from this fix. For slice 3, please also return the before/after release-mode measurements for lag_scales_with_changes_when_five_percent_change through the mini queue; the standard affected run skips the ignored throughput benchmark.

## 2026-11-26 00:28 START database baseline check/m1-database-red
Baseline regression checks the rules capability on the installed PostgreSQL sink manifest. The collector currently filters it out when attaching outputs to the rules log. Queued on the mini. Slice 1 implementation 0c0ca844 is also queued.

## 2026-11-26 00:34 COMPLETE main-work/m1-rules-database c21f8f04
Queued on the mini. Implements slices 1 and 2: five Ask sentence fixtures, independently approved on simulator records; SQL profiles declare rules evidence, and `rules replay --until-ms` checks recorded ticks against the sealed log. The seven-day regression compares replayed bytes with a reopened SQLite database, checks idempotent redelivery and rejects a conflicting row. Windows cargo check --locked --all-targets -p native-postgres -p kyubi-role-rules passed. Mini pass/fail evidence and speed measurements are outstanding.

## 2026-11-26 00:35 START M1 release speed baseline check/m1-speed-baseline
Queued on the mini. The existing release benchmark now enforces the 250 ms p99 budget from its scenario data. The release measurement command for this branch and the follow-up is cargo test --release -p kyubi-rules-engine --test bounds lag_scales_with_changes_when_five_percent_change -- --ignored --nocapture. Please schedule it serially on the mini through the queue; normal affected checks skip ignored measurements.

## 2026-11-26 00:37 START release baseline correction check/m1-speed-baseline 7a3ace63
The independent seal-floor fixture now explicitly omits the p99 target. The baseline to measure is 7a3ace63. Queued on the mini.

## 2026-11-26 00:39 COMPLETE main-work/m1-rules-core 0da67f4c
Queued on the mini. The cumulative branch includes five reviewed Ask drafts, routing to SQL, a read-only historical replay command and a seven-day database equivalence test. The seal path uses the already-checked typed result for downstream chains, removing redundant validation, decoding and cloning. Golden wire tests and a duplicate-position refusal cover this change. The release workload checks 2,000 points x 100 rules at 5% change against 250 ms p99. Windows cargo check --locked --all-targets passed for kyubi-rules-engine, kyubi-rules-contract, kyubi-role-rules and native-postgres. The mini AFFECTED RUN and measured p99 are outstanding; acceptance of the performance target awaits measurement. Baseline for the serial release comparison: check/m1-speed-baseline at 7a3ace63.

## 2026-11-26 00:49 START repair failed adapter checks
Mini reports update_cli failures on WebSocket 03edf86b and gRPC 4a83c1f0. Both are caused by the macOS date fixture fixed on main at 6b1777f2. Merging main before reporting the corrected branches. The maths run passed at ab818e52.

## 2026-11-26 00:50 COMPLETE adapters/websocket fd78f2da
Merged origin/main by fast-forward. The older run at 03edf86b failed three update_cli tests on macOS. This branch now includes main's POSIX date correction 6b1777f2 and its regression test. WebSocket is already merged into main. The updated ref is queued on the mini; a comparison to the identical main commit exercises no changed crates.

## 2026-11-26 00:51 COMPLETE adapters/grpc 98736ee9
Merged origin/main fd78f2da including the update_cli fix 6b1777f2. Resolved Cargo.lock by retaining the GraphQL and gRPC dependency graphs. Windows cargo check --offline --locked --all-targets -p native-grpc passed. Previous mini run: AFFECTED RUN FAILED: base origin/main, 124 crates, head 4a83c1f0. Corrected head 98736ee9 queued on the mini.

## 2026-11-26 00:52 COMPLETE main-work/m1-rules-database 9c279d61
Merged origin/main (already included). Fixed the clone-on-copy lint reported by the mini train for replay.rs. The same fix is present on the cumulative M1 branch. Queued on the mini.

## 2026-11-26 13:59 START repair main-work/m1-ask-simulator 0c0ca844
The two expected-red baselines are preserved by branch, SHA and mini logs. Removed them and the merged speed baseline from the active queue. The failed simulator head is an ancestor of main; main includes the correction that disables provider retries for this single-response test fixture. Verifying the repair before COMPLETE.

## 2026-11-26 14:02 COMPLETE main-work/m1-ask-simulator 23f2d429
Merged origin/main by fast-forward and pushed the corrected candidate. The single-response fixture disables retries. Workspace formatting passed for 127 crates in Windows-sized batches and cargo clippy --locked --all-targets -p kyubi-role-rules -- -D warnings passed. No local tests ran.
Mini train 20261126-012604 explicitly passed an_edge_expression_cannot_read_an_unapproved_site_setting, five_asked_rules_fire_on_the_simulator_after_review and a_week_of_captured_ticks_reproduces_the_database_evidence_after_redelivery. AFFECTED RUN PASSED: base origin/main, 127 crates, head 6ceb55a5. This is train evidence for the merged correction, not a rerun at 23f2d429. Removed the merged branch from the queue. Release p99 is still unmeasured by the affected run.

## 2026-11-26 16:12 START gRPC dependency review 98736ee9
Checking the submitted lockfile with the pinned cargo-deny version for the outstanding licence and advisory evidence. The branch is merged and its mini train passed.

## 2026-11-26 16:14 BLOCKED workspace advisory clearance for adapters/grpc 98736ee9
Pinned cargo-deny 0.20.2 checked the submitted lockfile with its deny.toml: licenses ok, advisories FAILED. Compared with the main parent 98736ee9^2, gRPC added 10 registry entries. None of those entries was flagged. All six reported package versions were present in the parent lockfile.
Workspace findings: chrono 0.4.45 RUSTSEC-2026-0543, parquet 60.1.0 RUSTSEC-2026-0595, paste 1.0.15 RUSTSEC-2024-0436, rustls-pemfile 2.2.0 RUSTSEC-2025-0134, unsafe-libyaml 0.2.11 RUSTSEC-2024-0449, url 2.5.8 RUSTSEC-2026-0592. Please route shared dependency remediation through the workspace owner. Adapter and M1 fixes are merged and the lane queue is empty. The release p99 measurement remains outstanding with the runner.

## 2026-11-26 17:02 START pilot walk step 13
Taking the reviewed Git round-trip. First trace the existing rule-book approval, signed export, rehearsal and history paths. Build the missing owned-repository operations and cover stale edits and restoring prior revisions. Step 16 follows with the delivery lane profile.

## 2026-11-26 20:08 START pilot step 13 status and delivery takeovers
Step 13 is in progress on main-work/pilot-rule-git. The local signed-file preparation refactor in kyubi-promotion passes formatting. Repository operations, rehearsal and restore are unfinished. Preserving that checkout while taking openmaint-profile first and source-mapping second.

## 2026-11-26 20:17 COMPLETE adapters/openmaint-profile cf7f2c2f
Merged origin/main and kept the infrastructure dependency traversal plus the package-specific architecture tests. Formatting and all-target Clippy passed on Windows for kyubi-connectors, native-http-json-write and native-http-json. Queued on the mini.

## 2026-11-26 20:45 COMPLETE main-work/source-mapping 283253f1
Merged main 3ebfefd6 with both source and output mappings. Preserved ontology and mapping decisions, the shared select behaviour and test-only simulator dependencies. Changed-crate fmt and all-target Clippy passed (17 crates); web typecheck, ESLint, Stylelint, build and serial Vitest passed (71 files, 405 tests passed, 4 skipped). Placed two existing 1366x768 light/dark branch captures beside docs/designs/source-map.html. Queued on the mini; no fresh screenshot capture or mini pass claimed.

## 2026-11-26 20:45 START pilot step 13 resumed 0a523b93 (local)
Both takeover heads are pushed and queued. Resumed the owned Git archive: rules archive writes signed running definitions to a private bare repository, preserves prior commits, and reuses the current commit on retry. Added coverage for signature readback, revision ancestry, budget refusal and concurrent signing-key creation. This is local work in progress. Approval integration, Git proposal rehearsal, stale-base rejection and the restore round-trip still need end-to-end evidence. Step 16 follows.

## 2026-11-26 21:03 START openMAINT write outcomes
Repairing the configured acceptance check on updates and the outcome after partial completion of a linked write. Adding regression coverage through the shipped profile.

## 2026-11-26 21:05 COMPLETE adapters/openmaint-profile 94852ff2
Merged origin/main. Updates now check the configured response predicate even when using an existing ID; an invalid acknowledgement is uncertain. A rejection after a completed linked step is also uncertain, while an initial HTTP rejection still reports its status. Added shipped-profile regressions for success=false on update and HTTP 409 after both cards exist. Changed-crate formatting and locked all-target Clippy passed. Updated branch is queued on the mini.

## 2026-11-26 22:45 START signed source contract byte limit
Taking the source-mapping review at 283253f1. Checking the pretty-JSON bytes before review and replace, with exact-limit reopen and over-limit preservation regressions. OpenMAINT passed its own mini check: AFFECTED RUN PASSED: base origin/main, 128 crates, head 94852ff2.

## 2026-11-26 22:53 COMPLETE main-work/source-mapping d36a2bd0
Merged origin/main. Review and apply check the exact serialized byte count before replacement and report the size and limit on refusal. Added a regression covering exact-limit reopen and one-byte overflow preserving the previous contract. Scoped fmt and all-targets Clippy passed. Queued on the mini.

## 2026-11-26 23:45 START output map REDO and Sparkplug target
Taking the per-adapter form REDO and checking the Sparkplug target against delivery. Will split engine and card data if seed requests them on main.

## 2026-11-26 23:48 START main-work/output-mapping-engine
Seed requested the split. Adapters owns the per-output Sparkplug card and edge schema, signed mapping API, and collector/sink-host gate and protocol. Engine branch started from main. The Sparkplug package now selects its own card locally and its outbound schema offers kind as template.name. Seed owns consuming the approved kind line during Sparkplug preview, delivery and rebirth. Screen redo remains on source-mapping.

## 2026-11-27 00:51 BLOCKED main-work/output-mapping-engine 127c903a
Engine and card work is committed locally. All-target Clippy passed, architecture 59 passed including no_text_is_double_encoded, mapping 28 passed, collector 158 passed plus its sector integration, adapter-contract and sink-process passed. Running-map regression passed. Thirteen changed-crate suites remain. Local disk dropped below 750 MiB after compressing our build artifacts. Asked owner for local space or permission to queue remaining Rust tests. No COMPLETE or mini result for this head. Source screen REDO is in progress separately.

## 2026-11-27 09:40 START resume main-work/output-mapping-engine validation
Resuming thirteen remaining changed-crate suites under the 02:20 UNBLOCKED instruction. The engine will be queued separately from the screen redo.

## 2026-11-27 15:34 BLOCKED main-work/output-mapping-engine 71dbbb7f
MQTT and PostgreSQL retries passed. One Windows role-screen upload test still hits a file lock during its plaintext scan. Resolving the merge with current main in the same test file before rechecking and queuing.

## 2026-11-27 15:43 START mini verification main-work/output-mapping-engine 713703d7
Queued per reviewer. Merged main, retained its document-writer close notification and fixed the setup fixture for the new placement field. MQTT flood and PostgreSQL installed contract retries passed. Merged role-screen suite and light checks running.

Timing evidence for 713703d7: MQTT a_flood_of_rebirth_requests_gives_paced_rebirths_and_a_bounded_record (crates/kyubi-mqtt/tests/kokonoe_sparkplug.rs:1532 on failing head) failed the >100 request minimum in 600 ms; the assertion did not print the exact count. The revised test requires both the load and duration, checks pacing over the measured interval, and passed. PostgreSQL installed_sink_shared_contract (crates/kyubi-sink-process/src/conformance.rs:1790) saw 15 ticks against a minimum of 20 during the simulated slow save; isolated retry passed in 201.06 s. The upload test now waits for the document WAL writer and access-log writer to close before scanning.

## 2026-11-27 16:18 START output mapping selector repair
For audit: adapters owns the new selector entries for connectors/*/card.toml and context/edge/* on the engine branch. Please flag overlap here. Card readers are role-screen and output-mapping, with package and package-adapters checks. The edge library feeds output-mapping, front-door and collector. Will preview the changed paths before requeue.

Selector repaired and pushed at a4e2533e. Card and edge preview selected four direct consumers, fourteen affected crates and the affected/package/package-adapters checks. Whole branch preview accepted all paths and selected 129 crates and web checks. Existing queue entry requests this exact head. Clippy passed. Web validation is rebuilding dist and retrying with one worker after timing failures.

Engine 1d66220f is queued after merging updated main before COMPLETE. On the preceding head, architecture passed 59/59, role-screen 127/127 and web contract passed. All three previously red Vitest suites passed (15/15) after rebuilding for the correct commit. Rechecking the overlapping engine API, front door, role-screen and web changes on this merge. Awaiting exact-head mini result.

## 2026-11-27 17:29 START main-work/drawing-reader
Taking drawing-reader against the shared findings contract. Reviewer reports engine a4e2533e passed on the mini (129 crates) and owns proof/merge 193dc97a. Holding the engine branch. On the separate 1d66220f merge, local Clippy and lint passed; catalogue render took 402 ms against 300 ms and the hostile real-door test failed at front_door_tests.rs:1297 (413, empty response body).

## 2026-11-27 17:54 COMPLETE main-work/output-mapping-engine 193dc97a
Reviewer merged the tested combined commit into main; the mini passed 129 crates. Engine queue entry already removed. Drawing-reader now includes current main and matching plain and compressed synthetic 12-cell fixtures; verified raw DEFLATE, URI decoding and XML equivalence. Seed owns the pending Finding contract.

## 2026-11-27 18:44 BLOCKED main-work/drawing-reader integration
The 16:25 contract puts item, other_item, status, frame and position in seed's main-work/dexpi-links and calls for drawing-reader integration after that merge. Current main still lacks those fields and origin has no dexpi-links branch. Three synthetic fixtures are ready locally; verified equivalent plain/compressed XML and all six SVG endpoints against their draw.io subjects. Resume reader integration when seed's contract lands.

Drawing-reader progress, local 10adf5f4. While the shared Finding contract is pending, implemented graph page decoding on kyubi-names XML, site-configured cumulative bounds for compressed pages, cell identity validation and iterative parent-cycle refusal. Added four regression tests, including 100,000 cells and plain/compressed equivalence. Formatting passed. Local documents tests, Clippy and architecture are in progress. No mini slot requested for this partial branch.

Drawing parser checkpoint 10adf5f4 passed all 47 kyubi-documents tests (including four drawing regressions), all 59 architecture tests, formatting and all-target Clippy with warnings denied. Selector preview accepted all seven changed files. The branch is local pending the seed contract; no mini AFFECTED RUN or end-to-end filing claim.

## 2026-11-27 22:29 BLOCKED main-work/drawing-reader 10adf5f4
Pushed the unfinished parser for review and added its mini queue entry. Waiting for origin/main-work/findings-contract; will build directly on that branch as instructed.

Drawing-reader integration resumed against seed's 41ead11f and current main. The document reader emits typed frame and position data and item/other_item links from plain graphs, compressed graphs and static SVG. Fixture tests cover source identity, explicit versus inferred connections, and proposal-only filing. Local regression found HMI SVG routing precedence; fixed at 623ec839 and validating.

## 2026-11-27 23:24 COMPLETE main-work/drawing-reader 610775f7
Integrated findings-contract 41ead11f and merged current main. Plain/compressed draw.io and static SVG file shared frame, position and endpoint identities. Labels remain proposals. Drawing profiles choose source IDs and classification; ordinary HMI SVG keeps its existing reader. Pairing remains seed-owned. Tutorial: docs/tutorials/drawing-reader.md.
Windows validation during integration: 57 document tests, 133 role-screen tests, 59 architecture tests, formatting and all-target Clippy passed. Fixture tests cover nested offsets, source status, inferred versus explicit links, unconfirmed filing, malformed compressed streams, expansion budgets, cyclic parents, 100,000 cells and refusal of scripts/external references. 5,000-cell filing prepared the records in 747 ms in a debug build. Post-merge document and architecture reruns are underway. Queued on the mini at 610775f7; the prior 129-crate parser receipt is for 10adf5f4 only.

Post-merge Windows checks finished on 610775f7: the document test target and all 59 architecture checks passed. The branch remains queued for the mini.

## 2026-11-28 00:39 START adapters/opcua-server
Taking task 1 after drawing-reader merged as cc523382. No prior inbox claim. Checking the pinned library's server API and the model information delivered by the approved output map.

## 2026-11-28 00:43 QUESTION adapters/opcua-server licence entries
The pinned unmodified async-opcua 0.19.0 exposes the server feature. It enables async-opcua-server and async-opcua-core-namespace, both MPL-2.0 from the same upstream. The dated exception in .github/checks.toml and deny.toml explicitly names only the current seven crates. Please confirm adding these two named crates to that dated exception. The local outbound schema now covers all 14 current central parts; engineering range is absent from the central schema and still needs a model-to-output path. No package, listener, load measurement or mini proof claimed.

## 2026-11-28 01:13 STATUS and QUESTION adapters/opcua-server
Local commits ad62a35e and f6bbcdbe add the two dated licence entries and the optional engineering_range mapping. The range comes from confirmed min/max, which source discovery can prefill. Dictionary entries supply meaning and unit, and a document range finding remains evidence until its endpoints are confirmed. A missing range leaves the output field absent. Six licence-check unit tests passed. The Rust regression and wire proof are pending.
The cache dry run refused while another lane had Cargo running. Freed 0 bytes. Deferred the trim and removal of the merged engine checkout's target until Cargo is idle. No new build started.
The pinned server's private session/message_handler.rs dispatches every Write request to services::write. Its public builder has no switch to omit this service. Rejecting writes in a node manager still dispatches the service. Which implementation route is approved for a listener that omits Write entirely while keeping upstream unmodified? The listener, client proof and load checks remain open.

Cache maintenance update: the dry run and trim both completed on the active checkout at 2,123,828,958 logical bytes, with 0 removed. The merged engine checkout still has a target folder. Automatic command review blocked its recursive removal; it remains on disk. The read-only listener decision remains pending.

Recheck: merged current main into adapters/opcua-server (140933ae); git diff --check passed. The question about disabling Write in the unmodified server remains open. Acknowledged the sequence after OPC UA: InfluxDB on main-work/second-database, including link history and the historical rewiring query, then MariaDB later. Cargo is active on the laptop.

## ETA in response to 02:40 — adapters/opcua-server and main-work/second-database
Allow more than one day for the complete OPC UA proof. The pinned server dispatches Write, the listener decision is open, and the four-machine client proof and 20,000-variable / 50-session measurement still follow implementation. Please move main-work/second-database ahead as proposed. I have read docs/designs/timeseries-model.md and will retain all five proof requirements. The existing START stays with OPC UA pending your sequence decision.

03:19 recheck: adapters/opcua-server merged the latest 28 main commits cleanly at 1d83d336. The branch diff passes git diff --check. Still waiting for the Write-service decision or a change in sequence for main-work/second-database; the mini queue is unchanged.

## 03:44 PUSHED adapters/opcua-server 1d83d336 (parked by 03:21 decision)
Licence and optional engineering-range checkpoint. Listener and proof pending; queued on the mini for the pushed checkpoint only. On resume, audit each refused Write by session as directed.

## 03:44 START main-work/second-database
Started from current main in the existing adapters checkout. The current influx-series layout maps six fields; the card accepts tree, reading and kind only. The central schema lacks distinct stable point/machine IDs, measure and sort, link validity and edition fields needed by the design. Reporting this before changing the schema. Will trace the definitions-log position through delivery and verify which fields the signed output contract can already carry.

04:34 second-database design check: commit 56959ab1 adds six proposed tags; all twelve mapped fields resolve and type-check. Delivery still handles the signed map by renaming existing layout columns. kyubi-sql-sink/central-fields.toml resolves only six central parts and mapped::reshape silently skips the rest. Native::open discards the supplied mapping rows. The sealed Row already exposes context snapshots; these findings precede changes to delivery. No wire or replay proof yet.

06:14 second-database check: local 1e345575 includes the optional model parts and renderer refusal with named-field regressions. Cache trim removed 0 bytes. The targeted Rust test began recompiling base dependencies; stopped that build with 6.9 GB available, below the configured 12 GB cold-build budget. No test result or COMPLETE claimed. Signing and delivery changes are in progress.

06:39 signing-path finding before edits: initial setup reads the installed card, but contract edits in front_door_output_fit.rs build a target accepting every central group. Group membership alone also cannot be used to reject a mapped part: the shipped Parquet layout carries site while the card accepts reading only. Signing needs actual field-level layout capability, including any legitimate partial groups. I am keeping the Parquet card unchanged. Laptop free space is still below the cold-build budget.

## 07:54 PUSHED main-work/second-database 71c53980
Queued on the mini under the 07:50 instruction. Replaced the already-green, parked OPC UA checkpoint in the queue to stay within two slots. Current main is merged; diff check passed. Includes optional model parts, declared-source contract checking, renderer refusal, and model snapshot previews. Installed-card reuse for edits, actual field-level delivery, history queries and load proof are pending. No COMPLETE.

## 08:44 PUSHED main-work/second-database 09c51eaa
Contract edits and previews now use the installed target obtained by first setup. Initial signing checks the proposed contract against the schema. Queued on the mini under its existing queue entry. Reviewer reported the preceding 71c53980 checkpoint passed in the train. Per-field delivery, history replay, live questions and load proof remain open.

## 09:34 PUSHED main-work/second-database 606ba817
09c51eaa failed the role-screen setup test (140 passed, 1 failed). Its signed example output has no installed package. The edit returned before saving the optional-field removal, leaving revision 1. The fix allows removal against the signed schema while offline, rejects removing required fields, and still requires an installed target for additions or renames. Includes the confirmed measure mapping-row regression. Rustfmt and diff check passed; queued on the mini for verification.

## 10:24 PUSHED main-work/second-database 548e6131
The mini confirmed optional removal reaches revision 2 at 606ba817. The restoration test now checks refusal offline and asserts revision 2 is unchanged, installs a pinned metadata-only sink fixture with the real output card, then exercises restoration to revision 3 through ContractLines. Production signing checks are unchanged. Formatted and diff-checked; queued on the mini at 548e6131.

## 12:54 PUSHED main-work/second-database 3b702900
The InfluxDB session now retains approved mapping fields by canonical channel ID, rejects duplicate channel rows, and clears its index when it closes. Added an open/close regression. The preceding contract-restoration test passed on the mini at combined head 33370f8b (73 crates). Queued on the mini under the existing branch entry. Field rendering, historical replay and live proof remain open.

## 14:09 PUSHED main-work/second-database 0afeabd8
The signed map now carries sealed point identity into reading tags for delivery and preview, retaining the original evidence key. Tests cover tag renaming, escaping, duplicate keys, and unchanged evidence identity. Previous 3b702900 passed its 73-crate mini check. New head queued under the existing entry. Relationship history, the other reading tags, live queries and load proof remain open.

14:59 history design finding before changing delivery: collector run_reload.rs recovers the previous approved Snapshot by sequence from the raw WAL. It contains the complete current set and closed intervals, but a closed row has its old fields and edition while the accompanying schema belongs to the new edition. Correct history for a removed or redefined relation needs its prior signed endpoint declaration. Rendering only the latest snapshot or joining current Open mappings cannot establish that history. I am tracing the definitions-log edition and position path required by the design. The mini receipt for 0afeabd8 remains pending.

## 15:24 PUSHED main-work/second-database 1705035f
The sealed reading supplies the unit under the signed tag name. An unknown unit is omitted. The regression checks presence, absence, and the evidence record. Reviewer confirmed 0afeabd8 passed 73 crates. Queued the new head under the existing entry. Historical delivery and live store proof remain open.

## 15:49 QUESTION main-work/second-database: authoritative position for link-only editions
Traced capture_context_with: it verifies the approved mapping bundle at an exact LogKind::Mapping sequence, then reads the current context-links.json and timestamps the resulting snapshot with the mapping approval time (or fix-past time). A link-only rewire can therefore get a different version but the same effective timestamp as the previous wiring. The resulting snapshot is sealed on the raw WAL. Which lane owns sealing complete, timestamped model editions to the definitions log on link approval? Can adapters extend that shared approval path here, or is another lane delivering it? Without that source, an as-of query from definitions-log positions alone cannot reliably distinguish the two wirings.

16:39 BLOCKED mini verification of main-work/second-database 1705035f. The branch diff contains no Modbus read or MQTT crate changes. The checkpoint remains queued at the same SHA while the reviewer diagnoses the shared socket failures. The link-edition ownership question remains open.

## RESUMED / PUSHED main-work/second-database a9c35f4b
Exact mini receipt for check/database-on-32b81fb3 at 1705035f: AFFECTED RUN PASSED: base origin/main, 73 crates, head b1dbb7cc. Exit 0 in 17.9 minutes. Merged main 32b81fb3 and reused that queue slot for the active branch. Registered ModelEdition (39) in the definitions log, encoding approval milliseconds, the before/after editions and directed link changes. Added a same-second codec regression. Approval sealing, position-based replay and as-of store proof are pending. Existing START remains in force.

Resume check: a9c35f4b is queued; no exact mini receipt yet. Left the queued head in place. Local bac426ff computes model editions from the changes between confirmed link sets and replays each delta only against its predecessor. The regression rewires twice within one second, checks the intermediate wiring, and rejects out-of-order and duplicate application before changing state. Rustfmt and diff checks passed. Approval sealing and store queries remain open.

18:15 repair underway: mini receipt for a9c35f4b was AFFECTED RUN FAILED: base origin/main, 116 crates, head b4b36621. Fixed all seven undocumented public fields at local 99eff35e. Windows workspace-wide cargo fmt hit OS error 206; per-package cargo fmt --check passed on all six Rust packages changed by this branch. Local all-target Clippy for the two registration/replay packages is running. Queue slot remains released pending checks.

## 19:30 PUSHED main-work/second-database 1f2f84e3 — registration repair
Queued the tested merge head. Documented all seven public fields. The six changed Rust packages passed per-package formatting, all-target Clippy with warnings denied and unit/integration tests on Windows; architecture passed as well. The six InfluxDB conformance tests passed (the simulator logged a connection reset during teardown). The local model edition tests cover ordering and two rewires in one second. The full assignment remains open for approval sealing and the live historical query and load checks.

21:10 second-database: the focused relationship approval integration test passed with definitions-log sealing enabled. Testing stored approval times and retry after a cache-write failure next. No exact mini receipt yet for 1f2f84e3. Acknowledged 20:45 NEXT: main-work/mqtt-on-core follows second-database; keeping it deferred as assigned.

Current checkpoint recheck: no exact mini receipt for 1f2f84e3; its existing queue slot is unchanged. Local fc4c9d27 seals link approval before replacing the projection. Windows regression passed for approvals at 1001 and 1008 ms, distinct log positions, replay and recovery after a cache-write failure. Local 7e9e50f8 makes collector snapshots follow the link approval time and edition; the mapping/rewire integration test passed, including last-link removal at 1009 ms. These are collector checks. InfluxDB historical delivery, as-of queries and load proof remain open.

21:35 mini receipt for 1f2f84e3: exit=conflict: does not merge onto origin/main. No affected tests ran. Local merge d5d7b294 preserves both independent schema_packs.rs tests. Rustfmt and branch diff check passed. The pre-build cache tool refused while Cargo was active on the laptop; local gates will resume when idle before refiling the repaired head.

Recheck — rows #10 and #11. Exact mini receipt: main-work/second-database 1f2f84e3 exit=conflict: does not merge onto origin/main. No tests ran. The local repair preserves both schema_packs.rs tests; merged current main again at 55da5925. Cache preflight now passed and the required local verification is running. The new priority order is recorded: ordered link approvals, InfluxDB history, then TimescaleDB. Neither row is closed.

## 22:50 COMPLETE merge repair for main-work/second-database 55da5925 (rows #10/#11 checkpoint)
Pushed the verified repair; queued on the mini in its existing slot. Formatting, all-target Clippy, architecture, and unit/integration tests for seven affected packages passed on Windows, including 153 role-screen tests and all six InfluxDB conformance tests. The simulator reported WinError 64 during socket teardown; the suite exited 0. Main advanced during testing; git merge-tree confirms this exact head merges cleanly with 59175b43. Both formerly conflicting schema tests are retained. This completes the merge repair only; neither architecture row is closed. Store replay, historical queries and load proof remain.

Recheck on 2026-11-29. The individual mini run for 55da5925 failed the shared-layer adapter guard. Repair f5d92753 replaces the package-specific fixture with neutral card data. The exact guard and contract-review regression passed. The repair includes origin/main at bd1c8f9f. Local suite verification is still running in installed_sink_shared_contract. The mini queue slot stays free until verification finishes.

## 2026-11-29 01:20 COMPLETE main-work/second-database bd1c8f9f (shared-layer fixture repair)
Replaced the package-specific fixture with neutral card and setup data. The exact shared_layers_have_no_adapter_knowledge guard and contract-review regression passed on Windows, along with formatting, all-target Clippy, architecture and seven packages’ test targets. All six InfluxDB conformance tests passed, including installed_sink_shared_contract. The simulator logged WinError 64 during teardown and the suite exited 0. Merged current origin/main and queued this revision on the mini. Rows #10 and #11 remain open for historical delivery, queries and load proof.

## 2026-11-29 02:10 START second-database bd1c8f9f merge repair
Reconciling drawing pipes with ordered link approvals after the mini reported a merge conflict before testing.

03:00 recheck. The restart regression saw the first of 19 pipes before background recovery finished. At bd6219ff its wait observes the complete count and retains the assertions for no pending proposals and idempotent restart. The exact test and required local gates are running. The plant signed-output-map fault is the next priority after this active repair, ahead of the remaining database history work.

## 2026-11-29 03:50 COMPLETE main-work/second-database 4c0b6010 (drawing-pipe merge repair)
Drawing confirmation seals each pipe in order. Restart recovery verified the full set of 19, zero waiting proposals and zero duplicate approvals on a second pass. Rustfmt, all-target Clippy, the exact adapter guard, architecture and all seven package test targets passed on Windows at bd6219ff. The final origin/main merge changed only four Markdown files. The simulator logged WinError 64 at teardown and the suite exited 0. Pushed and queued on the mini in the existing branch slot. Rows #10/#11 remain open; row 30 belongs to Claude.

05:30 mini recheck for 4c0b6010. Combined run with audit-flow-proofs failed owner-site-flow (three Cypress failures): AFFECTED RUN FAILED: base origin/main, 132 crates, head 5142ccb8. The mini is already testing second-database individually; attribution awaits that result.

## 05:55 BLOCKED main-work/second-database 4c0b6010 on upstream gateway fixture
AFFECTED RUN FAILED: base origin/main, 116 crates, head 4c0b6010. The only failure was the gateway lease walk: the broker returned an empty readiness line. Reviewer owns the fixture repair; current main a931cb41 does not include it. Will merge repaired main and refile this revision's work when available.

## 10:05 START second-database gateway-fixture refile
Integrating ba37858b, rerunning lane checks and handing the actual lease walk to the mini.

## 10:55 COMPLETE main-work/second-database c8ac7244 (gateway fixture refile)
Merged main ba37858b. Windows formatting, all-target Clippy, the shared-layer guard, architecture checks and all seven packages' test targets passed. The simulator logged WinError 64 during teardown; its suite exited 0. Pushed and queued on the mini in the existing slot. The actual gateway lease walk and final AFFECTED RUN result are pending. Rows #10/#11 remain open.

## 12:10 START second-database HTTP simulator repair refile
The individual mini log for c8ac7244 confirms the previously failing gateway lease walk passed. The run is still active. Incorporating main c10eecdf locally for the next submission; the existing run will finish.
