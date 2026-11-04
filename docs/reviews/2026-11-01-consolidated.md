# Selvedge consolidated review

Reviewed 1 November 2026 against `/Users/leovin/Desktop/Rosettalight`, HEAD `aca2a0f`.

This combines the codebase, mapping-workbook, and demo-reference reviews. It supersedes the earlier separate lists. It is a review, not a claim of exhaustive correctness or a production certification. No application fixes were applied.

## Assessment

The architecture is sound: domain logic is separate from adapters, OPC UA access is constrained to read operations, and WAL fault injection, contracts, property tests, and independent known-answer fixtures target meaningful risks. Recent workbook changes improve the review workflow substantially.

The main remaining debt is at boundaries: propagating failure to callers, keeping mapping activation and audit history consistent, accounting for decoded memory, and making filesystem persistence match success messages. Address these before adding more integration paths.

## A. Confirmed code findings

"Reproduced" means exercised with the existing CLI or a focused probe in temporary directories. Other findings are from implementation inspection. Power-loss behavior was not physically tested.

### C01 — P1: Oversized records disappear from the sealed history

- Location: `crates/selvedge-bin/src/run.rs:327`.
- Evidence: `Batcher::next_batch` returns the rejected record in `OversizedRecord`; the pipeline prints an error and continues without sealing a corresponding gap or failing.
- Impact: a received value can be absent from the log without an explicit loss record. A later valid reading does not reveal that omission.
- Fix: define a deliberate oversized-record policy. Either seal a channel-specific loss record before continuing, or stop recording with a nonzero exit. Preserve the rejected record's identity and timing.
- Acceptance: inject a payload above the batch limit between two normal values; verify an explicit sealed loss record or a clearly failed process, never unexplained success.

### C02 — P1: Terminal source failure looks like successful shutdown

- Locations: `crates/selvedge-bin/src/run.rs:262`, `:285`.
- Reproduced: a source with missing client certificates recorded zero values, printed a normal stopped summary, and exited 0. Source errors and feeder task failures are logged but not propagated as run failures.
- Impact: supervisors and operators can believe recording completed normally when the configured source never operated. With multiple devices, loss of one device can remain a log-only condition while others continue.
- Fix: distinguish requested shutdown, retryable connection trouble, and terminal source failure. Return structured feeder outcomes and define an explicit degraded-service policy.
- Acceptance: missing credentials, terminal configuration errors, and a panicking feeder must produce the agreed failure/degraded outcome; Ctrl+C should remain successful.

### C03 — P1: Queue byte accounting is not a decoded-memory bound

- Location: `crates/selvedge-connectors/src/opcua/queue.rs:74`.
- Reproduced: 100,000 Boolean elements encoded to 100,005 bytes but their `Vec<Variant>` allocation occupied 3,200,000 bytes. The queue uses encoded length plus a fixed slot size.
- Impact: arrays can consume roughly 32 times the counted payload budget in this example; a slow consumer can exhaust memory despite the configured cap.
- Fix: account conservatively for decoded allocations, capacities, array element storage, and nested objects. Consider a per-value limit as well as a total queue limit.
- Acceptance: test Boolean/byte arrays, nested values, large strings, structures, and sustained slow consumption; measure actual memory alongside logical counters.

### C04 — P1: Mapping activation and audit recording are not one recoverable operation

- Locations: `crates/selvedge-bin/src/mapping_import.rs:336`, `:355`, `:298`.
- Reproduced: holding the mapping-history WAL lock caused import to activate the new bundle and then fail its history append. Releasing the lock and retrying returned "unchanged"; no history manifest or entry was created.
- Impact: an effective mapping change can permanently lack the promised audit record.
- Fix: stage an import transaction with a stable ID, bundle identity, and recoverable audit state. Recovery/retry must reconcile activation and audit without duplicating events or losing evidence. Simply moving the append earlier creates the inverse failure and is insufficient.
- Acceptance: inject interruption/failure before and after staging, audit append, and activation. Every effective change must reconcile to exactly one identifiable audit event.

### C05 — P1: Mapping bundle publication is atomic but not fully crash-durable

- Locations: `crates/selvedge-bin/src/mapping_export.rs:407`, `crates/selvedge-bin/src/mapping_bundle.rs:100`.
- Evidence: the helper syncs temporary file contents, renames them, and returns without syncing the containing directory. Bundle-directory creation and publication of `current` also lack the necessary directory persistence ordering.
- Impact: after power loss, a reported-successful import can lose directory entries or expose a pointer without all required persisted entries. Atomic rename alone does not establish durable publication.
- Fix: persist bundle contents and their directory entries before publishing the pointer; persist the pointer's parent and any newly created parent directories. Surface synchronization errors.
- Acceptance: fault-inject each persistence boundary and verify reopen selects a complete durable version. Process-kill tests alone are insufficient evidence for power-loss ordering.

### C06 — P2: WAL close suppresses final acknowledged-head failures

- Location: `crates/selvedge-wal/src/writer.rs:539`.
- Evidence: `record_acked_head` discards both the worker result and `write_acked` result; `close` returns no result. The pipeline can subsequently report successful shutdown.
- Impact: synced segment contents may exist while the final ACKED marker is stale or missing; detached readers can remain behind, and the caller cannot enforce its final checkpoint guarantee.
- Fix: return and propagate `Result` through checkpoint/close. Keep alarm delivery available until the final checkpoint has completed.
- Acceptance: inject final ACKED write, sync, rename, and directory-sync failures; assert non-successful completion and visible diagnostics.

### C07 — P2: Fresh mapping import fails before creating its state folder

- Location: `crates/selvedge-bin/src/mapping_import.rs:135`.
- Reproduced: import into a previously nonexistent state directory failed opening `mapping.csv.lock`, before bundle storage could create directories.
- Fix: create the required state directory before opening its lock, preserving the read-only contract of `mapping check`.
- Acceptance: first-run export/check/import with an absent state directory must work without first running the recorder or creating files manually.

### C08 — P2: Conflicting equipment classifications pass validation

- Locations: `crates/selvedge-core/src/mapping_rules.rs:389`, `crates/selvedge-bin/src/model_show.rs:83`.
- Reproduced: two confirmed signals for the same site/area/unit/equipment, one classified as tank and the other as pump, passed `mapping check` with no problems.
- Impact: the model groups by equipment name and class, so one asset can become multiple apparent assets. Equipment summary takes the first nonempty class rather than exposing the conflict.
- Fix: validate shared attributes against a canonical asset key and report both conflicting rows. Apply consistent normalization in validation, summaries, and model rendering.
- Acceptance: conflicting classes and differently cased/spaced spellings of the same asset must have predictable, consistent treatment across all views.

### C09 — P2: Read-only commands trigger migration writes

- Location: `crates/selvedge-bin/src/state.rs:34`.
- Reproduced: `model show` moved a legacy mapping from the configuration directory into the state directory. `mapping check` also reaches this side-effecting lookup helper.
- Impact: inspection/checking can move runtime state without an explicit migration operation or migration-wide lock.
- Fix: separate pure path lookup from explicit migration. Readers should support the legacy layout without moving it; migration should be locked and recoverable.
- Acceptance: compare filesystem contents before and after all advertised read-only commands on both layouts.

### C10 — P2: Non-ASCII `--since` input panics

- Location: `crates/selvedge-bin/src/cli.rs:317`.
- Reproduced: `selvedge read --since é` panicked because a byte-index split landed inside a UTF-8 character.
- Fix: parse recognised ASCII suffixes using safe suffix/character operations and return a normal argument error for everything else.
- Acceptance: property-test arbitrary Unicode input for no panics; retain duration and record-number boundary tests.

## B. Workbook and model improvements

These are remaining design or verification tasks, not assertions that the original workbook still matches the current generator. `/Users/leovin/Desktop/demo.xlsx` was reviewed earlier; regenerating a workbook is necessary to assess the latest generator visually.

| Item | Remaining concern | Recommendation |
| --- | --- | --- |
| W01: terminology | Signal and Measures remain closely related concepts for a first-time user. | Put a concrete example next to the help: Signal = "Discharge pressure"; Measures = "pressure." Explain which is an asset-specific name and which is a vocabulary term. |
| W02: confidence | Confidence measures filled-in parts and availability of source units; it does not independently prove semantic correctness. | Describe it as suggestion completeness/heuristic confidence. Explain limits before promoting bulk approval of High rows. |
| W03: validation visibility | Required-cell highlighting is a preliminary check, not all import validation. A clean-looking sheet can still contain duplicate paths, contradictory assets, or invalid ranges. | Clearly label workbook checks as preliminary and make the CLI report actionable with sheet, row, tag, and field. Keep one authoritative validation implementation. |
| W04: bulk actions | **Passed 2026-11-01.** Verified in native Excel: filtered fill-down, filtered paste, sort, and a row's own No surviving an equipment-summary Yes. | Test real Excel filtered selections, paste operations, sorting, protection, and precedence. Document the verified exact selection steps, not assumptions about keyboard shortcuts. |
| W05: scale | Workbook import joins technical rows by repeated linear lookup; multiple mapping routines also repeatedly scan collections. | Benchmark realistic site sizes first, then index by stable tag/asset identity where measured costs justify it. Include repeated equipment names across devices/sites. |
| W06: provenance | Export context and history counts help, but the audit event does not identify the exact activated bundle by content hash. | Record transaction ID, bundle/version identity, and a canonical content digest with approval provenance. Distinguish importer identity from who reviewed individual rows. |
| W07: lifecycle | Operators need a supported correction, rollback, and vocabulary-change workflow, not just first import. | Document how to restore a prior bundle through an audited new activation, handle renamed/deleted PLC tags, and migrate renamed ontology terms. |

## C. Demo and command-reference corrections

Source: `/Users/leovin/Downloads/Selvedge Demo and Command Reference.md`.

| Item | Problem | Correction |
| --- | --- | --- |
| D01 | `--by <your name>` is unsafe to copy directly into a shell. | Use a quoted example, e.g. `--by "Leo"`. |
| D02 | Ontology snippets use `meaning`; schema requires `description`. The example synonym `storage tank` also violates the current letters-only rule. | Validate all documentation JSON against the shipped schema. Decide deliberately whether phrase synonyms should be supported. |
| D03 | The reference claims a child class inherits everything from its parent. | Current code carries classification relationships; it does not implement that inheritance. Remove the claim or specify and implement the intended semantics. |
| D04 | "Verify proves nothing was altered" exceeds what local hash chaining establishes. | Explain verification against available checkpoints and the need for a trusted external reference to detect a complete rewrite of local data and markers. |
| D05 | Deleting the demo workbook does not reset mappings, rules, proposals, bundles, or audit history. | Use a dedicated demo configuration and state directory. Provide a reset procedure confined to disposable demo state. |
| D06 | The text suggests `model show --demo-plant`, which is not a supported option. Generic export examples also omit the required source selection. | Publish exact commands: `--device X` or `--demo-plant` where required. Explain which model views can display demo mappings directly. |
| D07 | Zero alarms in the overnight summary does not establish uninterrupted recording. ADR 0008 records host-sleep/session interruptions. | Include environment, gap counts, interruptions, and recovery results alongside duration, records, memory, and hash verification. |
| D08 | The demo changes a pump's class to lyophiliser as a vocabulary example. | Use an asset whose intended class is genuinely unknown, or clearly identify the edit as a disposable demonstration. Avoid teaching semantically wrong mappings. |

## D. Earlier findings now resolved or substantially addressed

Do not keep these on the open bug list:

- Cleared visible workbook values no longer restore hidden status/range fallbacks.
- Site rules now require explicit valid answers instead of defaulting to Yes.
- Use it? is beside the PLC tag, and both columns are frozen.
- Exporter-suggested exclusions remain suggestions rather than automatic No decisions.
- Workbook styling is simpler; context, progress, and preliminary needs-fixing information have been added.
- Site rules are presented as advanced, with an example and impact reporting.
- Concurrent exports use locks and unique temporary files instead of sharing a fixed `.tmp` filename.
- Mapping and rules are grouped into versioned bundles. C04 and C05 are the remaining audit and persistence limitations, not a claim that the original separate-file implementation remains.
- Certificate-expiry checks now precede incoming readings, removing the earlier starvation ordering.
- Queue accounting now includes structured encoded payloads. C03 is a remaining decoded-allocation problem, distinct from the former fixed-256-byte allowance.
- A runnable recording pipeline, read/verify commands, model views, and mapping history now exist; the earlier empty-main finding is obsolete.

The HTTP API and check-strategy crates are still placeholders. Runtime backfill and Weft publishing remain future work; new core backfill types do not establish a complete backfill pipeline.

## E. Verification and limitations

- Full review gate: formatting check and Clippy passed; 718 tests passed and 11 ignored tests remained skipped.
- Independent Python known-answer outputs matched the Rust fixtures, including the current backfill-related fixtures.
- Temporary-directory probes reproduced C02, C04, C07, C08, and C09; a focused type-size probe established C03's allocation mismatch. C10 was reproduced through the CLI in the preceding review.
- C01, C05, and C06 are implementation findings; their proposed fault-specific acceptance tests remain to be added.
- Native Excel editing, long-duration deployment/soak behavior, physical power-loss recovery, and an external security/dependency audit were not verified by this review.
- This review does not substitute for a release-specific regression run after fixes. Application source files were not changed by the review.

## F. Order of work to avoid accumulating debt

1. **Recording contract:** resolve C01–C03 and C06. Every received value is either durably represented or produces an explicit failure/loss outcome; process status must reflect source and storage failures.
2. **Import transaction:** resolve C04, C05, and C07 together. Define activation, audit, crash recovery, retries, and fresh-state creation as one workflow.
3. **Model correctness:** resolve C08 and add cross-row asset invariants before expanding the ontology or bulk approval features.
4. **Inspection contract:** resolve C09 and C10; make every read-only command provably nonmutating and every user argument panic-free.
5. **Engineer acceptance:** regenerate the workbook and verify W01–W04 in native Excel, then benchmark W05.
6. **Traceability and release readiness:** implement the necessary W06/W07 lifecycle guarantees; correct D01–D08 and rehearse the complete demo with isolated state.

For each fix, add a regression that reproduces its actual failure, update the corresponding contract/documentation, and close the item only when that acceptance condition passes. Avoid unrelated refactoring or adding abstractions without a concrete use.
