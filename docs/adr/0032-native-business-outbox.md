# ADR 0032: Native business page recovery

> **Current reading (2026-11-08):** Compatible native SQLite outbox, ownership and retained-page
> authenticated delivery implemented. Read with the business ingest contract (docs/business-ingest-contract.md); no automatic active-
> runner switch, scheduled host or generic wizard.
> See the [all-ADR reading guide](README.md) for source evidence and current scope.

Status: implemented storage adapter; runtime composition remains open.

ADR 0029 assigns shared delivery/checkpoints to the Rust host. The existing
business read runner persists a page in SQLite before delivery and fences owners
with a second SQLite connection holding `BEGIN EXCLUSIVE` on `<path>.owner`.
Replacing this with an unrelated lock/format would allow a Python and native
owner to run together or strand pending submissions.

Add `kyubi-ingest-json::outbox` as a blocking local storage adapter. It retains
the v1 binding/page/pending tables, exact submitted wire bytes and original
receipt evidence. It uses the existing strict submission decoder and receipt
decoder; it does not implement another business identity/hash/receipt format.
No vendor, PLC, terminal or WAL-writer dependency is introduced. Host workers
must invoke this blocking API outside UI/async execution threads.

Use pinned rusqlite with bundled SQLite to avoid a separately installed database
server/library. This dependency is justified by native access to existing SQLite
recovery files; it is not a new configuration authority or general ORM. See
[the binding's maintained documentation](https://docs.rs/rusqlite/0.41.1/rusqlite/)
and configuration migration boundaries.

The host supplies validated item/body/receipt/main-file budgets and absolute,
host-owned local paths. Existing state over a lowered budget is refused, never
evicted. Tables, scope/instance, ordinals, identity/content keys, bodies, cursor
encoding and retained receipts are checked on open. Views, triggers and extra
application objects are refused. Local storage is protected through kyubi-fs.
Network/distributed leasing, hostile direct DB writers and encrypted storage are
not supplied by this API. SQLite main-file budget excludes its rollback journal
and owner file; reserve storage headroom accordingly.

Stage and finish use transactions, FULL synchronization and DELETE journals.
Staging does not advance a checkpoint; finishing requires every item to have a
matching durable receipt. Repeated receipts must retain their original WAL
reference/hash. A storage/commit error requires reopening and inspecting retained
state before retry, not an assumption that no local effect occurred.

No live database migration, active-runner switch, HTTP sender, automatic retries,
wizard registration, configuration DB or write-back is enabled by this slice.
The subsequent [native page-delivery slice](../business-ingest-contract.md) adds
authenticated ingress sending/recovery without switching the active runner.
See [recovery evidence and remaining order](../business-ingest-contract.md).
