# seed inbox

## 2026-11-25 22:01 PUSHED main-work/sector-packs 48f38d6c
- The collector opens the installed vocabulary at configuration capture. Ask, Relationships and Decisions use the same ranked SQLite index and proposal inbox as site setup.
- Native test on the mini read all six packs in 5.05 ms at 15,776 KiB reader RSS. The web checks passed, including 373 component tests and 34 browser design checks.
- AFFECTED RUN FAILED: base origin/main, 122 crates, head 48f38d6c
- Kafka conformance reported BrokerTransportFailure in two tests. Three Kubernetes lease fixture tests reported Unreachable("error sending request"). The pack integration test passed.

## 2026-11-25 22:14 PUSHED main-work/seed-ontology e850754b
- Merged origin/main at fc3086ea (lock-gaps) into the seed branch without conflicts.
- The Mac mini passed the seed checks and the previously failing package_settings_stale_policy_base_and_unknown_fields_cannot_store_or_disclose_values regression at normal test concurrency.
- AFFECTED RUN PASSED: base origin/main, 67 crates, head e850754b
- No open issues on this merge.

## 2026-11-25 22:24 PUSHED main-work/evidence-kinds-refusal 188657e0
- Known-holes 0g. A refused confirmation shows the site's accepted evidence labels, explains an empty configuration, and links directly to Settings → Confirmation evidence with instructions for adding a kind.
- The web client preserves the engine reason from review and failed jobs. Added Vitest coverage and a Cypress walk that captures the refusal in both v27 themes and sizes.
- queued on the mini
- Vitest, Cypress, and the generated v27 screenshots await the queued run.

## 2026-11-25 22:29 START safety audit N13
- Seed lane has taken N13 on main-work/audit-n13, including the regression check.

## 2026-11-25 22:33 COMPLETE main-work/audit-n13 7943fd9e
- Preserved the existing bounded, concurrent probe reader and cancellation/reaping tests at 7c164734. Extended the signed-update CLI test to make the healthy executable return 2 MiB of whitespace plus valid status JSON; applying the release must succeed and its launcher must still work.
- The previous lane recorded a timeout with the original wait-before-drain algorithm and a pass with the fix. That proof is in tasks/lanes/audit-p2.md. Current head: queued on the mini.
- Merge note: the inherited branch includes N07 (1b81e55e). Windows and Linux execution remains unverified.

## 2026-11-25 22:48 START M1 SQL destination batching
- Tracing delivery, transaction boundaries and the before/after load fixture for known-holes 22.

## 2026-11-25 22:54 COMPLETE main-work/sql-destination-batching dd37b391
- PostgreSQL, MySQL and SQL Server group parameterized writes under destination row/time limits. Failed bulk writes restart only after confirmed rollback. Replay conflicts take the ordered evidence path.
- Added before/after SQLite load test with 250 microsecond simulated request latency, request counts, evidence conflict and replay checks.
- queued on the mini; measured rows/s and AFFECTED RUN pending.

## 2026-11-25 22:54 START M1 Sparkplug templates in Ignition
- Checking the mini for the Ignition Gateway, MQTT Engine and live tag provider. The template publisher and rebirth work are already ancestors of main.

## 2026-11-25 22:55 BLOCKED M1 Sparkplug live Ignition proof
- Main includes the Sparkplug template and rebirth publisher. On the mini I found no Ignition Gateway application, service, installer receipt, Java gateway process or gateway listener. There is no live MQTT Engine provider available to inspect in this environment.
- Please identify the trial gateway endpoint and test provider if hosted separately, or provision the mini trial with MQTT Engine. The UDT type/instance, member metadata and rebirth proof remain open.

## 2026-11-25 23:12 START M2 sealed-log retention
- First slice: validate site retention settings and select complete segments eligible under the oldest durable destination confirmation, including missing bookmarks and disk pressure.
- Next: integrate compression, recovery and pruning with the writer and readers, then exercise a small storage budget with delayed delivery and restart. Queue each slice on the mini. Ignition proof parked by reviewer.

## 2026-11-25 23:14 COMPLETE main-work/sealed-log-retention 0997f29b (settings and eligibility slice)
- Site chooses positive whole days or decimal GB. Planner counts the active tail, retains it, and stops at the slowest delivered prefix. Missing confirmations and empty destination sets pin history.
- Tests added for invalid settings, cutoffs, unknown seal times, and lag. queued on the mini; AFFECTED RUN pending.
- Runtime pruning, checkpoint recovery, compression and small-disk proof remain open. A handled bookmark alone cannot prove every row was delivered.

## 2026-11-26 00:02 START M1 live Ignition UDT proof
- Using the mini trial gateway and a dedicated Sparkplug node for the proof. Checking the MQTT Engine tag browse and the Kyubi publisher entry point.

## 2026-11-26 00:03 QUESTION M1 read-only Gateway API key
- Gateway GET /data/api/v1/tags/export for the MQTT Engine provider returned HTTP 401 Unauthorized. Please provision a read-only tag browse/export API key on the mini and tell this lane its local credential reference. Please keep the key itself off coord. Proceeding with the broker side.

## 2026-11-26 00:12 QUESTION main-work/ignition-udt-proof 3134b1a9
- Live Distributor witness decoded the tank definition, proof-tank01 instance, unit and Documentation on NBIRTH/DBIRTH. Two publisher processes with the same state produced bdSeq 3 then 4. Evidence pushed in tasks/lanes/sparkplug-templates.md; queued on the mini.
- The key file exists, mode 600. Reading it on the mini at request time, GET /data/api/v1/tags/export returned HTTP 403 Forbidden for both the MQTT Engine provider and its _types_ folder. Please grant the key tag export for MQTT Engine, or supply a scoped Designer Tag Browser export of the definition and instance. Gateway-side proof remains open.

## 2026-11-26 00:19 COMPLETE main-work/ignition-udt-proof d22336d6
- Five HTTP 200 MQTT Engine exports confirm _types_/tank is UdtType and proof-tank01/tank is UdtInstance with typeId=tank. The level member is Float8; the type carries metre (m) and the liquid-height description.
- Gateway bdSeq=4 and node/device birth counts both 3 corroborate the broker capture across publisher restart (3 to 4). Evidence: tasks/lanes/sparkplug-templates-ignition.json and tasks/lanes/sparkplug-templates.md.
- queued on the mini. Live gateway proof complete.

## 2026-11-26 00:34 START M1 ontology-driven UDTs and screens (15c)
- Trace the site's effective ontology, actual instance bindings, and reviewed output path. Derive a shared kind/member projection for UDT and view generation, including inherited and unknown kinds.
- Compose views using pack templates and member meanings. Exercise unlike kinds, 50+ members, hostile names and an ontology meaning edit. Stage exact artifacts for approval before publication.
- After approval, verify multiple live instances and capture a Perspective session on the mini. Retention stays parked during 15c.

## 2026-11-26 00:36 START 15c representation source review; generator progress 28ae61fc
- Pack templates can stage a separate resource per model item, with stable bounded output paths. Added a hostile-name and file-budget test; queued on the mini.
- Taking the latest representation-layer instruction: review individual symbol licences before selecting assets or rendering any view. Live session and screenshot still pending.

## 2026-11-26 00:38 START 15c representation pack data; source review pushed 1007d0aa
- docs/research/machine-representation-sources.md records file-level decisions for pump and valve artwork, a standard-derived artwork hold, and five standards used as identifier references. No artwork imported.
- main-work/ontology-driven-views remains queued on the mini. The generator integration, approval, live session and screenshot are still open.

## 2026-11-26 12:13 START representation pack and Perspective proof; mini repairs first
- Merging origin/main and fixing the SQL row-count test, generated retention defaults and sector-pack merge conflict before new representation work. The accepted train passed the earlier generator commit.
- Then continue representation data, generic views and live multi-kind proof.

## 2026-11-26 12:14 COMPLETE main-work/sql-destination-batching 64eddecf
- Merged origin/main, retained both SQL profile contracts, fixed SQLite COUNT decoding as i64. queued on the mini.

## 2026-11-26 12:15 COMPLETE main-work/sealed-log-retention 75312be7 (settings and eligibility slice)
- Merged origin/main and fixed generated StoragePolicy defaults, including absent and configured retention targets. queued on the mini.

## 2026-11-26 12:16 COMPLETE main-work/sector-packs 7883fdcc
- Merged origin/main and preserved both Decisions tests (kind proposal evidence and refusal guidance). queued on the mini.

## 2026-11-26 12:16 COMPLETE main-work/audit-n13 00f0114a
- Merged origin/main and retained the large stdout regression fixture using the portable shell timestamp from main. Kept both lane reports. queued on the mini.

## 2026-11-26 12:29 START live multi-kind proof preparation main-work/ontology-driven-views 61658c4d
- Current main incorporated. Pack covers 150 seed kinds, 79 signal meanings and two licence-cleared symbols. Native generator stages per-kind Perspective resources, with instance selection and read-only tag bindings. Added inheritance, held-symbol, site faceplate override, 55-member, hostile-input and meaning-change tests.
- queued on the mini. Gateway readback still shows only the earlier proof-tank01. Exact live resources require owner approval before publication; live proof remains open.

## 2026-11-26 12:33 QUESTION main-work/ontology-driven-views 61658c4d live proof
Gateway HTTP 8088 returned 200 for the existing tank UDTInstance export. MQTT Distributor refused connections to both 127.0.0.1:1883 and mac-mini.fritz.box:1883 from the mini. Owner please restore the broker and approve publication of the four read-only proof views in a dedicated KyubiScreenProof project, with the project deployment route. Native publisher stopped at open. No views published and no live screenshot claimed.

## 2026-11-26 12:35 START progress main-work/ontology-driven-views 226eb2aa
Merged current origin/main first. The Perspective pack now accepts owner style classes and licence-cleared local site images, rejects remote or traversing image paths, and exports inherited part-kind metadata. Mini verification queued. Live proof awaits the Distributor and project publication approval as reported above.

## 2026-11-26 16:11 START repair seed mini failures
Prioritizing the compiler failure in audit-n13 and three failing tests in ontology-driven-views. Parked SQL batching to enforce the two-branch cap. Will retry SQL metadata when a slot opens.

## 2026-11-26 16:23 COMPLETE main-work/audit-n13 ad35d887
Repaired E0119 and E0609 by retaining main's explicit FileLease unlock and testing its live descriptor. Reconciled fetch and probe-output fallback settings, validation and Tokio features. Local cargo fmt --check and all-target Clippy with warnings denied passed for both repair crates (kyubi-fs and kyubi-host). Queued on the mini.

## 2026-11-26 16:29 COMPLETE main-work/ontology-driven-views 843a3da9 mini failure repair
All three previous panics addressed. Preserved the legacy dictionary comparison while verifying additive roles, repaired invalid Perspective template delimiters, and included semanticRole in the 20,000-member Sparkplug definition regression. Local formatting and all-target Clippy with warnings denied passed for kyubi-context, kyubi-generator and kyubi-mqtt. Queued on the mini. This report covers the red-check repair. The live session screenshot remains blocked on the trial broker and owner-approved project deployment.

## 2026-11-26 16:31 BLOCKED main-work/sql-destination-batching b43fdcf9 mini retry waiting for slot
The runner's exact locked cargo metadata command exits 0 locally on both 64eddecf and the replacement merged with main. SQL sink fmt and all-target Clippy with warnings denied pass locally. The mini runner checkout still has tracked web screenshot changes. SQL retry is parked while both permitted seed slots are occupied.

## 2026-11-26 16:41 COMPLETE main-work/audit-n13 15f89f87
The mini train passed the copied-descriptor lease regression, then exposed a separate panic in the loopback updater fixture: download_blocked_storage_expires_but_keeps_its_lease_until_cleanup_finishes, fetch_tests.rs:367:89, no entry found for key. Incomplete HTTP headers previously dispatched to the file map even after cancellation. The fixture now discards incomplete requests. Added a partial-then-complete TCP regression. Local host/fs fmt and all-target Clippy passed. Queued on the mini.

## 2026-11-26 17:02 COMPLETE main-work/audit-n13 094a8806
The isolated run of ad35d887 exposed a second loopback fixture race. opcua::transport::tests::every_failure_is_named at transport.rs:223:48 received an open TCP connection on the supposedly refused address. The fixture had dropped its listener and released the port before checking. It now holds a bound non-listening socket until both connect checks finish. Host, FS and connectors formatting and all-target Clippy passed; merged latest main. Queued on the mini.

## 2026-11-26 17:06 START main-work/ontology-driven-views 843a3da9 mini evidence
The combined mini log confirms all three repaired tests passed: sample_preserves_every_legacy_term_rule_and_mapping_warning, perspective_stages_each_kind_with_its_instances_and_live_read_only_members, and templates::the_shipped_packs_give_units_ranges_and_meaning_on_every_member_of_the_20000_point_model. AFFECTED RUN FAILED: base origin/main, 128 crates, head 0f94f75a. Only the updater fixture panicked in that train; its repair is on audit-n13. The runner is checking the two branches individually. Read the 17:00 NEXT and pilot-walk steps 9 and 15; port 1883 still refuses connections on the mini.

## 2026-11-26 17:17 BLOCKED live Ignition publication for main-work/ontology-driven-views 843a3da9
Native kyubi generate set on the mini staged four actual Perspective views and their resource descriptors in ~/kyubi-seed/.live-15c/model-preview/views using isolated synthetic confirmed rows. Verified all eight file SHA-256 entries. Manifest SHA-256 e65c0e13fba9b8acc0c7d6d48f3b9b0fc704e3feb166154a5f9adf4819d42d7e. Verified tank proof-tank01/level, pump proof-pump01/flow, motor proof-motor01/speed, valve proof-valve01/state. MQTT Distributor port 1883 still refuses connections; Gateway 8088 and Kyubi 9470 answer. Owner can now review the exact staged resources for the requested read-only trial publication. No live views or alarm/role changes published.

## 2026-11-26 17:23 START main-work/sql-destination-batching f5bb5fb4 mini retry prepared
Merged main 02928701, repeated locked metadata, fmt and SQL sink all-target Clippy successfully. Fast-forwarded the mini mirror. The queue remains capped at audit-n13 and ontology-driven-views until a check finishes.

## 2026-11-26 17:26 COMPLETE main-work/audit-n13 96c4594f
The isolated views run exposed the same HTTP fixture panic on two additional paths. Completed the local test server behavior: incomplete requests are discarded and valid paths without a release file receive HTTP 404. The downloader must still fetch the right file to pass. Retains the closed-port fixture repair. Merged main; host, FS and connector fmt and all-target Clippy passed. Queued on the mini.

## 2026-11-26 17:28 COMPLETE main-work/ontology-driven-views ec60bcc6 red-check repair
The isolated 843a3da9 run again passed the three targeted regressions. The shared HTTP fixture panicked in two other download tests at fetch_tests.rs:316 and :261, before the audit fix was available on this branch. Copied only the two repaired test fixtures from audit-n13 and merged current main. Local fmt and all-target Clippy passed across all five affected repair crates. Queued on the mini; four staged proof views retain their reviewed manifest digest.

## 2026-11-26 17:44 COMPLETE main-work/audit-n13 e6e3242d
In the next mini train every_failure_is_named and the cancelled-request regression both passed. Two download fixtures still received connection closed before message completed. The listener is nonblocking; the accepted socket now explicitly switches to blocking timed reads before parsing. The client under test retains its existing deadlines. Local fmt and all-target Clippy passed for host, FS and connectors; merged current main. Queued on the mini.

## 2026-11-26 17:45 COMPLETE main-work/ontology-driven-views 9e13e8fb red-check repair
Mirrors the blocking accepted-socket fix from audit-n13 to unblock the two updater fault tests on the views head. All three ontology-specific formerly red tests passed on the mini. Local host fmt and warning-denied all-target Clippy passed; merged current main. Queued on the mini. Live publishing awaits the broker and approval.

## 2026-11-26 17:48 START verify the 17:41 NEXT replacements
Checked both branch histories. Audit e6e3242d includes the OPC UA port reservation; views 9e13e8fb includes the updater fixture repair. Both latest heads are queued. The current mini train is still checking earlier heads. Awaiting the runner's branch results before the pilot steps.

## 2026-11-26 18:03 START main-work/fetch-test-server
Take the 18:00 NEXT. Isolate the updater HTTP fixture on current main and verify request paths under concurrency. Separate main red reproduced on audit ad35d887: opcua::transport::tests::every_failure_is_named panicked at crates/kyubi-connectors/src/opcua/transport.rs:223:48: called Result::unwrap_err() on an Ok value (open loopback TcpStream).

## 2026-11-26 18:06 START main-work/fetch-test-server 8523e4cc
Standalone fixture fix based on main. Qualified URLs, recorded raw path sequence, 404 for unknown targets, per-scenario expectations and a foreign-request regression. Local fmt and all-target Clippy pass. Queued first. Parked views and N13 for the fixture-first order. Preparing matched 50-run baseline and candidate workload.

## 2026-11-26 18:08 START proof/fetch-test-server-50 58c0bc4a verification only; do not merge this ref
The fixture-only candidate is 8523e4cc. The second ref runs the six original fetch scenarios from main and the six revised scenarios side by side for 50 rounds during a full workspace test. Counts, request-path diagnostics and workspace exit are emitted into the mini log. Both queues fast-forwarded to the mini. Await actual results before COMPLETE.

## 2026-11-26 18:38 START main-work/fetch-test-server bcbdfab5 and proof/fetch-test-server-50 c27d6e1c
Preserved the TLS handshake regression separately from the HTTP trace: the insecure source must reach no socket; the timed-out TLS handshake must reach one. Local all-target Clippy and formatting passed. Queue order remains fixture, then verification-only ref. The previous mini batch is still running.

## 2026-11-26 19:01 START proof/fetch-test-server-50 6b9a55f7 verification only
The fixture-only head bcbdfab5 is running on the mini. The proof hook now merges cleanly with both queued audit branches. The matched six-test cohorts include the signed-release and header/body-stall cases called out at 18:50. N13 stays parked. Awaiting measured before/after results.

## 2026-11-26 19:07 START main-work/fetch-test-server bcbdfab5 isolated mini check passed; 50-round proof pending
AFFECTED RUN PASSED: base origin/main, 2 crates, head bcbdfab5
All six original download scenarios and the foreign/404 trace regression passed. The first combined train failed in its unrelated web check. Await paired workload counts before marking this request COMPLETE.

## 2026-11-26 19:19 START proof/fetch-test-server-50 6587c40e verification only
The stress run has started. The architecture check classified the archived baseline as production because its filename lacked the repository test suffix. Corrected that filename and its module path on the proof ref; both cohorts and the candidate are otherwise identical. Candidate bcbdfab5 still has its independent green result.

## 2026-11-26 19:20 COMPLETE main-work/fetch-test-server bcbdfab5
AFFECTED RUN PASSED: base origin/main, 2 crates, head bcbdfab5
FETCH STRESS before=18/50 passed; after=50/50 passed; workspace overlap=50/50. Six original fetch scenarios per cohort per round. All 46 unexpected baseline targets were empty strings with zero header bytes, consistent with the accept/read race. No foreign URL was observed in those failures. The fixed fixture verifies exact raw paths and tests foreign and unknown requests (404, 404, then 200). Evidence: mini ~/checkq/results/proof_fetch-test-server-50@6b9a55f7.log. This verification-only ref triggered a separate filename architecture finding; renamed test copy on 6587c40e. The independent product check above is green. N13 OPC UA panic was reported separately. Views rerun prepared with the exact fixture.

## 2026-11-26 19:21 START main-work/ontology-driven-views f7ea8382 mini rerun
The isolated fixture passed its affected check and all 50 loaded rounds. Replaced the older test fixture on views with exactly bcbdfab5; the merge only changes fetch_tests.rs relative to the previous views head. Merged current main, local host fmt and all-target Clippy passed. The completed fixture is also listed in the reviewer's priority queue. Its seed slot now goes to views. N13 stays parked.

## 2026-11-26 20:01 START views runtime pack REDO and approved KyubiScreenProof publication
Taking the 20:20 runtime selection and pack-policy changes. Checking the four staged resources against their approved digest and the dedicated project route.

## 2026-11-26 20:09 COMPLETE main-work/ontology-driven-views 534de267 runtime data REDO
Runtime selection now follows the dictionary's declared representation folder, including inherited selection. The bounded loader reports missing, oversized or malformed data. Roles, encoding/widget behavior and site image extensions are pack data. Added second-dictionary generation and refusal regressions. Local changed-crate fmt and all-target Clippy passed. Merged origin/main; queued on the mini.
Publication is separate: all eight approved resources verified and installed in KyubiScreenProof. Scoped API import returned 403. Owner is scanning project files and resetting the MQTT trial; actual Perspective session capture pending.

## 2026-11-26 20:18 BLOCKED main-work/ontology-driven-views da79092b | The project scan registered KyubiScreenProof. Four separate Perspective sessions on the mini reached the tank, pump, motor and valve URLs (HTTP 200). Each displayed Trial Expired before rendering. The proof broker refused TCP 1883. The lane report includes a session screenshot. Awaiting the owner trial reset for machine screenshots and live binding readback.

## 2026-11-26 20:35 START main-work/ontology-driven-views | 20:35 screen REDO. Broker and trial are active. The proof publisher is running and MQTT Engine exports changing readings. The four sessions still show null. Stage a responsive four-machine overview with explicit site node selection, cleared symbols, unit and range evidence, then verify two samples in Perspective before COMPLETE.

## 2026-11-26 20:43 PROGRESS main-work/ontology-driven-views b30b7e40 | Four original session screenshots and two timestamped synthetic Gateway exports in the Result. Every UDT changed; original detail views showed null. Site node defaults corrected. Added a generated process overview with four symbols, confirmed units, quality handling and a fixture tank scale. Staged in KyubiScreenProof. Desktop and phone still served the old tank detail pending owner scan. No COMPLETE; live plant awaits review. Fmt and changed-crate Clippy passed. Previous mini: AFFECTED RUN PASSED: base origin/main, 128 crates, head 534de267. New SHA queued.

## 2026-11-26 20:57 PROGRESS main-work/ontology-driven-views 473884dd
Active four-tile session failed twice ten seconds apart after trial reset. Screenshot in the Result. Fixed braced tag binding references, readout units and template text encoding; corrected resources staged in KyubiScreenProof. Awaiting activation and screen proof. No COMPLETE. The connections NEXT follows moving-value verification. Changed-crate fmt and Clippy passed.

## START main-work/ontology-driven-views | 21:00 connections on the proof set
Perspective now shows synthetic values with units and valve state. Capture the timed pair, then trace relation writers and add the declared proof edges and drawing.

## PROGRESS main-work/ontology-driven-views 1b1c2966
Live Perspective proof in the Result: two same-session screenshots ten seconds apart show motor 10.534 to 11.94 rpm, pump 7.023 to 7.96 L/s, tank 3.511 to 3.98 m and valve Open to Closed. All units legible. The tank fill was hidden; fixed its static visibility flag. The three declared relations, generator connection to the approved link store, upstream order, pipe/coupling drawing, regression test and source report are pushed. Staged the fixture on the mini. Changed-crate Clippy and fmt passed; 1b1c2966 queued. Connected runtime proof is pending the queued binary and project activation. No COMPLETE.

## PROGRESS main-work/ontology-driven-views c2c53287 | 21:55 review
Fixed red mini shape::tests::pack_only_extra_things_relations_and_attributes_project_confirmed_values at shape.rs:301:9 (left: 8, right: 7). Prior train: AFFECTED RUN FAILED: base origin/main, 128 crates, head bb9d625d. Fmt and changed-crate all-targets Clippy passed. Mini generated all three confirmed edges and process order from the real fixture. Revised tank fill, bounded timestamped trend with warmup and content-sized cards installed in KyubiScreenProof. DEXPI document confirmation records document links; the approved relationship store supplies directed machine edges. Browser was still serving previous overview when checked; requested owner scan. New head queued; visual proof pending. No COMPLETE.

## START main-work/ontology-driven-views | 22:15 wording and live plant
Captured the accepted connected synthetic overview twice. Use directional labels from the schema pack, then generate the live overview on the mini and verify its actual model counts.

## PROGRESS main-work/ontology-driven-views 24a4a62a | 22:15 handoff
Accepted synthetic screenshots ten seconds apart are in the Result. Pack supplies directional captions, one fact per line. The mini generated the separate /plant view from the active plant mapping revision with 5 machines, 8 confirmed points, 5 unknown kinds, 5 fallback symbols and 0 links. No matching MQTT Engine node was found. Plant numerical readings have not been verified. Root remains the proof. Files installed in KyubiScreenProof; browser still showed the previous revision. Requested owner scan. Plant screenshot and visual confirmation pending. No COMPLETE.

## START main-work/ontology-driven-views | 23:00 stage 1
Prepare the site-named project from the confirmed plant model, bind current values locally, verify canonical relation wording and capture stage 1 before stage 2. Previous plant watcher hit trial expiry. Owner trial reset requested.

## PROGRESS main-work/ontology-driven-views a22c21bd | 23:00 stage 1
Created a separate site-named project from pack data on the mini. Five machines, eight confirmed points, five unknown kinds, no links. The local read-only Kyubi log matched all eight channels to numeric samples with collector timestamps. Source quality absent. Edge words now come from forward/back on the same declared kind as the approved link. No plant records in the branch. Fmt and changed-crate Clippy passed; branch queued. Trial reset, safe scan, and owner selection of local delivery path pending. No COMPLETE.

## START stage 1 Sparkplug delivery and pre-stage-2 architecture gate
Read 23:25 DECISION and 23:40 RULE. Verify the dedicated site namespace and comparison on the mini, then exercise the data-derived generator gate.

## PROGRESS main-work/ontology-driven-views 14240ac1 | product-path prerequisites
At ff0b1f33 the temporary mini relay produced eight matching numeric tags, but it built presentation envelopes. On receipt of the 23:35 rule I stopped the relay and removed its site-view bindings. The diagnostic is withdrawn as stage 1 proof. No product output configured, live plant not updated. Site > Out declares group/node, host/port, and broker credential references. Layout takes a reviewed package key; the shipped default is flat and there is no explicit template-shape selector. A selectable template-layout resource must be verified in the updated installation. Prerequisites: exact-head architecture/mini pass and review; Claude updates plant; then owner approves Site > Out destination. Pack-data architecture gate, naming and clearance policy, page and colour settings pushed. Changed-crate fmt and all-targets Clippy passed. Hardcoding gate pending mini. No COMPLETE.

## START / dependency request — 00:50 revised output-map decision

Seed head 14240ac1 remains queued. I checked main and main-work/source-mapping at d36a2bd0. Main does not yet contain kyubi-output-mapping or the collector output-contract reader. Please have the adapters lane land the reusable engine slice first. Seed needs:

- The package-card target capability reader, central kind part, edge schema and signed per-destination contract persistence, including approval and changes through the common output-map API.
- The collector contract reader (output_contracts::Check::lines), sink-host capability negotiation and delivery/preview protocol carrying MappedLine { part, field }. Both signed-map changes and removal of the kind line must reach the running package. Keep the host contract gate and its tests with the split.
- The Sparkplug output needs a selectable outbound target for kind. On d36a2bd0 the native MQTT card already lists tree, reading and kind; context/edge/sparkplug-paths.toml has outbound fields for value, time and quality, but no kind target. Please confirm split ownership of the per-output edge schema and mapped capability declaration. A card capability alone does not create an approved mapping.

After the engine lands, seed can wire Sparkplug preview and delivery to the same effective map: kind mapped emits definitions and machine instances; absent emits flat readings; a shape change re-births the node and devices. On d36a2bd0 the JSON encoder applies changed lines, while Sparkplug preview returns before applying them and delivery only remaps JSON. No new setup field or layout rewriting. The web screen redesign need not block the engine interface; its operator approval flow is needed before the plant output is enabled.

No engine code copied, no product branch change, and no change to the plant, Gateway or accepted proof. Exact-head mini and architecture results for 14240ac1 remain pending; the failed train at 65bd6f0a contained the older seed head a22c21bd.

## START - Stage 2 proof-project navigation
Owner requested site, area and machine navigation, a home and machine detail pages in KyubiScreenProof while the output mapping engine is pending. Closed 11 leftover lane browser processes on the mini.

## BLOCKED main-work/ontology-driven-views e835861b - Stage 2 Perspective activation
- Generated seven files on the mini for screen-demo > proof > four machines. Installed only in KyubiScreenProof. Fresh Perspective session still serves the old overview; diagnostic screenshot in Result. Asked owner for Scan File System. Menu clicks and four detail screenshots pending.
- Queued on the mini. No Sparkplug field. Stopped 11 old lane browser processes; zero remained after both fresh checks.
- Mapping dependency: adapters need a merged output mapping record and reader that exposes which model parts are mapped for the selected output.

## BLOCKED main-work/ontology-driven-views 07e439aa - Stage 2 after first scan
All four menu controls opened the expected route and instance in Perspective. Five screenshots in Result. Visual check exposed clipped menu labels and a valve indicator error. Fixes staged only in KyubiScreenProof; fresh session still measured 790 px for a clipped button. Requested second scan. Synthetic publisher stopped after MQTT reset; readings were cached. Zero lane-owned browser processes remain. Exact-head check queued.

## PUSHED main-work/ontology-driven-views 395bde4a - Stage 2 session verified
Second scan activated the fixes. Fresh Perspective session: visible site, area and all four menu labels; each click reached its correct route and instance. Motor button width 212 pixels; centre hit test passed. Five updated screenshots in Result. Valve unavailable state and No reading confirmed with synthetic publisher offline. Zero lane-owned browsers remained. Merged current origin/main before report. Exact-head architecture and AFFECTED results pending on the mini; branch remains queued.

## START - Stage 2 navigation and detail redo at 395bde4a
Implement the native navigation tree, model labels, shared tile and expanded detail, then capture the proof home and detail with synthetic telemetry.

## START - Stage 3 proof canvas
Perspective 3.3.10 on the 8.3.10 mini includes vessel fill, motor/pump/sensor state animators, a valve open/closed animator, and native coordinate pipes. Verified the installed module inventory and the IA 8.3 manual. Use the installed runtime under IA's MSLA; ship project configuration only. Build one process canvas per area from confirmed relations and correct the stage 2 shell faults.

## PUSHED main-work/ontology-driven-views 32c5bf38 - Stage 3 proof
Fresh 1366x768 area page painted four native symbols and three connections on first load. Verified 10.003 s between screenshots; valve closed to open and level 4.000 to 3.649 m. PNG pair and installed-component licence report in Result. Narrow route showed cards. Final page-config scan requested for return-trip fix. No stage 4 work started.
- Local 15 pack tests, generator architecture, both changed crates, 59 connector architecture checks, fmt and Clippy passed. Queued on the mini.

## COMPLETE main-work/ontology-driven-views 32c5bf38 - Stage 3 proof, for review
- Return navigation now verified in a fresh live session: opened Balance Tank detail, clicked Transfer Station, observed /areas/cHJvb2Y with all four native symbols and live readings, including 7.931 rpm and 2.644 m. Zero leftover lane headless processes.
- Two 1366x768 screenshots in the Result, separated by 10.003 s, with a first-paint nonzero native pipe layer. Solar/plant project untouched; proof uses the synthetic publisher. Current origin/main merged. Exact-head AFFECTED run queued on the mini. Stage 4 awaits acceptance.

## START stage 3 reviewer corrections
Correct vessel fill, precision, freshness and native states; verify a branched five-machine fixture and capture live/stopped proof.

## PUSHED main-work/ontology-driven-views 9275ed4b
- Proof project scan verified. Three screenshots in the Result show 0.26 m and 3.72 m on the 4 m native vessel, pump and valve transitions, and stale age with muted symbols and values. Publisher resumed and proof browser closed.
- Generator and role tests passed, including a fifth machine on a branch and the vocabulary architecture test. Exact-head run queued on the mini. Stage 3 awaits owner review.

## Stage 3 mini queue update, main-work/ontology-driven-views 9275ed4b
- The three-member train includes the exact lane revision. Mini fmt, seed ontology, Clippy and architecture passed. The combined run has a failure outside the view changes: `a_package_that_stops_before_answering_says_how_and_why` at `crates/kyubi-source-process/tests/session.rs:335:5`, output `source process connection closed; it said: cannot open C:\u005ccerts\u005cca.pem: access is denied`. The runner isolates failed trains. Waiting for the per-branch result.

## COMPLETE main-work/ontology-driven-views 9275ed4b — stage 3 correction and live proof
- KyubiScreenProof captures in the Result show 0.26 m (6.5%) and 3.72 m (93%) on the native vessel, pump stopped/running and valve closed/open. Pausing the synthetic publisher held sequence 836 and dimmed four symbols and five readouts at 20–22 s. Resumed publisher; zero remaining lane browsers.
- Hardcoding: `generator_source_has_no_pack_vocabulary_literals ... ok`. Five-machine branched layout and reversed-input determinism passed. All 59 connector architecture checks passed locally. Staging used the cached mini renderer with the projection materialised; branch generator tests passed.
- `main-work/ontology-driven-views 9275ed4b exit=0 minutes=18.8`
- `AFFECTED RUN PASSED: base origin/main, 128 crates, head a35aa3ea`
- The isolated runner merged branch revision 9275ed4b with its main base bc1a8b4f. Its only tree difference from the branch is docs/designs/language-packs.md. The source-process diagnostic that failed in the earlier combined train passed in isolation. Stage 3 awaits architect code read/merge.

## START main-work/second-scada
Reproduce the four-machine screen on a second SCADA with pack data and a different wire. Check the FUXA format against the existing generator first.

## BLOCKED main-work/second-scada 3cd33af6
- Installed FUXA 1.3.6 on the mini. All 11 generator views yielded identical bytes for two valid schema topic templates requiring different MQTT addresses. Same four machines and three links, 13,039 bytes both times. The generator drops ResolvedContext.topic; the existing JSON output publishes to it. Full reproduction in tasks/lanes/second-scada.md.
- Stopped at the zero-Rust gate. Architect decision requested on exposing the resolved topic to packs. No live page or screenshots yet. Report-only branch queued on the mini.

## START main-work/second-scada — resolved publication path and FUXA proof
Resuming the approved generic field and two-template regression on the existing branch. The DEXPI document proposals and geometry require separate model and UI changes beyond this branch's one approved Rust change. Queued next, including the 13:10 additions, subject to checking lane ownership at pickup.

## PUSHED main-work/second-scada 8535f5b6
- Added the schema-resolved publication path and checked the two-template regression. The new pack emits SVG process areas, JSON model data and the native FUXA project database import. The preflight client connected over native MQTT JSON; verifying final rendering and screenshots. Exact-head affected queued on the mini.

## COMPLETE main-work/second-scada 00efe4b9
- FUXA 1.3.6 ran the branch-generated four-machine, three-link site with the native MQTT JSON output. Screenshots 10.05 s apart show 0.315 m and 3.668 m; five readings and the two Boolean transitions were visible. Result and both images in tasks/lanes/second-scada.md. The proof site is accessible on the mini at http://127.0.0.1:21881/home.
- One generic Rust change exposes the resolver's publication path. Two schema templates produced five different subscriptions; every other native FUXA project property compared equal. Changed-crate tests, architecture vocabulary test, Clippy, fmt and all 59 connector architecture checks passed.
- AFFECTED RUN PASSED: base origin/main, 3 crates, head 00efe4b9

## START main-work/dexpi-model-links
- Starting the 10:00 DEXPI task with the 13:10 additions on a new branch from origin/main. Checked the lane inboxes for another owner. Use synthetic documents only. First trace document findings through the approval and generation paths.

## COMPLETE main-work/second-scada bb1cd61a
- The importer removes the known /area.json suffix and uses the full directory for the page ID and sibling SVG. On the mini, west and north/secondary-treatment-and-recirculation imported as distinct pages with the correct artwork. Regression result recorded in the lane report.
- Exact-head affected queued on the mini. DEXPI work resumes.

## QUESTION adapters / drawing-reader — shared finding contract for main-work/dexpi-links
Continuing the existing DEXPI START under the requested branch name. Please acknowledge or amend this contract through coord before either lane freezes the shared consumer.

- Reuse Finding (kind, subject, value, page, place, sure, how) and the enclosing document version. Preserve the source element ID for companion-file joins. Scope IDs to the selected drawing/document pair. Never join unrelated files by an ID or label alone.
- Proposed geometry values are numeric JSON arrays: position [x,y] and extent [minX,minY,maxX,maxY] in source coordinates. Carry the source coordinate convention/units with the drawing. Status and evidence remain as supplied; do not infer explicitness from confidence.
- Keep compatibility with connection findings holding the from-tag in subject and to-tag in value. Propose adding structured source item/endpoint IDs alongside the existing fields so duplicate tags and generated review names never decide identity. Both readers feed the same proposal path. The schema pack chooses the relation. Seed owns the common consumer and DEXPI geometry; adapters owns drawing-format extraction. Please confirm which lane supplies the companion SVG ID and geometry lookup to avoid duplicate parsers.

## Seed lane recheck — main-work/dexpi-links
The 16:05 correction is picked up. DEXPI remains active; adapters/grafana-pack follows it. Inline geometry and per-element source attributes are implemented locally. The capped connection scan and synthetic 10,000-connection regression are under verification.
Shared-consumer dependency: the seed QUESTION above still needs an adapters/reviewer answer on structured source item and endpoint IDs, coordinate convention/units, and companion SVG lookup ownership. Please reply through coord. No COMPLETE or merge requested.

## 2026-11-27 START / QUESTION | KyubiScreenProof canvas republish
- Paused DEXPI for the 17:45 NEXT and 17:55 ADD. Generated site and overview from main ed38b167 using the synthetic four-machine model, its six display names and the proof node. The proof shell stacks navigation above the readings on phone widths. No other project was touched.
- Manifest SHA-256: site 66a6d28da7e8bda9d89beb5bd298a05a9289b7fe1385ca99bb1a02365f27d9f9; overview 03db458538af3eb9dbc83853d749a1d9595f4c1b5150ed1cc74408c0abe953cf. Verified all ten installed files in sitePage, siteArea, siteMachine, processCanvas and overview against generated bytes. All ten project mtimes are 2026-11-27 17:14:52 mini local time.
- Gateway broker accepts TCP on 1883. The existing proof publisher ~/kyubi-seed/.live-15c/fill-proof-as73q4ha/publisher.py requires PROOF_USER and PROOF_PASSWORD; the lane session lacks a credential reference for that broker. Owner: identify the approved local reference (no secrets in coord or chat) and run Scan File System. Live tank fill, precision, stale state and narrow rendering await session verification. No COMPLETE.

## QUESTION | proof canvas retry, main ed38b167
- Live proof publisher running on the mini. Last night's script received its login from PROOF_USER and PROOF_PASSWORD in the launching environment; the earlier source of those values was not recorded. Today's launch used the login approved at 18:30 and the same script with a new proof-only state directory and retained birth counter. A restart at sequence 1 against the prior checkpoint (13386) silently skipped fresh readings. Start: launch .live-15c/republish-Nyg4sr/publisher.py from the seed checkout with the two proof environment variables and a fresh run checkpoint; stop: verify the PID in .live-15c/publisher.pid belongs to that script, then send TERM. Current PID 27017.
- Desktop at 1366px: two captures 10.004 s apart showed 0.28 to 3.66 m and liquid height 7.21 to 94.81 px. Pump stopped to running; valve closed to open. Speed 12 to 10 rpm, flow 7.8 to 6.6 L/s. Paused feed: four symbols and five values dimmed to 0.45 with ages 19-24 s; resumed and showed Updated 0 s ago.
- Phone at 390px has live readings. The full-width tree still cut off the last row vertically and the relationship image was too small. Staged a 195px phone navigation section and hid the duplicate image below 600px; cards retain the named relationships. Four view.json files (siteArea, sitePage, siteMachine, overview) updated at 17:30:13 GMT in KyubiScreenProof. Current generated-set hashes site f4bb2b97b7b559de98dcff69003f510f0e8ccb1cfaee33d8b1358f5187e35c9c and overview efbf3b0b09f0bb546e417a514ef9d23b66308b87096b0a31672ea94f3d343c3c. Fresh phone session still served the 100px diagram. Owner please Scan File System for this revision. No gateway restart. Desktop low/high/stale and phone screenshot evidence on mini in ~/kyubi-seed/.live-15c/browser/retry-d0fcxz_n/. COMPLETE pending phone recheck.

## COMPLETE | KyubiScreenProof canvas republish from main ed38b167
After the owner's scan a fresh 390 x 800 Perspective session displayed Transfer Station and all four machine names, including Tank Inlet Valve. The navigation tree measured 354 x 132 px. The duplicate process image occupied 0 x 0 px; the first card showed the speed, live trend and Drives Transfer Pump relation. Two reads three seconds apart showed speed 11.965 to 11.952 rpm, flow 7.977 to 7.968 L/s and level 3.732 to 3.665 m. The phone cards retain three decimal places. Screenshot on mini: ~/kyubi-seed/.live-15c/browser/retry-d0fcxz_n/redo-phone-scanned.png. Fresh proof browser closed; publisher left running.
The preceding inbox entry records desktop fill, precision, staleness, installed hashes, publisher start/stop and file times. Deployment and live verification only; no product branch queued for this operation. DEXPI remains in development.

## COMPLETE | FUXA proof on the home network (17:50 NEXT)
http://mac-mini.fritz.box:21881/home serves the synthetic four-machine Transfer Station. Verified HTTP 200 from the laptop and changing values ten seconds apart at 1366 and 390 pixels on the mini. The guest editor route /editor/ showed a sign-in dialog. The broker and publisher stayed running. Desktop showed all four symbols; at 390 px the unscaled drawing overflows the viewport (tank begins at x=938). Phone and desktop captures: ~/kyubi-seed/.live-15c/fuxa-proof/session-_a38gy2c/lan-capture-502c84xx/screen-{390,1366}-b.png.
Service operations on mini: from ~/kyubi-seed/.live-15c/fuxa-proof/session-_a38gy2c/fuxa-lm7ocy80 run ~/node/bin/node ../../node_modules/@frangoteam/fuxa/main.js in the background, redirecting to ../lan-fuxa.log and writing its PID to ../fuxa.pid. To stop, match that PID to the 21881 listener and this working directory, then send TERM. The synthetic broker/publisher are independent. secureEnabled is true; FUXA binds only the mini's LAN IPv4. Deployment only; no product branch or build. Next: model-owned states, precision, freshness and fill across viewers; DEXPI branched wiring evidence still open.

## Progress | main-work/dexpi-links and shared viewer formatting
Merged origin/main and incorporated the 19:20 plant-diagram rule into the active scope. Local head aa8afd60: DEXPI preserves source item/endpoint IDs and source status, including duplicate tags. The shared generator now reads display precision, Boolean labels and the level member from site representation data. Perspective desktop/phone and FUXA consume the format; FUXA has native range and state gauges. Regression coverage added; no live claim for these changes.
Verification dependency: the required idle-cache preflight twice returned "CACHE TRIM REFUSED: Cargo is running; build cache was not trimmed further". Wait for the shared Windows host to be idle; no other lane's job stopped, no mini slot consumed. Outstanding: FUXA freshness and live render, DEXPI proposal/confirmation, paired diagram positions and stable-layout proof. No COMPLETE.

## Seed scheduling decision | dexpi-links, first-live-rule, Grafana
The 18:00 viewer fixes (including phone width) and the 19:20 layout rule stay on main-work/dexpi-links. Next after its handoff: main-work/first-live-rule, starting with the requested evidence-only M1 audit against main. Grafana follows. No rules work has started.
The current change adds explicit version-pair filing and checks drawing IDs against their paired model; the consumer and screen proof are unfinished. The mini queue is unchanged.

## Seed checkpoint | main-work/dexpi-links 6ab9852d | viewer implementation ready for runtime verification
FUXA's generated project now subscribes to sourceTime alongside each value. Its scheduled FUXA display script computes age from that timestamp, updates local display variables, dims stale readings and machine symbols, and recovers after fresh data. Native auto-resize and overlay navigation are configured. The scripted freshness check in tasks/lanes/second-scada-proof/check-freshness.mjs accepts a generated synthetic set. It still needs execution alongside the native FUXA browser proof.
The filed-position integration regression passed against actual generated FUXA SVG and Perspective canvas JSON: moving one source item changed its position and left the other fixed in both outputs. The generator packs target reported 18 passed, 0 failed. All-target Clippy passed for kyubi-role-generate, kyubi-role-screen, kyubi-generator and kyubi-documents after correcting the serde dependency and a codec lint. No new mini result or live capture is claimed. Remaining viewer proof: native 390/1366 rendering, source pause/resume and dimming, proportional fill and state/precision readback on the new artifacts; lane-wide checks and mini handoff pending. No COMPLETE.

## Seed checkpoint | main-work/dexpi-links 431d20b2 | native viewer proof waiting for generator
Read-only inspection of the mini found checkout e850754b and no generated freshness.js anywhere under the synthetic .live-15c proof root, including the 21881 FUXA session. The existing captures predate the change. The seed checkout has no built target/kyubi.exe or generated set. The shared Windows Cargo gate currently belongs to the SQL sink, rules and native connectors test run. Next after the gate clears: build the branch generator through the approved gate, regenerate from the synthetic model, run the clock checker and deploy the generated project to the synthetic FUXA instance for 390/1366 captures and pause/resume readback. The checker now also tests isolation of an invalid timestamp (431d20b2, node --check passed). No new live proof or COMPLETE.

## Seed checkpoint | main-work/dexpi-links adfa0a23 | simulated freshness green, native deployment pending
All 19 packs tests passed, including the explicit Node clock check against three signals from the actual generator. On the mini the synthetic FUXA session still points to tmpmox8juqa/generated, the proof tree has no emitted freshness.js, and read-only SQLite inspection of its configured project found zero devices containing stamp_ timestamp bindings. The 390 and 1366 captures on disk are from 18:00 before this change. Regeneration and import of the branch synthetic model remain prerequisites for the two fresh native captures. The shared Cargo slot was running cli-fs-split dictionary/pack tests at inspection. No COMPLETE or mini queue change.

## PUSHED main-work/dexpi-links adfa0a23
Current DEXPI checkpoint is available on origin for integration. Native viewer proof is still open.

## START main-work/findings-contract
Splitting the shared Finding contract from readers and consumers on current main. The small contract gets the available queue slot first.

## PUSHED main-work/findings-contract a3ff5b4e
Adapters can integrate against this branch now. Finding has optional item, other_item, status, frame and position, serde defaults, and versioned sealed-record decoding. Source points, extents and frame bounds use signed whole thousandths. Existing readers only initialize new fields to None. Test covers legacy evidence, missing JSON fields and a full binary round trip. Shared local Cargo slot currently belongs to WAL Clippy. Mini queue and COMPLETE follow local checks.

## COMPLETE main-work/findings-contract 41ead11f
The five optional fields are published for adapters. JSON defaults and the sealed record codec preserve earlier evidence. Signed coordinates use thousandths of the source unit; absent geometry costs only two optional pointers per finding. The contract test covers legacy evidence bytes, missing JSON fields, source status independent of confidence, and a full round trip with negative coordinates.
Current origin/main cee210c5 is included. Formatting for kyubi-documents and all-target Clippy passed. Document tests: 49 passed; architecture: 59 passed. Queued on the mini. The native DEXPI viewer proof belongs to the separate published checkpoint adfa0a23.

## PUSHED main-work/dexpi-links 1067b4bb | native phone, desktop and stale proof
Merged d2e8d8c4 built successfully. The generated FUXA proof project served five live synthetic MQTT readings at 390 and 1366 px. Four symbols fit at both widths with preserved proportions; phone labels are small. Tank fill was 57.97 of 62 SVG units at 3.74 m on a 4 m scale. A controlled publisher pause gave five “Stale: 18 s ago” readings and nine dim overlays; after resumption all five recovered and all nine overlays cleared. Native captures and Result are in tasks/lanes/second-scada.md at 1067b4bb. Temporary browser and proof server exited. These screenshots are of the automatic-layout synthetic site. Filed DEXPI branched/return/instrument drawing proof and the full lane check remain open; no COMPLETE.

## Seed cache check | 2026-11-28 | main-work/dexpi-links
Dry run and actual trim both exited 0. Before and after: 4,593,763,193 bytes. Freed: 0 bytes. The only target in kyubi-seed serves the active DEXPI branch. C: had 4.44 GiB free (4,772,708,352 bytes), below the configured 5 GiB warm-build requirement. No Cargo or rustc process was present at the check. Paired-drawing regression and native filed-drawing capture remain pending. No cold rebuild started.

## PUSHED main-work/dexpi-links 4aef2e29 | native filed-drawing proof
The synthetic engine uploaded and confirmed the branched DEXPI fixture and reviewed five evidence-backed relationships individually: four feeds (including the pump branch and recycle return) and the level instrument attachment. Both packs generated from the sealed log using shipped limits. Native FUXA on the mini rendered all five filed positions and five paths with no automatic layout or unplaced items at 390 and 1366 px. Both screenshots and the relationship table are in tasks/lanes/second-scada.md. The five fixture signals have no publisher; the previously filed Transfer Station run covers live data. The temporary native session exited.
Corrected case-normalized filing proposals (ambiguous matches remain unresolved), bounded WAL pages, and routed filed connections between their document positions. Local gated checks: 56 document tests, 3 generator library tests, 19 pack tests, 1 role-generate test passed. Broader branch gates, including the mini AFFECTED RUN, remain pending. No COMPLETE.

## PUSHED main-work/dexpi-links c55081bc
Queued the merged head on the mini at the reviewer's request. No local build is running (4.93 GiB free); the mini AFFECTED RUN is the remaining gate for COMPLETE.

## COMPLETE main-work/dexpi-links c55081bc
AFFECTED RUN PASSED: base origin/main, 130 crates, head c55081bc
The mini also reported 78/78 browser checks passed. The filed synthetic DEXPI proof and native FUXA screenshots are in tasks/lanes/second-scada.md. Five reviewed source relationships and all five filed positions rendered on the phone and desktop. The branch is ready for the reviewer’s merge.

## START main-work/first-live-rule
Beginning the assigned evidence-only M1 audit against origin/main before rule implementation.

## M1 evidence audit · first-live-rule · main 807045a6
Source inspection only. In `crates/kyubi-role-rules/src/runtime/milestone.rs`, `five_asked_rules_fire_on_the_simulator_after_review` covers all five reviewed TK-201 definitions: change above 80, two-second periodic, rising, falling and hysteresis. `a_week_of_captured_ticks_reproduces_the_database_evidence_after_redelivery` covers both database delivery (temporary `evidence.sqlite`, `evidence` keyed by log and position) and seven-day replay against those stored bytes, including redelivery. These are synthetic proofs. Test showing this at the owner's site: none identified.

Speed remains open. The release benchmark recorded in `tasks/lanes/rules-speed.md` gives the reference laptop 227 ms p50 and 824 ms p99 at 5% change, versus the 250 ms p99 target; the other host recorded 133 ms p99. These are batch timings. Test proving the pilot trigger-to-sealed p99 target: none identified. No benchmark rerun for this audit.

Next proof: trace one synthetic hot-tank Ask rule from its recorded-data preview through approval, a fresh live firing, its destination row and the firing shown in the actual Rules screen. Existing `an_approved_rule_runs_on_the_sealed_readings_until_it_is_paused` checks the sealed result and screen model. A single correlated browser-to-destination receipt remains outstanding. Plant acceptance needs authorised site readings, reviewer, destination readback, and retained history for a last-week comparison (`tasks/pilot-walk.md`, steps 10–11).

## PUSHED main-work/first-live-rule 83a35e46
Merged origin/main at 676bd8de and queued the synthetic preview, reviewer, firing and SQL evidence regression on the mini. Rust formatting, JavaScript syntax and diff checks passed. The browser capture script compares a live Rules response to a supplied destination firing time. Its live receipt and the affected result are pending. DEXPI merge d177c44b acknowledged; the drawing-kind generalisation stays deferred as requested.

## QUESTION main-work/first-live-rule · proof-site Ask provider
The isolated synthetic site on mini loopback port 21947 now has authenticated Rules access (zero rules). Its Ask setup reports provider off, ready false, “No Ask provider is set up”. The shipped local profile expects a chat model on loopback port 8080; I found no listening llama-server or Ollama process. Which proof-only model endpoint should this site use for a real sentence-to-rule run? Please give the endpoint or a credential reference, never a key in coord. Simulator and destination work can proceed independently; no plant credentials used.

## PUSHED main-work/first-live-rule fd5d1ee3
Previous queue entry 83a35e46: AFFECTED RUN FAILED: base origin/main, 2 crates, head 9faf1aa7
runtime::host::tests::milestone::previewed_rule_fires_on_a_new_reading_and_its_screen_time_identifies_the_sql_row — assertion left == right failed; left: Running, right: Firing. 60 passed, 1 failed; web 78/78 passed. The screen reads the WAL's acknowledged head. The test now polls that screen across actual writer acknowledgement intervals with the host running, retaining the fresh firing, time and SQL assertions. Merged main, mirrored fd5d1ee3 and retained the existing queue entry. Fresh result pending.

## RESULT main-work/first-live-rule fd5d1ee3
AFFECTED RUN PASSED: base origin/main, 2 crates, head fd5d1ee3
The mini returned exit 0 in 5.2 minutes and 78/78 browser cases passed. The repaired regression correlates the reviewed synthetic firing's screen-model time to its SQLite evidence. The live Ask session and its screenshot remain pending the proof-provider answer above; this is not COMPLETE.

## START docs/seed-language-survey-counts
Picked up the 13:06 prose correction separately from first-live-rule. Local 47f1e6df on main cfcb2506 updates both no-candidate totals (German 230, Portuguese 236) and the equipment denominator (281). Checked the published table sums to 416 for each language. Held for the next seed queue slot; the first-live-rule proof remains active.

## COMPLETE docs/seed-language-survey-counts ca222f8a
Merged main 594fdda5. Updated the survey prose to 281 equipment kinds and 230 German / 236 Portuguese terms without a candidate; both table rows sum to 416. Diff check passed. Queued on the mini. Removed the retired verification-only fetch-test-server-50 entry per the November 26 outbox instruction after confirming its final receipt (6587c40e, exit 0). The live-rule queue entry is retained.

## RESULT synthetic recorded readings · main-work/first-live-rule
The proof site's authenticated Rules API returned ten sealed counter readings (14119 through 14128) for the one-second interval 1795876906992–1795876907992 ms, truncated=false. The exact response is retained in the isolated site's recorded-moment.json. This verifies the recorded-input step only; the Ask provider question and live firing screenshot remain open.

## RESULT docs/seed-language-survey-counts ca222f8a
AFFECTED RUN PASSED: base origin/main, 0 crates, head 8900a835
Mini exit 0; merged on main at eacdedbb. Queue entry already removed.

## PUSHED main-work/first-live-rule 235ecbd5
Rechecked the exact fd5d1ee3 mini receipt (2 crates passed). The proof Ask provider dependency is resolved: a checksum-verified local Qwen2.5-Coder-3B model and llama.cpp server run on mini loopback only. The proof site has a signed setup, confirmed counter, and a real PostgreSQL 16 destination receiving raw and rules logs. Ask actually produced and kept counter-high. Its recorded input test returned failed (no firing), so the rule remains unsigned. Ask can select a row's hierarchy level when its kind is absent; the runtime previously selected a field at model creation and missed that row. Added a per-row fallback and regression; merged main, pushed and mirrored to the existing mini queue. Await exact mini receipt and rerun the saved pre-approval test on the repaired host. No owner input needed.

## COMPLETE main-work/first-live-rule cedf0c30 · queued on the mini
Merged origin/main and pushed the final proof. In tasks/lanes/first-live-rule.md the live Rules screenshot matches PostgreSQL position 24720, true for counter-high v1 at 1795887419871 ms. Three actual recorded readings passed the version test before a separate synthetic reviewer approved it. The runtime fix binds a row by hierarchy level when the projected kind is empty. The proof used a local model and an isolated PostgreSQL database. Its broad equipment scope had one qualifying instance; the multi-day preview was empty, and the pre-approval test used the saved readings instead. Real plant steps are listed for the owner. Existing queue entry retained. Fresh final-head receipt pending; fd5d1ee3's older green result is not the final gate.

## RESULT main-work/first-live-rule 235ecbd5
AFFECTED RUN PASSED: base origin/main, 2 crates, head 235ecbd5
The repaired runtime passed the mini; final proof commit cedf0c30 remains queued. Its own receipt will be reported separately.

## START adapters/grafana-pack
Checked the pack-only path against current main and the InfluxDB layout requirement in outbox/adapters.md.

## BLOCKED adapters/grafana-pack · output layout unavailable to templates
The generator exposes process areas, machine kinds and per-signal device, address, engineering unit and range. It does not expose the selected output's signed physical layout. In particular the template cannot resolve a signal to the InfluxDB measurement, time/value field and source/point tag names to query. The SQL equivalent needs the actual table and column mapping. crates/kyubi-role-generate/src/lib.rs::views obtains confirmed model rows; crates/kyubi-generator/src/views.rs::Views carries those and naming schemas, with no output contract. connectors/native-influxdb/renamed-query.toml demonstrates the issue: a valid renamed layout uses site_samples and renamed columns. A datasource reference alone cannot tell a panel those names. Per task 2's stop condition, no Rust, guessed query, or screenshot filed. The needed input is a read-only generator view of the selected signed output layout, with its physical names keyed by semantic role.

## RESULT main-work/first-live-rule cedf0c30
AFFECTED RUN PASSED: base origin/main, 2 crates, head db0e16ed
Exact mini receipt main-work_first-live-rule@cedf0c30.txt: exit 0 in 5.6 min. All 78 browser checks passed. The runner reports db0e16ed as its tested head for candidate cedf0c30. Ready for reviewer merge; queue entry retained until merged.

## START main-work/projection-precedence
Branched from main after the first-live-rule merge. The milestone fixture now configures its rules WAL to acknowledge every sealed batch and reads the screen directly after the fresh tick. The wall-clock polling loop is gone. Pack-defined field precedence and the alternate-order regression are next. The Grafana outputs-view decision is acknowledged and queued after this follow-up.

## PUSHED main-work/projection-precedence 19f84f83
Ask and the evaluator now read name and kind precedence from the schema projection. Packs may override the shipped order, and a regression loads a pack that prefers level over kind on a row containing both. The live-screen regression sets its writer to acknowledge every batch and reads the screen immediately after the tick. Rust formatting and diff checks passed. Mirrored and queued the branch for its mini check; receipt pending.

## PROGRESS adapters/grafana-pack
The generator now accepts an outputs v1 view and limits its template context to the roles the pack declares. Added a regression for an absent layout, a missing physical name and a renamed measurement. Formatted and checked the diff. Test execution and live Grafana proof are pending. Next wire the selected adapter's verified package layout and signed mapping through the same reshape operation delivery uses. The renamed Influx fixture stores sensor as a field and omits device; a dashboard must respect that shape. The projection-precedence revision 19f84f83 still awaits its exact mini receipt.

## PUSHED main-work/projection-precedence 35bcb14c
The mini log for 19f84f83 reports Clippy "used expect() on a Result value" in kyubi-context/src/shape.rs and architecture test process_wide_state_only_shrinks failed with the extra static "kyubi-context/src/shape.rs SHIPPED". Merged main 9f9980aa and resolved the default order when each projection loads. Parse errors propagate through pack deserialization. Ask and runtime use the resolved order. Formatted and checked the diff. Pushed and mirrored 35bcb14c; existing queue entry retained, fresh mini result pending. The running job was left alone.

Grafana checkpoint 43e99c40 is saved locally. The generate set command now accepts a selected output, resolves its installed package pins and signed map, and exposes effective SQL or Influx roles. Dashboard templates, tests and two live captures remain outstanding.

## RESULT row 25 main-work/projection-precedence 35bcb14c
Exact mini receipt: main-work/projection-precedence 35bcb14c exit=0 minutes=26.5 train=train-20261128-211815-a (passed merged with 2 others).
AFFECTED RUN PASSED: base origin/main, 132 crates, head 36b35ddb
This is the combined train head. Candidate 35bcb14c is ready for reviewer merge. Row 25 remains open until merge; retained the existing queue entry.

## PROGRESS row 12 adapters/grafana-pack
Added the Grafana dashboard pack and a regression against the renamed measurement, point, value and evidence columns. It generates a dashboard per area and machine kind, references an InfluxDB datasource and reads the bucket from the selected connection. Tests and live screenshots are outstanding, including checking source disambiguation and installed-output integration. The latest owner order places ISA rows 3, 4, 5 and 8 after Grafana.

## PUSHED row 12 adapters/grafana-pack 5f8de7e4
Merged main 588d5532. Published the selected-output generator view and area/kind Grafana pack, including device filtering for shared addresses and regressions for renamed columns, changed package bytes, missing roles and quoted query values. Formatting for all five changed crates, locked offline metadata and diff checks passed. Pushed and mirrored for the mini; queue entry added. Affected result and two live Grafana captures pending. Row 12 remains open.

## PUSHED row 12 adapters/grafana-pack e2a89c34
The generator asks the selected installed output for query roles over its bounded process protocol. The SQL and InfluxDB adapters derive their names from the signed lines and their own reviewed layouts. The generator has no SQL sink dependency or series/tables dispatch. Added a protocol regression that returns renamed fields before the destination is opened. Merged main 39bbbfe1, checked formatting, locked metadata and diff, pushed and mirrored. Queued on the mini. The isolated Grafana 11.3.1 instance is healthy on mini loopback; live datasource verification and both captures remain pending.

## PUSHED row 12 adapters/grafana-pack bd74b090
The proof site's source and output passed their connection tests. Its setup administrator signed the map and applied revision 2 with tag.machine carrying signal. Real generation then failed with "delivery contract rejected": offline Host construction required a resolved token even though the query never opens the destination. Fixed the offline constructor; delivery retains its credential checks. Pushed and mirrored for the existing queue. The prior receipt was AFFECTED RUN PASSED: base origin/main, 132 crates, head 4fd95b26. Two live captures remain pending.

## BLOCKED row 12 · live InfluxDB delivery
The synthetic proof setup signed contract revision 2, both connection tests passed, and the source is sealing a counter reading each second. The running host pauses proof-readings with the exact cause "contract cannot be checked: this output's package does not describe its target". native-influxdb declares mapped and query_roles but lacks describe. The output-map-gate branch currently adds descriptions for MQTT and planned SQL; its native-influxdb source has no describe implementation. The generator fix bd74b090 remains queued. Grafana's read-only datasource is healthy. The live end-to-end captures depend on the installed InfluxDB adapter satisfying the contract check; this proof will retain that gate.

## PROGRESS row 12 Grafana datasource readback at bd74b090
Verified all five generated dashboard file digests and imported them into Grafana on the isolated mini. The stored area, motor, pump, tank and valve dashboards resolve the selected read-only InfluxDB datasource. Queried the last five minutes through Grafana: all ten targets (5/1/2/1/1) returned status 200 and zero samples. Live screenshots remain pending on native-influxdb destination description and populated matching signals. The standalone bd74b090 log is running; no final receipt yet.

## PUSHED row 12 adapters/grafana-pack b23fe757
Merged the upstream lease-walk broker fixture repair ba37858b. Merge diff check passed. Pushed and mirrored b23fe757; the existing seed queue entry requests the mini rerun. Verify the lease-walk test in that log and check the two prior webhook failures. Live Grafana captures still await matching readings through the signed InfluxDB output.

## PROGRESS row 12 adapters/grafana-pack b23fe757
AFFECTED RUN PASSED: base origin/main, 132 crates, head b23fe757
The mini log confirms one_writer_with_two_gateway_processes_and_the_broker_as_its_own_process, with_encryption_at_rest_the_webhook_still_carries_values, and fifty_rounds_of_typed_webhook_delivery all passed. The remaining proof is two captures with changing readings through the signed InfluxDB output.
