# ADR 0028: Paged immutable WAL evidence inside the terminal

> **Current reading (2026-11-08):** Paged original evidence and session-local business-ID index
> implemented. Index is not persistent database search or a complete B+ tree WAL query engine.
> Detached reads do not repair data or establish whole-chain qualification.
> See the [all-ADR reading guide](README.md) for source evidence and current scope.

- **Status:** Implemented; native CI/release qualification remains required.
- **Date:** 2026-11-04

## Decision

F3 Inspect in `kyubi open` is a read-only browser, not a command approval or
mapping editor. The core EvidenceRead port returns compact original evidence;
the composition root injects an adapter over the existing detached WalReader.
No TUI dependency on a storage/protocol adapter and no second WAL parser is added.

Raw uses configured log_dir, Mapping uses the existing mapping-history location,
and Write uses state/write. Chains retain separate identities and sequence orders.
Missing logs or refs are Unavailable, not declared corrupt. Unsupported/foreign
chain references are refused rather than resolved against a same-numbered local
record. Custom gateway write directories outside this workspace remain accessible
through the existing CLI `read --log`; Inspect does not guess their location.

Readers open lazily, take no writer lock, repair nothing and serve only the
existing acknowledged head. The adapter caches at most three readers. Native WAL
opening/reading runs on a dedicated bounded worker; slow storage cannot trap
terminal input, quitting or Configure. One request runs, one newer intent is kept,
and responses carry generations so superseded pages cannot overwrite newer intent.
Cached readers reuse the existing WAL segment/index metadata; opening can still
scan a large log and is not promised constant time.

Business-only queries in F4 build a session-local index of business record
sequence IDs while scanning the WAL. Each scan window uses one streaming read.
Subsequent queries skip already scanned telemetry and load matching candidates
through the verified reader. The index is bounded to 100,000 IDs and falls back
to sequential paging at capacity. It stores no payloads or files, checks its
scanned-through hash against the WAL, and rebuilds when the terminal is reopened.

## Bounds and evidence semantics

Each page returns at most 50 previews, scans at most 500 original records and
returns its actual scanned-through cursor. Sparse filters advance rather than
looping over the same nonmatching records. Returned previews retain hashes,
previous hashes, actual chain/sequence, original record type and source identity,
local/source time, encoding, quality and typed links where available. The existing
CLI scalar decoder provides bounded value previews. No current mapping is applied.

Payload previews contain the first 256 bytes as hex and explicit total length.
Each rendered field/summary is capped at 1024 UTF-8 bytes at character boundaries;
large text/JSON values are not decoded into unbounded preview strings. One bounded
WAL envelope is decoded transiently by the existing engine; its configured frame
limit still applies. The browser does not promise a memory cap smaller than one
valid envelope. It retains one compact page and 64 cursor/reference bookmarks,
not the full record history. No payload duplication or permanent export is added.

The decoder checks existing frame/envelope integrity. The UI says that full-chain
verification was not requested; it never badges a visible page as the whole log
Verified. `kyubi verify` remains the explicit verification tool. A decode/read
failure is visible, retains any prior page with its own log identity, pauses
follow, and attempts no repair. Missing references are not evidence of corruption.

Filters are AND terms: device:, channel:, command:, kind:, after:, before:, plus
plain text. Matching uses original bounded metadata. Time bounds are inclusive
local-recording epoch milliseconds; records without that time do not match them.
The query is at most 256 bytes and rejects controls/invalid time syntax explicitly.
There is no inferred ontology classification, current-name overlay or auto-promotion.

## Navigation and follow

Left/Right selects Raw/Mapping/Write; PgDn/PgUp pages through scanned ranges.
j/k selects; i/Enter opens a wrapped/scrollable original-evidence inspector.
[ and ] selects a typed link; l follows it, clearing the filter and enforcing the
original target LogId. Close details with Esc and Backspace returns to the prior
bookmark. Missing target records are reported without presenting a different row
as the requested record. Foreign edges must not silently resolve locally.

Follow is explicit (f). Selecting/inspecting/filtering pauses it. While paused,
head-only polling shows newly appended record count in the selected chain without changing the page
or selected record; it is not a count of new filter matches. A backwards/unavailable
head pauses follow and requests a refresh rather than silently trusting stale
selection. Full refresh is r. Search text, including q, stays text while editing;
exiting elsewhere still routes through Configure's dirty-draft guard.

## Evidence

Tests cover active writer/reader concurrency and advancing acknowledged heads,
50-row pages, sparse-filter scan limits, large payload previews, foreign links,
missing logs, corrupt segments without repair/byte changes, filter validation,
head-only selection stability, follow pause and stale worker responses. Committed
80x24/160x50 TestBackend snapshots include timeline, details, help and all cell
styles, with ASCII/monochrome checks. Canonical records and known answers do not
change. Ignored/Docker tests and full-workspace local gates are not run.

Windows/macOS/Linux runtime behavior continues to rely on their existing native
storage implementation; native CI validates compilation/tests, not hardware
power-loss durability. Capacity/free-space sampling and richer per-device charts
remain future work. CMMS integration is the next integration-roadmap milestone.

## Captured inspection settings extension (2026-11-08)

The earlier fixed inspection budgets describe historical defaults. The existing
revisioned settings authority now supplies an inspection snapshot to F3/F4 backend
and controller, and the CLI read formatter. Runtime page/scan/query/preview guards
and labels use that same opening snapshot. Saves require terminal reopen; each new
CLI read captures desired policy. No collector identity or audit activation changes.

```mermaid
flowchart LR
    SETTINGS["Existing settings repository / file-F1 CAS"] --> SNAP["Captured inspection policy"]
    SNAP --> INPUT["Query validation and UI page guard / labels"]
    SNAP --> READER["Indexed / sequential acknowledged reads and previews"]
    READER --> ORIGINAL["Unchanged WAL identities and typed links"]
```

Settings documents export v6; v1-v5 revisions retain exact bytes/hashes and frozen
pre-extension behavior. Legacy public entry points retain owned default behavior.
This refines operating budgets, not immutable record formats or the read-only/
sole-writer boundary. See [inspection setting units, bounds and activation](../runtime-settings.md#inspect-and-cli-read-settings)
and [story acceptance/evidence](../stories/2026-11-08-007-inspection-settings.md).
