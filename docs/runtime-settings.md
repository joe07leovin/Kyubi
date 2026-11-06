# Local runtime settings

Open `kyubi open`, select **F1 Configure**, then **Ctrl+G settings**.
Use Up/Down to select a field, Enter to enter a replacement (zero where allowed), and
Enter again to review the exact before/after values. **Ctrl+S** stores only
that reviewed field against the displayed revision. Esc cancels entry or review;
Esc from the field list returns to Configure. Saving displays progress and
settles before leaving. R reloads after validation or stale-edit errors.
No raw JSON is required. Names ending in `_ms` use milliseconds, `_bytes` use
bytes; other units are explicit in the name or are item counts.

The same application action is available for scripting:

```text
kyubi settings show
kyubi settings set ui.freshness_ms 750 --expect <revision> --by <actor>
kyubi settings history --limit 20
```

For file-based editing, export the current complete policy to a **new** TOML file:

```text
kyubi settings export runtime-settings.toml
# Edit values under [policy.runtime], [policy.ui], [policy.security], [policy.repository], [policy.recovery], [policy.planning].
kyubi settings review runtime-settings.toml
kyubi settings import runtime-settings.toml --review <review-digest> --by <actor>
```

Review shows a structured before/after table and changes nothing. Import requires
the exact review digest and exported revision. Editing the file after review or
saving through another interface makes the import fail visibly. Unknown, missing,
disallowed zero, duplicate and unsupported-version fields are rejected. Export never
overwrites an existing file. The bounded file contains the complete typed policy
and expected revision, with no credentials.

The settings file is an explicitly reviewed candidate, **not a second live
source** or an automatically watched override. The existing repository is the
single desired-policy revision authority. File import and TUI edits call the
same validation/update action; both produce the same revision/audit history.
No existing revision bytes are rewritten. Version-three documents include planning
and recovery settings; version-one/two documents use frozen compatibility definitions
described below.

The store is `settings.db` in the selected workspace state directory, including
an explicit `--state` override. It contains bounded, immutable numeric policy
revisions with actor, time, parent and digest. It contains no credentials.
Concurrent changes from the same revision cannot silently overwrite each other.
An explicit database capacity bounds retained history; exhaustion rejects the
new change and preserves prior revisions. Do not delete history to make room.

`config/runtime-defaults.toml` plus the owned
`config/recovery-planner-defaults.toml` asset seed a genuinely new database once.
Duplicate declarations across these assets fail rather than choose precedence. Editing the
seed does not overwrite an existing database. Existing invalid, empty, corrupt,
unavailable or unsupported stores fail visibly; they never fall back to TOML.
Older offline readers and explicit library constructors without a store retain
bundled compatibility defaults. Normal collector and TUI startup create/read
the selected store and inject one validated snapshot into their owners.

## When changes take effect

- `runtime.*`: restart the collector. Budgets also captured by terminal backends
  (browse/discovery, inspection and operations reads) require terminal reopening. The running collector retains its captured
  values and refuses live activation of a changed runtime policy. Runtime policy
  identity participates in the existing configuration fingerprint and activation
  WAL evidence. A stored revision is not proof of activation.
- `recovery.*`: restart the collector; reopen the editor to load its new desired values.
  These settings join runtime identity and are not hot-activated.
- `planning.*`: restart the collector; reopen the editor. These values join runtime
  identity and cannot be hot-activated.
- `ui.*`: reopen the terminal. CLI status reads the current freshness policy;
  an already open TUI keeps its captured policy until reopened.
- `security.*`: applies to the next preparation/review. Policy changes invalidate
  an earlier certificate preparation review; existing identities are untouched.
- `repository.*`: applies to the saving transaction and subsequent updates.
  A limit below already retained pages is rejected.

Budgets have fixed safety ceilings, including a one-second maximum event poll
wait so a numeric setting cannot make terminal input unresponsive. Validation
rejects disallowed zero, unknown fields, overflow and values above the declared ceilings.

## Compatibility and limits

Connection declarations and mapping bundles retain their existing authority and
formats. Theme assets still own branding/colours; protocol constants, fixed
format bounds and structural layout dimensions remain in their owning code.
This is a numeric policy migration, not a migration of connection configuration,
a persistent business query index, or a completed generic connection wizard.
SQLite must live on storage supporting its transactional locking and durability;
network share/power-loss qualification remains deployment work.

Verification covers disposable repository CAS/corruption/capacity fixtures,
keyboard/render states at 80x24 and 160x50, real native backend save/reopen/stale
workers, and runtime activation rejection. The actual native Windows `kyubi open` path was also rehearsed through a PTY:
Ctrl+G loaded, Enter entered a replacement, Enter reviewed it, Ctrl+S saved,
Esc/q exited normally, and reopening displayed the same stored revision/value.
CLI independently verified retained values, history and stale rejection without
changing the connection file. No user demo state was used.
Hardware/power-loss/macOS/ARM qualification remains separate.

Scoped gates passed: pinned native fmt check; Clippy with warnings denied for
core/config/TUI/bin; repository and TUI suites; focused operations, reload,
workspace UI/revision, inspection, alarms, runtime, business and CLI tests;
12 dependency-architecture checks. The Linux amd64 Configuration Docker suite
passed fmt, Clippy and config/TUI tests as an unprivileged user. No ignored or
full-workspace tests were run. Native PTY rehearsal found and fixed a main-loop
polling bug; a regression proves completion without active discovery and while
another tab is selected.

## Reviewed file workflow evidence (2026-11-06)

Native CLI export/edit/review/import stored `runtime.status_interval_ms=200`
and `ui.freshness_ms=750` in disposable state. A real `kyubi run` against an
unavailable loopback-only source emitted status approximately every 200 ms,
proving the configured runtime consumer rather than storage alone. F1 Ctrl+G
loaded the imported value; numeric entry/review/Ctrl+S changed freshness to 800,
then normal Esc/q exit and CLI reopen confirmed it. The old candidate was
rejected as stale. Connection bytes and previous revisions were preserved.

The PTY did not deliver Ctrl+C to the read-only collector, so only that identified
disposable collector was terminated after observation; normal console-signal
shutdown is not claimed by this rehearsal. Its four-record WAL independently
verified with matching sealed/acknowledged heads afterward. No real endpoint,
PLC write, user demo state or credentials were used. Normal TUI exit succeeded.

Focused native checks cover document validation, exact-file review, no-overwrite
export, stale imports/TUI edits, history/reopen, existing TUI backend and CLI.
The dependency architecture suite passed. Linux amd64 config/TUI gates cover
portable document/repository validation; macOS/ARM/power-loss qualification is
still separate. This verifies file access for the current numeric schema, not
all adapter settings or the repository-wide no-magic-number requirement.

## Numeric policy reference

Every setting below is non-secret. Shipped defaults have owned sources:
[host defaults](../config/runtime-defaults.toml) and
[planner defaults](../config/recovery-planner-defaults.toml). These assets seed
new stores; thereafter a stored revision is authoritative. Explicit reviewed file
import and TUI save replace that desired revision with CAS. There is no file vs
TUI precedence and no secret value is copied into these numeric revisions.
Ranges below describe current validation; the full audit separately tracks the
rationale review for implementation admission ceilings.

| Setting | Meaning | Unit | Accepted range | Owner; activation |
|---|---|---|---|---|
| `runtime.max_source_workers` | Maximum source workers admitted at startup/handover. | items | `1..=1000000` | collector/runtime; collector restart |
| `runtime.handover_timeout_ms` | Maximum wait for replacement-source readiness. | milliseconds | `1..=2678400000` | collector/runtime; collector restart |
| `runtime.reload_interval_ms` | Control-plane revision polling interval. | milliseconds | `1..=2678400000` | collector/runtime; collector restart |
| `runtime.runtime_input_max_bytes` | Maximum bytes per runtime configuration input file. | bytes | `1..=1073741824` | collector/runtime; collector restart |
| `runtime.import_history_scan` | Mapping import provenance lookback rows. | items | `1..=10000` | collector/runtime; collector restart |
| `runtime.position_max_bytes` | Maximum publisher-position cache bytes. | bytes | `1..=1073741824` | collector/runtime; collector restart |
| `runtime.live_queue` | Live observation handoff capacity. | items | `1..=1000000` | collector/runtime; collector restart |
| `runtime.backfill_queue` | Recovery handoff capacity. | items | `1..=1000000` | collector/runtime; collector restart |
| `runtime.backfill_batch` | Maximum recovered records per writer batch. | items | `1..=1000000` | collector/runtime; collector restart |
| `runtime.status_interval_ms` | Status-line interval. | milliseconds | `1..=2678400000` | collector/runtime; collector restart |
| `runtime.ack_interval_ms` | Durable-head publication interval. | milliseconds | `1..=2678400000` | collector/runtime; collector restart |
| `runtime.append_retry_ms` | Delay between existing append retry attempts. | milliseconds | `1..=2678400000` | collector/runtime; collector restart |
| `runtime.shutdown_attempts` | Existing bounded final append attempts on shutdown. | items | `1..=1000` | collector/runtime; collector restart |
| `runtime.alarm_queue` | Alarm handoff capacity. | items | `1..=1000000` | collector/runtime; collector restart |
| `runtime.alarm_collapse_ms` | Repeated-alarm collapse interval. | milliseconds | `1..=2678400000` | collector/runtime; collector restart |
| `runtime.alarm_tick_ms` | Alarm summary polling interval. | milliseconds | `1..=2678400000` | collector/runtime; collector restart |
| `runtime.business_queue` | Business observation handoff capacity. | items | `1..=1000000` | collector/runtime; collector restart |
| `runtime.business_index_capacity` | Default business duplicate index capacity when no explicit ingress override exists. | items | `1..=1000000` | collector/runtime; collector restart |
| `runtime.audit_queue` | Runtime decision handoff capacity. | items | `1..=1000000` | collector/runtime; collector restart |
| `runtime.browse_timeout_ms` | Operator discovery/test deadline. | milliseconds | `1..=2678400000` | TUI backend; terminal reopen (runtime identity also requires collector restart) |
| `runtime.discovery_shutdown_ms` | Deadline for stopping temporary discovery runtimes. | milliseconds | `1..=2678400000` | TUI backend; terminal reopen (runtime identity also requires collector restart) |
| `runtime.telemetry_batch_bytes` | Telemetry-only WAL batch budget. | bytes | `1..=1073741824` | collector/runtime; collector restart |
| `runtime.business_batch_bytes` | Business-enabled WAL batch budget. | bytes | `1..=1073741824` | collector/runtime; collector restart |
| `runtime.operations_max_bytes` | Maximum operations snapshot bytes, shared by producer and reader. | bytes | `1..=1073741824` | collector/status reader; collector restart and terminal reopen |
| `runtime.operations_interval_ms` | Operations snapshot production interval. | milliseconds | `1..=2678400000` | collector/runtime; collector restart |
| `runtime.inspect_index_capacity` | Business evidence lookup index capacity. | items | `1..=1000000` | TUI backend; terminal reopen (runtime identity also requires collector restart) |
| `ui.history_seconds` | Graph history window in seconds; at most one sample per second. | seconds | `1..=1000000` | TUI/status; terminal reopen |
| `ui.freshness_ms` | One freshness/rate-gap threshold for CLI status and TUI status. | milliseconds | `1..=2678400000` | TUI/status; terminal reopen, or next CLI status read |
| `ui.event_poll_ms` | Terminal event wait. | milliseconds | `1..=1000` | TUI/status; terminal reopen |
| `ui.redraw_ms` | Live rendering refresh interval. | milliseconds | `1..=2678400000` | TUI/status; terminal reopen |
| `ui.head_poll_ms` | Durable-head polling interval. | milliseconds | `1..=2678400000` | TUI/status; terminal reopen |
| `ui.business_catalog_capacity` | Latest-record catalogue capacity, not an authority or completeness claim. | items | `1..=1000000` | TUI/status; terminal reopen |
| `security.validity_days` | Lifetime requested for newly generated identities. | days | `1..=36500` | certificate preparation; next reviewed preparation |
| `security.certificate_bytes` | Maximum encoded public certificate bytes. | bytes | `1..=1073741824` | certificate preparation; next reviewed preparation |
| `repository.max_database_bytes` | Main database budget; rollback journal space is additional. | bytes | `65536..=1073741824` | local repository; saving transaction |

## Recovery settings and compatibility

The recovery policy is host-owned, independent of a particular history protocol.
All fields are non-secret; new-workspace defaults come from runtime-defaults.toml,
and stored revisions remain authoritative. These fields appear automatically in
F1 Ctrl+G and reviewed files through the shared numeric schema.

| Setting | Meaning/unit | Accepted range | Owner/activation |
|---|---|---|---|
| `recovery.rescan_ms` | Gap rescan interval, milliseconds | `1..=2678400000` | recovery scheduler; collector restart |
| `recovery.settle_ms` | Wait for queued live readings after reconnect, milliseconds | `1..=2678400000` | recovery scheduler; collector restart |
| `recovery.job_capacity` | Queued jobs per source, items | `1..=1000000` | recovery worker; collector restart |
| `recovery.recent_per_channel` | Supplementary recent dedupe keys per channel, items | `1..=1000000` | recent cache; collector restart |
| `recovery.read_slack_ms` | Source/receive-time allowance for earliest WAL lookup, milliseconds | `1..=2678400000` | verified WAL lookup; collector restart |
| `recovery.timestamp_probe_records` | Records scanned per timestamp probe, items | `1..=1000000` | verified WAL lookup; collector restart |
| `recovery.live_busy_percent` | Pause recovery above this live-queue occupancy, percent (a full queue always pauses) | `1..=100` | live-first scheduling; collector restart |

The cache supplements verified WAL reads; it is not evidence storage. Reducing
read slack assumes the source/receive-time skew fits the chosen allowance and
can narrow historical lookup coverage. Original evidence remains unchanged.

Old stored revisions have no recovery group. The reader first verifies their
original hashes, then interprets the omitted group using the frozen historical
`config/runtime-v1-recovery.toml` definition. It never uses current deployment
defaults to repair an old record. Changing defaults for a new workspace cannot
change the interpretation of an old revision. Reads preserve exact original
bytes/digests; a subsequent edit appends a complete child revision. Missing or
invalid fields inside any declared group still fail validation.

New settings documents use version 3 and require complete recovery and planning
groups. Version 1/2 documents remain supported with frozen semantics and their
original expected revision; stale revision checks still apply. A v2 document
missing recovery or v3 document missing planning is rejected. Older binaries
cannot interpret the new policy schema: upgrade/restart the collector and TUI
together; no backward-binary compatibility is claimed for newly written fields.

Recovery-policy verification (2026-11-06): old revision hashes/bytes and frozen
semantics passed, including strict duplicate rejection; v1 document compatibility
and missing-v2 rejection passed. Native tests cover runtime identity, restart-only
selection, one-entry recent cache plus verified disk dedupe, configured live-load
threshold, full-queue cancellation and independent settle/rescan timing in both
orderings using Tokio's paused test clock. The existing file and TUI backend
regressions passed. Actual native F1 loaded a reviewed file with job capacity 3,
rescan 50 ms and settle 20 ms; review/Ctrl+S saved capacity 4, normal Esc/q exited,
and CLI reopen retained it. No user demo state or PLC writes were used.

The optional external secured-setup test was not exercised because its endpoint
and fixture certificate were not configured; its early-return result is not
live-collection evidence. Linux amd64 config/TUI checks passed, including an
additional run with the cached pinned toolchain image and networking disabled.
This does not qualify ARM/macOS, hardware recovery, or production history servers.

## Planner settings and allocation safety (2026-11-06)

All four non-secret settings belong to the pure recovery planning policy. Their
single current default source is recovery-planner-defaults.toml; revisions become
authoritative after bootstrap. File review/import and F1 Ctrl+G share validation.
All require collector restart and editor reopening.

| Setting | Meaning/unit | Accepted range |
|---|---|---|
| `planning.max_age_ms` | Maximum recoverable gap age, milliseconds | `1..=2678400000` |
| `planning.skew_margin_ms` | History window allowance, milliseconds | `0..=2678400000` |
| `planning.chunk_span_ms` | History request chunk duration, milliseconds | `1..=2678400000` |
| `planning.max_chunks` | Maximum chunks admitted per plan, items | `1..=1000000` |

The complete policy also requires
`ceil((max_age_ms + 2 * skew_margin_ms) / chunk_span_ms) <= max_chunks`.
An actionable error reports required versus allowed chunks. Runtime admission
checks the actual gap before allocating a chunk vector: an anomalously wide span
remains pending with a warning, without history reads or a false recovery link.
Review the policy and restart to reconsider it. It is not added to an unbounded
retry collection. The original WAL gap is preserved.

The existing pure library Default is generated at build time from the same owned
asset. Core gains build-time parsing only; its normal dependency graph has no
file/database/TOML reader. Explicit legacy planner APIs remain supported; normal
collector composition always supplies the bounded policy.

Historical v1/v2 revision bodies are hash-verified before strict compatibility
decoding. Frozen runtime-v1-recovery.toml and runtime-v2-planning.toml preserve
old behavior independently of current defaults. The chunk admission budget is a
new resource guard, not a claim that historical binaries enforced that budget.
Original bytes/hash/parents and non-default values are preserved; edits append
a full child. Unknown/duplicate/missing declared fields fail.

Native file review/import stored a one-day horizon and zero skew in disposable
state. Actual F1 loaded these values, reviewed/saved skew 250, then reviewed/saved
zero with visible loading/success states. Normal exit and CLI reopen were checked.
The UI derives zero acceptance through shared validation rather than a field-name
switch. Focused regressions cover bounded allocation, no-read/no-false-link refusal,
strict old revisions/files, CAS, and generic TUI entry. No real PLC write occurred.

Pinned native affected all-target Clippy, fmt and focused planner/config/TUI/adapter/
CLI/reload tests passed, along with 12 dependency checks. Linux amd64 config/TUI
fmt/Clippy/tests passed offline; focused core planner tests then passed with
networking enabled to fetch an existing uncached dev dependency. The image tag
lookup failed despite listing the cache; its verified immutable ID worked.
macOS/ARM/hardware/power-loss qualification remains unverified.
