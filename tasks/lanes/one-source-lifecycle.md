# Side task — one source lifecycle (audit finding 13)
Status: PLAN, waiting for approval. No code until it is approved.

Finding 13 of `tasks/lanes/audit-findings-shared.md` (branch `main-work/audit-shared`, e9c3ec1):
plant, push and poll each own the same source lifecycle (open state, pending observations,
Read admission, stop and close cleanup) in three copies. Rules 9 and 11.

## Ground rules for every step

- No change in behaviour. Every reply a package writes on the source pipe, every
  `--package-manifest` output and every probe transcript stays byte-identical. Each step is
  proved by the tests named for it, plus the golden transcripts from step 1.
- The queue receipt is never the common acknowledgement. The only receipt the shared code
  knows is task 023's `SealedThrough`. A helper that does not declare it confirms nothing.
- Protocol and transport stay in the existing backends: the plant `Driver`, the push `Codec`
  and HTTP listener, and the poll `PollSource`. Only lifecycle bookkeeping moves.
- One commit per step. Dead code is deleted in the step that makes it dead.

## Preconditions (not part of this refactor)

1. `main-work/shared-fixes` is merged. Its findings 1 and 2 give push and plant the
   sealed-through path. Today on `origin/main` both still treat the next Read as the receipt.
   Refactoring before that merge would copy the next-Read receipt into the shared code, which
   the audit forbids.
2. The poll helper exists only on `adapters/sql-rest-csv-in` (4606f09). Its users there are
   native-sql-in, native-csv-in and kyubi-sql-sink. Its `Cursors` keep a private position file
   and commit it on the next Read: that is a second position store and a next-Read receipt
   (rules of task 023, audit finding 2). Moving poll onto the sealed-through token is a
   behaviour change, so it is its own task, decided and reviewed before step 8 below.

## What is the same today, and what differs

| Piece | plant (`kyubi-plant-source`) | push (`kyubi-push-source`) | poll (`kyubi-poll-source`, branch) |
|---|---|---|---|
| Describe | same shape | same shape | same shape |
| Validate | `D::channels`; own summary text | `docs.validate` + channel count; own text | `S::validate`; own text |
| Open | resets driver, pending, catalog; checks channels; opens driver under policy timeout; checks peers | refuses a second Open; binds the HTTP listener for Collect; builds the queue | resets reader, cursors, pending; checks channels; connects; checks peers; opens `Cursors` for Collect |
| Browse | cursor/limit paging over a catalog | same paging over declared points | same paging over declared channels |
| Read | poll when pending is empty; drain pending under `EventsBudget` or `ReplyBudget` | drain the HTTP queue under `EventsBudget`; loss and silence events | `cursors.next_read()`, poll when pending is empty, drain under `ReplyBudget` |
| Receipt | `Driver::sealed()` from `SealedThrough` when the batch empties pending (after shared-fixes) | `SealedThrough` releases HTTP tickets (after shared-fixes) | next Read commits `Cursors` |
| Offered token | counter resumed from the sealed token (after shared-fixes) | same code, second copy | none |
| StopIntake | `stopped = true` | `stopped = true`, queue stops accepting | `stopped = true` |
| Close / shutdown | drop driver, pending, credentials | close queue (tickets answered "not delivered"), stop and join the server under `close_timeout_ms` | drop reader, cursors, pending, secrets |
| Credentials | only declared reference fields | only `token` | only declared reference fields |
| Peer versions | from the driver's Open | `unannounced()` of the documents | from `connect` |
| Manifest | `Documents::manifest` | `Documents::manifest` | `SourceDocuments::manifest` |

Byte-level differences that must survive the move: each helper's Validate summary text, its
error mapping (which failure becomes `Configuration`, `Disconnected`, `Budget`), where a
timeout wraps a far-side call (plant wraps open, browse, poll and sealed in `timeout_ms`; push
and poll do not), the `finished` rule (plant: stopped and pending empty; push: stopped, nothing
offered and nothing pending), and the version string in Describe (`CARGO_PKG_VERSION` of the
helper crate; all are the workspace version today, but the value must come from the helper).

## Where things move

All shared pieces go into `kyubi-source-process`, beside `server::Backend`, `EventsBudget` and
`ReplyBudget`, which all three already use. No new crate.

- `kyubi_source_process::lifecycle::Lifecycle<I: Intake>`: implements `server::Backend`. Owns
  the phase (closed, open, draining), the pending queue, the Read admission loop, the offered
  token and its resume, the Read-before-seal refusal, Browse paging, credential admission,
  peer versions and close cleanup.
- `trait Intake` (small, one per family, implemented in the existing helper crates):
  `open(...)`, `fetch(limit) -> events` (plant: driver poll; push: take from the HTTP queue;
  poll: query rows), `sealed()` (confirm to the far side), `stop_intake()`, `close()`, plus the
  family's Validate text and its timeout rule. It never sees tokens.
- `enum Receipt { None, SealedThrough }`, chosen by the package's declared capability. `None`
  confirms nothing to the far side. There is no next-Read variant.
- `kyubi_source_process::documents::PackageDocuments`: setup, versions, rating, namespace and
  contract, with the one `manifest(...)` builder. Each family keeps its own typed `Policy`.

## Order of work, each step with the test that protects it

1. **Golden transcripts, no production change.** Add a test in `kyubi-source-process` that
   drives a `Backend` in process with a fixed script (Describe, Validate, Open, Browse twice,
   Read, SealedThrough, a Read before a seal, StopIntake, drained Read, Close) and compares the
   encoded replies with files recorded from today's code. One script each for: a fake plant
   `Driver` (events and snapshot modes, with and without the position label), a fake push
   `Codec` over loopback HTTP (HTTP status per request recorded too), and later a fake
   `PollSource`. Also record `--package-manifest` output for native-bacnet, native-dnp3,
   native-melsec-mc, native-mtconnect, native-http-in and native-telegraf-in.
   Protects every later step. Proof the goldens are real: they are recorded before step 2.
2. **Browse paging** moves to one shared function; three call sites use it.
   Tests: golden transcripts; the Browse checks in the plant and push probes
   (`crates/kyubi-plant-source/tests/probe.py`, `crates/kyubi-push-source/tests/probe.py`);
   the installed contract's Browse in each package's `installed_shared_source_contract`.
3. **Credential admission and peer versions** move to shared helpers.
   Tests: golden transcripts (Open with a wrong credential key); the push probe's 401 and
   token paths; the installed contract with fixture credentials.
4. **One documents and manifest builder** replaces the three.
   Tests: the golden `--package-manifest` outputs, byte for byte; `kyubi-core --test
   adapter_agnostic`; `kyubi-connectors --test architecture`.
5. **Receipt bookkeeping** (offered token, resume parse, Read-before-seal refusal, the
   SealedThrough check) moves into one shared `Receipts` value used by plant and push; the two
   copies are deleted.
   Tests: golden transcripts (seal, wrong token, Read before seal); the push probe's
   "a Read before the sealed-through receipt must be refused" and 204 checks; the plant probe's
   DNP3 receipt audit; the shared replay qualification run by native-http-in,
   native-telegraf-in and native-dnp3 (`installed_shared_source_contract`); template-source's
   conformance tests.
6. **Plant onto `Lifecycle`.** `kyubi_plant_source::Native<D>` becomes `Lifecycle<PlantIntake<D>>`;
   its old dispatch is deleted.
   Tests: golden plant transcripts; `native_wire_probe` and `installed_shared_source_contract`
   for native-bacnet, native-dnp3, native-melsec-mc, native-mtconnect (outage, and replay for
   DNP3); kyubi-plant-source unit tests.
7. **Push onto `Lifecycle`.** The HTTP listener, queue and tickets stay in kyubi-push-source
   behind `Intake`; `sealed()` releases tickets; `close()` answers open tickets "not delivered"
   and joins the server within `close_timeout_ms`.
   Tests: golden push transcripts including HTTP statuses; `native_http_handoff_and_crash_probe`
   and `installed_shared_source_contract` for native-http-in and native-telegraf-in; the
   Telegraf Docker case where Docker is available.
8. **Poll onto `Lifecycle`**, only after precondition 2 is done and the branch is merged.
   Tests: golden poll transcripts recorded after precondition 2; the native-sql-in and
   native-csv-in conformance tests and probes on that branch; kyubi-sql-sink's tests that use
   the helper.
9. **Guard.** Add one assertion to `kyubi-connectors/tests/architecture.rs`: a signal source
   helper implements `server::Backend` only through `Lifecycle`, so a fourth copy is caught.
   Tests: the architecture test itself, run once against a deliberate fourth copy (then removed)
   to show it fails.

Each step also runs: `cargo fmt --check`, clippy `-D warnings` on the touched crates, and
`tools/smoke/run.py` for one package of the family it touches, at both depths.

## Risks and how they are caught

- **A pending or offered observation is confirmed or dropped by mistake.** The golden
  transcripts record the HTTP status for every push request and the order of every DNP3
  confirm. The replay qualification kills a source between read and seal and counts the
  readings.
- **Timeouts move.** A far-side call that gains or loses a timeout changes failure replies. The
  goldens include a stalled driver for plant, and the timeout rule stays in each `Intake`.
- **The `finished` rule merges wrongly.** The goldens include a drain after StopIntake for each
  family, with a batch still offered.
- **Describe changes its version.** The goldens compare Describe byte for byte.

## Open questions for approval

1. Is `kyubi-source-process` the right home, or should the lifecycle be a new crate?
2. Should step 8 (poll) wait for the SQL/REST/CSV lane, as proposed, or should that lane be
   rebased onto `Lifecycle` before it merges?
3. Is the guard in step 9 wanted, or is one shared implementation enough?
