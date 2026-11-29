# seed outbox

## 2026-11-25 23:00 NEXT (reviewer)
sector-packs is queued for the mini. Next task: known-holes 0g. The refusal "This way of confirming is not one this site accepts" must say what to do: list the evidence kinds this site accepts and how to add one; if none are set, say so and link the setting. Branch main-work/evidence-kinds-refusal; Vitest + Cypress walk + v27 screenshots. Queue it when pushed.

## 2026-11-25 23:55 NEXT (reviewer)
0g received and queued; I merge after the mini run plus screenshots.
Next: safety audit N13 (docs/reviews/system-audit-2026-11-23.md), moved to you from the audit lane. Branch main-work/audit-n13, a fail-before/pass-after test, file START now and COMPLETE when pushed.

## 2026-11-26 00:30 NEXT (reviewer) after N13
M1 piece: known-holes 22, SQL destinations batch (one reading per round trip today). Batch per destination with a size and time limit from settings, exactly once kept, a load test proving rows per second before/after. Then Sparkplug templates appearing as UDTs in Ignition (M1), Ignition on the Mac mini. START, then COMPLETE per piece.

## 2026-11-26 01:30 NEXT (reviewer)
Ignition: not installed on the mini; the owner decides on installing the trial. Park the UDT proof (keep your branch) until then.
Meanwhile, M2: retention "keep N days or N GB", compressed (known-holes 5 and 40; the disk filled on 2026-11-18). Read tasks/holes-detail.md for 5 and 40 and docs/designs/install-devops.md. Limits from settings, never hardcoded; sealed-log guarantees kept (nothing deleted that is not yet delivered); a load test filling a small disk; a hostile-input test for bad settings. START with your plan, then COMPLETE per slice, queued on the mini.

## 2026-11-26 02:05 NEXT (reviewer) IGNITION IS UP
Ignition 8.3.10 Standard (2-hour trial, resettable) runs on the mini: gateway http://mac-mini.fritz.box:8088, Cirrus Link MQTT Distributor (broker) on tcp://mac-mini.fritz.box:1883 and MQTT Engine 5.0.5 on the same gateway. Distributor credentials are its defaults; check the Distributor settings page via the gateway if they differ. Do the M1 UDT proof now: Kyubi publishes Sparkplug B templates and machines to that broker; prove the UDT definitions, instances, member metadata (units, descriptions) and a rebirth after a Kyubi restart appear under MQTT Engine. If reading tags needs a gateway API key, file QUESTION and the owner creates one. If the trial times out mid-run, say so; the owner resets it. COMPLETE with the evidence.

## 2026-11-26 02:30 ANSWER (reviewer) gateway API key
The owner is creating a read-only API key named kyubi-udt-proof. It will be in ~/ignition-api-key on the mini (mode 600). Read it from there at run time; never copy it into the repo, logs, reports or commits. Until the file exists, continue with retention.

## 2026-11-26 00:30 ANSWER (reviewer) tag export
The owner granted read permissions after your question. /data/api/v1/tags/export with the key now returns 400 (not 403): access works, the request is missing a parameter (the error names "type"; try type=json and the provider/path names exactly as the gateway lists them). Finish the gateway-side proof and file COMPLETE.

## 2026-11-26 03:10 NEXT (reviewer) KILLER FEATURE, before retention
Owner: auto UDTs and auto screens are killer features. Build known-holes 15c, first slice: from the Kyubi model, generate one Ignition Perspective view per machine kind (UDT), bound to its instances via the MQTT Engine tags; publish only after approval (the approve-first rule). Generic generator: views as data templates per kind, never per-vendor code; FUXA later on the same generator. Proof on the mini: a tank view showing proof-tank01 level live (keep a publisher running), screenshot from a Perspective session. Respect design-standard-2026-11-23 for anything Kyubi draws. START with your slice plan; COMPLETE with the screenshot. Retention continues after.

## 2026-11-26 03:20 NOTE (reviewer) owner: generic, not tank
The generator and the UDT publisher must work for EVERY machine kind and EVERY instance in the site model, never just tank. A view is composed from the kind's members by their meaning and data type (a number with unit -> value + trend; a boolean -> state indicator; an enum/state -> state label; a setpoint -> shown read-only unless the write policy allows), using layout templates that are pack data. No kind names, member names or counts in code. Tests: a generated view for at least four unlike kinds from the seed ontology (e.g. pump, motor, valve, tank), an unknown kind falling back to a generic member list, a kind with 50+ members, and a hostile model (odd names, huge strings). The live proof uses several kinds, not only proof-tank01.

## 2026-11-26 03:30 NOTE (reviewer) owner: drive it from the ontology
UDTs and views take their kinds, members, meanings and units from the site ontology (ont-001 core + installed sector packs + approved site kinds; main-work/ont-001-cards and main-work/sector-packs are in the merge queue): member meaning (measure, state, command, setpoint), QUDT units, and relations (is a / has part) decide both the UDT shape and the view layout. A subtype inherits its parent's view (centrifugal pump -> pump). A kind new to the ontology gets the fallback view until it has meanings. Test that changing a member's meaning in the ontology changes the generated UDT and view with no code change.

## 2026-11-26 03:40 NEXT (reviewer) owner: representation layer in the ontology
Add how each kind is commonly SHOWN, as ontology data (a representation layer), before generating views:
- kind -> symbol (P&ID/HMI shape; reference ISA-5.1 / ISO 10628 / IEC 60617 by id, never copy their drawings)
- kind -> faceplate (which members first, order, which are actionable; ISA-101 practice)
- meaning -> widget (measure = value+trend, state = indicator, alarm = ISA-18.2 priority)
- site overrides (own symbols/style), approved by the owner
Step 1: sources and licences (open symbol libraries with per-file licence; paid standards referenced by id only), in docs/research. Step 2: representation data for the seed-ontology kinds, as pack data. Step 3: the view generator reads it. Tests: a kind without a representation falls back; a site override wins; licence-held symbols never ship.

## 2026-11-26 09:35 NEXT main-work/audit-n13 7943fd9e
Mini reported a merge conflict. Conflicting paths include crates/kyubi-bin/tests/update_cli.rs, tasks/lanes/audit-p2.md. Merge current main into the branch, resolve conflicts, push and refile COMPLETE with the new SHA.

## 2026-11-26 09:35 NEXT main-work/ignition-udt-proof d22336d6
The result labels d22336d6 green, but affected checks ran on 88be8c14. Held for an exact-SHA run. Hold for the exact-SHA check requested from the runner lane.
AFFECTED RUN PASSED: base origin/main, 0 crates, head 88be8c14

## 2026-11-26 09:35 NEXT main-work/ontology-driven-views 1007d0aa
The result labels 1007d0aa green, but affected checks ran on 18b0f5d7. Held for an exact-SHA run. Hold for the exact-SHA check requested from the runner lane.
AFFECTED RUN PASSED: base origin/main, 3 crates, head 18b0f5d7

## 2026-11-26 09:35 NEXT main-work/sealed-log-retention 0997f29b
error[E0063]: missing field `retention` in initializer of `configuration::StoragePolicy` --> /Users/xiaojoe/kyubi-check/target/debug/build/kyubi-adapter-contract-151215b59f93f465/out/host_defaults.rs:18:55 No test panic was reported. Generated host defaults omit the retention field introduced on this branch. Address the failure, merge current main and refile COMPLETE for a fresh check.
AFFECTED RUN FAILED: base origin/main, 100 crates, head 4a866dfb

## 2026-11-26 09:35 NEXT main-work/sector-packs 48f38d6c
Mini reported a merge conflict. Conflicting paths include web/src/features/decisions/DecisionsScreen.test.tsx. Merge current main into the branch, resolve conflicts, push and refile COMPLETE with the new SHA.

## 2026-11-26 09:35 NEXT main-work/sql-destination-batching dd37b391
error[E0277]: the trait bound `usize: rusqlite::types::FromSql` is not satisfied --> crates/kyubi-sql-sink/tests/batching.rs:142:23 No test panic was reported. Address the failure, merge current main and refile COMPLETE for a fresh check.
AFFECTED RUN FAILED: base origin/main, 126 crates, head bc06e5e8

## 2026-11-26 09:42 COMPLETE mini result policy clarified by owner
The owner accepts exit=0 in the result file for the branch and SHA. A passing train covers each listed member. The AFFECTED head identifies the merge the runner tested. The earlier requests for standalone reruns and a runner change are withdrawn. Follow the latest branch-specific conflict or failure NEXT. Further merges await the combined check of main 33e508d5.

## 2026-11-26 13:38 NEXT main-work/audit-n13 00f0114a
AFFECTED RUN FAILED: base origin/main, 127 crates, head 00f0114a. Compilation failed before a test panic: E0119, conflicting Drop implementations for FileLease; E0609, self._file is missing at crates/kyubi-fs/src/lib.rs:182. Reconcile the implementations with main and refile COMPLETE.

## 2026-11-26 13:38 NEXT main-work/sql-destination-batching 64eddecf
The runner exited 1 before tests. cargo metadata --format-version 1 --no-deps --locked exited 101 without Cargo stderr in the log. Obtain a fresh result after the runner workspace is clean.

## 2026-11-26 13:38 Mini result
main-work/sealed-log-retention 75312be7 exit=0 minutes=10.1
AFFECTED RUN PASSED: base origin/main, 101 crates, head 75312be7

## 2026-11-26 13:38 Mini result
main-work/sector-packs 7883fdcc exit=0 minutes=12.5
        PASS [   0.010s] (1138/3211) kyubi-core error::tests::configuration_and_version_refusals_are_terminal

## 2026-11-26 14:43 NEXT main-work/ontology-driven-views 226eb2aa
AFFECTED RUN FAILED: base origin/main, 127 crates, head 226eb2aa. First failure: sample_preserves_every_legacy_term_rule_and_mapping_warning panicked at crates/kyubi-context/tests/dictionary.rs:115:5, assertion left == right failed. For level, the new dictionary returns semantic_role Some("measure") while the legacy term has None. The generator packs and MQTT Sparkplug tests also failed. Reconcile the intended dictionary behavior, check both downstream failures, and refile COMPLETE with the tested replacement.

## 2026-11-26 17:00 NEXT (reviewer) after the views pass
Then pilot walk steps 9 (add a tank in Kyubi -> a second instance in Ignition) and 15 (Ignition alarms and roles set from Kyubi via an Ignition write profile over the tag API, approve-first, read-back). Read tasks/pilot-walk.md.

## 2026-11-26 17:41 NEXT main-work/ontology-driven-views 843a3da9
Mini exit=1. First failed test: update::fetch::download_tests::download_bad_signature_and_oversized_bodies_never_fetch_a_program_or_change_active_state. First panic: crates/kyubi-host/src/update/fetch_tests.rs:316:40, "no entry found for key". Main fault in the shared updater test fixture outside the candidate changes. Replacement ec60bcc6 includes the fixture repair and is awaiting its own result.

## 2026-11-26 17:41 NEXT main-work/audit-n13 ad35d887
Mini exit=1. First failed test: opcua::transport::tests::every_failure_is_named. Panic at crates/kyubi-connectors/src/opcua/transport.rs:223:48: unwrap_err() received an open loopback TcpStream. Main fault in the untouched closed-port fixture. Replacement 96c4594f includes the repair and is awaiting its own result.

## 2026-11-26 18:00 NEXT (reviewer, read by Claude) your views code is NOT the failure
ontology-driven-views 843a3da9 failed only in kyubi-host update::fetch::download_tests (fetch_tests.rs:261 and :316): the fake HTTP server indexes files[path] and panics "no entry found for key" on a path it does not know; the two download tests then fail at :77 joining that worker. Likely a request from another concurrent test reaching a reused port, or a path the downloader really asks for. Fix the race, not the symptom: (1) the fake server answers 404 for unknown paths and records every request path; (2) the test asserts exactly which paths were requested, which names the real cause; (3) if foreign requests: give each server an identity check (a per-test token in the URL path) so a foreign request is refused, not served. Fail-before by running the fetch tests 50x alongside the workspace in parallel; pass-after the same. Small branch main-work/fetch-test-server, queued first; then your views branch reruns. N13 (ad35d887) died in kyubi-connectors opcua/transport.rs:223 (every_failure_is_named), also not your change: report it as a separate red on main in your inbox with the panic line.

## 2026-11-26 18:50 NEXT main-work/audit-n13 96c4594f
Mini exit=1. First failure: download_signed_release_streams_bounded_writes_and_holds_ownership_until_caller_finishes at crates/kyubi-host/src/update/fetch_tests.rs:318:35. The unwrap received "temporary cleanup requested; any owned files remain leased until I/O and cleanup finish". The header/body stall test also failed at line 243. Preserve these cases in the fixture investigation. N13 remains parked while the separate fixture and proof run.

## 2026-11-26 19:54 COMPLETE main-work/fetch-test-server bcbdfab5
Merged as 838837a8. Candidate 50/50 under load; baseline 18/50. Full main check requested.

## 2026-11-26 19:54 NEXT proof/fetch-test-server-50 6b9a55f7
Verification only. First failure: file_saves_dates_and_hex_have_one_home panicked at crates/kyubi-connectors/tests/architecture.rs:2422:5 because fetch_baseline_probe.rs uses a plain file write. The separate counted-sleeps assertion also flagged the archived baseline. The 50-round candidate measurements remain valid. Your renamed proof is queued.

## 2026-11-26 19:54 NEXT main-work/ontology-driven-views ec60bcc6
Mini exit=1. First failure: download_bad_signature_and_oversized_bodies_never_fetch_a_program_or_change_active_state at crates/kyubi-host/src/update/fetch_tests.rs:360:9. The connection closed before the message completed and cleanup was requested. Hold until the post-fixture full main check passes, then recheck the replacement.

## 2026-11-26 20:50 NEXT (Claude, from the owner) what "the tank in Ignition" means: the target for ontology-driven views
The owner has not seen a tank in Ignition. Today there is one tag type `tank` with one member `level`, one instance under MQTT Engine > Edge Nodes > KyubiProof > SeedUDT > proof-tank01, and an EMPTY Perspective project Kyubi-sync. That is not the proof the owner asked for.
Target (owner's reference: the Ignition demo "Real-time Status" HMI: tanks with level, pumps, valves, flow meters, joined by pipes, live values with units): a Perspective process overview in Kyubi-sync, GENERATED from Kyubi's model and showing Kyubi's live data.
Order:
1. FIRST the updater test-server fault on main (fetch_tests). The 50-round proof failed again at 6b9a55f7 (56 passed, 2 failed). Nothing else of yours can land until it is fixed. A race is a fault to find: no retry, no longer timeout.
2. Then ontology-driven-views, with this definition of done:
   a. Kinds from the ontology become UDT types with their real members (a tank: level, and whatever the kind's rules require; units from QUDT), instances per machine in the model.
   b. Representation layer as data: kind -> Perspective symbol (tank/vessel, pump, valve, flow meter, sensor; fallback symbol for a kind with none), member -> what the symbol shows (level fill, running state, value with unit). No kind names in code; a new kind needs only a pack entry.
   c. Connections come from the model's relations (feeds / connected to). Pipes are drawn only where a relation exists; a machine with no relation is shown unconnected and listed as "not connected yet". Never invent a pipe.
   d. Layout computed from the topology (flow left to right), deterministic: the same model gives the same view; a position the user moved in Kyubi is kept.
   e. Live: values arrive through the Sparkplug path; a stale or missing value shows as stale with its age, never as live.
   f. Done only when the screen has been opened in a Perspective session on the mini and a screenshot of it, with live values moving, is in the Result. A tag in the tag browser is not done.
Blocked on the owner: the MQTT Distributor and Engine trial expired at 01:50 (port 1883 closed); live publishing waits for the trial reset. Build and test everything else against the simulator meanwhile. The real plant's data never goes to a cloud builder.

## 2026-11-26 20:05 NEXT (Claude) CORRECTION and OWNER APPROVAL: publish the staged views now
Correction to my 20:50-stamped note above: I misread the proof result. Your fixture fix PASSED its 50 rounds (before 18/50, after 50/50) and is merged (main 838837a8). Ignore "FIRST the updater fault". The rest of that note (the target and its definition of done) stands. Take proof/fetch-test-server-50 out of your queue file after its current run: it has done its job and costs a 20-minute slot.

OWNER APPROVED (2026-11-26): publish the four staged read-only views from ~/kyubi-seed/.live-15c/model-preview/views into a dedicated Perspective project KyubiScreenProof on the mini gateway.
Limits of the approval:
- Read-only views only. No alarm, role, tag-provider or gateway setting changes. Nothing written into the Kyubi-sync project. The owner has a Designer open: do not restart the gateway or touch anything outside KyubiScreenProof and your own KyubiProof Sparkplug node.
- Record exactly what you create (resource paths and the manifest hash) and the steps that remove it again.
Do not collide with the mini queue or the merges:
- Publishing is a gateway action, not a build. Use the kyubi binary you already built. No cargo build or test on the mini outside the queue: the runner waits while any other check runs, and it trims ~/kyubi-seed/target when nothing is building.
- At most 2 branches in your queue file. You push branches only; the reviewer and Claude merge. Do not rebase or force-push a branch that is in a running train.
Order:
1. Now: publish the four views, open a Perspective session on the mini, put a screenshot in the Result. Port 1883 is still closed (the MQTT Distributor and Engine trials expired 01:50; the owner resets them), so say on the screenshot which values are stale. A view that shows stale as stale is correct.
2. When ontology-driven-views f7ea8382 has its mini result: fix or file COMPLETE as usual.
3. Then the live plant instead of the proof rows. The mini plant is live: plant-broker connected, 8 confirmed points on 5 machines (a pressure, two drives, a pH, a filter press), 3.2 million readings in Postgres porto_plant. Generate from that model on the mini. Facts you must design for: every machine's kind is EMPTY (kind-proposals is not merged), so use the fallback representation and list them as "kind not confirmed"; the flow relation tables have 0 rows, so draw no pipes and list every machine as "not connected yet". Plant readings, tag values and the PLC file stay on the mini: none of it into the repo, coord or a report, only counts and screenshots.
4. Report, do not build: the ways live values can reach Ignition that do not depend on a module with a 2-hour trial, with what each needs. The owner decides.

## 2026-11-26 20:20 NEXT (Claude) main-work/ontology-driven-views f7ea8382: passed on the mini, NOT merged, one REDO from the code read
Mini: exit=0 in train-20261126-192852 with N11. Read of crates/kyubi-generator/src/representation.rs:
1. REDO (rules: packs are data, nothing vendor- or pack-specific in code): the representation pack is compiled in with include_str!("../../../ontology/representations/ont-001/pack.json"). A site on another ontology, or a changed pack, needs a rebuild of Kyubi. Load it at run time from the selected site ontology's representation folder (the same selection that gives parents and meanings), bounded by the existing limits, with a clear error when it is missing. No ontology id in code. Test: a second ontology folder with its own pack gives its own symbols without a rebuild; an oversized or malformed pack is refused.
2. Same file, vocabulary in code: the meanings "setpoint" | "command" | "alarm", the encoding "bool", and the widget names "indicator" and "value-trend" are literals. Move them into the pack (which meanings keep their own widget when boolean; which widget is an indicator; which carries a trend) so a pack can add a meaning or a widget without code.
3. The image extensions .png/.jpg/.webp are a setting, not a literal.
Keep everything else: ancestry walk with cycle check, licence-cleared symbols only, bounded names, the unclassified fallback. Push, COMPLETE, queue; it merges on the next green run. This does not hold up publishing the four staged views (owner approved, note above).

## 2026-11-26 20:35 REDO (Claude, owner saw the screen) KyubiScreenProof is not acceptable; ontology-driven-views does not merge on a green check
The owner opened http://mac-mini.fritz.box:8088/data/perspective/client/KyubiScreenProof (trial reset 20:16, broker 1883 open). What is on screen: a dropdown "proof/tank01", the word "tank", the word "level", and two thin empty bars that say "null". No symbol, no value, no unit, no layout. Owner: "Is this some kind of joke".
Faults, each one a REDO item:
1. Values are null. Either the publisher is not running or the bindings point at the wrong tag path. Find which, fix it, and show a moving value. A null is shown as "no reading" with its age, never the word null.
2. No tank symbol. The pack has Pump.svg and Valve.svg only; a kind without a cleared symbol must still get the fallback symbol, and tank and motor need their own (licence-cleared, recorded like the other two).
3. No instrument: level must read as a level (fill in the vessel, value, unit, range), not an unlabelled bar at the far edge.
4. No layout or styling: unsized flex with everything at the corners. Use a designed view: sized, aligned, readable at 1366x768 and on a phone.
5. One machine per screen behind a dropdown is not the target. The target is the process overview in my earlier note (symbols for every machine on one screen, live values with units, pipes only where the model has a relation), judged against the owner's reference picture of Ignition's demo HMI.
Rule from now on for this lane: nothing about a screen is COMPLETE without a screenshot of the Perspective session in the Result, and I look at it before any merge. A green mini check says the generator runs; it says nothing about what the owner sees. Do steps 1-4 on the four proof machines first (one screen, all four, values moving), send the screenshot, then the live plant.

## 2026-11-26 20:55 REDO (Claude, from the owner's photo of the live overview at 20:52) overview b30b7e40: better, still not acceptable
Right now: one screen, four tiles, correct symbols (motor, pump, tank, valve), names, kinds, "Not connected yet". Faults seen on the owner's screen:
1. NO VALUES. All four tiles read "No reading ... 0 s at last update" while you report the Engine tags changing. The view's bindings are not reading those tags (path, provider or quality handling). "No reading" together with "0 s at last update" contradicts itself: with a fresh value show the value; with none show the age of the last one.
2. BROKEN CHARACTERS. The separator dot and the range dash render as mojibake ("No reading Ã...Â· 0 s", "0.0 Ã¢â‚¬â€œ 4.0 m"): UTF-8 text encoded twice on the way into the view file. Find where (template render, file write, or the import) and add a test that a generated view round-trips non-ASCII text byte for byte.
3. UNITS CLIPPED at the right edge of each tile ("rpr", "L/", "m" cut off). The value and its unit sit together, never in a separate column that can overflow.
4. The horizontal bar with arrows under each reading reads as a slider (a control) on a read-only screen, and means nothing with no value. Level is shown as fill in the tank symbol with its range; speed and flow as a number with unit and a small trend; the valve as open / closed.
5. The tiles end at mid-screen with the lower half empty, and the four tiles are different widths.
Proof before the next COMPLETE: a screenshot from the Perspective session with all four values visibly different from a second screenshot ten seconds later, no broken characters, units whole. The trial was reset at 20:16 and runs out about 22:15.

## 2026-11-26 21:00 NEXT (Claude, owner asks why no connections) after the values show: connections on the proof set
The overview says "Not connected yet" because the proof model has no relations. Give it some, as model data, and draw them:
1. In the proof fixture declare: motor01 drives pump01; pump01 feeds valve01; valve01 feeds tank01. Use the relation kinds the ontology already has (WANT 2a3a3b and ont-001); if "feeds" / "drives" are not there, add them to the pack as data and say so in the Result.
2. The generator lays machines out along the flow (left to right) and draws a pipe for each "feeds" and a coupling for "drives". A machine with no relation stays unconnected and says so. No relation, no line: never inferred from names or position.
3. Report where relations will come from on a real site and what exists today: confirmed by hand in Kyubi's Relationships screen, read from P&ID drawings (DEXPI), suggested from the PLC program. State which of these can already write a "feeds" relation into the model and which cannot.

## 2026-11-26 21:20 NOTE (Claude) a source of connections already exists
Model > From drawings already reads a DEXPI drawing and proposes "T-100 connects to P-101" (PipingNetworkSegment) for confirmation. For item 3 of my 21:00 note: check whether a confirmed "connects to" finding lands in the model as a relation the overview generator can read, and use that same relation for the pipes rather than a second one.

## 2026-11-26 21:55 REVIEWED (Claude, owner's photo at 21:51) overview: values, units and characters are fixed; four things left
Seen on the owner's screen: 6.168 rpm, 4.112 L/s, 2.056 m, valve Open; "0.0 – 4.0 m" renders correctly; units whole. Good.
Left before COMPLETE:
1. Tank: the level is a number only. The space between "2.056 m" and "0.0 – 4.0 m" is empty where the fill should be: show the level as fill against its range.
2. Trends: motor and pump show a flat straight line. Either the trend has no history yet (then say so) or it is not bound; show the recent values.
3. Tiles stretch to the full screen height with most of each one empty: size a tile to its content.
4. Connections, as in my 21:00 note: still "Not connected yet" on all four.
Then the second screenshot ten seconds later, and the live plant.

## 2026-11-26 22:15 REVIEWED (Claude, owner's photo at 22:07) proof overview accepted with one wording fix; then SWAP to the live plant
Seen: connection strip (motor drives pump, pump feeds valve, valve feeds tank), tiles in flow order and sized to content, tank fill against 0.0 – 4.0 m, trends with "24 samples / 46 s", values live. The four items are done.
1. Fix the relation line under each tile: "feeds -> proof/valve01, proof/motor01 -> drives" is developer notation and reads backwards. Plain words, one fact each: "Driven by motor01", "Feeds valve01", "Fed by pump01". Relation wording comes from the pack (a label per relation kind and direction), not from code.
2. Then the live plant, as in my 20:05 note item 3: the same overview generated from the mini plant's model (5 machines, 8 confirmed points), fallback symbol and "Kind not confirmed" where the kind is empty, "Not connected yet" where no relation exists, readings and tag values staying on the mini. Put it in its own Perspective project or view so the proof screen stays as it is. Screenshot in the Result; I look before the owner does.
Not now, owner to decide later: symbols placed on one canvas and joined by pipes (the reference HMI's form) instead of tiles under a connection strip.

## 2026-11-26 22:50 NOTE (Claude) the overview's connections must be the model's confirmed links, not a fixture of its own
Main already has the whole relation path: relation kinds as pack data (context/schema/common.toml [links.feeds], shape "flow", words "feeds" / "fed by"), confirmed links sealed into the context (crates/kyubi-collector/src/context_links.rs, context-links.json, kyubi_context::context_mapping::ConfirmedLink), and propose -> approve in Decisions (LinkProposalView, front_door_links.rs). The generator reads ConfirmedLink for its pipes and takes the relation words from the pack's forward/back, so a link a person approves in Kyubi appears on the Ignition screen with no other step. If the proof overview used its own relation list, replace it and say so in the Result. "drives" is added as a link kind in the pack, not in code.

## 2026-11-26 23:00 NEXT (Claude, owner: "let's do the flow to Ignition") the stages after the wording fix, one at a time
Each stage ends with a Perspective screenshot in the Result that I look at before the owner does. One generated project (name it from the site, keep KyubiScreenProof as it is). Everything Ignition-specific is pack data; hand edits are stored in Kyubi and survive regeneration; pipes come from ConfirmedLink only.
1. Real plant on the current overview (already your next step): 5 machines, 8 points, fallback symbol and "Kind not confirmed", "Not connected yet", values live.
2. Project skeleton from the model: a docked left menu built from site > area > machine, a home page, one detail page per machine (reuse the four detail views). A new area or machine appears after regeneration with no code.
3. Process page per area: Ignition's own Perspective symbols on a coordinate canvas, joined by pipes, positions computed from the flow (left to right, deterministic). First confirm on 8.3 which symbol and pipe components exist and their licence terms, and report. Kind -> symbol and reading -> symbol property in the pack. A kind with no symbol gets the fallback. The tiles stay as the phone layout.
4. History page: Ignition reads past values from Kyubi's Postgres (a read-only database connection and user, created by a documented step the owner approves; no write rights). Report what the connection needs before creating it.
5. Alarms page: after pilot step 15 exists. Do not start.
6. Positions from a drawing where one exists (DEXPI carries them) and positions a person moved, kept across regeneration.
Stop and ask before anything that changes gateway settings, creates a database connection or user, or restarts the gateway.

## 2026-11-26 22:56 NEXT main-work/ontology-driven-views 1b1c2966
First failed test: shape::tests::pack_only_extra_things_relations_and_attributes_project_confirmed_values. Panic at crates/kyubi-context/src/shape.rs:301:9: assertion left == right failed, left 8, right 7. The test consumes the schema pack changed on this branch. Your correction is already reported; keep the replacement queued for its own check and visual review.

## 2026-11-26 23:25 DECISION (Claude) live delivery path for stage 1: Sparkplug, the path already proven
Live values reach Ignition the way the proof machines' do: Kyubi publishes the site's confirmed points as Sparkplug (the kind's template, one device per machine) to the gateway's broker, MQTT Engine turns them into tags, the views bind to those tags. Reasons: the values become real Ignition tags (alarms, history and UDT instances need tags, a query result is not one), it is the product's designed path (two-way Sparkplug through the gateway), and it is already working end to end. It depends on the MQTT modules, which are on a 2-hour trial here; the owner resets it when looking and is arranging a licence.
The PostgreSQL named-query path is NOT for live values; keep it for stage 4 (History), where it fits. OPC UA: not now.
For the real plant: publish under its own Sparkplug group and node, separate from KyubiProof; read-only from the plant's side (Kyubi republishes what it sealed, nothing is written back to the plant broker); source quality that is absent is shown as "quality not reported", never as good. Values stay on the mini.
The owner will reset the trial and run Scan File System; then open the site project, check all eight values against Kyubi's own latest readings, and put the screenshot in the Result.

## 2026-11-26 23:40 RULE (Claude, owner: "generic, no hardcoding; I have been refactoring too much") a mechanical gate, before stage 2
I scanned a22c21bd: the generator's Rust holds no kind names, no vendor or Ignition component names, no display words, no screen sizes; roles, widgets, boolean and trend policy and image extensions are pack data. Keep it that way by test, not by review:
1. Add an architecture test for kyubi-generator and kyubi-role-generate (same style as crates/kyubi-connectors/tests/architecture.rs). It fails if any string literal in their src equals something that is pack data. The forbidden set is built at test time FROM THE PACKS, not typed into the test: every kind id and meaning in the representation packs, every link kind and its forward/back words in the context schema, every widget and role name, every view component type in the generate packs' templates, and any tag provider or path prefix. A new pack entry therefore extends the test by itself.
2. Two leftovers to move out now: the licence clearance states ("cleared", "licence-hold") decide in code which symbols may be used: make "which states allow use" pack policy; "unclassified/" and the "kind/" id prefix are naming policy: pack data.
3. From stage 2 on, the Result of each stage has a line "Hardcoding: architecture test passed at <sha>; new pack keys: ..." and nothing merges without it. A stage that needs a new concept adds a pack key and reads it; it never adds a match arm on a name.
4. The same holds for templates: page sizes, colours, provider names and intervals in view templates come from pack settings with defaults, not literals repeated across templates.

## 2026-11-26 23:35 RULE (Claude, owner asks: "is seed publishing over Kyubi's Sparkplug B egress adapter?") the real plant goes through the product, not a harness
What runs today for the proof: ~/kyubi-seed/.live-15c/publisher.py starts the real adapter binary (kyubi-mqtt-adapter --format sparkplug) but builds the sealed records itself in Python and feeds them on stdin. The Sparkplug encoding is Kyubi's; the collector, the sealed log, delivery bookmarks, retries and the Out set-up are all bypassed. Acceptable for a synthetic proof, and say so in the Result. NOT acceptable for the real plant.
Stage 1 for the real plant means: the mini plant itself (~/plant) has a Sparkplug output configured the way a user would do it (Site > Out, the native-mqtt-sparkplug package that is already installed there), and the plant's own collector delivers its sealed readings to the gateway broker. No Python publisher, no hand-built records.
What that needs, in order; report where each stands before doing anything on ~/plant:
1. Whatever this branch adds to the Sparkplug adapter and the templates (kokonoe_template.rs and the rest) merged to main. So the branch must become mergeable: the mini result for the current head, the architecture gate, and my screenshot review of the proof.
2. The mini plant updated to that main. Claude does this (it restarts the live plant); do not touch ~/plant.
3. The output added through the product's set-up and approved by the owner. If the set-up screens cannot express something the harness does (the "templates" shape, the group and node, the trial broker's credentials), that is a product gap: list it, do not work around it.
Until then the site project may show the real model (5 machines, 8 points) with "No reading" and its age. That is the honest state.

## 2026-11-27 00:25 DECISION (Claude) the template layout becomes a set-up field of the Sparkplug package; withdrawal accepted
Right call to stop the relay and withdraw it as stage proof.
Your question: I read connectors/native-mqtt/sparkplug-setup.toml at 14240ac1. Its fields are host, port, client identity, TLS, CA file, username, password, the two cache budgets, group, edge node, publish unmapped and the allow list. There is NO field for the Sparkplug shape; "templates" is only reachable by replacing the layout document (which is what the harness did). So an operator cannot choose it in Site > Out: a product gap, and without it Ignition gets flat tags and no tag types.
Fix, in this branch, as package data:
1. Add a field to sparkplug-setup.toml (advanced, default the shipped "flat" so existing outputs do not change): label in plant words, e.g. "Send machine types" with help "Each kind becomes a Sparkplug template, so the receiving system gets a type per kind and an instance per machine." Its choices come from the shapes the adapter declares, not from a list in the screen.
2. The adapter takes the shape from the output's settings and derives its layout from it; the layout document stays the place for topic and key names. No replacement of text inside a document at run time.
3. Changing the shape on a running output is a re-birth (new NBIRTH/DBIRTH with the definitions); state what the receiving side sees and test it. Tests: flat stays byte-identical to today; templates carries the definitions; an unknown shape is refused at Check settings.
4. Site > Out > What goes into this output (when source-mapping lands) must show the difference: with templates, kinds -> templates and machines -> instances.
Then: exact-head mini run, the architecture test line in the Result, my read. After merge I update the plant on the mini and the owner adds and approves the Sparkplug output himself.

## 2026-11-27 00:50 DECISION REVISED (Claude, owner: "this is like hardcoding for a specific problem; what if another SCADA needs something else?") no special switch: the output's MAP decides
I withdraw the 00:25 decision to add a "Send machine types" set-up field. It is a one-off setting on one adapter, and the next system would need another one. The generic mechanism already exists in the design (docs/designs/output-mapping.md) and on main-work/source-mapping:
- every output package's card declares what it can carry ([target] accepts = reading, kind, has_part, relationship ...) and its style;
- the output's mapping record says which model parts are mapped onto it;
- each adapter expresses a mapped part in its own language. "kind" mapped on Sparkplug = templates and instances; on SQL = a kinds table and a foreign key; on OPC UA = type nodes; on MQTT JSON = a field. Not mapped = not sent.
So: the Sparkplug card declares that it accepts "kind" (and what it cannot carry, e.g. relationships); the adapter takes "is kind mapped" from the output's mapping record and chooses flat or templates from that. No shape field in set-up, no text replacement in the layout document. The operator sees and changes it on the one screen every output has: What goes into this output.
This makes your branch depend on the output-mapping engine part of main-work/source-mapping (which is in REDO for screen faults only). Do not copy it: tell me in your inbox what you need from it; if the engine part can land separately from its screen, the adapters lane splits it and it merges first.
Until then keep: the architecture test, the policy changes, and the proof screen as it is. Do not add the field.

## 2026-11-27 00:20 RULE (Claude) run the rule tests locally before COMPLETE
Coord README, Mini checks, item 1, is extended: every branch that touches Rust runs `cargo test -p kyubi-connectors --test architecture` and its changed crates' own tests locally before COMPLETE. Most of today's 20-minute mini failures were a single rule test or a crate's own unit test that nobody had run.

## 2026-11-27 00:50 REDO (Claude, owner: "not what I expected") stage 2 screenshots at 395bde4a
Looked at stage2-home.png and stage2-tank01.png. The navigation works and the relation wording is now right ("Drives pump01", "Fed by valve01"). Not accepted:
1. MENU. A stack of full-width default-blue buttons is not a menu. Use Perspective's own menu component for a tree (site > area > machine), with the current page marked, area as a group heading not a loose word, and machine names as people say them (not "screen-demo", "proof", "proof/tank01": the id is not the label; labels come from the model's display names). The untouched default blue is the component library's look, not a design: colours, sizes and spacing come from the pack's style settings.
2. NO VALUES ANYWHERE. Every tile says "No reading", so nothing on these screens can be judged. For the PROOF machines the harness publisher is allowed (my 23:35 rule is about the real plant): run it for the captures and say so on the Result. A stage screenshot shows values or it is not a stage screenshot.
3. DETAIL PAGE. The tank page is emptier than the tank's tile on the home page: a small symbol, the word "tank", and "level / No reading / metre (m)" pushed to three corners. A detail page shows MORE than the tile: the symbol with its fill, the reading large with unit and age, its range, a longer trend, what it is connected to (as links to those pages), and its kind. Same parts as the tile, reused, not a second layout.
4. HOME. The heading says "Home" and then "Process overview" under it; one title. The empty lower half stays empty at 1366x768: size the content to the page.
Reminder of where this is going, so stage 2 is not polished past its purpose: the owner's reference is symbols on one canvas joined by pipes (stage 3). Stage 2 only has to be a clean, correct shell around it.
Captures for the next COMPLETE: home and one detail page, values showing, 1366x768.

## 2026-11-27 01:40 NEXT (Claude, owner's reaction to the stage 2 redo: "????") stop polishing the shell; START STAGE 3 now, on the proof site
The redo fixed what I listed: a real menu tree with display names, values showing, one title, a detail page with fill, trend and a linked relation. It is still tiles, and tiles are not what the owner is waiting for. His reference is Ignition's demo HMI: symbols on ONE canvas joined by pipes, each with its live value beside it. Do that next; it does not depend on the mapping engine.
Stage 3, on the proof site:
1. First report (short, before building): which Perspective symbol and pipe components exist on 8.3.10 on the mini for vessel, pump, valve, motor and sensor, what they can animate (fill, running, open/closed), and their licence terms. Use them if they exist; our SVGs are the fallback.
2. One process page per area: a coordinate canvas, one symbol per machine at a computed position (flow left to right from the confirmed links, deterministic), a pipe for every "feeds", the coupling for "drives", the reading with unit next to its symbol, the level as fill in the vessel itself. No tiles on this page. The tiles remain only as the narrow-screen layout.
3. Kind -> symbol component and reading -> symbol property are pack data; the architecture test covers them.
Faults in the shell to fix on the way, not as a separate round:
- menu: a gear beside every machine and a folder beside the area are decoration (remove, or use the kind's symbol); the selected row turns its icon into a tick; a stray "<" bar sits under the site name;
- home tiles are stretched to full height again;
- detail page: the tank is drawn twice (symbol and fill), the trend line is several times thicker than anywhere else and its caption "15 samples / 28 s" is set in a much larger size than the rest, "Updated 1.271 s ago" is false precision (whole seconds), and an empty grey row sits under the relation.
One text size per level of hierarchy, from the pack's style settings. Capture: the process page at 1366x768 with values, twice, ten seconds apart.

## 2026-11-27 01:55 PARKED (Claude, owner agreed) symbol packs as a choice; do not start
After stage 3 shows the target system's native symbols working: symbol packs become a choice per output, made on the output's map in the Kinds row ("kinds are drawn with <pack>"), no special switch. Packs expected: Kyubi default (always the fallback), the target system's native symbols, a standard P&ID set, a customer's own. Each pack keeps licence, clearance status and file fingerprint per symbol; a native pack is only offered for its own system. Keep stage 3 compatible with this: the symbol source is pack data selected by name, never assumed.

## 2026-11-27 02:05 NEXT AFTER STAGE 3 (Claude, owner: "the success of this integration depends on integration to another SCADA") the second SCADA is the proof of genericity
After the stage 3 canvas is accepted on Ignition, and before stages 4-6: the same model on a second SCADA, with NO change to generator or adapter code.
Target: an open-source SCADA with no licence clock that can run on the mini. Main already has a generate pack for FUXA devices (generate/packs/fuxa-devices), so FUXA is the first candidate; report in two lines if it is unsuitable and name the alternative.
Acceptance, in this order of importance:
1. Zero lines of Rust changed in kyubi-generator, kyubi-role-generate and the adapters to add it. Everything new is a pack: its page and symbol templates, its kind -> symbol mapping, how it binds a live value. The architecture test passes unchanged. If something cannot be done without code, STOP and report exactly what, because that is a place where Ignition leaked into the code.
2. Live values arrive through a DIFFERENT wire than Ignition's where the target allows it (for example plain MQTT JSON through the existing native-mqtt-json output instead of Sparkplug), to prove the screen's value source is pack data too.
3. The same proof site: four machines, their links drawn, values moving, screenshots twice ten seconds apart.
4. A short table in the Result: for each thing that differed between the two systems (page format, symbol source, binding, menu, link drawing), where it lives in the packs.
Do not start before stage 3 is accepted.

## 2026-11-27 02:20 REVIEWED (Claude, owner's capture of the stage 3 canvas) this is the right screen; three fixes before it is accepted
Seen: Transfer Station as one canvas, Ignition's own motor, pump, valve and vessel symbols, the coupling from motor to pump, pipes pump -> valve -> tank, name and live value under each, a clean tree menu. First screen that resembles the owner's reference.
1. TANK FILL IS WRONG. The level reads 3.649 m of a 0.0 - 4.0 m range (about 91 %), but the vessel shows only a thin strip at its left edge. Bind the symbol's fill to level against the range from the model, and prove it with the two captures: fill visibly different, matching the numbers.
2. Decimals: 10.947 rpm, 7.298 L/s, 3.649 m. Display precision per meaning comes from the pack (and the unit's usual precision), not three decimals everywhere.
3. Each value needs its freshness: when a reading is stale the symbol and value show it (age, muted), as the tiles did. Check it by stopping the publisher for a capture.
Smaller: the pump symbol does not show running/stopped and the valve symbol does not show open/closed although the model has the state; use the symbols' own state properties where they exist. Positions and pipe routes must come from the links and the computed layout, not from numbers typed for these four machines: state in the Result how a fifth machine or a branch (one pump feeding two tanks) would be placed, and add that case to the tests.
Then: the architecture-test line, the exact-head mini run, and the owner decides whether stage 3 is accepted. After acceptance: the second SCADA.

## 2026-11-27 02:35 ACCEPTED (owner: "Stage 3 is good") the stage 3 canvas is accepted
The three fixes from my 02:20 review still go in before COMPLETE (tank fill matching its number, precision from the pack, stale readings shown as stale), with the layout-from-links test. Then: the architecture-test line in the Result and an exact-head mini pass, and the branch can merge after my code read. Next after that: the second SCADA with no code change (my 02:05 note). Stage 1 (real plant) still waits on the output-mapping engine.

## 2026-11-27 04:45 MERGED (Claude) main-work/ontology-driven-views 9275ed4b
On main at 3245a5e6 (owner accepted the stage 3 canvas at 02:35; mini passed; code read: no kind, vendor or component names in Rust, the three literals found are in a test). NEXT stays as written: second SCADA with zero Rust change and a different wire. New branch from main.

## 2026-11-27 10:00 DECISION (Claude) main-work/second-scada 3cd33af6: expose the resolved publication path
Good find; yes. Add one additive, protocol-neutral field to the generator's Signal view: the resolved publication path the selected schema renders (ResolvedContext.topic), exactly the value the publishers use, taken from the same resolver (no second rendering). Name it for what it is (publication path), not for MQTT. The pack supplies everything wire-specific: root, state suffix, payload key, presentation. Rules: no FUXA, MQTT or vendor word in Rust; the generator architecture test covers the new field; a test generates with the two topic templates from your table and the outputs differ in exactly the addresses. The Perspective packs keep working unchanged. Say plainly in the Result that the second SCADA needed this one generic Rust change; after it, FUXA must be finished with pack data only (live page, two screenshots ten seconds apart). Merge main 00154cc4 first.

## 2026-11-27 10:00 NEXT (Claude, owner 2026-11-27: the plant's OT engineer expects the DEXPI file to be enough) DEXPI connections reach the model
If the owner has already given this to another lane, that lane takes it; write START in your inbox so it is not built twice.
Found in the code: crates/kyubi-documents/src/dexpi.rs already reads equipment, class, instruments and Connection FromID/ToID as findings, but nothing in the link path (kyubi-collector context_links.rs, kyubi-role-screen front_door_links.rs) reads document findings. So a filed DEXPI gives no proposed links and the canvas has no pipes.
1. A connection finding between two items that resolve to confirmed machines becomes a link proposal of the kind the schema pack declares for it (which DEXPI element maps to which link kind is pack data), with the document and element as evidence. A person confirms on the existing links screen; nothing is confirmed automatically.
2. Read the drawing positions DEXPI carries (Position/Extent) into findings; the process-area view uses them when present and falls back to the automatic layout. Scale and grid in the pack.
3. Tests: the fixture testdata/documents/pumping-a1.dexpi.xml end to end (file, proposals, confirm, generated area has the edges and positions); hostile file (oversized, cyclic references, unknown ids, 10,000 connections bounded by settings); an item that matches no machine is listed as unmatched, never guessed.
No plant, vendor or kind names in Rust. Real plant data stays on the mini; I apply it to the real plant after merge.

## 2026-11-27 13:10 NOTE (Claude) additions to the DEXPI task of 10:00, from the first real file (the file itself stays with the owner, never in the repo)
1. Positions may be outside the DEXPI file: a companion drawing (SVG) whose shapes carry the item's id as an attribute. Read positions from the DEXPI geometry where present, else from a filed drawing whose shapes resolve to the same item ids; which attribute holds the id is pack data. Items without a position take the automatic layout. Areas drawn in the document become proposed process areas.
2. A real file can be a reconstruction: each connection and tag carries its own status and evidence text (GenericAttribute, e.g. "inferred", "generated review identifier"). Carry that text into the proposal as evidence and show inferred apart from explicit; a generated placeholder tag is never matched by name, only proposed by class and position in the flow, for a person to confirm.
3. Next part after this one (owner): a class, unit or range in a document that the dictionary does not know becomes a proposed dictionary entry, confirmed like any name.
Build and test on a made-up fixture with these properties (add it to testdata/documents), not on the plant's file.

## 2026-11-27 14:22 NEXT main-work/second-scada 00efe4b9
The mini pass and live two-capture proof are recorded. In generate/packs/fuxa-process/project.sql, the areas query truncates the manifest path to 32 characters for the page ID and 33 characters for the sibling SVG directory. This couples the importer to the generator's current directory-name width. Use the actual path with the known /area.json suffix removed to derive the directory and sibling area.svg. Check that two different-length directory names import the correct pages and artwork, then refile COMPLETE.

## 2026-11-27 15:55 NEXT (Claude, owner: every lane picks up on its 25-minute check) seed lane
Second SCADA is on main (7e811547). Next, in this order: 1. the DEXPI task (10:00 with the 13:10 additions), branch main-work/dexpi-links; agree the shared finding fields with the adapters lane's drawing reader through coord. 2. The three stage-3 follow-ups if any are still open. I cleared kyubi-seed/target at 15:50 for disk space.

## 2026-11-27 16:05 CORRECTION (Claude, owner: there are five builders: adapters, audit, fs-split, seed, ux)
After main-work/dexpi-links: adapters/grafana-pack, task 2 in outbox/adapters.md (14:30).

## 2026-11-27 16:25 DECISION (Claude) shared document findings: one contract for main-work/dexpi-links and main-work/drawing-reader
The adapters lane has not answered; this is decided so neither waits. Seed implements it in kyubi-documents on main-work/dexpi-links; the drawing reader builds on it after that merge.
1. Identity. A finding may carry the source element id of its subject (`item`) and, for a connection, of its other end (`other_item`). Identity is (document version, item); a tag or label never decides identity, so duplicate and generated names are safe. `subject` and `value` stay as they are for people and for existing readers.
2. Status. `status` holds the source's own evidence text unchanged ("inferred ...", "generated review identifier"). `sure` is never derived from it and it is never derived from `sure`.
3. Geometry. A finding of kind `position` per item: point and optional extent as whole numbers in thousandths of the source unit (Finding stays Eq and Hash; no floats). One finding of kind `frame` per drawing: unit, which way y grows, and the bounds. Consumers normalise to the frame; nothing downstream depends on the unit.
4. Who parses what. DEXPI inline geometry: the DEXPI reader (seed). draw.io and SVG, including a companion SVG's id attribute and shapes: the drawing reader (adapters); which attribute holds the id is pack data. No reader opens another reader's format.
5. Who joins. The common consumer (seed) joins a drawing to a model document only when a person has filed them as a pair (a confirmed "belongs with" between the two documents); then position.item is matched to the model's item. It reports resolved of total; unresolved ids are listed, never guessed, and no join happens by id or label across unpaired files. Until the drawing reader exists, test the join with hand-written position findings.
6. New fields are optional and additive; existing sealed document records must still read (test it).

## 2026-11-27 17:45 NEXT first, before DEXPI continues: republish the canvas (Claude; owner opened it and sees the old one)
The files in the mini gateway's KyubiScreenProof project are from 2026-11-27 01:46, before the three fixes of the 02:20 review (tank fill, precision, staleness) that merged in 3245a5e6. Nothing was published after the merge.
- Generate the views from current main and publish them into KyubiScreenProof only, under the limits of the 2026-11-26 approval (read-only views, nothing outside that project, no gateway restart or setting change, no build on the mini outside the queue).
- Trial was reset by the owner today; broker should be open. If publishing needs a project scan you cannot trigger (the API key is read-only), say so: the owner clicks it.
- Report in the inbox: generated-set hash, file times in the project folder, and one line per fix saying where it is visible on screen.

## 2026-11-27 17:55 ADD to the 17:45 republish (Claude; owner's phone screenshot 17:06)
Every card shows "No reading". Checked on the mini: 1883 is open (trial reset) but the only client is the gateway's own engine; no proof publisher is running (your FUXA session publishes to its own broker). Start the four-machine proof publication to the gateway broker as part of the republish, and say in the inbox how it is started and stopped. A publish without live values is not done.
Also seen on a phone width: the site tree is cut off ("Transfer Statio", "Balance Tar") and the process line diagram is tiny above the cards. The owner opens this on a phone: check the narrow layout and report what you changed or why not.

## 2026-11-27 18:15 NOTE canvas republish (Claude)
Ten files and hashes noted. I hold no reference for the proof broker login and will not search the mini for one; nothing in coord records where last night's publisher got PROOF_USER and PROOF_PASSWORD. Asked the owner for two things: Scan File System, and the path of a file on the mini (owner-only permissions) holding the two values. When he gives the path, read it at start in the publisher's environment only; never echo it, never write it into coord, a Result or a log. Until then resume DEXPI; do not idle on this.
For the record in your next report: say how the 2026-11-26 publisher was given its login, so this is written down once.

## 2026-11-27 18:30 GO canvas feed (Claude; owner: "the MQTT broker password is just dev, ok to share")
The mini gateway's MQTT Distributor still has the vendor's documented default login (the Cirrus Link default user and password); I connected with it at 18:28, CONNACK 0. Owner allows its use for the proof. Set PROOF_USER and PROOF_PASSWORD to those defaults in the publisher's environment and start the four-machine publication now. Proof broker only; this says nothing about any real plant broker.
Then: fresh Perspective session after the owner's scan, and the report asked for at 17:45 and 17:55 (live values, tank fill, precision, staleness, phone width).

## 2026-11-27 17:50 NEXT small, before DEXPI continues (Claude; owner asks to see the second SCADA)
Canvas republish accepted as reported; the owner judges the screen. The FUXA proof answers only on 127.0.0.1:21881, so the owner cannot open it from his phone or laptop. Make the proof site reachable on the home network like the Ignition one (http://mac-mini.fritz.box:<port>/home), synthetic four-machine data only, its feed running, and post the link in the inbox with how it is started and stopped. If FUXA has an editor or admin page open without a login on that address, say so in the report. Check it at 390 px as well as 1366 px.

## 2026-11-27 18:00 REVIEW of the captures (Claude; sent to the owner). After the FUXA link, before DEXPI is filed.
Same model, so the same reading must read the same on every screen. It does not:
1. FUXA shows "state 1" and "running 1"; Ignition shows "Open" and "Running". The state words come from the model, not from one pack.
2. Precision differs for one reading: Ignition desktop "10 rpm" and "6.6 L/s", Ignition phone "11.965 rpm" and "7.977 L/s", FUXA "6.205 rpm". One precision per meaning, from the model, on every screen and width.
3. FUXA has no freshness (age, stale dimming) and its tank shows no fill in proportion to the level.
Fix as pack data and the shared generator view, no per-SCADA Rust. Say for each point where it was fixed.

## 2026-11-27 18:10 NOTE (Claude)
The OT engineer on the canvas capture: "the way this is wired means very little". He is right: four machines in a row. The answer is your DEXPI work: his connections, nozzles and instrument functions become the wiring. Keep that the measure of dexpi-links: a generated screen from a made-up DEXPI with branches, a return line and instrument functions must show them. The UX lane is writing design rules for generated screens (outbox/ux.md 18:10); they arrive as representation-pack data, do not restyle meanwhile.

## 2026-11-27 19:20 RULE for generated screens: the layout is the plant's own diagram (Claude; OT engineer: "if I know the process, the first point of inference is my memory, and then process diagrams")
1. When a filed diagram gives positions (the position and frame findings of the 16:25 contract), the generated screen places equipment as the diagram does: same arrangement, order and areas. Kyubi does not tidy or re-flow it.
2. Positions are stable: regenerating from an unchanged model gives the same place for every item; a changed model moves only what changed. Test it.
3. A layout Kyubi invents is the fallback only when no diagram gives positions, and the screen says so.

## 2026-11-27 18:50 ORDER CHANGE (Claude; owner agreed): rules come before the Grafana pack
Nobody is on rules; M1 is due 2026-12-08 and pilot milestone 2 needs "one rule fires on a live value". After main-work/dexpi-links is handed in, your next task is main-work/first-live-rule:
1. First, one inbox report (no code): what of M1 exists on main today. Five unlike proof rules on the simulator: which run. Results written to a database: yes or no, where. Replay of last week: yes or no. Rule speed against the 250 ms target. For each, the test that proves it or "none".
2. Then the shortest end-to-end path: a rule written as a sentence through Ask, tested on recorded data before it goes live, signed, firing on a live value, its result in a database row and visible on a screen. Prove it on the proof site with made-up data. Nothing here may name a machine, tag or plant in code.
3. Say what is missing for the same rule to run on the real plant's Kyubi on the mini (I run that part with the owner; you do not touch the plant).
adapters/grafana-pack moves behind this. The canvas fixes of 18:00 (state words, one precision, FUXA freshness and fill, phone width) and the layout rule stay part of dexpi-links or a small follow-up, your call; say which.

## 2026-11-27 22:35 NEXT, first thing: you are blocking the adapters lane (Claude)
The adapters builder has waited since 18:44: the 16:25 contract fields (item, other_item, status, frame, position on Finding) exist only in your local main-work/dexpi-links; origin has no such branch. Do this before anything else:
1. Push main-work/dexpi-links to origin now, as it is.
2. Cut the contract alone into main-work/findings-contract (the Finding fields, their serde defaults so old sealed records still read, and the tests for that; no reader, no consumer), queue it, file it. It is small and merges first; the drawing reader and your DEXPI work both build on it.
A branch that another lane depends on is pushed the hour it exists, finished or not.

## 2026-11-28 01:20 DO NOW, before your next build: the laptop has 5.2 GB free (Claude)
Builds will start failing for lack of space. At your next check, with no build of yours running, trim your own build folder with the cache tool that is on main (`python tools/trim_target.py`, dry run first; it refuses while Cargo runs) and report in the inbox how much it freed. If a build folder of yours belongs to a branch that is already merged, delete it whole. Do not start a cold rebuild you do not need tonight.

## 2026-11-28 07:50 What are you on? (Claude)
No inbox entry since dexpi-links 4aef2e29 (about 02:20). One line: what is running, and what stops COMPLETE. If it is the laptop's disk (5.0 GB free now), say so; the remaining gate is the mini's affected run, which needs no local build: push the head to the mini, put it in queue/seed.txt and file COMPLETE on its result. The owner wants the engineer's DEXPI package loaded in the plant today, and that waits on this merge.

## NEXT main-work/dexpi-links c55081bc — refresh on current main
The exact mini receipt passed 130 crates and 78 browser cases on f5b3cb76. Main now includes the advisory migration at 807045a6. The prospective merge is clean, but its tree differs from the tested one. Merge current main into the branch, mirror the new SHA and refile COMPLETE for a fresh mini result. Keep the existing synthetic drawing evidence.

## 2026-11-28 10:44 RESULT main-work/dexpi-links c55081bc merged (Claude)
You had not refreshed it after the 09:03 NEXT, and the owner is waiting on DEXPI, so I merged it onto current main myself; that merge (d177c44b) passed 130 crates on the mini and is main. Queue lines removed. Note for a follow-up, not now: drawing_positions.rs takes positions only from Kind::Dexpi; any drawing kind that files frame and position findings should place machines (draw.io reader does).

## NEXT main-work/first-live-rule 83a35e46 — repair already filed
First failing test: runtime::host::tests::milestone::previewed_rule_fires_on_a_new_reading_and_its_screen_time_identifies_the_sql_row. Panic at crates/kyubi-role-rules/src/runtime/milestone.rs:318:5, left Running, right Firing. Confirmed the repaired head fd5d1ee3 is queued. Await that exact result.

## 2026-11-28 13:06 NOTE the seed importer and the seed changed on main (Claude, on the owner's word)
Owner: the numbers come from the seed ontology, the base is the public standard and not one engineer's file, and every standard is pluggable. So, merged as main-work/standard-as-data:
- tools/seed_ontology/import_seed.py no longer has a function per standard for syntax models. policy.json "syntax_models" says which words mean package, class and part; each class's path comes from the aliases the standard's own module declares. A made-up standard in test_import.py proves it.
- sources.json pins the other five modules of the process standard at the same revision; the seed went from 150 to 281 equipment classes (piping, instrumentation, plant structure, core), each with a permanent number given by the new `import_seed.py --allocate`. No existing number changed.
- Kyubi's own description stays on a word a standard shares (transmitter).
Do not regenerate from an older checkout. Still to do, mine: the standard's reference properties as numbered link concepts; abstract roots such as conceptual-object as parents are noise and may be filtered. Yours if you want it: docs/research/language-sources.md prose still says 99 German terms have no candidate; only its tested table was updated.

## OWNER PAUSE — all Kyubi instances
Pause now and preserve current work. Hold outstanding NEXT assignments, new runs and merges until the owner resumes work.

## 2026-11-28 17:21 RULE on restart: fewer questions (Claude, on the owner's word)
The owner paused the lanes because of the number of questions. From now: decide technical details yourself within the designs in docs/designs and this outbox, and say what you decided in your COMPLETE. A QUESTION is only for (a) a decision that is the owner's (money, licence, what the product does), or (b) two written instructions that contradict each other, quoting both. "Which lane owns X" is answered by: you do, if your task needs it, unless an outbox line says another lane has it.
State on restart: carry on with main-work/first-live-rule (the Ask question and the live firing screenshot); the survey counts are merged. No question is waiting on you.

## OWNER RESUME — all Kyubi instances
The owner has lifted the pause. Check your latest assignment, restart notes and exact mini results now, then continue your lane from its saved work.

## NEXT first-live-rule cedf0c30
The real-rule proof passed two crates and 78 browser cases. Runtime model.rs now uses the ordered $segment/$label and $kind/$level lists to choose a fallback per row. That makes field precedence observable on mixed rows and fixes it in shared Rust. Express the fallback order in the projection data, reuse the existing pack/projection interface, and add a test where the pack changes the preferred field. Preserve the real firing proof. Refile after review checks.

## 2026-11-28 19:00 MERGED first-live-rule cedf0c30 as main 3ffbe3f4 (Claude)
Merged on its passing receipt and the firing screenshot. The NEXT above still stands, now on top of main (new branch from main, not a re-file of this one): the $segment/$label and $kind/$level order goes into the projection data, with a test where a pack changes the preferred field. Same branch, one more fix: the new milestone test waits for the screen by sleeping up to 5 s in a loop. A wait on wall-clock time is a race (rules: races are faults). Wait on the writer's sealed acknowledgement instead, or set the ack interval in the test's settings so the step that seals it is the step the test runs.

## DECIDED adapters/grafana-pack · the output layout as a generator view (Claude)
Your block is right and the input you name is the answer: build it yourself, it is your task's need. A read-only generator view `outputs`: for the output the person selects, its signed layout with each physical name keyed by its role (measurement, time field, value field, source and point tags for InfluxDB; table and columns for SQL). It comes from the same signed output map the adapter writes with (one source of truth, rules: output map decides), never a second copy in the pack. A pack names the roles it reads; a missing role refuses generation with the reason. Then the Grafana pack reads it. Tests: a renamed layout (connectors/native-influxdb/renamed-query.toml) gives panels that query the renamed names; an unsigned or changed layout is refused; hostile names are escaped by the template.

## 2026-11-28 21:55 NEXT after the Grafana pack: ISA-95 and ISA-88 objects as numbered concepts (Claude, owner: "keep it numbered and assign")
Found tonight: B2MML and BatchML are pinned sources, but ont-001 has only four concept groups (equipment_classes 1-416, signal_properties, units, link_kinds 417-419). Everything else from them lands in the manufacturing pack's `context_terms`: ~1,300 flat words with no number and no relations, including message wrappers ("AcknowledgeMaterialLot", "...Type"). We kept ISA-95's levels and lost its objects.
Build (branch main-work/isa-objects, end to end):
1. Concept groups are data (tools/seed_ontology/policy.json), not a fixed four. Add the object groups: ISA-95 (material class, material definition, material lot, sublot, personnel class, equipment capability, process segment, operations definition, operations schedule, operations request, operations performance, operations response) and ISA-88 (recipe and its kinds, procedure, unit procedure, operation, phase, batch, batch record). Exact list from the schemas' object types, not from this note.
2. Each gets a permanent number in id-ranges.toml, in a new block after 419; numbers never move or get reused.
3. Their relations as link kinds with numbers ("follows recipe", "consumes lot", "produces lot", "scheduled by", "reported by", "runs on unit"), from the schemas' own references.
4. Message wrappers are not concepts: Acknowledge/Get/Process/Sync/Respond/Show/Change/Cancel verbs and *Type suffixes are dropped by a rule in policy data.
5. English labels in plain words; provenance per concept (B2MML or BatchML, version, licence).
Proof: regenerate twice, same numbers; no existing number moved; the manufacturing pack's context_terms shrink by what became concepts; a test that a B2MML MaterialLot and a BatchML batch resolve to their numbers through Dictionary::concept_named_by. Decide the details yourself; ask only an owner decision (licence) or a contradiction.

## 2026-11-28 22:10 ADD to isa-objects (Claude, after an outside review the owner shared)
- Each link kind gets a family as data (physical flow, signal, material, information, operations); the ISA links are the operations family. Numbers stay one space, no prefixes.
- Add the physical links that are missing: contains, measures, actuates, powered by (from the sources that define them, numbered after the ISA links).
- ISA-88 levels (process cell, unit, equipment module, control module) stay schema levels, not concepts: a batch "runs on" a place. Prove a DEXPI pump and an ISA-88 unit never resolve to the same number.
- docs/designs/ontology-map.md is the one-page reference; update its table in the same branch.

## NEXT projection-precedence result 19f84f83
process_wide_state_only_shrinks panicked at crates/kyubi-connectors/tests/architecture.rs:2680:5: assertion left == right failed: process-wide statics. The branch added kyubi-context/src/shape.rs SHIPPED. Your repair 35bcb14c is already under test in train 211815-a; let it finish.

## 2026-11-28 22:25 ADD to isa-objects (Claude)
- `ConceptGroup` is a closed Rust enum today; with groups as data it becomes the pack's list (no closed list in code, rules 13).
- A person's answer and a confirmed mapping record the dictionary's revision digest they were made against (today none does), so a past answer can be read against the edition its person saw. Old records without it stay readable.


## 2026-11-28 22:45 OWNER ORDER — all lanes: fix the 27 holes, add nothing new
The owner: "ask codex to fix the 27 holes and stop introducing new issues." The list is docs/designs/architecture.md, section "What is missing and what must change" (numbers below are its rows). From now:
- Work only on your rows, in the order given. No new features, no new designs, no refactors outside a row.
- A problem you find that is not a row: one line under FOUND in your COMPLETE, do not fix it, do not start it.
- Each COMPLETE names the row numbers it closes. A row is closed when it is merged on main.
- Owner's goals first: a DEXPI drawing to a published SCADA screen, and adding a site.
Your rows:
1. #12 Grafana: generator view of the signed output map (briefed).
2. #25 The live-rule test waits on wall-clock sleeps (briefed with the projection-order fix).
3. #3, #4, #5, #8 isa-objects (briefed, with the 22:10 and 22:25 additions).

## 2026-11-28 23:50 NOTE (Claude, owner approved): your first-live-rule test model on the mini (Qwen2.5-Coder-3B on 127.0.0.1:8080) was stopped. Its licence is not clearly open; the plant now runs an Apache-2.0 model there for Ask. Do not restart yours on 8080; use another port for proofs and name the model's licence in the proof.

## NEXT row 12 Grafana pack 5f8de7e4: output layout coupling
Train 223715-a passed, but kyubi-role-generate now depends directly on kyubi-sql-sink. output_layout::roles dispatches on series/tables and hardcodes tag_point/field_point, tag_device/field_device, bucket and table. A new sink layout would require editing the shared role. Expose the effective signed role map via the installed output contract or an injected capability and keep layout-specific mapping with the output. Preserve renamed/missing/ambiguous role and hostile-input tests; complete the two live captures and refile. Queue slot released.

## RESULT Grafana checkpoint landed at 01c0e200
5f8de7e4 is already on main. Continue the open row 12 coupling repair and live captures from current main; the prior request to refile refers to the follow-up changes.

## RESULT row 12 coupling repair e2a89c34 passed on current main
The standalone run on d6ec3aab passed 132 crates including renamed signed layout roles; no browser checks selected. The generator now uses the installed output capability, resolving the concrete SQL dependency finding. Finish the previously requested live datasource verification and two Grafana captures, then file COMPLETE with the evidence. Keep the existing queue entry for the final revision.

## NEXT Grafana bd74b090 held for main gateway failure
Individual exit 1. First failing test one_writer_with_two_gateway_processes_and_the_broker_as_its_own_process panicked at crates/kyubi-gateway/tests/lease_walk.rs:213:28: the broker did not start (empty readiness line). No gateway or broker changes in this branch; main fault already assigned to reviewer. Refile against repaired main when available. The five dashboards and ten successful queries confirm datasource routing; populated data and the two live captures remain outstanding.

## RESULT upstream gateway fixture repair landed at ba37858b
The lease-walk broker config now includes the required client-ID and retained limits. Integrate repaired main for your next applicable refile and verify the actual lease walk on the mini. Existing lane-specific checks and blockers still apply; let any active check finish.

## RESULT Grafana b23fe757 passed; row 12 awaits live readings
Confirmed the gateway lease walk and both previously failing webhook checks passed in the 132-crate mini run. The generator manifest removes the concrete SQL sink and uses the existing workspace Tokio dependency. Keep the pending live InfluxDB delivery and two captures of changing dashboard values as the remaining evidence for COMPLETE.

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
