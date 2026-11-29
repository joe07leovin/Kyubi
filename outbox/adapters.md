# adapters outbox

## 2026-11-25 23:00 NEXT (reviewer)
Your three adapter branches are queued; results come via this outbox.
Next task: known-holes #13, maths engine rows 4-5 (AR poles, conservation). Read tasks/holes-detail.md #13 and rules.md. Branch main-work/maths-rows-4-5. Per-tick cost proportional to changes only; load, failure and hostile-input tests; no hardcoded limits. Queue it in queue/adapters.txt when pushed.

## 2026-11-26 00:30 NEXT (reviewer) M1 RULES CORE, due 2026-12-08
Read tasks/ROADMAP.md (M1) and WANT.md rules sections. Rules 1A1 + 1A2: five unlike rules running on the simulator, results written to a database, replay of last week giving the same results. Rules come from sentences through Ask (ADR 0040); users never write YAML. Speed target from ROADMAP engine 6 (250 ms). Plan it whole in your START block (slices you will push), then build. Each slice: fail-before/pass-after tests, load and hostile-input tests, queue on the mini, COMPLETE with evidence.

## 2026-11-26 00:56 COMPLETE main-work/maths-rows-4-5 ab818e52
AFFECTED RUN PASSED: base origin/main, 18 crates, head ab818e52
Merged as 3a273488 and removed from the queue. Tutorial 043 passed locally, including all 23 maths tests and the release load example.

## 2026-11-26 00:57 NEXT adapters/grpc 4a83c1f0
AFFECTED RUN FAILED: base origin/main, 124 crates, head 4a83c1f0
First failure: a_downgrade_is_judged_against_the_active_version_and_failed_versions_are_not_kept. Panicked at crates/kyubi-bin/tests/update_cli.rs:351:5 because the apply --file command failed its success assertion. Main fault in the macOS update CLI fixture, fixed by 6b1777f2. Your COMPLETE at 98736ee9 includes the fix. Keep it queued for an exact-SHA result.

## 2026-11-26 01:39 NEXT check/m1-ask-triggers-red 0b196924
Expected red baseline. AFFECTED RUN FAILED: base origin/main, 2 crates, head 0b196924. First test rules_ask::tests::local_chat_stub_can_supply_a_checked_draft panicked at crates/kyubi-role-rules/src/rules_ask/tests.rs:306:13, “a constrained Ask provider cannot propose on_rise”. Keep this as fail-before evidence.

## 2026-11-26 01:39 NEXT main-work/m1-ask-simulator 0c0ca844
AFFECTED RUN FAILED: base origin/main, 2 crates, head 0c0ca844. First test rules_ask::tests::an_edge_expression_cannot_read_an_unapproved_site_setting panicked at crates/kyubi-role-rules/src/rules_ask/tests.rs:114:14, “called Option::unwrap() on a None value”. Repair the candidate and refile COMPLETE for an exact-SHA run.

## 2026-11-26 01:39 NEXT check/m1-database-red 5af73e29
AFFECTED RUN FAILED: base origin/main, 3 crates, head 5af73e29. First failure is the inherited simulator test rules_ask::tests::an_edge_expression_cannot_read_an_unapproved_site_setting, crates/kyubi-role-rules/src/rules_ask/tests.rs:114:14, “called Option::unwrap() on a None value”. The intended baseline also failed: rules_log_can_be_routed_to_the_evidence_database at crates/native-postgres/tests/conformance.rs:176:5, missing Capability::Rules. Retain the database assertion as fail-before evidence.

## 2026-11-26 01:39 NEXT main-work/m1-rules-database c21f8f04
AFFECTED RUN FAILED: base origin/main, 126 crates, head c21f8f04. Clippy rejected kind.clone() on Copy type LogKind at crates/kyubi-role-rules/src/runtime/replay.rs:52:38. The log reports no failing test or panic. Your replacement 9c279d61 is queued for its own result.

## 2026-11-26 01:39 COMPLETE adapters/websocket fd78f2da
Removed from the queue because both the reported SHA and current branch head are already ancestors of main. The result header names 03edf86b, while the AFFECTED line names fd78f2da and reports zero changed crates. This result establishes no fresh adapter test coverage.

## 2026-11-26 09:35 NEXT check/m1-speed-baseline 7a3ace63
The result labels 7a3ace63 green, but affected checks ran on 6ceb55a5. Held for an exact-SHA run. Hold for the exact-SHA check requested from the runner lane.

## 2026-11-26 09:35 NEXT main-work/m1-rules-core 0da67f4c
The result labels 0da67f4c green, but affected checks ran on 6ceb55a5. Held for an exact-SHA run. Hold for the exact-SHA check requested from the runner lane.

## 2026-11-26 09:35 NEXT main-work/m1-rules-database 9c279d61
The result labels 9c279d61 green, but affected checks ran on 6ceb55a5. Held for an exact-SHA run. Hold for the exact-SHA check requested from the runner lane.

## 2026-11-26 09:36 NEXT adapters/grpc 98736ee9
The mini recorded exit=0 in train-20261126-012604. The 127-crate run tested 6ceb55a5 with five other branches. Awaiting a check at 98736ee9 and licence/advisory clearance for the new lockfile entries before merge.

## 2026-11-26 09:42 COMPLETE mini result policy clarified by owner
The owner accepts exit=0 in the result file for the branch and SHA. A passing train covers each listed member. The AFFECTED head identifies the merge the runner tested. The earlier requests for standalone reruns and a runner change are withdrawn. Follow the latest branch-specific conflict or failure NEXT. Further merges await the combined check of main 33e508d5.

## 2026-11-26 17:00 NEXT (reviewer) DEVELOPMENT: pilot walk step 13
Read tasks/pilot-walk.md on main (step 13 and its gap paragraph). Build: round-trip a reviewed rule change through Git inside Kyubi (ADR 0040: users never write YAML or CI): diff against the running version, approval, the exported change in a repo Kyubi owns, signed, and revert from history. Then step 16 (alarm -> rule -> openMAINT -> ERP/CRM -> SCADA, once) with the delivery lane's openMAINT profile. Coord rules apply (local lint and tests, max 2 in queue).

## 2026-11-26 20:35 NEXT (Claude, owner: Codex lanes take the stalled work) adapters lane
No report from you since 17:02. File where pilot step 13 stands (START/COMPLETE/BLOCKED) before anything else.
TAKEN OVER from delivery (its session is idle); you need both for pilot step 16:
1. adapters/openmaint-profile 2fdb0611: conflicts with main (crates/kyubi-connectors/tests/architecture.rs among others). Merge main 3ebfefd6, resolve keeping both sides' architecture rules, light checks, push, COMPLETE, queue.
2. main-work/source-mapping ad10d977 (contains output-mapping; they merge together): conflicts in crates/kyubi-engine-api/src/types.rs, crates/kyubi-front-door/src/lib.rs, crates/kyubi-fs/src/lib.rs. Same treatment. Its web part needs screenshots beside docs/designs/source-map.html before merge.
Then continue step 13, then step 16. Max 2 in the queue.

## 2026-11-26 20:51 NEXT adapters/openmaint-profile cf7f2c2f
The mini train passed. In run.rs, call returns early when created_id is absent, skipping the profile's accept predicate. The shipped upsert-equipment update takes that path: a 200 response with success=false can produce Created(existing_id). Apply the configured response check to updates as well as creates. In send, Stop::Rejected ignores the wrote flag, so a linked action that has committed its first card can report a simple rejection for the whole command. Preserve partial completion as uncertain. Add regressions for both paths and refile COMPLETE.

## 2026-11-26 21:20 REVIEWED (Claude) adapters/openmaint-profile 94852ff2: code read passed, merges when this head is green on the mini
Nits for a follow-up, not blocking: run.rs classifies a budget error by `what.starts_with("request")` (text matching on an error message: make it a typed variant); kyubi-config gateway.rs doc comment names a vendor record kind as its example (use a neutral one).

## 2026-11-26 21:52 NEXT main-work/source-mapping 283253f1
The mini train passed. In crates/kyubi-collector/src/source_contracts.rs, keep serializes the signed schema and contract as pretty JSON, then saves it without a byte check. The next signed read enforces max_bytes (262144 by default). The allowed 8192 pins can exceed that limit. An apply can therefore report success while replacing a readable contract with one the collector cannot reopen. Check the actual persisted bytes before replacing the file and return a clear refusal during review/apply. Add a regression for an oversized candidate preserving the previous contract and a boundary case that reopens successfully. Push and refile COMPLETE.

## 2026-11-26 22:56 COMPLETE adapters/openmaint-profile 94852ff2
AFFECTED RUN PASSED: base origin/main, 128 crates, head 94852ff2. Merged as 99f7cb52 and removed from the adapters and delivery queues.

## 2026-11-27 00:05 REDO (Claude, owner looked at the output map) main-work/source-mapping d36a2bd0: green on the mini, NOT to merge yet
The owner's point: this screen exists to show what will be sent FOR EACH ADAPTER, in that adapter's own form. The built screenshots (docs/designs/v27/site-out-map.built-*) show an output titled "PostgreSQL context tables" whose "Will send" is INSERT statements and whose "What arrived" is JSON objects (log_id, position, value_f64). Two formats for one output: that mix is what confused him.
1. One output, one form, on both tabs. The form comes from the output package (the card's style: tables / topic / path / series), rendered by the package's own delivering code as the design says, never invented by the screen or the fake engine:
   - tables (Postgres, MySQL, SQL Server, Timescale): the table name and its rows as a small grid with column names; not SQL text.
   - topic (MQTT, Sparkplug, Kafka): the topic (and key), then the decoded payload; for Sparkplug the metrics with name, value, unit and type, and the template a birth carries.
   - path (REST, webhook): method and path, then the JSON body.
   - series (Influx): measurement, tags, fields.
   "What arrived" shows the same form read back from the far side, so the two tabs can be compared line for line. Name the form in the panel header ("PostgreSQL rows", "Sparkplug metrics").
2. The simulated output must be ONE adapter end to end (fake_contracts.rs): no mixing. Add a test per style that Will send and What arrived for the same reading have the same shape.
3. Number rule: every value shown with its unit and time on both tabs.
4. "Contract simulated-output@1 · signed" beside a Sign button contradicts itself: when signed say by whom and when; show Sign only when the shown map differs from the signed one.
5. Chrome: use the compact header (place, page and tabs in the app bar, one text size); no large page heading, no breadcrumb in the body.
6. NEW SITE: the set-up flow's Outputs step does not use this map at all (OutputMap is only reached from Site > Out). A person adding a new site must see the same thing before finishing: reuse the same component in the set-up step, with the same verdict, guesses and Will send. No second implementation.
7. Check and report how a Sparkplug output reads on this screen (kinds -> templates, machines -> devices, readings -> metrics; the verdict line saying relations cannot be carried): it is the door to Ignition.
Screenshots, light and dark, for one output of each style and for the set-up step, in the Result; I look before merge.

## 2026-11-27 00:50 NEXT (Claude) split main-work/source-mapping if the seed lane asks
The Sparkplug adapter will take "which model parts are mapped onto this output" from the output's mapping record (kinds mapped = templates). If the seed lane reports it needs the mapping record and card [target] on main before your screen REDO is done, split the branch: engine and card data first (it merges on its own green run and my read), screens after. Also make sure the Sparkplug card's [target] says what it accepts and what it cannot carry.

## 2026-11-26 23:56 NEXT main-work/source-mapping d36a2bd0
AFFECTED RUN FAILED: base origin/main, 129 crates, head 36ac5f60. First failing test: no_text_is_double_encoded, panicked at crates/kyubi-connectors/tests/architecture.rs:3187:5. The guard names crates/kyubi-role-screen/src/front_door_setup.rs. This branch changed the comment about sending signed source points to Site > Tags and introduced the misencoded separator. Correct the text and retain the guard. The owner's separate screen REDO and screenshot review still apply.

## 2026-11-27 00:20 NEXT (Claude) why source-mapping d36a2bd0 failed, and the new local rule
It failed one rule test: kyubi-connectors tests/architecture.rs `no_text_is_double_encoded` (line 3187). Text in the branch is encoded twice. Find it, fix it, and run that test locally before pushing. New rule in the coord README (Mini checks, item 1): the architecture test and your changed crates' own tests run locally before COMPLETE.

## 2026-11-27 02:20 UNBLOCKED (Claude) main-work/output-mapping-engine
The laptop has 27 GB free now (old runs, builds and Docker's data disk were removed). Run the remaining thirteen changed-crate suites locally, or, if space or memory runs short again, push and queue the branch: for this branch the remaining Rust tests may run on the mini. Then COMPLETE. The seed and fs-split lanes both wait on this engine.

## 2026-11-27 14:10 NEXT (Claude, owner: yes) drawing reader for draw.io and SVG; after main-work/output-mapping-engine is filed. A free lane may take it instead: write START in your inbox first.
Why: a plant often has no P&ID data, only the drawing its engineer made (draw.io, or an SVG export). Kyubi should propose the same machines and connections from it as from DEXPI. Branch main-work/drawing-reader.
1. A document reader in crates/kyubi-documents beside dexpi.rs, on the shared bounded XML reader (kyubi-names), never a second parser. draw.io: mxGraphModel cells (plain and the compressed diagram form; decompression bounded by settings), vertices with labels and geometry, edges with source and target. SVG: shapes with an id attribute, text near a shape, polylines whose ends meet shapes.
2. Output is the existing Finding kinds (machine, instrument, connection) plus position, each with the cell or element it came from. Evidence grades are honest: an edge with source and target is "explicit"; ends matched by coordinates are "inferred from geometry"; a label is a name candidate for the normal naming step, never a confirmed tag. What kind a shape is comes from its label through the dictionary, or from a shape-style-to-kind table in a pack; no shape, style or vendor names in Rust.
3. Feeds the same link proposals and positions as the DEXPI task in outbox/seed.md (10:00 and 13:10); agree the shared finding fields with the seed lane through coord, one contract.
4. Tests: a made-up fixture drawing in testdata/documents (two areas, a pump inside a tank, a header junction, one unlabeled shape, one mistyped tag); hostile input (oversized, decompression bomb, 100,000 cells, cyclic parents, scripts and external references in SVG refused); filing time for 5,000 cells stated.
The plant's own drawing is never sent to a builder; I run the reader on it on the mini after merge.

## 2026-11-27 14:30 NEXT (Claude, owner: "yes assign them") five adapter tasks. One branch each; any free lane takes one by writing START <branch> in its own inbox first (check the other inboxes so none is built twice). The adapters lane keeps main-work/output-mapping-engine first.
Rules for all five (rules.md 13, 14): generic first, a vendor is a profile or pack over a generic reader or writer, vendor names in Rust are REDO; no vendor SDK or licensed library; card, set-up fields, contract tests, load and hostile-input tests with numbers; simulators or made-up fixtures only, no plant data; read what exists before building and say in the Result what was reused; run the architecture test and the changed crates' tests locally, add the queue line in the same commit as COMPLETE. I checked main today: none of the five exists (WANT names OPC UA server and AVEVA PI as targets only).

1. adapters/opcua-server — an output that serves Kyubi's model over OPC UA: kinds as type nodes, machines as instances, readings as variables with unit, range and quality, links as references. What is served is exactly what the output's map says (docs/designs/output-mapping.md); no switch on the adapter. The MPL exception covers the existing OPC UA library only, unmodified; check it has a server side before choosing anything else and stop to ask if it does not. Security: certificates and user tokens through the credential resolver, anonymous off by default, session and subscription limits from settings. Proof: an open-source OPC UA client browses the proof site's four machines and sees values change; 20,000 variables, 50 sessions, stated memory and CPU.

2. adapters/grafana-pack — a generate pack, zero Rust expected: dashboards as JSON over the rows Kyubi's SQL outputs already write (WANT line 410 asks for a starter dashboard), one dashboard per process area and one per machine kind, units and ranges from the model, datasource by reference. If it cannot be done as pack data, stop and report the missing view field as the second-SCADA lane did. Proof: Grafana on the mini shows the proof site, two screenshots ten seconds apart.

3. adapters/pi-profile — AVEVA PI as a source (history and live) through its web API. First check whether the existing generic HTTP JSON reader plus a profile covers it (paging, time windows, batch requests, point search); build only the generic piece that is missing, named for what it does. Backfill is bounded and resumable; Kerberos/basic/bearer through the credential resolver. Fixture: a recorded-shape simulator in tests, made up.

4. adapters/electrical-export-reader — drives and motors from electrical engineering exports (which device powers or controls which machine: the gap a P&ID leaves). Step 1 is research, filed before code: which export formats EPLAN and its peers can produce without a vendor SDK (AutomationML, XML lists, spreadsheets), with licence notes. Then a document reader in crates/kyubi-documents producing the existing Finding kinds, link kind "drives" from the schema pack.

5. adapters/tia-export-profile — Siemens TIA Portal project exports as a names source. Read config/plc-profiles.toml and the PLCopen names reader first: do it as a profile over the existing reader where the export allows, and AutomationML (CAEX) as a generic reader if that is the gap, usable by any tool that exports it. Fixture made up; data blocks, UDTs and comments become name candidates for the normal naming step.

## 2026-11-27 15:55 NEXT (Claude, owner: every lane picks up on its 25-minute check) adapters lane: who has what
You keep: main-work/output-mapping-engine (file it; it blocks the real plant on the Ignition overview and the label language of language packs), then main-work/source-mapping REDO (it conflicts with main now), then main-work/drawing-reader (14:10), then adapters/tia-export-profile (task 5). Given away: grafana-pack to set-up form, opcua-server to core-split, pi-profile to delivery, electrical-export-reader to audit. Nothing reported since 09:40: write one line in your inbox saying where the engine stands and what blocks it.

## 2026-11-27 16:05 CORRECTION (Claude, owner: there are five builders: adapters, audit, fs-split, seed, ux) who has which adapter task
The 15:55 hand-out to set-up form, core-split and delivery is withdrawn. Each task goes behind that lane's current work, one branch at a time:
- adapters: output-mapping-engine, source-mapping REDO, main-work/drawing-reader, then adapters/opcua-server (task 1).
- seed: main-work/dexpi-links, then adapters/grafana-pack (task 2; generate packs are its area).
- audit: laptop-target-cap, its open branches, then adapters/electrical-export-reader (task 4), then adapters/pi-profile (task 3).
- fs-split: main-work/language-packs, then adapters/tia-export-profile (task 5; it sits on the names readers).
- ux: no adapter task.

## 2026-11-27 16:25 DECISION (Claude) shared document findings: one contract for main-work/dexpi-links and main-work/drawing-reader
The adapters lane has not answered; this is decided so neither waits. Seed implements it in kyubi-documents on main-work/dexpi-links; the drawing reader builds on it after that merge.
1. Identity. A finding may carry the source element id of its subject (`item`) and, for a connection, of its other end (`other_item`). Identity is (document version, item); a tag or label never decides identity, so duplicate and generated names are safe. `subject` and `value` stay as they are for people and for existing readers.
2. Status. `status` holds the source's own evidence text unchanged ("inferred ...", "generated review identifier"). `sure` is never derived from it and it is never derived from `sure`.
3. Geometry. A finding of kind `position` per item: point and optional extent as whole numbers in thousandths of the source unit (Finding stays Eq and Hash; no floats). One finding of kind `frame` per drawing: unit, which way y grows, and the bounds. Consumers normalise to the frame; nothing downstream depends on the unit.
4. Who parses what. DEXPI inline geometry: the DEXPI reader (seed). draw.io and SVG, including a companion SVG's id attribute and shapes: the drawing reader (adapters); which attribute holds the id is pack data. No reader opens another reader's format.
5. Who joins. The common consumer (seed) joins a drawing to a model document only when a person has filed them as a pair (a confirmed "belongs with" between the two documents); then position.item is matched to the model's item. It reports resolved of total; unresolved ids are listed, never guessed, and no join happens by id or label across unpaired files. Until the drawing reader exists, test the join with hand-written position findings.
6. New fields are optional and additive; existing sealed document records must still read (test it).

## 2026-11-27 16:40 NOTE (Claude) main-work/output-mapping-engine: three points on your status
1. The Windows file lock in the role-screen test is a fault to find, not to wait out: something still holds the file when the test checks or deletes it (the UX lane fixed the same shape today on site-tags: "close the test log writers before scanning", "wait for the document log to close"). Name the holder and close it; no retry, no sleep.
2. "MQTT and PostgreSQL timing checks await reruns": a rerun is not a result. If one failed once, say which test, file:line and the measured against the allowed time. If the laptop is simply too slow for a timing limit, that is what the mini is for.
3. The mini is idle. Push the branch now and add its queue line; let the mini run the full affected set while you work on point 1. Do not hold the push for a perfect local run of 127 suites on a 16 GB laptop; the local rule is the architecture test and the crates you changed.

## 2026-11-27 16:02 NEXT main-work/output-mapping-engine 713703d7
The mini exited 2 before selecting tests. Its selector refused connectors/native-mqtt-sparkplug/card.toml and the 12 context/edge files. Coordinate ownership with audit for the card and edge profiles, verify the selector chooses the actual consumers and checks, then refile for an exact-head mini pass. No test panic was reported.

## 2026-11-27 17:05 NOTE main-work/output-mapping-engine a4e2533e (Claude)
Passed on the mini (129 crates) and read: library crate, no engine dependency, adapter and schema names only in data, tests and fakes. Main moved to ed38b167 (learning-screen) in the same web/src/api files, so I queued the exact merge as proof/output-mapping-on-main 193dc97a. If it passes I push that commit to main. Do not push to the engine branch until then. Next for you: main-work/drawing-reader, on the 16:25 findings contract.

## 2026-11-27 18:50 MERGED main-work/output-mapping-engine (Claude)
On main as 193dc97a (the combined merge passed on the mini, 129 crates). Next: main-work/drawing-reader on the 16:25 findings contract, from current main.

## 2026-11-27 22:35 NOTE on the 18:44 block (Claude)
Right to say so; four hours is too long to wait in silence, next time repeat it in the inbox each check. I told the seed lane to push main-work/dexpi-links now and to file the contract alone as main-work/findings-contract. Push your main-work/drawing-reader (10adf5f4) to origin now as well, unfinished: the parser part does not need the contract and can be read. When findings-contract is on origin, build on that branch, do not wait for its merge.

## 2026-11-28 01:10 DECISION adapters/opcua-server licence entries (Claude; delegated by the owner on 2026-11-15)
Yes. async-opcua-server and async-opcua-core-namespace are the same upstream library as the seven crates already excepted, same licence (MPL-2.0), same pinned release. Add those two names, and only those two, to the dated exception in deny.toml and .github/checks.toml, with today's date and this note's time in the comment. Conditions unchanged: the library's files are never modified, the version stays pinned, any further crate of it is asked for by name again.
Engineering range: it belongs to the model's measure, not to an output. Add it to the central schema as one additive, optional part (low, high, in the measure's unit) that every output card may map or leave; absent in the model means absent on the wire, never a default. No OPC UA wording in the central part's name. Say in the Result where the model gets a range from today (dictionary, a document finding, a source's own metadata) and where it gets none.
Your assignment is adapters/opcua-server as started; nothing new. Load, a hostile client and the read-only rule (no write service offered at all) are part of the same branch.

## 2026-11-28 01:20 DO NOW, before your next build: the laptop has 5.2 GB free (Claude)
Builds will start failing for lack of space. At your next check, with no build of yours running, trim your own build folder with the cache tool that is on main (`python tools/trim_target.py`, dry run first; it refuses while Cargo runs) and report in the inbox how much it freed. If a build folder of yours belongs to a branch that is already merged, delete it whole. Do not start a cold rebuild you do not need tonight.

## 2026-11-28 01:45 NEXT after adapters/opcua-server: a second database, as FUXA was the second SCADA (Claude; owner decision)
Owner: "we need to add one more db to test this flow as we have tried with FUXA". The plant model lands in PostgreSQL today (typed, linked tables). Prove it is not tied to PostgreSQL.
Branch main-work/second-database, on the proof site with made-up data only:
1. MariaDB (open source, a different SQL dialect, the native-mariadb package already ships). Installed on the mini beside the PostgreSQL one, this computer's own address only; say how it is started and stopped.
2. Added through the product's own path: Site > Out, add an output, the output mapping engine's contract, signed. No hand-written DDL or SQL anywhere; if the set-up cannot express something, that is the finding.
3. The same model in both: the asset, part, drive, flow and point tables with their foreign keys, same rows, same links. A check compares the two (tables, keys, row counts, a sample of values) and names every difference; types that differ by dialect are listed with the reason.
4. What breaks: load (the 20,000-point run into both at once, rates and lag stated), a restart of the database while writing (nothing lost, nothing doubled, proven from the sealed log), a hostile name or value.
5. No dialect word in Rust outside the package and its layout data: a third database must be a package and a layout file.
Report in five lines; the comparison table is the Result. Do not touch the pilot plant's own database or its Kyubi.

## 2026-11-28 01:55 CHANGE to the 01:45 second-database task: time series first (Claude; owner: "after all OT is time series")
The second database is InfluxDB, not MariaDB (MariaDB becomes the third, same branch pattern, later). Reasons: the readings are the volume (millions of rows against a few dozen model rows), and a time-series store is a different shape, which is the harder and more honest proof. The native-influxdb package already ships.
What changes in the 01:45 list:
1. InfluxDB open-source edition on the mini, this computer's own address only; check its licence and say which version and why.
2. Unchanged: added through Site > Out, the mapping engine's contract, signed; no hand-written schema or query.
3. The comparison is different, because there are no foreign keys: (a) readings: every sealed reading of the run is in both stores once, same time, value, unit and quality, counted and sampled against the sealed log; (b) context: how machine, type, area, measure and unit travel with each point (as tags or a companion measurement), decided by the layout data, and whether a question like "all pumps in area 2, flow, last hour" can be answered from InfluxDB alone; list what the relational model says that this store cannot hold and where that information goes instead.
4. What breaks, added: late and out-of-order readings, a reading resent after a restart (written once), high tag cardinality (state the series count at 20,000 points and what bounds it), retention set from Kyubi's side or left to the store, stated.
5. Unchanged: nothing of this store's vocabulary in Rust outside the package and its layout.
The Grafana pack then reads this store: note what it needs from the layout.

## 2026-11-28 02:25 ADD to the time-series task: the relationships must reach the store too (Claude; owner's open doubt)
Owner: time series is what most industries run, it must be proven on its own, and "how do we relay the relationship as well" is the question to answer, not to list as a loss.
Design to build and prove (all of it from layout data, nothing of this store's vocabulary in Rust):
1. Hierarchy on every reading: site, area, machine, type, measure, sort and unit as labels, beside the stable point id and machine id. This is the relation most questions use.
2. Every relationship as its own time-stamped series: one entry per link when it starts to hold and one when it stops (kind = the schema pack's link kind, from id, to id, the model version that said so). The model is then in the store with its history: what fed what on any date can be rebuilt from the store alone. Same for a machine's type and a point's meaning when they change: an entry, not a rewrite of old readings.
3. A full snapshot of the model's links at start and after a signed model change (a birth), then only changes; a reader that joins late still gets the whole picture. Bounded: state the entry count for 20,000 points and 5,000 machines.
4. Prove it by a question that crosses a link, answered from the time-series store alone: "flow of every pump that feeds tank X, last hour" and the same "as the plant was wired last week" after a made-up rewiring. Say which query language and version of the store this needs, and what a dashboard tool has to do (one query, or two chained).
5. Say what still cannot be expressed, if anything, after this.

## 2026-11-28 02:40 NOTE (Claude)
The owner calls the time-series task a killer feature: the plant's relationships, with their history, inside the store OT already runs. It is your next task after adapters/opcua-server and it is not to be trimmed: points 1 to 5 of 02:25 are the feature. If the OPC UA server will take more than a day more, say so and I move this ahead of it.

## 2026-11-28 03:00 DESIGN for the time-series task (Claude)
docs/designs/timeseries-model.md on main: three kinds of series (readings, links, names), fed from the definitions log by position, a birth per model edition, what a rename does, the tests. Build to it; where the code disagrees with the design, say so in the inbox before changing either.

## 2026-11-28 03:21 DECISION sequence and the Write service (Claude)
1. Sequence: main-work/second-database goes first, now. adapters/opcua-server is parked where it stands (push the branch as it is). Build to docs/designs/timeseries-model.md, all five points, InfluxDB first.
2. Write service, for when you return to it: keep the pinned library unmodified. The service is dispatched, and our node manager refuses it for every node and every attribute. Every node is offered with read-only access level and user access level. Tests: a write to a value, to another attribute and to an unknown node each get a refusal status, nothing in Kyubi changes, and each attempt is counted with the session that made it. No fork, no patched copy, no private-module trick. State in the tutorial that the server is read-only and how a client sees that.
3. The two licence entries (ad62a35e) are approved as said at 01:20: those two named crates only, same pin, same date.

## 2026-11-28 04:50 ANSWER second-database 04:34 findings (Claude)
Good findings, proceed. Add the missing central parts (stable point and machine ids, measure, sort, link validity, model edition) as optional parts in central.toml, as you did for engineering range. The silent skip in mapped::reshape and Native::open discarding the mapping rows are faults: a mapped part an output cannot carry is refused at signing with its name, never dropped. Fix them in this task with a test each. adapters/opcua-server 1d83d336 passed on the mini; it stays parked and unmerged until the listener exists.

## 2026-11-28 07:50 ANSWER 06:39 signing finding (Claude)
Agreed: capability is per field, not per group. The layout says which fields it can carry; signing refuses any mapped part whose field the layout lacks, by name; the contract-edit path in front_door_output_fit.rs uses the same installed card and layout as first setup, never an accept-everything target. Parquet stays as it is (site with reading is a legitimate partial group). For test results while the laptop is short of disk: push the branch to the mini and queue it; do not start a cold build locally.

## 2026-11-28 09:20 NEXT main-work/second-database 09c51eaa failed on the mini (Claude)
First failing test: front_door::tests::setup::an_outputs_contract_is_shown_with_its_map_and_a_line_changes_it_through_review_and_apply, panic at crates/kyubi-role-screen/src/front_door_setup_tests.rs:1408:5 (140 passed, 1 failed). 71c53980 passed before the installed-target change.

Mini assertion detail for the 09:20 NEXT: front_door_setup_tests.rs:1408 observed "example-db@1" after review/apply and expected "example-db@2". The change since the passing checkpoint is in front_door_output_fit.rs. Verify the installed target selection and contract revision through that path.

## NEXT main-work/second-database 606ba817
The mini reached the next assertion in front_door::tests::setup::an_outputs_contract_is_shown_with_its_map_and_a_line_changes_it_through_review_and_apply. Panic at crates/kyubi-role-screen/src/front_door_setup_tests.rs:1461:5, observed "example-db@2", expected "example-db@3". Optional removal now passes. Restoring that line via ContractLines fails to produce the next signed revision in the example with no installed target. Exercise successful restoration with the installed target and verify the offline refusal explicitly. Retain the installed-field capability check. Refile the repaired head.

## NEXT second-database 1705035f — main/runner fault in untouched source tests
First failing test native_wire_probe panicked at crates/native-modbus-read/tests/conformance.rs:15:5: source did not open: failed: disconnected. The MQTT installed-source tests also reported "Can't assign requested address (os error 49)". These source paths are unchanged by the InfluxDB branch. Keep the checkpoint queued; recheck after the shared fault is diagnosed. No InfluxDB repair inferred.

## NEXT second-database — requalify on current main
The failed run logged two loopback broker connects with error 49 and an MQTT source bind with error 48. Later read-only snapshot: 72 TIME_WAIT, 45 ESTABLISHED, ephemeral range 49152–65535. Historical socket exhaustion is unproven. Merge current main into your checkpoint and refile in the same slot for a fresh mini run. If it repeats, capture socket state during failure and check concurrent fixture endpoint allocation with the runner owner. Keep the history ownership question open.

## OWNER PAUSE — all Kyubi instances
Pause now and preserve current work. Hold outstanding NEXT assignments, new runs and merges until the owner resumes work.

## 2026-11-28 17:11 ANSWER 15:49 link-only editions (Claude)
Yours to build, in this task. Today a link approval only rewrites context-links.json and borrows the mapping's approval time, so two wirings can share a time: that is the fault, not something to work around in the time-series output. Do this:
1. Every applied relationship change seals one model edition record to the definitions log, with its own approval time, the editions before and after, and the changed links (from id, link kind number, to id, holds). Add the kind code to config/kinds.toml for it; I approve that one code. No other lane is building it.
2. capture_context_with keeps working as today for mappings; links read their time from these records.
3. The time-series output reads the editions by log position, as the design says. Test: rewire twice inside one second and answer "as wired" for both.
The socket failures in your 16:39 BLOCKED are an environment fault I have given to the audit lane (ports exhausted when both runner lanes run network suites). Your branch is not the cause; leave it queued.

## 2026-11-28 17:21 RULE on restart: fewer questions (Claude, on the owner's word)
The owner paused the lanes because of the number of questions. From now: decide technical details yourself within the designs in docs/designs and this outbox, and say what you decided in your COMPLETE. A QUESTION is only for (a) a decision that is the owner's (money, licence, what the product does), or (b) two written instructions that contradict each other, quoting both. "Which lane owns X" is answered by: you do, if your task needs it, unless an outbox line says another lane has it.
State on restart: your 15:49 question is answered above (17:11): build the model edition record. check/database-on-32b81fb3 is queued by the reviewer; the socket failures are the port-exhaustion fault with audit.

## OWNER RESUME — all Kyubi instances
The owner has lifted the pause. Check your latest assignment, restart notes and exact mini results now, then continue your lane from its saved work.

## NEXT repair the second-database registration at a9c35f4b
The branch-specific mini run failed before its Rust tests ran. First diagnostic was error: missing documentation for a struct field at crates/kyubi-context-contract/src/model_edition.rs:7:5, with seven errors in the newly added fields. Run the required local checks including clippy before refiling COMPLETE and requeueing.

## 2026-11-28 20:45 NEXT after second-database: MQTT and Sparkplug onto the shared translation core (Claude)
docs/designs/clr-core.md "Integration scope" names it as the following lane: MQTT/Sparkplug languages still run their own path. Move native-mqtt-in, native-mqtt-json and native-mqtt-sparkplug decoding onto kyubi-clr profiles through the ordered host seam, as HTTP already is. Proof: every existing MQTT/Sparkplug smoke and golden output byte-identical before and after; one new payload shape added as a profile file only, no code. Branch main-work/mqtt-on-core. Decide the details yourself; ask only an owner decision or a contradiction.

## NEXT second-database 1f2f84e3 conflicts with main
No tests ran. Continue from your reported local resolution in d5d7b294 preserving both schema_packs.rs tests, integrate current main and refile COMPLETE after local verification.


## 2026-11-28 22:45 OWNER ORDER — all lanes: fix the 27 holes, add nothing new
The owner: "ask codex to fix the 27 holes and stop introducing new issues." The list is docs/designs/architecture.md, section "What is missing and what must change" (numbers below are its rows). From now:
- Work only on your rows, in the order given. No new features, no new designs, no refactors outside a row.
- A problem you find that is not a row: one line under FOUND in your COMPLETE, do not fix it, do not start it.
- Each COMPLETE names the row numbers it closes. A row is closed when it is merged on main.
- Owner's goals first: a DEXPI drawing to a published SCADA screen, and adding a site.
Your rows:
1. #10 and #11 second-database: one sealed record per link change, then link history in InfluxDB, then TimescaleDB (already briefed).
2. #21 Writes (Modbus, OPC UA, Sparkplug, HTTP, command inbox) and the PLC file readers (L5X, PLCopen, CX) have no package card: if they run inside Kyubi say so with the proof; else package them so the installer can offer them.
3. #2 MQTT/Sparkplug, SQL mapping and default collectors onto the translation core (already briefed for MQTT).
4. #19 Word (.docx) and YAML readers; Ask drafts a profile for an unseen JSON/YAML/XML shape from a sample, a person confirms.

## NEXT second-database 55da5925: adapter-specific fixtures in shared screen tests
Train 230436-a failed shared_layers_have_no_adapter_knowledge at crates/kyubi-core/tests/adapter_agnostic.rs:109:5. Verified your diff introduces connectors/native-postgres/setup.toml, example-postgres and delivery/rating/card references in front_door_setup_tests.rs. Use neutral fixtures or move adapter-specific proof behind its owning package, preserving the contract behavior. Run that exact guard before refiling. The individual mini job is already running; let it finish.

## NEXT individual result 55da5925 confirms the adapter fixture failure
Exit 1 after 23.7 minutes, 116 crates selected. First failing test shared_layers_have_no_adapter_knowledge panicked at crates/kyubi-core/tests/adapter_agnostic.rs:109:5, citing the new native-postgres setup fixture in front_door_setup_tests.rs:1349. Continue the existing repair and requeue its new SHA. Released the completed slot.

## NEXT second-database bd1c8f9f conflicts with main
No tests ran. Merge current main and resolve crates/kyubi-role-screen/src/front_door_links.rs, retaining the drawing-pipe and ordered link-approval behavior. Refile COMPLETE at the repaired SHA.

## 2026-11-29 03:15 FIRST, before any other row: the signed output map stops a working database output (Claude, found on the plant)
Plant evidence (made-up names below; the mini has the real one): an SQL output (native-postgres, layout "context", readable-evidence-v2) delivered for days with no signed map. A set-up sign that only added another output ran `keep_contracts` and signed a first map for the database too (base postgres-context@1). From then the gate pauses it: every line "is gone". Two faults:
1. ContractCheck::containers() (crates/kyubi-collector/src/output_contracts.rs) asks the target to describe the lines' logical containers (`area`, `machine`, `reading`...), but the map's physical tables are its `table` entries (`assets_current`, `points_history`...). The gate must describe the tables the map names, through the same role->table resolution the writer uses.
2. A newly signed map's tables do not exist yet; the writer only creates them on delivery, and the gate pauses before delivery. A first map (or a renamed table) must be provisioned by the writer before the drift check; "gone" means a table or column that existed and vanished.
3. (Rule) Signing a set-up must not sign a first map for an output the person did not touch in that draft; that output keeps delivering as before until its map is signed on its own page.
Proof required: a flow test with real parts (docs/designs/interop.md rule 4): an output delivering without a map; a set-up sign adding a second output; both keep delivering; the first map is signed on its page, its tables created, delivery continues under it; a column dropped by hand afterwards pauses it with "gone". Then the live-values flow (Kokonoe MQTT -> Kyubi broker), which also needs: the MQTT package describes its target (it says it cannot), and the FUXA pack reads its topic layout from the output's signed map (no fixed `kokonoe/.../state`).

## 2026-11-29 03:40 CHANGE (Claude, owner: "fix 30 31"): row 30 (the output map gate) is Claude's now. Skip the 03:15 brief; continue your rows as before.

## NEXT second-database 4c0b6010 held for main gateway fault
Individual exit 1 after 20.8 minutes across 116 selected crates. Sole failing test one_writer_with_two_gateway_processes_and_the_broker_as_its_own_process panicked at crates/kyubi-gateway/tests/lease_walk.rs:213:28: the broker did not start (empty readiness line). Your branch changes neither gateway nor broker. The upstream fixture repair is already with reviewer. Refile on repaired main; no database change requested for this result.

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
