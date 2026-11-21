# Core split: a small contract, features in their own crates
Status: BUILT (builder 2026-11-21; was BRIEF, owner 2026-11-20: "we do the proper way")

Branch: main-work/core-split, from main. Never push to main.
Prompt: `Read rules.md, docs/designs/core-split.md and tasks/lanes/core-split.md on branch main-work/core-split, then build it.`
Design: docs/designs/core-split.md (measured reach table, module -> crate map, open records,
the three cycles, order, rules, proof).

## Why
A change to kyubi-core reaches 69 of 72 crates, so every lane retests the whole workspace
(3-4 hours a night run) and lanes collide. The core holds every feature, and its record enum is
a closed list of every record kind.

## Build (one commit per step; each commit passes `python tools/affected.py`)
1. 3a: the architecture tests of the design's Rules section, with a "still in the core" list
   that may only shrink. Commit and push this first, alone.
2. 3b: break the three cycles inside kyubi-core (design, Step 2). No move yet.
3. 3c: open records inside kyubi-core (design, Step 1): envelope keeps the body as bytes,
   `RecordKind` per kind, `kinds.toml`, named kind 255, site in the frame header for new
   writes, the old-layout reader. The old-log test passes byte for byte.
4. 3d: move each group to its own crate, smallest reach first (business, commands, rules,
   context, history, leaves, adapter contract last). One commit per group, every import fixed in
   that commit, no forwarding re-exports, no logic change in a move commit.
5. 3e: lock: list empty and required empty; core size cap; reach table and night-run time
   measured and pasted in Result.

Not in this lane: kyubi-fs, kyubi-wal, kyubi-process, kyubi-config (next lanes, same method);
the CLR fix. No rule in architecture.rs is widened; any list there only shrinks.

## Load and security (rules 14)
In the design's Proof section: old log byte for byte, unknown kind kept and verified, body that
lies about its length, oversized named kind, code collision. Each is a test named in Result.

## Done when
All steps pushed and each passed its affected run; Result has the reach table before and after,
the night-run time before and after, the rules-replay time before and after, and the tests for
each Proof line.

## Result
Proof runs are Linux (container, 4 cores, overlay disk); the reviewer runs Windows. Each line
is `python3 tools/affected.py` against origin/main with CARGO_INCREMENTAL=0,
KYUBI_SKIP_DOCKER_TESTS=1, KYUBI_TEST_PLUGIN_PYTHON and KYUBI_PARQUET_DUCKDB_PYTHON set, USER set.
Expected failures (the log refuses this overlay storage, check left unchanged), by name:
`kyubi-base run_kokonoe::tests::collector_delivery_follows_synced_appends_without_reopening_or_waiting_for_acked`.

### 3a rules first
Changed: crates/kyubi-connectors/tests/architecture.rs (one `CORE_FAMILY` list with tiers:
where a rule admits kyubi-core it admits the family crates a crate uses, nothing else; Rules 1
modules: contract list + `STILL_IN_CORE` (38, may only shrink, a stale entry fails); Rules 1
words: `STILL_NAMED` (25 file/word pairs in record.rs, ports.rs, envelope.rs, may only shrink);
Rules 2: `CORE_LINES_CAP` 20,358 (today, sub-folders included); Rules 3: tiers depend downward,
feature -> feature only from `FEATURE_USES`; Rules 4: no cycle over every dependency kind;
Rules 5/6: config/kinds.toml (32 kinds, owner kyubi-core today) equals the registered kinds,
codes unique, 255 never listed, and no other crate turns a code into a kind).
Reach before (path deps of every kind, itself excluded): kyubi-core 68, kyubi-fs 63,
kyubi-process 53, kyubi-wal 52, kyubi-config 47 of 72.
Affected run: fmt ok, clippy ok, architecture ok (28 passed), tests 781 passed, 1 failed (the
storage refusal above). `AFFECTED RUN FAILED: base origin/main, 11 crates` for that one only.

### 3b the three cycles
Checked from real uses (`crate::` paths and root re-exports): adapter <-> operations is inside
the adapter contract group, so no link crosses a group. configuration <-> backfill: backfill
now owns its dedupe default (generated into its own planner defaults, read from the same host
setting); configuration keeps `PlanningPolicy::backfill_config()`, one way (adapter contract ->
history, now named in the design's declared list). adapter -> business: `AdapterManifest.business`
became `sections` (an open table by name); `DeclarationSection` (core ports) is how a crate
registers a section; business registers `business`. A broken business section is now refused
when the business view reads it (`section::<T>()`), not at install; install still refuses a
section that is not a named table. Tests: template-business `declaration_section` (TOML round
trip, a refused section, a malformed one). Core lines: 20,443, under the 3b/3c ceiling (owner
2026-11-20: 21,000 until 3e).
Affected run (69 crates, 42 min): fmt ok, clippy ok, architecture ok, tests 2,270 passed,
2 failed: the storage refusal above, and `kyubi-nexo tests::restart_mid_batch_and_month_of_contacts_keep_one_bounded_site_state`
("lock is held by another writer" on restart). It passed in the run before and in 3 reruns on
its own: an intermittent fault in that test or its restart (not touched here), reported, not fixed.
`AFFECTED RUN FAILED: base origin/main, 69 crates, head 3b218be` for those two only.

### 3c open records (still one crate)
Envelope: `id ‖ prev ‖ [site header] ‖ kind ‖ body ‖ hash`; the seal covers exactly those bytes,
so verifying never opens a body. New site-bearing writes put the site in a header (frame code
254) before the kind; logs with the site after the body are still read and re-encoded byte for
byte (`site_after_body`). Kinds table is data (`config/kinds.toml`: `[frame]` site 254, named
255, `named_max_bytes` 128, then code/name/owner rows), checked by one function
(`kinds::table::check`) at build and in tests. `Kind` (listed code or named kind + version),
`RecordKind` (owner-only codec: `NAMES`, `VERSION`, encode/decode body), registered for every
listed kind; `Record::of(&T)` seals any kind, `envelope.open::<T>()` opens it,
`Envelope::kind_of(bytes)` reads the kind without opening the body. A kind this build does not
read is `Record::Unknown` (exact body kept, verified, exported unchanged, shown "unknown kind N
(not installed)" in the log view; left out of inspect evidence, which names a built-in type).
Fixed in passing: `stored_size` counted a site's length prefix as 4 bytes, it is 8.
Proof tests (kyubi-core `tests/open_records.rs`): old log byte for byte (240 envelopes sealed by
3b's code, 48 with the site after the body; covers raw, gap, check, tombstone, mapping, gap
recovery, command audit; the other kinds stay frozen by the existing known-answer files);
site header; unknown kind kept, verified and copied; named kind opened only by its owner;
body that lies about its length refused, log verifies up to it; oversized kind name refused at
the limit before it is read; code collision refused at load. Rule 6 test now checks every
listed kind is registered once, by its owner.
Kind filter vs full decode (core, release, this container): 480,000 frames, 1.9 ms vs 240 ms.
Rules replay on the laptop case not run here (Windows laptop).
Core lines: 20,963 (ceiling 21,000 until 3e).
Affected run (69 crates, 43 min): fmt ok, clippy ok, architecture ok (28), tests 2,278 passed,
1 failed: the storage refusal above. `AFFECTED RUN FAILED: base origin/main, 69 crates, head fc08c79`
for that one only.

### 3d.1 business -> kyubi-business
Moved unchanged (imports only): business, business_action, business_action_audit,
business_execution, business_presentation; their tests and the three business known-answer
files (tools/kat/check.py follows them). Groups confirmed from uses: business uses only the core
(commands are still in it). Core: the three `Record` variants and `RecordType` codes 13-15
leave the closed list; `kinds.toml` names kyubi-business as their owner; the core keeps them
as unopened bytes and readers open them with `open::<T>()` (kyubi-command coordinator,
kyubi-gateway evidence, kyubi-base inspect, log view and business run). Made public for the
owner: `record_kind!`, `RecordRef`/`LogId` encode and decode, three command review helpers.
Inspect evidence now carries `Kind` (shown with the same names). New: `RecordKind::is(&kind)`
(tell without opening), `BusinessError::Unreadable`. `CORE_FAMILY` gains kyubi-business
(feature); `STILL_IN_CORE` 38 -> 33; `STILL_NAMED` loses (record.rs, business).
Edited tests (owner rule 2026-11-20: how a record is built or matched, never what is
asserted): kyubi-business tests/business_action.rs, business_execution.rs,
business_known_answer.rs (moved; `Record::of`); kyubi-command tests/business.rs,
business_coordinator.rs (`Record::of`); kyubi-gateway tests/business_evidence.rs (`Record::of`,
`open`, fixture path); kyubi-base src/inspect.rs tests (`Record::of`, fixture paths),
src/run_business.rs tests (`Record::of` builds one assert's expected record; `open`);
kyubi-tui tests/inspect.rs, shell.rs (evidence kind built as `Kind`). Import paths only:
template-business, kyubi-ingest-json, native-http-json, kyubi-base support, business_worker.
For the reviewer: kyubi-core src/record.rs `codes_are_fixed` and `EVERY_RECORD_TYPE` drop codes
13-15 from their expected lists (the closed list shrank). Those codes stay frozen by
kinds.toml (rule 6 test) and the moved business known-answer files.
Reach after: kyubi-core 69 of 73, kyubi-business 18 (design target ~7; kyubi-base uses it, and
every role and the program depend on kyubi-base). Core lines 19,429.
Affected run (73 crates, 45 min): fmt ok, clippy ok, architecture ok (28), tests 2,292 passed,
1 failed: the storage refusal above. `AFFECTED RUN FAILED: base origin/main, 73 crates, head 327e9fc`
for that one only.


### 3d.2 commands -> kyubi-command-contract
Moved unchanged (imports only): command, command_execution, their test fixtures (core
testing/command.rs, now this crate's `test-support`), the command and execution known-answer
tests and files. kyubi-business uses it (declared in `FEATURE_USES`). Core: `Record` and
`RecordType` lose codes 9 and 10 (kinds.toml owner updated); the core's `record()` strategy
no longer makes command records. Made public for owners: `SourceChannel` encode/decode,
`ChannelId::from_hash`, `Record::open::<T>()`.
Old frames (owner decisions 2026-11-20): `KindOwner` port in the core; each owning crate
exposes `owners()`. WAL frames are now version 2 (envelope bytes and hashes unchanged); only
version 1 frames may hold a site after the body. `Envelope::decode` reads this build's layout
and never needs owners; `Envelope::decode_old(bytes, owners)` and `read_frame_with(buf,
owners)` read old frames: with the owner the site is exact; without, the record stays
unopened, verifies, and `site()` / `identity()` return `SiteUnknown` ("unknown (old frame)")
instead of the log's own box. Readers that get it: SQL/Influx/webhook rows and context
publication refuse the row; Kokonoe payloads skip it; the central role keeps the last known
site; nexo refuses the batch. Not yet done: production WAL readers do not pass owners yet
(they pass none, so old site-bearing frames of moved kinds read as site unknown); passing
them from the composition root is the next item.
Old-log test: moved to kyubi-bin tests/open_records.rs; changes: fixture path, reads with
`decode_old(&bytes, &owners)`, and the one value line goes through `shown()`, which opens a
command record through its owner and prints it in the frozen form. Fixture unchanged. The core
keeps a bytes/hash/chain check on the same fixture (`decode_old` without owners; unowned kinds
unopened). New tests: kyubi-wal tests/frame_versions.rs (new frame whose body ends like a site
opens without owners, site exact; old frame with a site after the body exact with owners,
unknown without; old-then-new log verifies end to end; unknown version 3 refused "frame:
unsupported version 3"); kyubi-command-contract tests/old_layout.rs.
Format change: kyubi-wal frame_v1 known answer is now read-only (v1 is no longer written)
and a new frame_v2 vector comes from tools/kat/kat.py (one line appended to kat-v1.txt,
existing lines unchanged). For the reviewer, expected values that changed with the version:
kyubi-wal frame.rs `layout` (written version 1 -> `FRAME_VERSION`), `unknown_version_is_rejected`
(2 -> 3); core record.rs `codes_are_fixed` / `EVERY_RECORD_TYPE` drop 9 and 10.
Other edited tests (how a record is built, matched or its site read; never what is asserted):
kyubi-command-contract tests/command.rs, command_known_answer.rs, execution_known_answer.rs;
kyubi-command tests/execution.rs, concurrency.rs, business.rs, business_coordinator.rs,
coordinator.rs, drivers.rs; kyubi-gateway tests/configuration_input.rs, business_worker.rs;
kyubi-wal tests/command_audit.rs, writer.rs (`site(..) == Ok(..)`); kyubi-core src/envelope.rs
test (`Ok(..)`), tests/source_known_answer.rs (command time and channel written out locally);
kyubi-sql-sink tests/context_tables.rs, site_mapping.rs (`from_envelope(..).unwrap()`);
kyubi-bin tests/command_audit.rs; import paths only elsewhere.
Reach after: kyubi-core 70 of 74, kyubi-command-contract 57 (kyubi-wal's tests use its
fixtures, and dev-dependencies count), kyubi-business 18. Core lines 18,342.
Affected run (74 crates, 43 min): fmt ok, clippy ok, architecture ok (28), tests 2,299 passed,
1 failed: the storage refusal above. `AFFECTED RUN FAILED: base origin/main, 74 crates, head 4b0bf5a`
for that one only.


### Fixes before more moves (owner 2026-11-21)
1. kyubi-wal no longer has any feature dev-dependency: its two tests that use the command
   fixtures moved, unchanged except names and paths, to kyubi-bin tests/wal_command_audit.rs
   and wal_frame_versions.rs. New architecture rule
   `infrastructure_depends_on_no_feature_crate_even_in_tests` (fs, wal, process, config: no
   normal, build or dev dependency on a feature crate).
2. Owners are built once in each program's `main` (kyubi-bin; kyubi-gateway's own) and passed
   through the existing context: `role::Program` -> `role::Context` (roles), and as a
   parameter to base's own commands beside the credentials, into every production log reader
   (`WalConfig::owners`, used by every frame read, replay and recovery): run (writer, reload
   snapshots), read, verify, names behaviour report, connections probe, kokonoe bookmark,
   inspect screens, central sites/replica/import/nexo copies, screen front door, parquet
   export, gateway write log and observations. Still without owners: the mapping and access
   logs (they hold only kinds the core opens today); they get owners in the context move.
   Delivery to packages: the package protocol still carries each envelope's stored bytes;
   an old envelope adds an optional `old_layouts` hint (index, record length or unknown), so
   a package needs no owner and one that reads bytes itself is unaffected. In-process
   transports (host session API, sealed link to nexo, Kokonoe cache, set-aside store) carry
   `Envelope::to_wire` (one layout byte before the stored bytes). Kokonoe caches written
   before this read as damaged and are rebuilt (dev phase). Old envelopes keep version 1 WAL
   frames when copied. Test: kyubi-bin tests/old_site_delivery.rs (old site-bearing command
   frames in a WAL, read with the program's owners, delivered to a sink row with site
   "plant-one", never refused; the same frames without owners: site unknown, row refused,
   chain verifies). Edited tests: callers of the changed functions pass `&Default::default()`
   owners; tests that hand bytes to a host session use `to_wire` (sealed-link, sink-process
   installed/conformance, mqtt, sql-sink, influx, webhook, nexo).
Affected run (74 crates, 38 min, both commits): fmt ok, clippy ok, architecture ok (29), tests
2,302 passed, 1 failed: the storage refusal above. `AFFECTED RUN FAILED: base origin/main, 74
crates, head d8b768e` for that one only.


### 3d.3 rules -> kyubi-rules-contract (owner decisions 2026-11-21)
Moved: the `rules` module (wire, unit tests, known-answer tests) under the same module path.
`alarm` stays in the core as contract: the minimal damage report the core's own
`AlarmSink` port carries; rule alarms belong to the rules crate (design table corrected).
Core: `Record::Rules` and codes 18-30 leave the closed list; `ValueError::InvalidRules` and
`RulesJson` are gone. New `ValueError::RefusedByOwner { kind, reason }` (the owner's reason in
words) and `KindNotInLog { kind, log }`. Log membership is data: `logs = ["rules"]` /
`["definitions"]` in kinds.toml; the chain checks it from the table without opening the body:
a kind that names its logs goes only there, and a log some kind names takes only the kinds that
name it, so an unlisted kind there is refused by its name. Validation moved to the owner:
`RecordKind::check`, run by `Record::of`; rules' `check` is its `validate`. The rules crate has
its own `RulesError` (Invalid { reason: Refusal }, Json, Value, Sealed); refusals keep their
meaning. kyubi-wal's rules test moved to kyubi-bin tests/wal_rules_logs.rs (infrastructure
rule). The rules engine opens records through the owner (`rules_of`) and refuses a log holding
a rules record that does not open where it reads it (`readable`, in the rules page and input
reads). kyubi-bin passes the rules owners with the others.
New tests (kyubi-core tests/open_records.rs): log membership from the table without opening
(wrong log refused, unlisted kind refused by name in a listed log, raw takes any kind); a value
its owner refuses is never sealed and carries the owner's reason.
Changed assertion shape (allowed): kyubi-rules-contract tests/rules_known_answers.rs
`ValueError::InvalidRules { reason: DigestMismatch }` -> `RulesError::Invalid { reason:
DigestMismatch }` (one assertion; the other two expected sites matched no assertion). Edited
tests otherwise only change how a record is matched or built (`open::<RulesRecord>()`,
`Record::of`): kyubi-rules-engine tests bounds.rs, crash.rs, exception.rs, read_tables.rs,
recovery.rs (the tampered checkpoint is rebuilt with `Record::of`), scenarios.rs;
kyubi-sink-process tests/installed.rs; kyubi-rules-lang tests/contracts.rs; import paths
elsewhere. Core unit test lists drop codes 18-30. Note: the engine opens a rules record on
each match (decode on demand); the rules-replay timing is for the laptop.
Reach after: kyubi-core 71 of 75, kyubi-command-contract 23 (kyubi-wal no longer a user),
kyubi-rules-contract 22, kyubi-business 18. Core lines 17,347.
Affected run (75 crates, 42 min): fmt ok, clippy ok, architecture ok (29), tests 2,304 passed,
1 failed: the storage refusal above. `AFFECTED RUN FAILED: base origin/main, 75 crates, head 43eb23e`
for that one only.


### Decision: context and the infrastructure crates (reviewer for the owner, 2026-11-21)
Context cannot move while kyubi-wal and kyubi-config name its types, and infrastructure may
depend on no feature crate. Options: (a) make them neutral: kyubi-wal's mapping reader becomes
generic (`last_record::<T: RecordKind>`), kyubi-config takes `SealedBundle { bundle, digest }`
that callers build from the mapping change; (b) move both helpers up into kyubi-base. Chosen:
(a), the recommended one. It keeps the helpers where their callers (base, gateway) already
find them, adds no copy, and leaves the WAL and config naming no feature. Tests that built
`Provenance` for config build `SealedBundle` with the same values and expectations.


### 3d.4 context -> kyubi-context-contract (after merging check/core-split-with-main 0218b56)
Moved: context, context_rows, context_audit, access_audit, the shared context fixtures
(test-support) and the mapping-change strategy; the `MappingApply` port and its error move
with the mapping change. No forwarding re-export: the core's root `MappingChange`,
`ApprovedBy`, `Provenance` and kyubi-context's re-export module are gone; users import from
the owner. Codes 5, 7, 17, 64 leave the closed list (owner kyubi-context-contract).
Infrastructure (decision above): kyubi-wal `tail::last_record::<T>(dir, log kind, storage,
owners)`; kyubi-config `SealedBundle` from `MappingChange::sealed_bundle()`; kyubi-config's
snapshot test moved to kyubi-bin tests/config_workspace_snapshot.rs (builds a SealedBundle
from the same provenance values). The snapshot's owner check now refuses a snapshot that would
not read back, so one is never sealed. Readers that could meet one that does not open say so
(Sparkplug warns and keeps its templates; the rules engine refuses the log where it reads it).
For the reviewer: the Sparkplug template fixture (kyubi-mqtt tests/kokonoe_sparkplug.rs
`snapshot()`) built a snapshot its own owner refuses ("Unknown context type point"); it passed
only because the in-memory store never decoded it, and in a real log it would have made the
log unreadable. The fixture now declares its two types in the schema; no assertion changed.
Main's merge added a parameter to `connections::probe`; credentials and owners are grouped as
`ProbeContext` (8 arguments otherwise). Core unit test `from_code_inverts_code` counts 5 codes
in 1..=6 (code 5 left the core). Other edited tests change only how records are matched or
built (letrw/of rewrites), listed by the diff: kyubi-context-contract tests/context_rows.rs,
kyubi-sql-sink tests/site_mapping.rs, kyubi-role-screen front_door_tests.rs, kyubi-base
mapping_import/mapping_commit/run_reload tests, kyubi-rules-engine tests, kyubi-mqtt tests,
kyubi-gateway tests, kyubi-bin tests (old-log helper gains its MappingChange line; the
delivery test passes the context owners too).
Reach after: kyubi-core 72 of 76, kyubi-context-contract 48, kyubi-command-contract 23,
kyubi-rules-contract 22, kyubi-business 18. Core lines 16,028.
Affected run (76 crates, 22 min): fmt ok, clippy ok, architecture ok (29), tests 2,337 passed,
1 failed: the storage refusal above. `AFFECTED RUN FAILED: base origin/main, 76 crates, head 993af2f`
for that one only.


### Decision: history and the backfill settings direction (builder, under the reviewer's rule)
`import` (log import plan and receipt) is the log's own operation: the core's `LogImport` port
names it and kyubi-wal implements it, so it stays in the core as contract (design corrected).
3b made the adapter contract's configuration hold `BackfillConfig` from history
(configuration -> history). With configuration still in the core, history cannot leave first.
Options: (a) keep the direction and move history together with the adapter contract in one
step (one large move, the order changed); (b) flip it: history owns the conversion
`backfill::config_of(&PlanningPolicy)` (history -> configuration, in the core today, the
adapter contract later, declared then). Chosen: (b), the smaller and safer change; the
3b decision is revised here and in the design's Step 2 table.

### Result 3d.5: history (builder)
Moved to kyubi-history: backfill (planning, dedupe, `config_of`) and gap_recovery; kinds 6 and 8
(`GapRecovery`, `GapRecoveryDedupe`) now owned by kyubi-history in config/kinds.toml. Readers
open them through the owners registry (`envelope.open::<GapRecovery>()`): base inspect, log
view, backfill tracker, run; MQTT publisher, payload, projection, package view. The seal path
builds the link with `Record::of` (an error is returned, never unwrapped). kyubi-bin's
composition root and its delivery and old-log tests add `kyubi_history::owners()`.
Decision: `kokonoe_position` does NOT move with history. It is the delivery bookmark the sink
host (kyubi-sink-process) and the MQTT output keep; moving it would make infrastructure depend
on a feature crate. It stays in the core (STILL_IN_CORE keeps it) and goes with the adapter
contract; the design's history row says so.
Edited tests (mechanical: how a record is built or opened, `Record::of(&..).unwrap()` /
`open::<GapRecovery>()`): kyubi-history tests/backfill_props.rs, bounded_planning.rs,
known_answer.rs (moved from kyubi-core, imports only); kyubi-history tests/gap_recovery_codec.rs
(the envelope gap-recovery round trip, moved from kyubi-core's envelope tests); kyubi-mqtt
tests/kokonoe_gaps.rs, kokonoe_payload.rs and the projection unit tests; kyubi-base run.rs test;
kyubi-connectors tests/history_probe.rs, setup_browse.rs and kyubi-source-process tests/session.rs
(import paths); kyubi-bin tests/open_records.rs (the `shown()` helper gains its GapRecovery line;
owners gain history) and old_site_delivery.rs (owners gain history). One assertion moved
crates unchanged in meaning: kyubi-config tests/repository.rs
`planner_defaults_have_one_asset_and_unsafe_chunk_counts_are_rejected` no longer checks that
planner defaults equal the bootstrap planning settings (config cannot see the planner now); the
same equality is kyubi-history tests/planner_defaults.rs (`config_of(&policy.planning) ==
BackfillConfig::default()`). Core unit tests: codes list [1,2,3,4,11,12,16], every record type 8,
`from_code` count 4 (codes 6 and 8 left).
Architecture: CORE_FAMILY gains kyubi-history (feature); STILL_IN_CORE drops backfill and
gap_recovery; STILL_NAMED drops envelope.rs/record.rs "recovery" and record.rs "backfill".
Affected run (77 crates): fmt ok, clippy ok, architecture ok (29), Rust tests 2,338 passed,
1 failed: the storage refusal (kyubi-base
`run_kokonoe::tests::collector_delivery_follows_synced_appends_without_reopening_or_waiting_for_acked`).
Web (runs because the main merge brought web/ changes): typecheck, lint, build and 147 vitest
tests passed; the Cypress e2e step could not run here: its binary download
(download.cypress.io) is refused by this container's network policy, so it is the reviewer's
Windows run that proves it. `AFFECTED RUN FAILED: base origin/main, 77 crates, head ad479d1`
for those two only.

### Must-fix before merge (reviewer, REDO; may be done inside the adapter contract step)
1. Adapters import kyubi_business (IdentityPart, Revision, DeliveryKey, payload_digest,
   MAX_PAYLOAD_BYTES; native-http-json, native-mtconnect, kyubi-ingest-json): move these generic
   identity and delivery primitives to the adapter contract (or the core).
2. kyubi-sink-process imports rules and context LABEL/VERSION (and RecordKind checks on their
   types): the delivery host learns accepted kinds and versions from the owners registry passed
   through the run context (data), never by importing a feature crate. kyubi-mqtt using them
   for its own output format is fine.
3. Re-exports that defeat the split: kyubi-context lib.rs:2 and ports.rs:2 `pub use
   kyubi_core::*`, mapping.rs:4, kyubi-command business.rs:6 `pub use ... BusinessTarget`.
   Remove them and fix the importers (opcua and xlsx re-exports are not core-split matters;
   reviewer lists them as known holes).
4. kyubi-connectors, kyubi-mqtt and kyubi-source-process depend on kyubi-history (feature):
   what sources need for backfill and gap recovery becomes a contract type (adapter contract or
   a small kyubi-history-contract); the feature stays out of their dependencies.
5. The architecture test catches all of them: adapters (connectors/*, native-*) depend only on
   the core and the adapter contract; infrastructure (incl. kyubi-sink-process) depends on no
   *-contract feature crate, kyubi-business or kyubi-history; no `pub use` of another kyubi crate
   in the crates this lane touches, with an allow-list holding only the unrelated ones, which
   may only shrink.

### Result: must-fixes 1-5 (builder)
Three commits: 29eca25 (3, re-exports), 18fc6ed (4, history contract), e3ebef9 (1, 2, 5).

1. Submission primitives: `IdentityPart`, `Revision`, `Operation`, `PayloadKind`, `payload_digest`,
   `content_digest`, `DeliveryKey`, `MAX_PAYLOAD_BYTES` (and the `frame` helper) moved unchanged
   from kyubi-business to the core's new `submission` module (contract; listed in
   CORE_CONTRACT_MODULES). Hash domains keep their spelling. Their two refusals are the core's
   `SubmissionError` (`Identity`, `PayloadTooLarge`, same words); `BusinessError` converts from it
   variant for variant, so every caller keeps its error and message. native-http-json and
   native-mtconnect no longer depend on kyubi-business.
   Left, for the reviewer: kyubi-ingest-json and template-business still depend on kyubi-business,
   now only for business types: the business observation record and identity, the business
   ingest port and its errors, the page gate, and the business presentation section. kyubi-ingest-json
   is the business submission wire (it builds the business record) and template-business the
   business package template, so they speak the business contract the way outputs speak context.
   Both are listed in SPOKEN_CONTRACTS (may only shrink). Option not taken: split a
   kyubi-business-contract out of kyubi-business; kyubi-business already holds only types and
   record kinds (its runtime is in kyubi-base and kyubi-command), so the split would be a rename.
   The native HTTP JSON and MTConnect adapters still reach kyubi-business through
   kyubi-ingest-json (not directly).
2. Delivery host and features: kyubi-sink-process names no feature in production. Each kind's
   owner gives a `DeliveryGate` (core `kinds`: capability name, label, version, `Undeclared::Refuse`
   or `Withhold`, revisioned), read by the host through `KindOwner::gate` and `KindOwner::logs`
   (logs from the kinds table). Rules: capability "rules", refused, and its logs (rules,
   definitions) not opened; context: capability "context", withheld, revisioned. Same words as
   before ("Package does not declare rules capability"; "… capability requires a supported …
   version declaration"). `Host::new` takes the owners; they reach it through the existing run
   context (`Pinned::capture`, the connection probe, `resend_command`); the conformance kit
   (test-support) passes the context and rules owners. The context capability for packages moved
   to a new output-side crate kyubi-sink-context: `enable` (was `package::enable_context`),
   `speaks` (the reported context version) and `publication` (was `context_publication`);
   `Backend::speaks` replaces `Backend::context_capable` (sql-sink and the MQTT wrapper derive the
   old bool from it). kyubi-sink-process keeps the evidence contracts only as test-support
   (conformance) and dev-dependencies.
3. Re-exports: kyubi-context lib.rs and ports.rs (`pub use kyubi_core::*`) and mapping.rs
   (`EngineeringRange`, `UnitOfMeasure`) are private imports now; kyubi-command business.rs no
   longer re-exports `BusinessTarget`; kyubi-protocol (`Backoff`, `Jitter`) and the OPC UA config
   (`Jitter`) no longer re-export the core's retry types. Importers name the owning crate.
4. History: kyubi-history-contract holds the gap recovery record kinds (owner in kinds.toml) and
   the planning and dedupe rules a source follows (pure); kyubi-history keeps the host side
   (`pending_gaps`, `plan_pending`, `config_of`). kyubi-connectors and kyubi-mqtt depend on the
   contract only; `TimeSpan` is a core time type, so kyubi-source-process depends on no history
   crate. FEATURE_USES gains history -> history contract.
5. Architecture (31 tests): `no_crate_re_exports_another_workspace_crate`: a core-family
   re-export fails always; other `pub use` of a workspace crate must be in KNOWN_REEXPORTS (14
   entries, may only shrink: the opcua and xlsx ones the reviewer named plus kyubi_process::data
   (3), kyubi_config qualification (2), sparkplug (2), protocol (1), http-sink (1), ProcessSpec
   (1); the reviewer counted three, the scan found these). `adapters_and_infrastructure_depend_on_no_feature_crate`:
   adapters (native-*, installed packages, the adapter crates, sql-sink, sink-context) depend
   on no feature crate except SPOKEN_CONTRACTS (may only shrink); infrastructure hosts (fs, wal,
   process, config, security, protocol, sink host, source host, plant and push sources, http
   sink) depend on none. Checked by hand that it fails for native-http-json -> kyubi-business and
   kyubi-sink-process -> a feature contract, and that the re-export rule fails on the old
   `BusinessTarget` line.
Edited tests: new: kyubi-sink-process `gate_tests::gates_come_from_the_owners_the_host_is_passed`.
Changed in how support is read, assertions unchanged: kyubi-sink-process
`declaring_context_requires_the_host_supported_version_but_legacy_remains_valid` (reads support
from `Gates` over that feature's owners, one capability at a time as the removed per-feature
functions did; the
context version rule is pushed by hand instead of `enable_context`, which moved out); kyubi-mqtt
main.rs unit test (`speaks()` empty / not empty instead of `context_capable()`; the peers list
extends with `speaks()` instead of pushing the same context version by hand). Import paths and
record construction only: run_kokonoe tests (owners passed to `Pinned::capture`), kyubi-bin
open_records and old_site_delivery (history contract owners), kyubi-business, kyubi-command,
kyubi-gateway, kyubi-ingest-json, native-http-json tests (submission paths), kyubi-connectors
opcua_config, history_probe, setup_browse, kyubi-history(-contract) tests (moved with their
code), kyubi-kafka, kyubi-mqtt installed/kokonoe tests, kyubi-sink-process installed
(owners), kyubi-sink-context tests/publication.rs (moved from kyubi-sink-process),
kyubi-source-process session.
Affected run (79 crates): fmt ok, clippy ok, architecture ok (31), Rust tests 2,343 passed, 1
failed: the storage refusal (kyubi-base
`run_kokonoe::tests::collector_delivery_follows_synced_appends_without_reopening_or_waiting_for_acked`).
Web: typecheck, lint, build and 147 vitest tests passed; Cypress e2e not run here (its binary
download is refused by this container's network policy). `AFFECTED RUN FAILED: base origin/main,
79 crates, head e3ebef9` for those two only.

### Result 3d.6: leaves (builder)
Moved unchanged: retry -> kyubi-retry; presentation (quality words, with the build step that
generates their defaults from config/quality-words.toml) and appearance -> kyubi-presentation
(`kyubi_presentation::appearance`). Both are Leaf tier in CORE_FAMILY (the tier is used now);
STILL_IN_CORE drops retry, presentation and appearance. Importers name the leaf; no test edited
except import paths (kyubi-config tests/appearance.rs uses the parse path it already had).
Decision: credentials and runtime_config do not move here. Adapter-contract modules still in the
core use them (adapter, adapter_source and connection_setup use credentials; operations and the
core's closed record list use runtime_config), and the core cannot depend on a leaf. credentials
becomes a leaf the adapter contract depends on, and runtime_config (it owns kind 11) is opened
and moves with the adapter contract, in that step.
Affected run (81 crates): fmt ok, clippy ok, architecture ok (31), Rust tests 2,343 passed,
1 failed: the storage refusal. Web: typecheck, lint, build and 147 vitest tests passed; Cypress
e2e not run here (download refused by the network policy).
`AFFECTED RUN FAILED: base origin/main, 81 crates, head 2b3f4c2` for those two only.

### Result 3d.7: adapter contract (builder)
kyubi-adapter-contract (new tier `Adapter` in CORE_FAMILY: the core and leaves; features may use
it) holds, moved unchanged: adapter, adapter_source, adapter_sink, adapter_write,
adapter_capabilities, adapter_versions, connection_setup, configuration (with the
host-defaults build step moved from the core's build), installed_sources, device_identity,
discovery, inspect, fault_control, operations, kokonoe_position, submission and runtime_config.
credentials is the leaf kyubi-credentials (no workspace dependency).
runtime_config owns kind 11 (`RuntimeConfig`, owner in kinds.toml): `Record::RuntimeConfig` is
gone; base opens it through the owners (inspect, log view, operations, reload validation and
seal by `Record::of`); kyubi-bin and kyubi-gateway add `kyubi_adapter_contract::owners()`.
Decision (safer option): import, source_lifecycle and source_position stay in the core as
contract. The core's own ports name them (`LogImport`, the `Source` port's `SourceEvent`, the
log's seal observer), and source lifecycle and position are core records (kinds 12, 16). Moving
them would mean opening two more kinds and moving the Source port events, which is a design change,
not a move. They are listed in CORE_CONTRACT_MODULES; STILL_IN_CORE is empty.
Edited tests: moved from kyubi-core to kyubi-adapter-contract with their fixtures, import paths
only: credential_contract.rs, external_source.rs (fixtures/external-source-v1.txt),
runtime_known_answer.rs (fixtures/runtime-v1.txt; builds the record with `Record::of(&audit)`),
typed_errors.rs. kyubi-base tests/support/source_handover.rs and run_reload.rs unit test build
or open the runtime audit with `Record::of` / `open::<RuntimeConfigChange>()`; run_kokonoe tests
and kyubi-bin open_records and old_site_delivery add the adapter-contract owners. Core unit test
`codes_are_fixed` lists [1, 2, 3, 4, 12, 16] and every record type 7 (code 11 left). Every other
edit is an import path. Architecture: the opcua-common optional-dependency literal names the
adapter contract next to the core (the owner's rule: a test admitting the core admits the
core-family crates a crate uses); STILL_NAMED drops record.rs "runtime".
Affected run (83 crates): fmt ok, clippy ok, architecture ok (31), Rust tests 2,343 passed, 1
failed: the storage refusal. Web: typecheck, lint, build and 147 vitest tests passed; Cypress
e2e not run here (download refused by the network policy).
`AFFECTED RUN FAILED: base origin/main, 83 crates, head 8eb5319` for those two only.

### Result 3e: lock (builder)
Locked in the architecture test:
- The core holds only its contract modules: `core_holds_only_the_contract` (STILL_IN_CORE is gone;
  any other module in kyubi-core fails). Contract modules: alarm, chain, channel, encoding,
  envelope, error, event, gap, id, import, kinds, log, measurement, ports, reading, record,
  source_lifecycle, source_position, testing, time, translation.
- Core size cap 8,000 lines (7,958 now, 27 files; it was a 21,000 ceiling, 17,700 lines in 56
  files on main). It may only go down.
- STILL_NAMED (feature words in record.rs, ports.rs, envelope.rs) shrinks by three: comments
  in ports.rs and record.rs no longer say credential, Kokonoe or context. What stays names core
  items, not features: the log kinds Access, Mapping and Rules (record.rs tests), the core record
  `SourceLifecycle`, the core's `Alarm` port and `import`, `LateDelivery::Backfill`, the
  `adapter` field of a source channel, and doc words (adapter, runtime, mapping, rule) in
  ports.rs. Renaming those would change the wire names or the contract, not move a feature, so
  the list is not empty; it may only shrink.

Reach (reverse dependency closure, `cargo metadata`, every dependency kind, as affected.py counts):

| Crate | Before (main 912fbe2, 76 crates) | After (83 crates) |
|---|---|---|
| kyubi-core | 72 (17,700 lines: every feature inside) | 77 (7,958 lines: the contract only) |
| a business change | 72 (in the core) | 18 (kyubi-business) |
| a commands change | 72 | 23 (kyubi-command-contract) |
| a rules change | 72 | 23 (kyubi-rules-contract) |
| a context change | 72 | 49 (kyubi-context-contract) |
| a history change | 72 | 12 (kyubi-history-contract), 8 (kyubi-history) |
| retry | 72 | 44 (kyubi-retry) |
| presentation | 72 | 52 (kyubi-presentation) |
| credentials | 72 | 69 (kyubi-credentials) |
| adapter contract | 72 | 68 (kyubi-adapter-contract) |
| kyubi-fs | 67 | 65 |
| kyubi-wal | 53 | 54 |
| kyubi-process | 55 | 54 |
| kyubi-config | 48 | 49 |

Against the design's targets (business ~7, rules ~4, retry ~5, adapter contract ~34): the
direct users are few (business 6, rules 5 counting the sink host's test-support kit, retry 7,
presentation 5), but kyubi-base, kyubi-config, kyubi-wal and the sink and source hosts
depend on them, and most crates depend on those. Lowering this is the next lanes' work
(kyubi-fs, kyubi-wal, kyubi-process, kyubi-config, "Later, same method"), not a move left
undone here. The core itself is still reached by nearly every crate, as a contract should be;
what changed is that a feature change no longer edits it.

Night run (Linux container, 4 cores, overlay disk; whole workspace tests, the same commands
the laptop runs; the laptop numbers are the reviewer's):
Being measured (`cargo test --locked --workspace --no-fail-fast` from a clean target, main
then branch); the numbers follow in the next commit.

Rules replay on the laptop case: not measurable here (the laptop's release build and its case);
the reviewer's laptop run is the proof for it.

Proof lines and their tests:
- Old log byte for byte: kyubi-core tests/open_records.rs
  `a_log_sealed_before_open_records_verifies_without_opening_kinds_the_core_does_not_own`
  (bytes, hashes, chain, unowned kinds stay unopened) and kyubi-bin tests/open_records.rs
  `a_log_sealed_before_open_records_reads_back_byte_for_byte` (every record opens through its
  owner to the value it had).
- Kind not installed: `a_kind_not_installed_is_verified_kept_and_exported_unchanged`.
- Body that lies about its length: `a_body_that_lies_about_its_length_is_refused_and_the_log_verifies_up_to_it`.
- Oversized named kind: `an_oversized_kind_name_is_refused_at_the_limit_before_it_is_read`.
- Code collision in kinds.toml: `a_code_collision_in_the_kinds_table_is_refused_at_load`
  (and the build refuses a colliding table: kyubi-core build.rs `table::check`).
Affected run (83 crates, 1,263 s): fmt ok, clippy ok, architecture ok (31), Rust tests 2,343
passed, 1 failed: the storage refusal. No web step (origin/main now carries the web changes).
`AFFECTED RUN FAILED: base origin/main, 83 crates, head 9abeac9` for that one only.

### Result: merge origin/main 26d90f1 (builder)
| Conflict | Resolution |
|---|---|
| Cargo.lock | main's, regenerated |
| kyubi-base role.rs, kyubi-bin main.rs | both: `installed` (main) and `owners` |
| kyubi-base run.rs | main's flow; owners passed to `prepare_setup` and `Snapshot::capture` |
| kyubi-bin Cargo.toml | both dependency sets |
| architecture test | both test sets (main's host and Ask rules, the core-split rules) |
| engine-api views.rs, role-screen front_door_setup_tests.rs, front_door_views.rs, lib.rs | main's; core paths rewritten to the adapter contract and credentials leaf; owners to `Ports::start` |
| role-rules rules_ask/provider.rs | main's delete (the branch changed only its import) |
Main's new code threaded: kyubi-screen-reads opens command records through the command contract
and names kinds from the kinds table (was the core's closed list); role-screen's read and trend
loops take the owners. Tests: main's new tests build command records with `Record::of` (mechanical).

| Affected run (88 crates, 1,326 s) | |
|---|---|
| fmt, clippy, architecture (33) | ok |
| Rust tests | 2,483 passed, 2 failed |
| expected | `run_kokonoe::tests::collector_delivery_follows_synced_appends_without_reopening_or_waiting_for_acked` (storage) |
| already failing on main | kyubi-core `shared_layers_have_no_adapter_knowledge`: main's kyubi-front-door src/fake_plant.rs:199 "MQTT" and kyubi-screen-reads src/writes/tests.rs "kyubi-sparkplug-write" (same lines on origin/main; the test runs here because the core changed). Not fixed here: main's code. |
`AFFECTED RUN FAILED: base origin/main, 88 crates, head 3d9f52d` for those two only.

### Fix after the merge: shared layers name no protocol (81cdbed)
| Test | Fix |
|---|---|
| kyubi-core `shared_layers_have_no_adapter_knowledge` | fake plant card tags moved to data (kyubi-front-door src/fake_plant_tags.toml); screen-reads write test names `fixture-write`; the scan unchanged |
Affected run (base origin/main): fmt, clippy, architecture ok; at push 2,397 passed, 1 failed (the
storage refusal); `adapter_agnostic`, kyubi-front-door and kyubi-screen-reads pass. Final: 2,484
passed, 1 failed (the storage refusal). `AFFECTED RUN FAILED: base origin/main, 88 crates, head abb125f` for that one only.

### Next (not done yet)
1. Night-run time before and after (measuring).

Reviewer, 2026-11-21: full Windows run on the merged head: fmt, clippy -D warnings (workspace),
397 test groups ok; adapter_agnostic failed on the earlier head and passes on 81cdbedf; one
role-screen test (hostile_calls_through_the_real_door) failed once while the disk was full
(9 MB free) and passes 3 of 3 after space was freed. Coupling read at every push; the
reviewer's must-fixes are done. Merged.
