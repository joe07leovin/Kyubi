# Declared machines in the outputs' tree (hole 13, revision 3)

Status: design, not built. Replaces the build on `main-work/hole-13` (head 0d8eb709), rejected at
design review. Language: Rust (web: TypeScript). Reads with `declared-items.md` (the records) and
`runtime-architecture.md` (engines step over the logs they read from their own position).

## Why the first build was rejected
- The screen role wrote `context-declared.json` in place for the collector to read: the
  collector's input was a file another role overwrites, with no sealed history.
- The context took the mapping change's time for a change the documents made (borrowed time).
- The tree was built from tags, and declared machines were bolted on after (knowledge-first
  backwards).
- A declared place the path rules refuse was dropped with `Ok(())`: silently.

## What the second draft got wrong (critic, checked in the code)
- A site with drawings and no mapping got no context at all: `capture_context_with` returns
  `(None, None)` before anything else when no mapping is imported (`run_reload.rs:693-695`).
- It added a second fold and a second decoder beside the ones that exist:
  `Documents::take` / `take_declared` / `take_closed` already fold the open set, with the
  close's version check and the `declared_most` bound (`side.rs:286-388`,
  `declared.rs:244-271`), and `DocumentRecord` already owns the codec (`lib.rs:347-359`).
- Refusals stop in the log: `declare()` logs only the first one (`front_door_documents.rs:1269-1276`).
  It also invented `declared_fits` beside the checks `declared_place` / `segment()` already make
  (`schema_pack.rs:832-909`).
- `drawing_positions::read` does not read from a position: it replays the whole log on every
  call (`drawing_positions.rs:156-177`).

## What
1. **The record already exists; nothing new is invented.** Every confirmed declaration is an
   `ItemDeclared` record in the documents log (`DocumentRecord`, kind version 7), and every end
   of one is a `DeclarationClosed`. Both are sealed, hash-chained and ordered by log position.
   Each holds who (`by`), when (`at_ms`, the time of the decision that confirmed it), the source
   document version (`version`, a SHA-256), the item's id in that document, the place, and the
   concept number. Only the documents engine writes that log. That stays as it is.
2. **One codec, one owner.** A new light crate, `kyubi-documents-contract` (built on
   `kyubi-core` and `serde` only, like the other `*-contract` crates), takes `DocumentRecord`,
   its `RecordKind` impl and `owners()`, and the plain types it holds (`Kind`, `Sure`,
   `Finding`, `DrawingFrame`, `DrawingPosition`, `Declaration`, with `encode` / `decode` /
   `check`). The code moves; it is not copied. `kyubi-documents` re-exports them under the
   same paths and its `owners()` delegates, so sealed bytes and callers do not change. There is
   no second decoder anywhere. `version()` and `id()` (sha2) stay in `kyubi-documents`.
3. **One fold.** The same crate takes the fold of declarations: `Declared::take(&record)`.
   It is the code now in `take_declared` / `take_closed` (open set, close only for the open
   version, `declared_most` and `closed_most` bounds, the not-kept counters, the change
   counter), plus what the collector needs and the screens should have had:
   - An `ItemDeclared` counts only if a confirming `DocumentDecision` for its version was
     taken earlier, and no decline after it. Otherwise it is refused and counted. The fold
     keeps one bit per decided version, bounded by the read side's document budget.
   - A `DeclarationClosed` for an id that is not open, or for another version, is ignored and
     counted (today it is ignored silently).
   `Documents` holds a `Declared` and its `take` hands those three record names to it. The
   collector holds the same `Declared`. There is no other fold.
   Signatures: hole 63's approval policy (`kyubi-security::approval::policy`) has target classes
   for writes to points only, so it requires no signature on a document confirmation today. The
   fold has one check point, "does the policy require a signature for this decision?", which
   answers no until a class for model changes exists (see Not covered).
4. **The collector follows the log from its own position.** A new
   `crates/kyubi-collector/src/documents_follow.rs` holds one open reader on
   `state/documents-log`, a `Declared`, and its position: the log id and the seq of the last
   record taken. A step reads the durable head; if it equals the position, nothing is read.
   Otherwise it reads `rows_since(position)` in pages up to that head and gives each record to
   the fold. If the reader's log id differs from the held one (the log was replaced and its
   seqs start again), the fold is dropped and the new log is replayed from the start.
5. **The log head is part of the probe.** `Probe` gains `documents: Option<(LogId, SeqId)>`,
   taken from the follower's `durable_head()` (the chain head the reader already holds, no
   record read). The probe already compares as a whole, so a new record in the documents log
   triggers a capture the way a changed file does today. No file is added to `Probe`.
6. **Knowledge first, even with no mapping.** `capture_context_with` no longer stops when no
   mapping is imported. One function in `kyubi-context` builds the snapshot in this order:
   - (a) Place every open declaration through the pack's tree projections (the
     `Hierarchy`/`Edge` scopes): an asset row and its containment rows, no point rows.
   - (b) Add each confirmed mapping row, if a mapping is imported. If its path is a declared
     node, the row attaches its point rows to that node and creates no second asset. If no
     declaration names its path, the row creates the node as today.
   - (c) Add the confirmed links.

   A site with drawings and no mapping yet seals a context of its declared machines. A site
   with neither seals nothing, as today. If a declaration and a mapping row give the same
   machine different kinds, the declared kind stays; the difference is counted as a
   contradiction and shown, never silently overwritten. The screens' tree
   (`kyubi-base::model_show::Model`) uses the same rule, so the screens and the outputs show
   one tree.
7. **The output shape stays as built.** A declared-only machine is an asset row with the same
   fields as a measured one, plus its containment rows, and no point rows. "No point" is the
   mark that it is not measured. No new column, table or format. Output crates are unchanged.
   With no declarations, the snapshot is byte-identical to today's.
8. **Each context names its own sources and time.** The version is
   `{mapping digest or "none"}+{digest of (links, open declarations)}@{documents log id}:{seq}`,
   where seq is the position of the newest declaration record folded (not the log head, so an
   upload's evidence records do not seal a new context). The log id is in it because a replaced
   log reuses seqs. `valid_from` is the later of the mapping change's time (when there is one)
   and the newest folded declaration record's own time, and never earlier than the context
   sealed before it. Any context traces back to the records behind it, with no new field in the
   snapshot record.
9. **Refused, one word, one check, on the screen.** A declaration that is not in the model is
   "refused", with a reason, everywhere: in records, metrics, logs and the screen. There are
   two moments, one check:
   - Before sealing: the documents engine places the item with `SchemaEngine::declared_place`,
     which already runs every level through `segment()`. Its refusals are `Outcome.refused`.
   - After sealing: the schema can change, so the collector asks the same engine whether a held
     place still fits: `SchemaEngine::place_fits(place)`. It is the second half of
     `declared_place` taken out as its own function (levels are the pack's, in order, ending at
     the machine level; each segment passes `segment()` unchanged). `declared_place` calls it on
     the path it built, so there is one check. `add_declared` returns its refusal instead of
     `Ok(())`. No `declared_fits` is added.

   Both kinds of refusal reach the person who confirmed the document:
   - `front_door_documents.rs::declare` keeps the whole `Outcome.refused` list (bounded by
     `[declared] items`, with a count of the rest) instead of logging the first one.
   - The front door works out "not in the outputs" with `place_fits` against the same pack the
     collector uses, over the fold's open set.
   - `DocumentsView` (`kyubi-engine-api/src/views.rs:3788`) gains
     `declarations_refused: Vec<DeclarationRefusedView { document, item, reason }>` and
     `declarations_refused_not_shown: u64`.
   - The Documents screen lists them beside the document, item and reason: `web/src/api/types.ts`,
     `web/src/api/decode.ts`, `web/src/features/model/Drawings.tsx` and its tests.
   The collector also counts its refusals in `ops_metrics` and says them once per change
   through `Report`.
10. **Files are only caches.** The collector may keep `declared-cache` in the state folder: the
    log id, the seq, the record hash at that seq, and the fold's state there. At start it is
    used only if the log has the same id and holds that seq with that hash; otherwise it is
    ignored and the log is replayed. Deleting it only costs a replay. No role writes a file for
    another role to read.
11. **Start-up reconcile, with an honest who and when.** The documents engine runs `reconcile`
    once at start, as soon as a model is prepared (today `declare` returns early with no
    prepared model, `front_door_declared.rs:173-176`; the start-up run waits for the first one).
    A declaration it seals takes its who and when from the confirming decision
    (`declared.rs:431-434`). A close caused by a decline takes the decline's
    (`declared.rs:371-376`). Any other close it seals (a machine became measured while the
    engine was down) has no person behind it: `by` is the fixed actor `start-up` and `at_ms` is
    the clock at that start. It is never dated as if a person did it.

## Where (checked in the code on this branch's base)
- New crate `crates/kyubi-documents-contract`: `DocumentRecord` and its codec, the plain types,
  `Declaration` with `encode` / `decode` / `check` / `is_id`, `owners()`, and the `Declared`
  fold. Moved from `kyubi-documents/src/lib.rs` (`:37-195`, `:219-690`) and `declared.rs`
  (`:14-155`, `:244-271`).
- `crates/kyubi-documents/src/side.rs`: `Documents` holds a `Declared`; `take` delegates
  `DocumentDecision`'s confirmation bit, `ItemDeclared` and `DeclarationClosed`. `declared()`,
  `closed_declarations()`, `declared_changes()`, `declared_not_kept()` read through it.
  `reconcile` stays in `kyubi-documents` (it needs `filing`, `settings` and `Placing`).
- `crates/kyubi-collector/src/run_reload.rs`: `Probe` (the head), `capture_context_with` (no
  early return without a mapping; version and `valid_from`). New
  `crates/kyubi-collector/src/documents_follow.rs` (the follower and the cache). The collector
  adds `kyubi-documents-contract`, not `kyubi-documents` (which brings `kyubi-ask`, `calamine`
  and the PDF readers). It turns a concept number into a kind name with `channels.ontology`.
- `crates/kyubi-context/src/schema_pack.rs`: `place_fits` split out of `declared_place`.
- `crates/kyubi-context/src/context_mapping.rs`: `snapshot_with_links` becomes the
  knowledge-first build and takes an optional mapping.
- `crates/kyubi-role-screen/src/front_door_documents.rs`: `declare` keeps the refusals; the
  start-up reconcile. `front_door_declared.rs`: the "not in the outputs" list with
  `place_fits`. The view in `kyubi-engine-api/src/views.rs` and the web files above.
- `crates/kyubi-base/src/model_show.rs`: `Model::build` / `Model::declare` get "declared kind
  stays". Today the row's kind wins (`get_or_insert_with`).

### Kept from `main-work/hole-13`
- `kyubi-context::context_mapping::add_declared`: it places through the pack's projections,
  limited to the `Hierarchy`/`Edge` scopes, with `PointMeaning` measure `Unsure` and no channel.
  Kept, returning a refusal from `place_fits` instead of `Ok(())`.
- `DeclaredMachine { place, kind }` as the tree builder's input, built from the fold. Its
  `serde` derive goes, because it is never read from a file.
- The "already in the tree, by identity" check and the depth loop that marks parents present,
  run the other way round: the rows check against the declared nodes.
- The context version digest over `(links, declared)`, and "no declarations, the same digest
  and the same snapshot".
- Tests: `crates/kyubi-sql-sink/tests/context_declared.rs` (shape, measured not repeated, link
  to a declared machine kept, SQL tree table holds it, the 5,000 + 20,000 load). The hostile
  test now expects refusals instead of silent drops. The `run_reload.rs` assertions (new
  context, no point row, digest back as before) are kept, fed through a documents log.

### Dropped from `main-work/hole-13`
`crates/kyubi-collector/src/context_declared.rs`, the file in `Probe`/`Snapshot`,
`Ports::keep_declared` in `front_door.rs`, and the file assertion in
`front_door_declared_tests.rs`.

## Why this way
- One writer, one order, one fold, one codec. The documents engine is the only writer. The
  screens and the collector read with the same fold and the same decoder, so they cannot
  disagree about which machines are declared.
- Knowledge first is literal: drawings alone give a tree; tags attach when they come.
- History comes free: closing, superseding and moving a declaration are already records.
  "Which machines were in the outputs' tree on day X" is a replay up to the log id and seq
  named in that day's context.
- The contract crate keeps the collector light, and it is the seam hole 10 (link approvals,
  the same file pattern in `context_links.rs`) and hole 65 can reuse.

## Blast radius
- New crate: `kyubi-documents-contract`. Workspace `Cargo.toml` gains it.
- Crates that change: `kyubi-documents` (types and fold move out, re-exported; bytes
  unchanged; reconcile at start), `kyubi-context` (build order, `place_fits`),
  `kyubi-collector` (follower, probe, cache, no-mapping context, version and time),
  `kyubi-role-screen` (refusals kept, "not in the outputs", start-up reconcile),
  `kyubi-engine-api` (two fields on `DocumentsView`), `kyubi-base` (kind precedence),
  `web` (types, decoder, Documents screen and its tests).
- Crates that do not change: every output crate, the sink contract, `kyubi-role-generate`
  (its `use kyubi_documents::...` paths still resolve through the re-export).
- Behaviour on a running site: the first collector start after the update replays the
  documents log once and seals one new context with the declared machines; outputs receive
  their asset and containment rows once. A site with drawings and no mapping gets its first
  context. A site with no confirmed documents sees no change, with the same digest.
- Screens: a declaration whose source was never confirmed, or whose close names another
  version, is now refused on the screens too (today `take_declared` accepts it). Only a forged
  or damaged log has such records; `reconcile` never seals them.
- Kind precedence: a machine both declared and mapped with different kinds now shows the
  declared kind in the screens and the outputs, and is counted as a contradiction.

## Downstream
- Outputs (SQL, time series, Kafka, files): the whole plant tree, with not-measured machines
  having no points. A confirmed relationship to a declared machine now reaches the outputs
  (before, it had no end and was dropped).
- Generators: no change. `drawing_positions::read` still replays the whole documents log on
  each call; moving it onto the follower is separate work (see Not covered).
- Rules: a rule on a declared machine has no signal until a tag is mapped. Nothing changes.
- Attach later: a mapping row whose path is the declared one lands on the same node. The id,
  relationships and position stay the same, and the machine turns from not measured to
  measured in the next context.
- Holes 10 and 65 can follow this pattern.

## Migration of existing data
- `ItemDeclared` / `DeclarationClosed` already in documents logs: read as they are, by the same
  codec moved to its new crate. No rewrite, no version bump.
- Documents confirmed before kind version 7, or a decision whose declarations were never sealed
  (the process died in between): the start-up `reconcile` seals them, dated by the decision.
- `context-declared.json` on test boxes that ran the rejected branch: never read. The collector
  deletes it at start (one line, dev phase, no compatibility code).
- Earlier sealed contexts are untouched.

## Tests (rules 14)
**Load**
- 5,000 declared plus 20,000 tags in one snapshot (kept). Time and memory printed; the item
  limit `[declared] items` enforced.
- A documents log of 100,000 evidence records and 5,000 declarations: restart with the cache
  and without it. Both times printed; with the cache only the records after its seq are read
  (records-read counter asserted).
- One new declaration over 5,000 open ones reads only the new records and seals one context.
  When the head has not moved, a probe reads zero records. Work grows with the change.

**Failure**
- No documents log: the same digest and the same snapshot as today.
- No mapping, three confirmed declarations: one context with three asset rows and no point
  rows. Then a mapping is imported: the next context attaches points to the same nodes.
- A damaged or unreadable documents log: the collector keeps the last sealed context and says
  why. It never seals a context that has lost declared machines.
- The documents log replaced (new log id, seqs from 1): the follower drops its fold and
  replays; the cache for the old id is ignored.
- Kill between the decision and its declarations: the start-up `reconcile` completes them,
  dated by the decision. Kill after a measured change: its closes carry `start-up` and the
  start's time.
- Kill between the collector's fold and its seal: the restart gets the same version string and
  seals no duplicate context.
- A cache with a wrong hash, a wrong log id, or a missing or garbled file: ignored, and a full
  replay gives the same open set.
- A document withdrawn: its machines leave the next context; the sealed history keeps both
  records.

**Hostile input**
- A forged `ItemDeclared` with no confirming decision earlier in the log is refused and counted,
  in the collector and on the screens alike. The same for one whose document was declined.
- Places with `/`, control characters, empty or repeated levels, a level the pack lacks, or too
  many levels: refused, with the reason in `DocumentsView.declarations_refused` and in metrics.
  A test asserts every one reaches the view (not only the first).
- More refusals than the bound: the view holds the bound and `declarations_refused_not_shown`
  holds the rest.
- A kind text like `'; DROP TABLE asset;--` reaches SQL only as a bound value (kept).
- A `DeclarationClosed` for an unknown id, or for another version than the open one: ignored
  and counted. The newer declaration stands.
- Two declarations at one place give one node. A row at a declared path gives no second asset.

**Integrity**
- One codec: a test lists every `RecordKind` impl whose `NAMES` include `ItemDeclared` and
  finds exactly one.
- One fold: `Documents` and the collector's follower, fed the same log, give the same open set,
  refusals and counters.
- `place_fits` accepts every path `declared_place` returns, for every pack in the repo.
- Bytes sealed before the move decode the same after it (a fixture log from kind version 7).
- The sealed log still verifies after a full run.

## Not covered
- A signature on document confirmations. Hole 63's policy has no class for model changes, so no
  signature is required today. Adding one means a policy class, an optional assertion on
  `DocumentDecision` (kind version 8) signed through the front door's ceremony, and the fold's
  check point asking the policy. That is the owner's decision on which model changes need a key.
- `kyubi-role-generate` reading the documents log from a position instead of a full replay.
  Same follower, separate work.
- A collector on a different box from the documents engine. The follower reads the local state
  folder; the sealed link carries the documents log later.
- Joining a declared machine and a mapped one that are spelled or placed differently.
- Resolving a kind contradiction. Here it is only counted and shown.
- Hole 10's links file and hole 65's contract files: same pattern, separate holes.
