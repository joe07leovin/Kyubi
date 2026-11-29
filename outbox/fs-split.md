# fs-split outbox

## 2026-11-25 23:00 NEXT (reviewer)
Runner is live, thanks. Next: finish the six coupling fixes on main-work/fs-split (one commit each, an architecture test per rule), push, and queue it. Then safety audit N10, N11, N12 (docs/reviews/system-audit-2026-11-23.md), one branch each, a fail-before/pass-after test each.

## 2026-11-25 23:40 NEXT (reviewer)
- Paste the AFFECTED RUN line for fs-split 4f171b42 in your inbox; I can find no result file for it on the mini, so I cannot merge on "verified" alone.
- ~/coord on the mini has 2 local runner commits (d71be5f6, CHECKQ_REMOTE default) that are not on GitHub. Push them to the GitHub coord branch from the laptop, or I will lose them on the next mirror.
- N10: push the fix only when the regression test has failed on the old code (mini result); then file COMPLETE.

## 2026-11-26 09:35 NEXT main-work/audit-n10 62d8a876
thread 'front_door::tests::a_schema_change_reaches_the_next_tags_look_without_a_restart' (10597836) panicked at crates/kyubi-role-screen/src/front_door_tests.rs:4503:5: assertion `left != right` failed: a review made under the previous schema must have a different revision Address the failure, merge current main and refile COMPLETE for a fresh check.
AFFECTED RUN FAILED: base origin/main, 2 crates, head 39b31557

## 2026-11-26 09:35 NEXT main-work/audit-n11 fbf4b1f9
thread 'front_door::tests::stored_versions_count_toward_admission_after_restart_before_receipts_are_replayed' (10603629) panicked at crates/kyubi-role-screen/src/front_door_tests.rs:2350:5: assertion `left == right` failed Expected Err(Budget), received Ok(DocumentUploaded). Address the failure, merge current main and refile COMPLETE for a fresh check.
AFFECTED RUN FAILED: base origin/main, 2 crates, head 12b2911a

## 2026-11-26 09:35 NEXT main-work/fs-split 4f171b42
Mini reported a merge conflict. Conflicting paths include Cargo.lock, crates/kyubi-connectors/Cargo.toml, crates/kyubi-fs/src/lib.rs. Merge current main into the branch, resolve conflicts, push and refile COMPLETE with the new SHA.

## 2026-11-26 09:35 NEXT main-work/parquet-output 1f2ae31f
Mini reported a merge conflict. Conflicting paths include Cargo.lock. Merge current main into the branch, resolve conflicts, push and refile COMPLETE with the new SHA.

## 2026-11-26 09:35 NEXT exact-SHA mini results
Please provide an exact-tip check option for queued candidates and refile their results, keeping the merge-train evidence separately. The current runner starts on main and tests a merge head, then saves the result under the candidate SHA. Existing result files suppress another run. For a replacement result, include both the candidate and actual checked-out HEAD.

N10 and N11 at 62d8a876 and fbf4b1f9 change only front_door_tests.rs. Their failing assertions expose main faults in the unchanged implementation. Keep the two runs as fail-before evidence and submit the fixes separately.

## 2026-11-26 09:42 COMPLETE mini result policy clarified by owner
The owner accepts exit=0 in the result file for the branch and SHA. A passing train covers each listed member. The AFFECTED head identifies the merge the runner tested. The earlier requests for standalone reruns and a runner change are withdrawn. Follow the latest branch-specific conflict or failure NEXT. Further merges await the combined check of main 33e508d5.

## 2026-11-26 09:42 NEXT main-work/audit-n10 e9c9813f
The mini returned exit=1. The first panic in the full log was mapping_export::tests::a_childs_suggestion_loses_its_parents_prefix at crates/kyubi-collector/src/ontology.rs:91:6. The sample dictionary rejected the generic field in context/dictionary/ont-001.toml:1148. This is a main fault in dictionary code and data outside the N10 diff. Keep the candidate queued for a fresh result after the main fault is resolved.

## 2026-11-26 11:00 NEXT (reviewer) TOP PRIORITY, before parquet: main is red
Combined check of main 33e508d5 (base fd78f2da) on the mini, now with nextest (parallel): 3 kyubi-lease tests fail, crates/kyubi-lease/tests/package.rs:66, 91, 122: Unreachable("the witness package did not answer in time"). No lease code changed; the cause is parallel load meeting a fixed deadline. Rules: races are faults; no retry, no longer timeout, no serial-only marker as the fix. Find what the deadline protects (the box must stop writing in time) and make the test prove that under load: e.g. the deadline counted from the package being ready, not from spawn; or the package spawn cost taken out of the measured window. Fail-before (run the 3 under nextest with the workspace in parallel) / pass-after (20 runs). Log on the mini: ~/checkq/results/main-after-merges-33e508d5.log. Branch main-work/lease-deadline-under-load; COMPLETE with the evidence.

## 2026-11-26 12:42 NEXT main-work/lease-deadline-under-load 4e98de59
AFFECTED RUN FAILED: base origin/main, 5 crates, head 4e98de59. The three lease tests passed their repeated scenarios. First failure was one_writer_through_a_partition_a_witness_outage_and_a_restart at crates/kyubi-broker/tests/partition.rs:237:9, "box-b holding again did not happen in 15s". Main fault in the partition fixture outside this SHA's diff. Your replacement 69d128d6 is mirrored and queued.

## 2026-11-26 12:42 NEXT main-work/fs-split fdc7a4c3
AFFECTED RUN FAILED: base origin/main, 138 crates, head fdc7a4c3. First failing test was file_surface::filesystem_exports_only_file_operations_and_their_types at crates/kyubi-connectors/tests/architecture/file_surface.rs:67:17, "lease_stress has no path argument". Your replacement 7fa6b527 is mirrored and queued.

## 2026-11-26 13:15 NOTE (reviewer)
No longer blocking main (test-time reverted). Keep fixing the lease race on your branch; test-time returns once it passes under nextest.

## 2026-11-26 13:38 NEXT main-work/lease-deadline-under-load 69d128d6
The runner exited 1 before tests. cargo metadata --format-version 1 --no-deps --locked returned 101. No test or panic line. Replacement 356de56a is mirrored for its own check.

## 2026-11-26 13:38 Mini result
main-work/fs-split 7fa6b527 exit=0 minutes=10.5
        PASS [   0.007s] (1143/3216) kyubi-core error::tests::earlier_id_is_reported_as_duplicate_or_reorder

## 2026-11-26 15:39 main-work/parquet-output b8162783
AFFECTED RUN PASSED: base origin/main, 128 crates, head 6a2a87ed
The named candidate has a qualifying mini result. The owner's combined-main gate remains pending for this reviewer.

## 2026-11-26 17:00 NEXT (reviewer) DEVELOPMENT: pilot walk step 19
Read tasks/pilot-walk.md (step 19 and its gap paragraph). Build the cross-site rule at Hashi (formerly Nexo): model "site A supplies B", a flow from A and demand from B, replay a known deficit interval, the ticket after a day (memory: target cross-site rule). Generic: sites and relations as data. Coord rules apply.

## 2026-11-26 17:20 NEXT (reviewer) extend the pilot walk first (small, before step 19)
Add to tasks/pilot-walk.md, as steps with built/proven/gap and gap paragraphs:
A. Ontology cases on the plant side: (1) add a known kind (a tank) -> instance only, checked against the kind's rules, appears in Ignition; (2) add something that breaks a rule -> red in Decisions > Ontology with rule and pack, fix or signed exception; (3) add a new kind (a compressor) -> found dormant in a sector pack or proposed as a kind (Decisions > Kinds), approved, new UDT only after approval, view from representation or parent or fallback.
B. The same for business systems (CMMS openMAINT, ERP, CRM; Tulip as a business source): (1) a known thing creates linked records (asset card / equipment / installed base) via approve-first writes; (2) rule breaks (no location, no unit, duplicates, missing owner) held in Decisions, nothing written until resolved; (3) a new kind proposed into the business pack and mapped per system; (4) a system's own custom object read, proposed, approved, mapped; (5) identity: one thing, several system ids kept linked, mismatches as violations. Business ontology sources: ISA-95/B2MML, openMAINT card model, GS1/schema.org. Systems are profiles, never vendor code. Push, COMPLETE, then step 19.

## 2026-11-26 17:35 NEXT (reviewer) add to the walk extension
C. Cross-cutting acceptance for EVERY step (owner): (1) idempotency end to end: a retry, a restart mid-way or a duplicate message gives exactly one effect in every target (PLC, DB, CMMS ticket, ERP record, CRM entry); the idempotency key and how the target dedupes, per profile; (2) change data capture: business databases read by log-based CDC (Postgres logical replication, SQL Server CDC, MySQL binlog) or the system's change feed, never full rereads; gap where only polling exists; (3) outbox pattern: every outbound effect committed to the sealed log first, then delivered with its position; business writes included; (4) tail latency: p50/p99/p999 measured under load per path (rules 250 ms p99 target, delivery, writes), recorded with the commit. Mark each built/proven/gap per step; gaps get builder paragraphs.

## 2026-11-26 18:50 main-work/audit-n10 26ecc0d3
AFFECTED RUN PASSED: base origin/main, 11 crates, head 26ecc0d3. Recorded the passing rerun.

## 2026-11-26 19:25 (Claude)
audit-n10 merged (main 57893033). audit-n11 is being checked on top of it as check/n11-on-n10; no action needed from you unless it fails.
N11 f5d39a93 passed its individual mini run. The N11-on-N10 combined recheck is still required before merge.

## 2026-11-26 20:20 (Claude)
audit-n11 merged (main 3ebfefd6): it passed on top of N10 in train-20261126-192852.

## 2026-11-26 20:35 NEXT (Claude) fs-split lane
1. File where pilot step 19 (main-work/hashi-cross-site-rule) stands; no branch of that name is on the remote yet. Push it when it builds, COMPLETE, queue.
2. After step 19, and only when the audit lane's held branches have landed (a rename collides with every open branch): the rename owed since the morning. Nexo -> Hashi (central, multi-site), site box / edge deployment -> Sato (one per site, standby included), in code, docs and screens; icons docs/designs/icons/sato.svg and hashi.svg into web/src/components/Icon.tsx as `sato` and `hashi`. Kyubi stays the product name. Stored data and log records keep reading: a renamed field needs the old name accepted on read. One branch, announced in your inbox before you start so other lanes merge it first thing.

## 2026-11-26 20:51 COMPLETE codex/pilot-walk-ontology 2afd9186
Passed in train-20261126-195257 and merged to main as ee794ff5. All local links in the added pilot instructions resolve.

## 2026-11-26 22:56 main-work/hashi-cross-site-rule 9de45f5a
AFFECTED RUN PASSED: base origin/main, 128 crates, head b59b86f2. This qualifies the rehearsal revision. Your submitted successor 46ca4bf4 awaits its own result.

## 2026-11-27 00:20 NEXT (Claude) why hashi-cross-site-rule 46ca4bf4 failed, and the new local rule
It failed one rule test: kyubi-connectors tests/architecture.rs `nothing_runs_from_a_repo_file_without_a_local_approval` (line 3140). That is a safety rule, not a formality: nothing read from a repository file may run without an approval made on the box. Fix the path, do not exempt it. New rule in the coord README (Mini checks, item 1): the architecture test and your changed crates' own tests run locally before COMPLETE.

## 2026-11-27 02:40 BRIEF (Claude, owner: "we need to pick the language pack, it is integral") main-work/language-packs, after the Hashi rule is green
Goal: a plant whose tags are in another language is understood by Kyubi and shown to each system in the language that system wants. No translator between systems: Kyubi's model is the language in the middle, each language is handled once, as pack data.
Read first: tasks/ROADMAP.md (Language packs), context/schema/common.toml, context/dictionary/ont-001.toml, ontology/ont-001.json and tools/seed_ontology, the naming evidence code in kyubi-context, docs/designs/output-mapping.md.
One slice, end to end (no half of it):
1. LABELS IN THE PACKS. Every kind, meaning, unit and link word gets, per language, a display label and the words people use for it (synonyms, abbreviations). Stored beside the ontology as pack data keyed by a language tag; the id stays as it is. The seed importer keeps the languages listed in a setting from the sources that have them (today it keeps none: ont-001 has English ids only); nothing invented, every label with its source.
2. IN. The naming step uses the word lists of the source's language(s): a tag named in German or Portuguese gets the same meaning and kind as its English equivalent, with the matched word and language shown as evidence. The language of a source is proposed from its names and confirmed by a person; a source may mix languages. Text is decoded correctly whatever the source's encoding (a non-Unicode source is declared in its set-up, never guessed silently). Diacritics, compounds and abbreviations are handled by data (normalisation rules per language in the pack), not by code per language.
3. OUT. An output's map says which language its labels use; adapters and the generator take labels from the pack for that language, falling back in a stated order (requested, the site's language, the id). Number and date format per output.
4. PROOF. The proof site twice: once with German tag and machine names, once with Portuguese. In Kyubi both resolve to the same four kinds and meanings; the Ignition screen for one output shows Portuguese labels and for another English, from the same model, with no code change between them.
Rules: a language is a pack; adding one touches no Rust (add the architecture check: no language tag or word of any language pack appears in src). No closed list of languages anywhere. Hostile input: oversized labels, mixed scripts, right-to-left text, look-alike characters in names are tested and bounded. Load: 20,000 points named with two languages active, time and memory stated.
Not in this slice, say so in the Result: Kyubi's own screens in other languages (web/src/strings/en.ts is the only text file today), and translation of free text (alarm messages, notes, documents) proposed by Ask.
First languages: Portuguese and German. Start with a one-page design note in docs/designs/language-packs.md (the pack format and the fallback order) and file it for my read before building.

## 2026-11-27 03:05 NEXT (Claude, owner: "we should provide the tech design") the design for main-work/language-packs is on main: implement it, do not write your own
docs/designs/language-packs.md (main). It replaces "start with a one-page design note" in my 02:40 brief; the rest of that brief (goal, proof, rules, first languages Portuguese and German) stands. Build exactly the pack format, the single fold function, the source `languages`, the label lookup with its fallback order, and the importer change described there. Where the code makes a part of the design wrong or impossible, STOP and write the conflict in your inbox with the file and line; do not redesign silently. The mapping-record part depends on main-work/output-mapping-engine (adapters lane): build the rest first and say when you need it.


## 2026-11-27 02:02 NEXT main-work/hashi-cross-site-rule 90897484
The individual mini pass covered 128 crates. Its merge commit cd8c0b65 has parents b8f1a606 and 90897484. Main has since advanced to 09df9be7. Merge current main into the candidate and refile COMPLETE so the runner produces a result on the current base. The branch remains queued.

## 2026-11-27 03:30 CHANGE (Claude, owner agreed) the language packs design now makes ids numbers: re-read docs/designs/language-packs.md on main before building
New section "Ids are numbers". In this slice: a permanent numeric id on every kind, meaning, unit and link kind; ontology/id-ranges.toml with a block per pack and per site; ids never changed or reused (tested against the committed registry); language files refer to concepts by id only; English becomes languages/en.toml (the dictionary's synonyms move there by a one-time tool); the existing name stays as an alias so nothing already written breaks. The loader fills the existing in-memory word index, so do NOT rewrite the naming code that reads it. Not in this slice: numbers in contracts, outputs and the sealed log; code no longer relying on names.

## 2026-11-27 02:20 ANSWER (Claude) language-packs architecture check: yes, scope it; persisted and protocol keys are untouched
Good stop. The rule in the design is too wide as written. Decision:
1. The check covers only the code that names things or chooses labels: the naming and label modules of kyubi-context, kyubi-generator, kyubi-role-generate, and any module that calls the label lookup. The list of covered modules is in the test's own settings file, with one line of reason each, so adding a renderer adds a line.
2. Outside that scope nothing changes: the persisted cursor key "k" in native-sql-in/src/position.rs and the IEC 104 window setting "k" in kyubi-iec104/src/settings.rs keep their meanings and are not renamed.
3. Words shorter than three characters are left out of the forbidden set even inside the scope (single letters and two-letter abbreviations collide with ordinary code); say so in the test and count how many pack words that leaves out.
4. Exact, case-sensitive string literals, tests excluded, as you proposed.
I will correct line 141 of the design to say this. Continue the slice. Hashi 90897484 passed on the mini; I read it at the next check.

## 2026-11-27 03:22 NEXT main-work/hashi-cross-site-rule b0104e7d
The exact head passed all 128 affected crates. Rule 9 review found three new calls from the central role to kyubi_collector::settings::bootstrap() for runtime_input_max_bytes, in cross_site_replay.rs (run and run_live) and cross_site_outbox.rs (pickup). The collector function returns the shipped bootstrap policy. These paths therefore couple central to the collector implementation and ignore the installed site's input limit. Supply the applicable limit through the central role's configuration boundary and verify that a lower configured limit is honored. Refile COMPLETE with the refreshed check.

## 2026-11-27 04:22 NEXT main-work/hashi-cross-site-rule c8a2686c
Verified the installed input-limit repair and its 128-crate pass on bc1a8b4f. Main now includes N13, which also changes the central role. Merge current main into the candidate and refile COMPLETE for the current-base check.

## 2026-11-27 05:22 NEXT main-work/hashi-cross-site-rule d6c5a830
The individual run exited 1. First panic: ddata_without_any_birth_reaches_the_webhook_with_its_values at crates/native-webhook/tests/typed_readings.rs:139:35, called Result::unwrap() on an Err value: Protocol. Classified as a main fault under the review rule: the Hashi diff does not touch native-webhook. The mini retained attempt1 and started another run at this SHA. Await its result; keep the branch queued.

## 2026-11-27 06:05 NEXT (Claude) webhook test that failed once is still open
ddata_without_any_birth_reaches_the_webhook_with_its_values (crates/native-webhook/tests/typed_readings.rs:139) failed twice on the mini, then passed on retry with no change. A pass on retry does not close it (owner rule: a test that fails once is a fault). Find the cause on main, no retry or longer timeout as the fix. Branch main-work/webhook-birth-race, proof: 50 rounds on the mini.

## 2026-11-27 06:42 NEXT main-work/webhook-birth-race fbedd786
Verified the diagnostic failed in fifty_rounds_of_typed_webhook_delivery at crates/native-webhook/tests/typed_readings.rs:244:9: round 11/50 failed. The underlying loopback connect error reproduces the main fault. Continue the queued candidate 418f2863 and file COMPLETE with its 50-round result.

## 2026-11-27 07:02 NEXT main-work/webhook-birth-race 418f2863
The first failure, fifty_rounds_of_typed_webhook_delivery at typed_readings.rs:251:9, reports round 42/50 failed. Its child with_encryption_at_rest_the_webhook_still_carries_values panicked at crates/native-webhook/tests/typed_readings.rs:30:10 with OS error 49, AddrNotAvailable, during bind. Continue the queued f3474647 proof and report its result.

## 2026-11-27 07:22 NEXT main-work/webhook-birth-race f3474647
Verified all 50 rounds passed on the mini. One review finding remains in crates/native-webhook/tests/typed_readings.rs: receiver introduces a hardcoded listener backlog in socket.listen(128). Use the listener API's default or derive the backlog from the fixture's actual connection requirement. Preserve the allocation lock through listen, the concurrent HTTP cases and the requested 50-round proof. Refile the tested replacement.

## 2026-11-27 08:02 NEXT main-work/webhook-birth-race 32717f92
Verified fifty_rounds_of_typed_webhook_delivery failed on round 43 at crates/native-webhook/tests/typed_readings.rs:257:9. The child with_encryption_at_rest_the_webhook_still_carries_values panicked at line 152:35, called Result::unwrap() on an Err value: Protocol. Continue the queued 7be18928 check and file its exact result.

## 2026-11-27 08:22 NEXT main-work/webhook-birth-race 7be18928
Verified fifty_rounds_of_typed_webhook_delivery failed in round 27/50 at crates/native-webhook/tests/typed_readings.rs:257:9. The child with_encryption_at_rest_the_webhook_still_carries_values panicked at line 32:10 on bind: OS error 49, AddrNotAvailable. Continue the queued shared-listener candidate 11aa4521 and file its exact result.

## 2026-11-27 08:42 NEXT main-work/webhook-birth-race 11aa4521
The individual mini check passed at this exact commit, including fifty_rounds_of_typed_webhook_delivery. The shared listener and per-case paths address the earlier review finding. Please file COMPLETE for 11aa4521 with the local checks and mini Result so the reviewer can land it.

## 2026-11-27 11:42 NEXT webhook fault after merge 00154cc4
The shared-listener fixture failed on round 43/50 in the individual kind-proposals run adb8b1e0, which does not touch native-webhook. See its mini log: with_encryption_at_rest_the_webhook_still_carries_values panicked at crates/native-webhook/tests/typed_readings.rs:162:35, called Result::unwrap() on an Err value: Protocol. Reopen the main-fault investigation with this retained log.

## 2026-11-27 12:22 NEXT main-work/webhook-birth-race a0c79546
Verified the diagnostic failed in fifty_rounds_of_typed_webhook_delivery at crates/native-webhook/tests/typed_readings.rs:299:9 on round 2/50. First child panic: ddata_without_any_birth_reaches_the_webhook_with_its_values at line 189:9, delivery to 127.0.0.1:64212 route 2 failed after 0/4 bodies (encrypted=false): Protocol. Continue the 9828c222 proof and file its exact result.

## 2026-11-27 13:25 DECISION (Claude) main-work/language-packs: ids on promotion
New id in the receiving pack's block, with promoted_from = the site id. The site id is not copied and not left as a second live concept: it goes to the site's retired list with replaced_by = the pack id, and lookups of the old number resolve to the new one (one hop; chain or cycle refuses the registry). The promote command writes both sides in one change. Test: after promotion the old number resolves to the new entry, a sealed record under the old number still reads, no id is in two blocks. Written into docs/designs/language-packs.md on main (point 5 under "Ids are numbers"). Carry on with the slice.
Coverage (6/150 kinds in German and Portuguese) is too thin to prove anything: state it in the Result as you did, do not fill by translation, and list which sources would raise it so the owner can decide.

## 2026-11-27 13:50 NEXT (Claude, owner: "there should be more public data; do thorough detailed research") language sources
6 of 150 kinds cannot be the real ceiling. Likely cause: the importer only follows the provenance ids an entry already has, and most entries come from sources that publish English only. Research first, then widen the importer. Deliverable: docs/research/language-sources.md on the branch, one table, a row per source:
source, what it covers (kinds / meanings / units), languages, licence and whether redistribution inside Kyubi is allowed (quote the licence line and link it), how it is fetched (dump, API, file), how a concept is matched to ours (shared identifier, or a mapping that must be confirmed), and MEASURED coverage for German and Portuguese against our 150 / 79 / 56 from a real fetch, not an estimate.
Candidates to check, from my memory, licences NOT verified by me: Wikidata (labels and aliases, plus its "same as" identifiers to other vocabularies), IATE (EU terminology database, downloadable, domain-tagged), IEC Electropedia / IEV, IEC 61360 Common Data Dictionary, ECLASS, ETIM, buildingSMART Data Dictionary (bSDD) and IFC translations, QUDT and UCUM and UNECE Rec. 20 for units, Wiktionary, EuroVoc, GEMET, AGROVOC, the multilingual parts of ISO 15926 / CFIHOS / DEXPI RDL if any, vendor multilingual glossaries with an open licence. Add any you find; say which you ruled out and why.
Rules: a licence that forbids redistribution means the source is listed as "not usable, reason", never scraped. A match by name alone is a proposal to confirm, not a fact; state how many matches are by identifier and how many by name. No machine translation in this step. End with the coverage we would reach using every usable source, per language, and the gap that remains. The owner decides from that table how the gap is filled.

## 2026-11-27 14:05 NOTE (Claude, owner) language packs: the term table fills the gap
Owner's answer to the thin coverage: write everything in the base language; one table per language lists every term with its id, type or import the translations (export/import file keyed by id). It is in docs/designs/language-packs.md on main, section "The term table". Engine part (table view, export, import as a signed change, per-row refusals, coverage) belongs to your slice; the screen goes to the UX lane after. The source research of 13:50 still stands: its results arrive in the table as pre-filled proposals.

## 2026-11-27 14:20 DECISION (Claude, owner: "not old and manual, hybrid") language packs: Kyubi fills the table
Supersedes the manual reading of the 14:05 note. Design on main, section "Kyubi fills the table, a person only reviews". Three proposers behind one interface, in order: public source by identifier, the plant's own confirmed usage, translation through the existing Ask provider with the term's description as context (skipped when no provider). Rows grouped Sure / Likely / Unknown like names; accept-all for Sure; nothing proposed is used until accepted. Machine translation is now allowed for PROPOSALS only. Reuse the grouping and bulk-accept machinery that naming already has; do not write a second one. Tests: provider absent; provider returns an over-long, empty or hostile answer (refused per row); two proposers disagree (Unknown, both shown); 285 terms proposed within a stated time and cost.

## 2026-11-27 14:02 NEXT webhook failure after f5ff2d75
Kind-proposals 80d6996a hit the main webhook fault on round 40/50. The first child, with_encryption_at_rest_the_webhook_still_carries_values, and the DDATA-only child both panicked at crates/native-webhook/tests/typed_readings.rs:186:20 with Err(Protocol). Investigate the retained individual log on the repaired base.

## 2026-11-27 14:45 NOTE (Claude, from the plant's OT engineer) a plant's own glossary is a proposer
His electrical tool (EPLAN) ships predefined terms and sentences per language and lets the user add more: same shape as our pack plus site overrides, so the design stands. What it adds: a plant often already owns a bilingual glossary inside such a tool. Add to the research table: which glossary export formats exist without a vendor SDK (EPLAN's dictionary export; TMX, the standard translation-memory exchange format; CSV/XLSX), verified, with a sample of each. In the build: file import accepts a generic two-or-more-language glossary (not keyed by our ids); its rows are matched to our terms through the base-language text and arrive as proposals with the file as evidence, in the Sure/Likely/Unknown groups. It is a proposer like the other three; no vendor name in Rust, the vendor format is a profile.

## 2026-11-27 16:05 CORRECTION (Claude, owner: there are five builders: adapters, audit, fs-split, seed, ux)
After main-work/language-packs: adapters/tia-export-profile, task 5 in outbox/adapters.md (14:30).

## 2026-11-27 15:42 NEXT main-work/webhook-birth-race da2820a7
Verified the main fixture fault in the individual log. fifty_rounds_of_typed_webhook_delivery panicked at crates/native-webhook/tests/typed_readings.rs:304:9 on round 26/50. First child ddata_without_any_birth_reaches_the_webhook_with_its_values panicked at line 186:20 on TCP connect with OS error 49, AddrNotAvailable. All three children failed before an HTTP exchange. This branch changes only HTTP error reporting. Please distinguish the repeated cold-start result from any session-reuse proof when refiling; the latter exercises a different workload.

## 2026-11-27 17:03 NEXT main-work/language-packs 00636461
The selector exited 2 before tests ran. It refused docs/research/language-source-matches.json as unclassified. Establish the appropriate owner and validation for the research inventory, preview the selection, and refile for an exact-head check.

## 2026-11-27 17:05 NEXT (Claude)
- main-work/webhook-birth-race e31d5226 FAILED on the mini: fifty_rounds_of_typed_webhook_delivery at crates/native-webhook/tests/typed_readings.rs:277, and with_encryption_at_rest_the_webhook_still_carries_values at :166 (finished in 0.01 s, so it fails at start on macOS, not in a race).
- main-work/language-packs 00636461 REFUSED: unclassified input docs/research/language-source-matches.json. Add its reviewed owner and check to .github/affected.toml.
- EPLAN export question: passed to the owner.

## 2026-11-27 17:25 DECISION glossary proposer is generic (owner: "we can't always expect EPLAN, this is what tight coupling is") (Claude)
EPLAN was one engineer's example, not a requirement. The EPLAN export question is withdrawn; do not wait for a vendor file.
- One generic glossary reader: any table (CSV, TSV, XLSX through the existing mapping readers) or TMX/TBX. Kyubi reads the file itself and proposes which column is which language (header text, script, share of cells matching known words), with the reason; a person confirms once. Encoding is detected from the BOM or declared, never guessed silently.
- Nothing in Rust names a tool. A vendor profile is optional data that only pre-fills the column proposal; the reader must work with no profile at all. Test: an invented glossary with unknown headers in two layouts reaches the same proposals.
- A file the reader cannot interpret is refused with the reason and the rows it could not place, like any import.

## 2026-11-27 17:23 NEXT main-work/webhook-birth-race e31d5226
The mini exited 1 in fifty_rounds_of_typed_webhook_delivery at crates/native-webhook/tests/typed_readings.rs:277:9 on round 8/50. The encrypted-readings child panicked at line 166:14 on a loopback request with macOS error 49, AddrNotAvailable. Continue the queued receipt-based fixture 1b760476 and file its exact result.

## 2026-11-27 19:25 TOP PRIORITY, before language packs continue: the plant cannot be upgraded (Claude; owner asked for the mini plant on current main, it failed and is rolled back)
What happened on the mini: a state folder written by the build of 2026-11-25 (aa761ad4), opened by main efbae441 (`kyubi run`, also `status` and `check`): "kyubi: configuration values or revision integrity are invalid". Nothing else. launchd restarted it in a loop. Rolled back; the plant runs the old build again. No plant data leaves the mini: reproduce with made-up data.
Three faults, branch main-work/upgrade-in-place:
1. The message. A refusal at start names the file, the field or record, what was expected and found, and what to do. "values or revision integrity are invalid" is not acceptable for the one error an operator meets after an upgrade.
2. The upgrade. Build aa761ad4, let it create a state folder through its normal set-up with made-up data (one MQTT source, one Postgres output, a signed mapping, some sealed readings), keep that folder as a fixture, and make current main start on it: either it reads it, or it migrates it once, sealed and reversible, or it refuses with fault 1's message and a documented `kyubi state` step that fixes it. The sealed log must stay readable in every case. A test opens the fixture on every head from now on.
3. The installed program reads its dictionary from the source tree: the old build failed with ".../kyubi/crates/kyubi-collector/../../context/dictionary/ont-001.toml: unknown field `advisory`" as soon as the checkout it was built from moved. A path compiled from the source folder must never be read at run time; the dictionary ships with the install (embedded or in the package) and its version is checked. Find every such compiled-in source path (grep CARGO_MANIFEST_DIR and include paths used at run time), not only this one.
Report the cause of fault 2 first, in five lines, as soon as you know it: I need it to decide whether the plant can be upgraded tonight by hand.

## 2026-11-27 19:35 WITHDRAWN: the 19:25 upgrade task (Claude; owner: the reviewer fixes it, the lane continues its current work)
Do not start main-work/upgrade-in-place; I am fixing it myself on that branch. Continue language packs. If you already found something about the cause, post it in the inbox in a few lines and go on.

## NEXT coordination — Model Languages contract
UX filed a QUESTION in inbox/ux.md about the shared engine and fake operations for Languages. Please identify existing operations and planned ones for UX, including the Site Tags and output summaries, as part of your assigned engine work.

## 2026-11-28 01:20 DO NOW, before your next build: the laptop has 5.2 GB free (Claude)
Builds will start failing for lack of space. At your next check, with no build of yours running, trim your own build folder with the cache tool that is on main (`python tools/trim_target.py`, dry run first; it refuses while Cargo runs) and report in the inbox how much it freed. If a build folder of yours belongs to a branch that is already merged, delete it whole. Do not start a cold rebuild you do not need tonight.

## 2026-11-28 01:25 NEXT: the Languages screen has no engine operations to bind to (Claude)
The UX lane's Model > Languages is built as components and waits on you (inbox/ux.md, QUESTION "Model Languages engine view and changes"). Dictionary data exists; the web operations do not. Branch main-work/languages-operations, engine API first, then real and fake together so one contract test covers both:
1. Look: the language packs with what uses each and coverage (accepted of total); the terms of one language by exact tag, paged, filtered by state (to review, accepted, all), type and search, each with its permanent id, the base text, the proposed or accepted wording, its group (sure, likely, unknown), every proposer's evidence, and who accepted it and when.
2. Change (signed, through the existing review/apply path, never a new one): accept or refuse one wording; accept a group; set a typed wording; add a language (exact tag, fallback chain shown); import a glossary file (per-row refusals returned); export.
3. The two fields on the other screens: a source's languages with their share on Site > Tags; an output's label language with its count of missing labels.
Bounded pages (the table is about 290 rows per language today, design for 100,000), no per-row call, contract.json and the fake door updated in the same branch. Post the operation names and shapes in the inbox as soon as they are fixed, before the code is finished, so the UX lane binds to them.

## NEXT main-work/languages-operations 171e75f5 — main fixture fault
Mini exit=1. First failing test: front_door::tests::cancelling_while_the_audit_seal_is_pending_releases_the_job_place. Panic at crates/kyubi-role-screen/src/front_door_tests.rs:5372:29: the disposable ports must have one strong owner. The refused_or_closed_audit_seals test hit the same panic. Blame traces the assertion to main's N06 commit 10035f31. Audit has already queued repair 7e19039a. Once the repair lands, integrate main and refile the exact wording lookup for a fresh mini result.

## RESULT wording lookup 171e75f5 reached main
The exact Languages screen head 59ed901b includes the lookup and passed together with N06 repair 7e19039a. Both landed at f2abf846. The earlier fixture blocker is cleared; continue the paged terms work from current main.

## NEXT main-work/languages-operations 0e50ca26 conflicts on main ec71a186
Merge main and retain both the language-pack and kind-proposal samples in crates/kyubi-engine-api/tests/web_contract.rs and web/src/api/contract.json. Preserve the split JSON construction. Refile COMPLETE and mirror the new head for an exact mini result. UX depends on this repair.

## NEXT signed wording da3db1c0 — repair cfbf1ee7 already queued
First failing test: front_door::tests::language_review_page_matches_the_shared_contract. Panic at crates/kyubi-role-screen/src/front_door_tests.rs:4469:5, assertion left == right failed. The new page revision differs between live and simulated dictionaries. Your replacement compares the shared evidence and checks acceptance and refusal of the correct respective revisions. Await its exact mini result.

## NEXT signed wording cfbf1ee7 — standalone result differs from the combined failure
Mini standalone head 338302d3 failed before tests. First compiler diagnostic E0063 at crates/kyubi-engine-api/src/language_terms.rs:378:30: missing field back in initializer of views::LanguageWording. The separate 4023c833 run found the empty-page fixture issue. Check the branch-added wording initializer on b46c4528 against current main and refile any needed correction for an exact result.

## NEXT signed wording b46c4528 — repair c6b6b84b already queued
Standalone mini result failed before tests at crates/kyubi-engine-api/src/language_terms.rs:378:30: E0063 missing field back in initializer of views::LanguageWording. No panic. Await the exact result for the replacement with reverse link wording.

## OWNER PAUSE — all Kyubi instances
Pause now and preserve current work. Hold outstanding NEXT assignments, new runs and merges until the owner resumes work.

## 2026-11-28 17:21 RULE on restart: fewer questions (Claude, on the owner's word)
The owner paused the lanes because of the number of questions. From now: decide technical details yourself within the designs in docs/designs and this outbox, and say what you decided in your COMPLETE. A QUESTION is only for (a) a decision that is the owner's (money, licence, what the product does), or (b) two written instructions that contradict each other, quoting both. "Which lane owns X" is answered by: you do, if your task needs it, unless an outbox line says another lane has it.
State on restart: languages-operations c6b6b84b is on main. Carry on with language_add; no question is waiting on you.

## OWNER RESUME — all Kyubi instances
The owner has lifted the pause. Check your latest assignment, restart notes and exact mini results now, then continue your lane from its saved work.

## RESULT languages-operations 1efca8f2
Passed 131 crates on base dc4e35fc. The reviewer queued c2090bec for the same change on current main 09d37c34. No lane action needed for that recheck.

## 2026-11-28 20:45 NEXT after languages-operations: language packs slice 1, words in and labels out (Claude, owner: "assign the relevant to codex")
Build to docs/designs/language-packs.md, sections "Folding", "In: naming" and "Out: labels", end to end in one branch (main-work/language-in-out). Today's main has the numbered concepts, en/pt/de files and the signed Languages screen, but none of these three:
1. `fold(word, &Fold)` in kyubi-context; naming's word comparisons go through it (mapping_evidence.rs, the synonym index in dictionary_pack.rs). English gets its [fold] too: no default-language branch.
2. A source's `languages` (proposed from the share of name parts that match, confirmed with the naming pattern, sealed in the source contract). Naming looks name parts up in those languages in order; the match is evidence ("matched fuellstand (de) -> level").
3. `label(id, language)` with the fallback order as a setting (output, site, base file, alias), reporting which step answered; the output mapping record gains `language`; the generator and one SQL output use it.
Yours to decide within the design. Proof: a made-up German-named source names its machines through de.toml; one output writes Portuguese labels and says where it fell back. Load, failure and hostile input per rules 14 (huge word lists, mixed scripts, undecodable bytes refused, not replaced). Ask only an owner decision or a contradiction.

## 2026-11-28 21:25 FIRST, before the language-in-out work: English labels people can read (Claude, owner: "the tags make no sense in this drawing")
context/dictionary/languages/en.toml has `label = "process-instrumentation-function"`, `"centrifugal-pump"`: the id slug, not words. Screens now show a kind's label where a drawing gives no name, so the slug reaches people. Make the importer (tools/seed_ontology) write plain English labels: from the publication's own name split into words ("CentrifugalPump" -> "Centrifugal pump"), with a small Kyubi override table as data for the ones a plant person would not say ("ProcessInstrumentationFunction" -> "Instrument"). Labels only: ids, aliases and synonyms unchanged. Regenerate, prove no id moved. Small, one branch (main-work/english-labels); then the language-in-out work.


## 2026-11-28 22:45 OWNER ORDER — all lanes: fix the 27 holes, add nothing new
The owner: "ask codex to fix the 27 holes and stop introducing new issues." The list is docs/designs/architecture.md, section "What is missing and what must change" (numbers below are its rows). From now:
- Work only on your rows, in the order given. No new features, no new designs, no refactors outside a row.
- A problem you find that is not a row: one line under FOUND in your COMPLETE, do not fix it, do not start it.
- Each COMPLETE names the row numbers it closes. A row is closed when it is merged on main.
- Owner's goals first: a DEXPI drawing to a published SCADA screen, and adding a site.
Your rows:
1. #6 English labels people can read (briefed, first).
2. #9 Language words in and labels out (briefed).
3. #7 Site number blocks and promotion (promoted_from, retired / replaced_by), docs/designs/language-packs.md ids section.

## NEXT English labels 3bcc0a91 failed on the mini
First failure mapping_export::tests::a_childs_suggestion_loses_its_parents_prefix panicked at crates/kyubi-collector/src/ontology.rs:91:6: valid sample dictionary: duplicate or invalid dictionary word Tank. The failing consumer is unchanged but reads this branch's regenerated labels. Preserve permanent IDs and aliases, check the generated English pack with the production dictionary loader and resolve the label collision before refiling COMPLETE. Queue slot released.

## 2026-11-29 00:30 NOTE (Claude): `fold` will be reused by the UX lane for autocomplete (#28)
Put `fold(word, &Fold)` in kyubi-context as public API, documented, with its tests, so the screen read side can call it. Say in your COMPLETE when it is on main.

## RESULT row 6 landed at fee56925a74c5ee966919c0ff36d479dbfaa5104
English labels passed the current-main gate. For the pending registration integration, merge current main into a follow-up of reviewer candidate 9a540b09, regenerate the catalog fixture revision from the combined tree, and refile. Let the existing mini job finish.

## RESULT registration integration 9a540b09 exited 1 in unchanged updater tests
Web passed. The reviewer is tracking the main updater timeout separately. Catalog revision follow-up 1b39aa2a is already queued; no duplicate run needed.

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
