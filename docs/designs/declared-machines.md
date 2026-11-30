# Declared machines in the outputs' tree (hole 13, revised)

Status: design, not built. Replaces the build on `main-work/hole-13` (head 0d8eb709), rejected at
design review. Language: Rust. Reads with `declared-items.md` (the records) and
`runtime-architecture.md` (engines step over the logs they read from their own position).

## Why the first build was rejected
- The screen role wrote `context-declared.json` in place for the collector to read: the
  collector's input was a file another role overwrites, with no sealed history.
- The context took the mapping change's time for a change the documents made (borrowed time).
- The tree was built from tags, and declared machines were bolted on after (knowledge-first
  backwards).
- A declared place the path rules refuse was dropped with `Ok(())`: silently.

## What
1. **The record already exists; nothing new is invented.** Every confirmed declaration is an
   `ItemDeclared` record in the documents log (`DocumentRecord`, kind version 7), and every end
   of one is a `DeclarationClosed`. Both are sealed, hash-chained and ordered by log position.
   Each holds who (`by`), when (`at_ms`, the time of the decision that confirmed it), the source
   document version (`version`, a SHA-256), the item's id in that document, the place, and the
   concept number. Only the documents engine writes that log. That stays as it is.
2. **The collector reads the documents log itself.** The collector follows the log read-only
   from its own position, the way `kyubi-role-generate` already reads it
   (`drawing_positions.rs::read`). It folds only four record names: `DocumentDecision`,
   `ItemDeclared`, `DeclarationClosed`, and `DocumentKept` (for the document's name). The result
   is the open set: id → place, concept, version, by, at.
3. **A declaration counts only behind a confirmation.** An `ItemDeclared` counts only if a
   confirming `DocumentDecision` for its version was sealed earlier in the same log, and no
   decline came after that. Anything else is refused and counted (see "Invalid is visible").
   Signatures: hole 63's approval policy (`kyubi-security::approval::policy`) has target classes
   for writes to points only. It has no class for model changes, so it requires no signature on
   a document confirmation today. The fold has one check point for this: "does the policy
   require a signature for this decision?" Today the answer is always no. When a class for model
   changes is added, the check asks the policy and refuses unsigned decisions (see Not covered).
4. **Knowledge first: the tree comes from declarations, then tags attach.** One function in
   `kyubi-context` builds the snapshot in this order:
   - (a) Place every open declaration through the pack's tree projections (the
     `Hierarchy`/`Edge` scopes): an asset row and its containment rows, no point rows.
   - (b) Add each confirmed mapping row. If its path is a declared node, the row attaches its
     point rows to that node and creates no second asset. If no declaration names its path, the
     row creates the node as today (measured, named by no source).
   - (c) Add the confirmed links.

   If a declaration and a mapping row give the same machine different kinds, the declared kind
   stays. The difference is counted as a contradiction and shown; it is never silently
   overwritten. The screens' tree (`kyubi-base::model_show::Model`) uses the same rule, so the
   screens and the outputs show one tree.
5. **The output shape stays as built.** A declared-only machine is an asset row with the same
   fields as a measured one, plus its containment rows, and no point rows. "No point" is the
   mark that it is not measured. No new column, table or format. Output crates are unchanged.
   With no declarations, the snapshot is byte-identical to today's.
6. **Each context names its own sources and time.** The context version becomes
   `{mapping digest}+{digest of (links, open declarations)}` (the digest scheme the branch
   built). `valid_from` is the later of the mapping change's time and the newest folded
   declaration record's own time, and never earlier than the context sealed before it. The
   version ends with `@{seq}`, the position of the newest declaration record it folded (not
   the log head, so a new upload's evidence records do not seal a new context). Any context
   can then be traced back to the records behind it, with no new field in the snapshot record.
7. **Invalid is visible.** A declaration the current schema cannot place is refused, never cut
   and never dropped quietly. Examples: a level the pack does not have, a `/` or control
   character, an empty or repeated level, more levels than the pack's owner level. One shared
   check, `context_mapping::declared_fits(engine, place) -> Result<(), Refusal>`, is used in two
   places:
   - The documents engine runs it before sealing, so the person confirming sees the refusal on
     the Documents screen, with the item and the reason. This uses the existing
     `Outcome.refused` list.
   - The collector runs it again when it builds the tree, because the schema can change after
     sealing. The refused declarations (id, document version, reason) are counted in
     `ops_metrics`, said once per change through `Report`, and listed on the Documents screen as
     "not in the outputs", worked out with the same check.

   An `ItemDeclared` with no confirmation is refused the same way. So is a `DeclarationClosed`
   for an id that is not open.
8. **Files are only caches.** The collector may keep `declared-cache` in the state folder. It
   holds the log id, a position, the hash at that position, and the open set and refusals at
   that point. At start, the cache is used only if the log still holds that position with that
   hash; otherwise it is ignored and the collector replays the log from the start. Deleting the
   cache only costs a replay. No role writes a file for another role to read.

## Where (checked in the code on `origin/main`, 03733e2d)
- `crates/kyubi-documents/src/declared.rs`: `Declaration`, `reconcile`, `Placing`. The record and
  its codec (`encode`/`decode`/`check`, which need only `kyubi-core`) move to
  `kyubi-context-contract` (new module `declared`). `kyubi-documents` wraps the moved types in
  `DocumentRecord::ItemDeclared` / `DeclarationClosed`, so the sealed bytes do not change.
  `id()` (sha2) stays in `kyubi-documents`.
- `crates/kyubi-documents/src/lib.rs`: `DocumentRecord`, which is `RecordKind` version 7 with
  `NAMES`. No new kind and no version bump.
- `kyubi-context-contract` (built on `kyubi-core` only): adds a read-only view of the
  documents-log kind that decodes the four names above and skips the rest, plus that kind's
  owner for reading. This means the collector does not depend on `kyubi-documents`, which would
  bring in `kyubi-ask`, `calamine` and the PDF readers. A contract test in `kyubi-documents`
  checks that the view decodes byte-for-byte what `DocumentRecord` encodes, for every name, and
  that it skips every other name.
- `crates/kyubi-role-screen/src/front_door_documents.rs`: `documents_log()` (the
  `state/documents-log` WAL, `LogMode::Sealing`) and the engine thread. Two changes: at start it
  runs `reconcile` once (the gap that `declared-items.md` "Not in this slice" names), and
  `front_door_declared.rs::ModelPlacing::place` also runs `declared_fits`.
- `crates/kyubi-collector/src/run_reload.rs`: `Probe` (the file list it watches), `Snapshot`
  (the digest parts), `capture_context_with` (where version and `valid_from` are set). A new
  module, `crates/kyubi-collector/src/documents_follow.rs`, holds the follower and the cache.
  The collector already has `kyubi-context-contract`, and `channels.ontology` (a `Dictionary`)
  to turn a concept number into the dictionary's kind name.
- `crates/kyubi-context/src/context_mapping.rs`: `snapshot_with_links` becomes the
  knowledge-first build, and `declared_fits` lives here.
- `crates/kyubi-base/src/model_show.rs`: `Model::build` / `Model::declare` get the same "declared
  kind stays" rule. Today the row's kind wins (`get_or_insert_with`).

### Kept from `main-work/hole-13`
- `kyubi-context::context_mapping::add_declared`: it places through the pack's projections,
  limited to the `Hierarchy`/`Edge` scopes, with `PointMeaning` measure `Unsure` and no channel.
  It is kept, but returns a `Refusal` instead of `Ok(())` for an unfit place.
- `DeclaredMachine { place, kind }` as the tree builder's input, built from records. Its
  `serde` derive goes, because it is never read from a file.
- The "already in the tree, by identity" check and the depth loop that marks parents present
  are kept. They run the other way round now: the rows check against the declared nodes.
- The context version digest over `(links, declared)`, and "no declarations, the same digest
  and the same snapshot".
- Tests: `crates/kyubi-sql-sink/tests/context_declared.rs` (shape, measured not repeated, link
  to a declared machine kept, SQL tree table holds it, the 5,000 + 20,000 load). The hostile
  test is kept but now expects refusals instead of silent drops. The `run_reload.rs` test
  assertions (new context, no point row, digest back as before) are kept, now fed through a
  documents log.

### Dropped from `main-work/hole-13`
`crates/kyubi-collector/src/context_declared.rs`, the file in `Probe`/`Snapshot`,
`Ports::keep_declared` in `front_door.rs`, and the file assertion in
`front_door_declared_tests.rs`.

## Why this way
- One writer, one order. The documents engine is the only writer of declarations. The
  collector is a reader at its own position, as the runtime design says an engine is. No role
  writes another role's input.
- History comes free: closing, superseding and moving a declaration are already records.
  "Which machines were in the outputs' tree on day X" is a replay up to the position named in
  that day's context.
- The contract module keeps the collector light, and it is the seam that hole 10 (link
  approvals, the same file pattern in `context_links.rs`) and hole 65 can reuse.

## Blast radius
- Crates that change: `kyubi-context-contract` (new module), `kyubi-documents` (types moved,
  bytes unchanged, reconcile at start), `kyubi-context` (build order, `declared_fits`),
  `kyubi-collector` (follower, cache, version and time), `kyubi-role-screen` (reconcile at start,
  the "not in the outputs" list), `kyubi-base` (kind precedence).
- Crates that do not change: every output crate, the sink contract, the generator role.
- Behaviour on a running site: the first collector start after the update seals one new context
  that includes the declared machines, and outputs receive their asset and containment rows
  once. A site with no confirmed documents sees no change, with the same digest.
- Kind precedence: a machine that is both declared and mapped with different kinds now shows
  the declared kind in the screens and the outputs, where the row's kind won before. It is
  counted as a contradiction.

## Downstream
- Outputs (SQL, time series, Kafka, files): the whole plant tree, with not-measured machines
  having no points. A confirmed relationship to a declared machine now reaches the outputs
  (before, it had no end and was dropped).
- Generators: no change. They still read the documents log through `drawing_positions.rs`.
- Rules: a rule on a declared machine has no signal until a tag is mapped. Nothing changes.
- Attach later: a mapping row whose path is the declared one lands on the same node. The id,
  relationships and position stay the same, and the machine turns from not measured to
  measured in the next context.
- Holes 10 and 65 can follow this pattern (the collector follows the sealed records; no file
  written for another role).

## Migration of existing data
- `ItemDeclared` / `DeclarationClosed` already in documents logs: read as they are. No
  rewrite, no version bump.
- Documents confirmed before kind version 7, or a decision whose declarations were never sealed
  (the process died in between): the documents engine's start-up `reconcile` seals them, dated
  by the original decision's who and when.
- `context-declared.json` on test boxes that ran the rejected branch: never read. The collector
  deletes it at start (one line, dev phase, no compatibility code).
- Earlier sealed contexts are untouched. History before the update stays as it was sealed.

## Tests (rules 14)
**Load**
- 5,000 declared plus 20,000 tags in one snapshot (kept). Time and memory are printed, and
  the item limit `[declared] items` is enforced.
- A documents log of 100,000 evidence records and 5,000 declarations: restart with the cache
  and without it. Both times are printed, and with the cache only the records after its
  position are read (records-read counter asserted).
- One new declaration over 5,000 open ones reads only the new records and seals one context.
  When the log head has not moved, a probe reads zero records. Work grows with the change, not
  with the total state.

**Failure**
- No documents log: the same digest and the same snapshot as today.
- A damaged or unreadable documents log: the collector keeps the last sealed context and says
  why. It never seals a context that has lost declared machines.
- Kill between the decision and its declarations: the next start's `reconcile` completes them.
- Kill between the collector's fold and its seal: the restart gets the same version string and
  seals no duplicate context.
- A cache with a wrong hash, a wrong log id, or a missing or garbled file: ignored, and a full
  replay gives the same open set.
- A document withdrawn: its machines leave the next context, and the sealed history keeps both
  records.

**Hostile input**
- A forged `ItemDeclared` with no confirming decision earlier in the log is refused and counted.
  The same goes for one whose document was declined after its confirmation.
- Places with `/`, control characters, empty or repeated levels, a level the pack lacks, or too
  many levels are refused with a reason on the Documents screen and in metrics. A test asserts
  the count and the reason, so none goes missing.
- A kind text like `'; DROP TABLE asset;--` reaches SQL only as a bound value (kept).
- A `DeclarationClosed` for an unknown id, or for another version than the open one: ignored
  and counted. The newer declaration stands.
- Two declarations at one place give one node. A row at a declared path gives no second asset
  row.

**Integrity**
- The contract view and `DocumentRecord` give the same bytes for every name.
- The sealed log still verifies after a full run.
- A replay of the log alone gives the same open set as the live follower.

## Not covered
- A signature on document confirmations. Hole 63's policy has no class for model changes, so no
  signature is required today. Adding one means: a policy class, an optional assertion on
  `DocumentDecision` (kind version 8) signed through the front door's ceremony, and the
  follower's check point asking the policy. That is the owner's decision on which model changes
  need a key.
- A collector on a different box from the documents engine. The follower reads the local state
  folder; the sealed link carries the documents log later.
- Joining a declared machine and a mapped one that are spelled or placed differently (name
  matching, separate work).
- Resolving a kind contradiction. Here it is only counted and shown.
- Hole 10's links file and hole 65's contract files: same pattern, separate holes.
