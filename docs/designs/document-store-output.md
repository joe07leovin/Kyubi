# Document-store output (hole 60 acceptance test)

> (owner-approved) Delivery superseded by clr-boundary.md: the package receives finished packets from the host and never calls kyubi_clr.
>
> (owner-approved) What changes here: the package holds no `Writer`; it receives TypedRow packets with their ModelSchema, maps each cell to BSON and answers Delivered or Refused, and the host commits after Delivered and records the CLR's losses.

Status: design, 2026-12-01. Builds on the CLR writer in `main-work/hole-60-rest`
(`kyubi_clr::writer::Writer`, `output::TypedRow`, `output::Audit`, the `readable-row` profile).
Language: Rust. No code here.

## Why

Hole 60 says every output is one shared writer (the CLR) plus a format profile (data) plus a
transport (bytes on a wire). This output is the test of that claim: a new category, the
document database, added with nothing but those two pieces. MongoDB is the first target; it is
a driver choice inside the package, not the package's name.

## Pass criteria (stated up front)

1. Zero changes to `crates/kyubi-clr`.
2. Zero changes to any other output (`crates/native-*`, `connectors/native-*`) or to shared
   encoding code (`kyubi-clr`, `kyubi-sink-process`, `kyubi-sql-sink`, `kyubi-http-sink`,
   `kyubi-sink-context`). This criterion depends on CLR fault 1 (below) being fixed and merged
   first: until then, adding a crate means editing two architecture tests by hand.
3. Allowed outside the two new pieces: the workspace member line, `Cargo.lock`, one row in
   `context/formats/README.md`, the package's catalogue/installer entry (data), its tutorial.
4. If the build needs any shared change, it stops: the change is written up as a CLR fault,
   fixed and merged first on its own, then the output continues. The fault count is part of
   the result (zero is the pass).
5. No new hole rows unless the build finds one.

### CLR fault 1 (found while designing, before any build)

Two architecture tests list crates by hand: `the_plain_text_loopback_rule_lives_once` and
`message_outputs_send_only_what_the_clr_writer_builds`. A new output would have to be added to
both lists, a shared change the test forbids, and an output left off a list escapes its check.
Fix, on `main-work/hole-60-rest` after origin/main is merged into it (the loopback test and `adapter_write::plain_text_allowed` exist only on main at 558c798ca): both tests discover crates from the workspace (`cargo
metadata` members) instead of a written list. The fault counts in the result; the output build
starts only after that fix is merged.

## Piece 1: the profile (data)

`context/formats/document-row.toml`, family `row` (named typed cells), so values keep their
types; the `json` family would turn time and large integers into text.

- `[values]`: `large_integers = "number"`, `bytes = "raw"`, `json = "text"`,
  `non_finite = "keep"` (the target stores NaN and infinity).
- `[tables]`: `readings`, `context`, `gaps` name the collections.
- `[native.mongodb]`: `text = "string"`, `bytes = "binData"`, `bool = "bool"`, `u8 = "int"`,
  `i64 = "long"`, `u64 = "decimal"` (exact, no cut), `f64 = "double"`, `time_ms = "date"`.
- Fields as `readable-row` (point, point_id, machine, value columns per kind, quality, unit,
  time), plus `[[context_field]]` and `[[gap_field]]`. Every other record kind under
  `[not_sent]` with why.
- Text cells name `max_bytes` so one document stays under the target's 16 MiB limit; longer is
  a recorded loss, never cut. A test sums every field's `max_bytes` (and the widest encoding
  of each fixed-size type) plus the audit fields and `_id`, and fails unless the total is under
  16 MiB.
- No profile field may be named `_id` or start with `kyubi_`: those names belong to the
  transport. The transport refuses such a profile at open, with the field named.
- Documents are flat. Nested documents would need dotted names to nest in the row family: that
  is a CLR feature, not a transport job, and is out of this test.

## Piece 2: the transport package

Crate `crates/native-document-store`, package `connectors/native-document-store`, started from
`crates/template-sink`, implementing `kyubi_sink_process::server::Backend`. Driver: `mongodb`
(Apache-2.0, MSRV 1.88, workspace is 1.89) with `bson` (MIT). Checked against `deny.toml`:
its required and TLS dependencies are MIT, Apache-2.0, ISC or CDLA-Permissive-2.0
(`webpki-roots` 1.x), all on the allow list; `cargo deny check` on the branch is the proof.

- **Connect**: host, port, database, replica set from `setup.toml`; the connection string is
  built in the transport, never stored with a password in it.
- **TLS and login**: TLS on by default; username, password and the optional CA file / client
  certificate come only through `credentials.toml` and `kyubi_credentials` (the secrets port).
  No dependency on `kyubi-sql-sink`. A secret never appears in a reason, log or error.
- **TLS off**: only when `kyubi_adapter_contract::adapter_write::plain_text_allowed` says yes
  (simulator consent plus a literal loopback IP address). The transport has no loopback check
  of its own; `localhost` and any `mongodb+srv` address are refused as plain text, since
  neither is a literal loopback IP.
- **Writer lifecycle**: the transport holds one `Writer` and passes the host through to it:
  `Backend::open` to `Writer::open`, the cited contract to `Writer::contract`, and
  `Backend::resume` to `Writer::resume`, so a reading after resume carries the same context
  and lines as in one pass. `Writer::commit` is called only after the bulk write is confirmed
  with write concern majority and journal; a batch not confirmed is never committed.
- **Write**: `Writer::rows` gives a `Batch<TypedRow>`; the transport maps each cell to a BSON
  value by the profile's `[native.mongodb]` type name and nothing else. It never reads the
  record or renders a value. Each row's `TypedRow::losses()` is recorded, as the SQL sink does.
  The audit set goes in as fields (`kyubi_log`, `kyubi_log_genesis`, `kyubi_position`,
  `kyubi_hash`, `kyubi_format`, `kyubi_contract`).
- **Idempotent upsert**: `_id` is the log genesis plus the log position. Each record is a
  replace-with-upsert on that `_id`, so a retried batch writes the same documents again, never
  twice.
- **Batching**: one unordered bulk write per batch per collection, sized by `delivery.toml`
  (`batch_records`, `request_bytes`, `in_flight`), under the host's bounds.
- **Delivery confirmation**: write concern `majority` with journal; a batch is confirmed only
  when the bulk result counts every record as matched or upserted. Declared-not-sent records
  are confirmed with nothing written, as the CLR says.
- **Refused, set aside**: a document the target refuses (too large, a collection validator
  fails, a duplicate on any index other than `_id`) and a record the writer refuses
  (`Batch::refused`) are a refusal of that record, not a hold. As
  `kyubi_sql_sink::deliver_named` does, the rows before it are written and confirmed, then the
  transport returns `Error::Refused { at, reason }` and the host sets that record aside. In an
  unordered bulk write, `at` is the first refused index; documents after it that the server
  already wrote are written again on the retry from `at + 1`, which the `_id` upsert makes
  harmless.
- **Retry**: network loss, primary step-down and retryable-write errors retry after
  `retry_ms`.
- **Hold, with reason**: only login, TLS and setup faults (wrong database, missing rights,
  write concern not available) hold the output with a `Held` reason the screens show.
- **Describe the target**: server version, the three collections, their indexes and
  validators, and the write concern in force; checked before the first batch (`describes:
  true`).

## Tests

- **Contract**: the shared sink contract suite, plus: same batch twice gives one document per
  record; a restart mid-batch gives no gap and no duplicate; a reading after resume carries
  the same context as in one pass; u64 max, NaN, infinity, bytes and a long text arrive exact
  or as a recorded loss; a refused record kind is set aside; a too-large document, a validator
  failure and a duplicate on a second unique index each give `Error::Refused` at the right
  position with every earlier row confirmed, and the retry leaves one document per record;
  `Writer::commit` is not reached when majority-with-journal is not confirmed; a profile field
  named `_id` or `kyubi_*` is refused at open; profile `max_bytes` total plus audit fields
  stays under 16 MiB.
- **Load**: a sustained rate at the configured batch size with memory flat over the run.
- **Failure**: server killed mid-batch, primary stepped down, password revoked, TLS
  certificate wrong; each ends in retry or a named hold, never a silent drop. TLS off with
  `localhost`, a `mongodb+srv` address or no simulator consent is refused.
- **Hostile input**: text holding `$` operators and dotted keys stays a plain value (typed
  BSON, never parsed); a profile field name the target forbids (`$` start, `.`, NUL) refuses
  the profile at open.
- **Smoke**: a real MongoDB server (container where Docker exists, the server binary
  elsewhere), Windows, Linux and macOS. The server is a test target only, never shipped.

## Record when done

| Measure | How |
|---|---|
| Time | First commit to merge, wall clock and builder hours |
| Transport lines | Non-blank, non-comment lines in `crates/native-document-store/src` |
| Package data lines | Lines in `connectors/native-document-store/*.toml` |
| Profile lines | Lines in `context/formats/document-row.toml` |
| Lines outside | `git diff --stat` outside the above and point 3: must be 0 |
| CLR faults found | Each one named, with its fix commit (fault 1: hand-listed crates in two architecture tests) |
