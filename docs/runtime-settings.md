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
# Edit declared [policy.*] groups; the export includes every current field.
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
No existing revision bytes are rewritten. Current documents (version 7) include
every group. Documents of versions 1 to 6, and stored revisions written by those
earlier development layouts, are refused with "written by an earlier development
version": export a new file with `kyubi settings export`, or move `settings.db`
aside and enter the settings again. Notes below about frozen compatibility for
older versions describe earlier builds; they no longer apply.

The store is `settings.db` in the selected workspace state directory, including
an explicit `--state` override. It contains bounded, immutable numeric policy
revisions with actor, time, parent and digest. It contains no credentials.
Concurrent changes from the same revision cannot silently overwrite each other.
An explicit database capacity bounds retained history; exhaustion rejects the
new change and preserves prior revisions. Do not delete history to make room.

`config/runtime-defaults.toml`, `config/recovery-planner-defaults.toml` and
`config/host-defaults.toml` seed a genuinely new database once.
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
  `cert create` also uses security.validity_days when --days is omitted. Explicit
  --days is a one-operation override within admission.max_lifetime_days; it does
  not change the stored default. Invalid/corrupt settings fail even with an
  override. Identity paths are created only after lifetime admission; existing
  certificates still require explicit --replace. The compatibility library default
  is generated from the shared owned asset, not a second operating constant.
- `repository.*`: applies to the saving transaction and subsequent updates.
  A limit below already retained pages is rejected.

Admission budgets are explicit `admission.*` policy. Their shipped values retain
the previous limits, including a one-second maximum input poll. Raising them is
a deployment choice, not automatic hardware sizing. Validation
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

Stored revisions without every current group are refused as written by an
earlier development version; they are never repaired with frozen or current
defaults. Reads preserve exact original bytes/digests; a subsequent edit appends
a complete child revision. Missing or invalid fields inside any declared group
still fail validation.

Current settings documents use version 7 and require all current groups.
Documents of versions 1 to 6 are refused. Older binaries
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

## Captured host configuration (version 4)

All fields below are non-secret and have one current default source:
`config/host-defaults.toml`. They are editable through F1 Ctrl+G and the existing
reviewed settings-file workflow over the selected workspace settings.db. Library
compatibility defaults are generated from the same owned assets at build time;
core has no normal file/SQL reader and there is no global mutable settings cache.

Collector/storage/ingress/publishing/admission changes require collector restart.
Gateway changes require gateway restart. Presentation applies to a new CLI
invocation, reopened terminal or next export/import. Existing workbooks and
proposal history are not rewritten. Failed saves retain the previous revision.

Meaning: collector lookup_window_records is the initial reverse WAL search window;
lookup_yield_records paces cooperative yielding while scanning. slow_append_ms is
the warning threshold after a successful durable append. default_dedupe_skew_ms
is the same-payload source timestamp tolerance when no connection override exists.

Storage segment_bytes controls rollover; batch_records/batch_wait_ms control
batch formation; index_stride is frames between index entries; acked_every_batches
and acked_interval_ms control acknowledged-head publication. reader_chunk_bytes
is a read allocation floor, not an encoded-frame limit; replay_queue bounds the
handoff of verified envelopes. A frame larger than a newly reduced floor is
still read completely and verified. Existing on-disk data is not reinterpreted.

Ingress request_timeout_ms covers the complete HTTP request including the durable
receipt wait; max_in_flight bounds concurrent handlers. A lost reply remains an
ambiguous delivery and must be retried with the same identity and retained bytes.
Publishing retry_ms paces failed connection attempts, idle_ack_ms paces no-ack
polling, and shutdown_slack_ms adds allowance outside the three existing phases.
The factor three is structural: drain, offline publication and disconnect.

Gateway input_queue bounds accepted deliveries before admission; ledger_capacity
bounds retained command identities without eviction. result_timeout_ms bounds
result publication; reconnect_ms paces broker reconnects; health_ms checks workers;
readback_poll_ms paces independent observations. observation_rows bounds verified
raw records scanned per tick; the cache stays unavailable while catching up.
Command approvals, expiry, ownership and independent readback remain unchanged.

Presentation read_last is the default unfiltered read count; follow_ms and
follow_name_width control follow output, spinner_ms progress animation,
stale_temp_ms abandoned session-folder cleanup, and ontology_examples new proposal
examples. Workbook extra width, spare rule rows and RGB colours affect future
exports only. Coordinates, format labels and schema identifiers remain fixed.

### Allowed values

Positive millisecond fields are at most admission.max_timer_ms; positive item
fields at most admission.max_capacity; positive byte fields at most
admission.max_database_bytes. Dedupe default permits zero. RGB fields permit
0..=16777215; workbook_extra_width permits 1..=255 character units and gateway
observation_rows permits 1..=10000 (the shared row-read contract). Segment size
must exceed both configured active batch byte budgets, with exact header-space
validation in the WAL builder. Admission limits must admit the entire candidate.

Admission itself must fit host queue/integer representations; durations fit signed
nanosecond timer representation and millisecond timestamps, byte budgets fit SQLite signed sizes, and repository
minimum <= maximum. max_lifetime_days bounds newly generated identity lifetimes;
max_shutdown_attempts bounds final append attempts. These are explicit budgets,
not promises that a particular Pi, VM or laptop has sufficient memory. RGB width,
Excel width and row-read API bounds are fixed interface/format definitions.

### Field defaults and units

| `collector` setting | Unit | Shipped default |
|---|---|---|
| `collector.default_dedupe_skew_ms` | milliseconds | 5 |
| `collector.slow_append_ms` | milliseconds | 1000 |
| `collector.lookup_window_records` | items | 4096 |
| `collector.lookup_yield_records` | items | 256 |

| `storage` setting | Unit | Shipped default |
|---|---|---|
| `storage.segment_bytes` | bytes | 67108864 |
| `storage.batch_records` | items | 1024 |
| `storage.batch_wait_ms` | milliseconds | 100 |
| `storage.index_stride` | items | 4096 |
| `storage.acked_every_batches` | items | 10 |
| `storage.acked_interval_ms` | milliseconds | 1000 |
| `storage.reader_chunk_bytes` | bytes | 262144 |
| `storage.replay_queue` | items | 64 |

| `disk` setting | Unit | Shipped default |
|---|---|---|
| `disk.reserve_bytes` | bytes | 1073741824 |
| `disk.reserve_percent` | percent | 2 |
| `disk.resume_margin_bytes` | bytes | 268435456 |
| `disk.check_ms` | milliseconds | 1000 |
| `disk.backoff_max_ms` | milliseconds, at least `disk.check_ms` | 60000 |
| `disk.set_aside_channels` | channels, at most `admission.max_capacity` | 100000 |

| `logging` setting | Unit | Shipped default |
|---|---|---|
| `logging.pending_bytes` | bytes | 1048576 |
| `logging.file_bytes` | bytes | 10485760 |
| `logging.repeat_ms` | milliseconds | 60000 |

| `ingress` setting | Unit | Shipped default |
|---|---|---|
| `ingress.request_timeout_ms` | milliseconds | 5000 |
| `ingress.max_in_flight` | items | 4 |

| `presentation` setting | Unit | Shipped default |
|---|---|---|
| `presentation.read_last` | items | 20 |
| `presentation.follow_ms` | milliseconds | 500 |
| `presentation.follow_name_width` | character units | 40 |
| `presentation.spinner_ms` | milliseconds | 100 |
| `presentation.stale_temp_ms` | milliseconds | 86400000 |
| `presentation.ontology_examples` | items | 3 |
| `presentation.workbook_extra_width` | character units | 20 |
| `presentation.workbook_spare_rows` | items | 200 |
| `presentation.workbook_grey` | RGB integer | 14277081 |
| `presentation.workbook_grey_light` | RGB integer | 15921906 |
| `presentation.workbook_guess_text` | RGB integer | 9211020 |
| `presentation.workbook_red_text` | RGB integer | 12582912 |

| `publishing` setting | Unit | Shipped default |
|---|---|---|
| `publishing.retry_ms` | milliseconds | 1000 |
| `publishing.shutdown_slack_ms` | milliseconds | 1000 |
| `publishing.idle_ack_ms` | milliseconds | 10 |

| `gateway` setting | Unit | Shipped default |
|---|---|---|
| `gateway.observation_rows` | items | 1000 |
| `gateway.result_timeout_ms` | milliseconds | 2000 |
| `gateway.input_queue` | items | 64 |
| `gateway.reconnect_ms` | milliseconds | 1000 |
| `gateway.health_ms` | milliseconds | 1000 |
| `gateway.readback_poll_ms` | milliseconds | 100 |
| `gateway.ledger_capacity` | items | 10000 |

| `admission` setting | Unit | Shipped default |
|---|---|---|
| `admission.max_input_poll_ms` | milliseconds | 1000 |
| `admission.max_capacity` | items | 1000000 |
| `admission.max_timer_ms` | milliseconds | 2678400000 |
| `admission.max_database_bytes` | bytes | 1073741824 |
| `admission.max_lifetime_days` | days | 36500 |
| `admission.min_database_bytes` | bytes | 65536 |
| `admission.max_shutdown_attempts` | items | 1000 |


### A full disk (hole 57)

On 2026-11-29 a full disk under the service's output made a log line panic and stopped Kyubi;
the readings of the next minute and a half were lost. Now:

- Kyubi's own output never fails. A line the output refuses (no space, a closed pipe) waits in
  memory up to `logging.pending_bytes`, the oldest dropped and counted beyond that; once the
  output takes writes again a line says how many were dropped. The subscriber's own error
  printing is off, and the runtime paths print through it or through a write that cannot panic.
  A repeating append failure is said once, then once per `logging.repeat_ms` with its count.
- The output file is bounded. When the output is a regular file Kyubi keeps it within
  `logging.file_bytes`: past it the file is emptied and a line says so. This covers macOS,
  where launchd writes `StandardErrorPath` (`crates/kyubi-host/launchd.plist`); newsyslog
  (`service.toml [launchd] newsyslog`) still keeps rotated copies, but launchd holds the file
  open, so without this bound the renamed file would keep growing. Linux sends the output to
  the journal (`packaging/linux/kyubi.service`), which journald keeps within its own limits;
  the Windows service host writes size-limited files (`service.toml [logs]`). The shipped
  logging values hold from the start of the program, before any settings store is open.
- Free space is kept on the log's volume. The reserve is the larger of `disk.reserve_bytes`
  and `disk.reserve_percent` of the volume, measured through one free-space port
  (`kyubi_fs::free_space`; `statvfs` on Unix, `GetDiskFreeSpaceExW` on Windows) every
  `disk.check_ms` and before a batch. Measuring and probing run on a blocking task off the
  sealing loop, which only polls for the result: a slow or hung volume never holds sealing or
  the stop. Below it intake pauses: sources acknowledged after
  sealing (a replay position) and history recovery wait and lose nothing; values from sources
  that cannot wait (an MQTT retained value, QoS 1 without a persistent session, a Sparkplug
  rebirth) are counted per channel and sealed as one `DiskLow` gap each, with the count and
  the receive times of the first and last, when intake resumes or at the stop. Intake resumes
  once `disk.resume_margin_bytes` more is free. A `DiskLow` alarm is raised and every screen
  shows the log disk in Notifications; outputs keep delivering. A write the disk still refuses
  is retried as before (nothing of a failed append is stored), and pauses intake at once; that
  pause resumes only once a measurement shows the margin free and a probe write succeeds (a
  quota can refuse what the volume reports free), so it does not resume and pause again at
  every check. The probe writes one batch (`runtime.telemetry_batch_bytes`, or
  `runtime.business_batch_bytes` with business intake), never more than
  `disk.resume_margin_bytes`: after a measurement showing the margin free it stays above the
  reserve, so it never takes the room the reserve keeps for the definitions log, the mapping
  store and the status cache. A refused probe, and a failed measurement, back off: the wait
  doubles from `disk.check_ms` up to `disk.backoff_max_ms`, and a success resets it. When the
  volume cannot be measured at all, a pause resumes on the probe write alone. One alarm per
  pause.
- Start refuses a `disk.reserve_bytes` smaller than one `DiskLow` gap per configured channel
  and one full batch more, naming both numbers. This counts the configured channels only:
  channels that appear at run time (a wildcard subscription, a browsed source) are not
  counted, so the check is a floor, not a guarantee. What can be set aside is bounded instead:
  values of at most `disk.set_aside_channels` channels are counted one `DiskLow` gap each;
  values of further channels are counted into one `Overflow` gap, on the first channel past the
  bound, whose count covers every value of every channel past it (a line says when this
  starts). So a pause seals at most `disk.set_aside_channels` + 1 gaps. A stop that cannot seal what was set aside
  (the disk still full) says exactly how many values that was, and on how many channels.
- Under pressure intake pauses until space is freed: there is no automatic pruning yet. The log
  does not retire segments, so nothing sealed is removed to make room; freeing space (another
  program's files, a larger volume) is what resumes intake. Retiring delivered segments under
  pressure, never inside the replay window, is its own hole in `docs/designs/architecture.md`.
- The definitions log, the mapping store and the status cache say a full disk as their own
  typed error (`kyubi_fs::free_space::Full`), naming the store and what it means for the change.

### Authority, precedence and compatibility

An explicit existing `[backfill] dedupe_skew_ms` retains its connection-file
authority. collector.default_dedupe_skew_ms applies only when that override is
absent; the `default_` name makes its role explicit. An explicit ingress profile
capacity also retains its existing documented precedence over the default runtime
business index budget. No duplicate live authority or automatic file watching is
introduced by numeric settings import.

Gateway host tuning can use the same workspace repository:

```text
kyubi-gateway --config gateway.toml --settings-database <workspace-state>/settings.db
```

The path is explicit; the gateway does not guess which workspace owns it. A missing
or corrupt specified store fails, without reseeding. Existing launchers without
the flag retain owned compatibility defaults. Command authorization config and
policy digests retain their existing authority; tuning cannot grant permission.
Restart the gateway after desired tuning changes.

The selected snapshot's `runtime.runtime_input_max_bytes` also bounds capture of
the gateway configuration file, before TOML parsing. This applies to `--describe`
as well as execution: diagnostic mode validates the selected store instead of
ignoring it. Inputs must be regular UTF-8 files; oversize or invalid documents
fail without opening the write log or a device. Parser errors show coordinates
and corrective guidance without copying submitted configuration lines into logs.
The existing command configuration schema and authorization-policy digest are
unchanged. Edit this budget through the same F1 runtime settings or reviewed
settings-file action, then restart the separate gateway to capture that revision.

Current documents export version 6 and require all declared groups. Historical
v1/v2/v3 bodies retain exact bytes/hash/parents and custom values; new host fields
use frozen runtime-v3-host.toml, never today's bootstrap defaults. Missing current,
unknown and duplicate fields fail. No WAL format migration is introduced.

Adapter declarations follow this host work: OPC UA session/history/browse,
MQTT transport defaults/keepalive/failover/polling and transitional Python profile
limits remain adapter-owned and need the common declaration/editor boundary.
They must not be copied into core as vendor-specific fields. Installed-package
hosting and repository-wide zero-literal claims are not established here.

A lowered writer byte-batch allowance does not establish corruption in an older
partial tail. WAL open returns an actionable RecoveryBudget refusal and retains
all original bytes. Review the prior allowance before reopening; CRC/hash/chain
and acknowledged-head checks still apply. Gateway readback with a small scan
budget accumulates privately and exposes observations only after catching up to
the verified head, including an exactly full final page. Neither case silently
discards evidence or authorizes from a partial cache.

Host-pass verification (2026-11-06): pinned native fmt/affected all-target Clippy,
scoped config/TUI/workbook/MQTT/ingress/gateway suites, 225 CLI unit tests, 12
architecture checks and WAL open/read/write/crash checks passed. Focused reruns
cover budget refusals, old tails, small private readback catch-up, startup lookup
and request cancellation/deadline behavior. Linux amd64 config/TUI/WAL Clippy and
tests passed. Real native file import and F1 load/review/save/normal exit/reopen
retained 25 imported non-defaults and the subsequent UI edit; a stale edit failed.
Actual read used its one-row default, and independent verification found the same
four-record sealed/acknowledged WAL head. Only disposable state was used.
Read budgets apply when a detached reader opens; reopen a terminal to replace
its already cached readers. No physical PLC/broker timing, macOS/ARM or power-loss
qualification is claimed. Adapter field parity remains the next declaration pass.

## Source supervisor policy (settings document version 5)

The common F1 Ctrl+G editor and `kyubi settings export/review/import` use the
existing desired repository and CAS action for these settings. Reviewed files
are candidates, not another live authority. All are non-secret; defaults come
from host-defaults.toml and values are captured at collector startup. Restart
the collector after saving; the TUI does not claim immediate adoption.

| Setting | Meaning | Unit | Default | Allowed range |
|---|---|---|---|---|
| supervision.control_queue | Queued source-control requests; backpressure preserves one receiver/acknowledgement owner. | requests | 4 | 1..=admission.max_capacity |
| supervision.readiness_poll_ms | Replacement-source readiness check interval; the overall handover deadline still bounds the wait. | ms | 20 | 1..=admission.max_timer_ms |
| supervision.reap_interval_ms | Completed/failed worker detection interval. | ms | 100 | 1..=admission.max_timer_ms |

The actual supervisor also uses runtime.max_source_workers and
collector.lookup_window_records / lookup_yield_records; a hidden 256-worker cap
or fixed lookup page no longer overrides these existing settings. Admission
checks the whole requested batch before opening new epochs. Protocol-specific
connection, close and retry policy stays in each adapter.

Version 5 requires the complete supervision group. Historical v1-v4 documents
and repository revision bodies keep frozen 4/20/100 behavior when the group did
not exist, independent of future defaults. Retained bytes, parent/actor/time and
hashes are not rewritten; the next reviewed edit records a child revision.
Invalid, missing-current or corrupt supplied data fails without fallback. The
new group participates in runtime identity, so an upgrade/reviewed change can
require collector restart; unchanged historical runtime-identity hashes across
binary versions are not promised. WAL and outbox encodings are unchanged.

## Inspect and CLI read settings

The `inspection` group uses the same reviewed file/F1 authority and CAS as the
other numeric settings. Changes take effect when reopening the terminal or starting
a new CLI read; saving does not hot-update an already-open F3/F4 controller. No
collector or gateway restart is needed for this presentation-only group.

```mermaid
flowchart LR
    FILE["Reviewed TOML candidate"] --> CAS["Existing settings validation and revision CAS"]
    FORM["F1 Ctrl+G edit / review / save"] --> CAS
    CAS --> DB["Desired settings revision"]
    DB --> ENTRY["Capture at terminal open / CLI read start"]
    ENTRY --> BROWSER["F3/F4 reader, filter input, page guard and preview labels"]
    ENTRY --> CLI["CLI read preview / alignment"]
```

| Setting | Default | Unit / effect |
|---|---|---|
| inspection.page_records | 50 | Matching records returned per page |
| inspection.scan_records | 500 | Original records or indexed candidates examined per request |
| inspection.query_max_bytes | 256 | UTF-8 filter bytes, shared by input/parser |
| inspection.detail_text_max_bytes | 1024 | UTF-8 bytes per rendered summary/detail value |
| inspection.payload_hex_preview_bytes | 256 | Original payload bytes shown as hex in evidence details |
| inspection.scalar_decode_max_bytes | 1024 | Payload bytes admitted to display-only decoding |
| inspection.opaque_hex_preview_bytes | 16 | Undecoded bytes represented in CLI/summary hex |
| inspection.read_name_width | 60 | Maximum name-column padding width in characters; complete identities remain visible |

All are positive and bounded by existing admission.max_capacity plus integer
representation. Scan count must cover page count; checked twice-the-payload hex
length must fit the detail byte budget. Increase the containing budget first for
single-field edits, or use a reviewed full-file atomic change. Very small query
budgets can reject built-in Business filters too; increase the budget if the
browser reports that its query exceeds it. Limits do not bypass WAL frame checks,
shrink a valid envelope or authorize any source/action. Larger values increase
memory/latency; no whole-process resource/soak guarantee is implied.

The existing owned host-defaults asset generates library defaults. Settings files
now export v6; strict v1-v5 readers supply frozen pre-v6 inspection values while
retaining exact original revision bytes/hashes/custom settings. A missing v6 group
or field fails, not silently defaulting. Use the upgraded binary for new revisions.
No settings database schema, WAL record or immutable evidence format changes.

## People and sign-in recovery (people.toml)

`people.toml` beside the configuration; every key has a shipped default (config/people.toml) and
an unknown key is refused. Read when the service starts and by `kyubi people`. Design:
docs/designs/sign-in-recovery.md. Tutorial: docs/tutorials/reset-a-password.md.

| Key | Default | Meaning |
|---|---|---|
| `code_life_ms` | 3600000 | How long a reset link lives (1 hour). A new link or a disable ends it earlier. |
| `code_typed_bytes` | 32 | Longest typed code taken; longer is refused unread. |
| `tries`, `wait_base_ms`, `wait_max_ms`, `forget_after_ms` | 5, 30000, 900000, 1800000 | Wrong password tries of one name before a wait; the wait doubles each further wrong try up to the longest; tries are forgotten after this long without one. Never a permanent lock. |
| `address_tries`, `window_ms` | 20, 60000 | Wrong tries from one address in one window. |
| `hash_slots` | 2 | Password hashes at once; others are told to try again. |
| `redeem_per_address`, `redeem_per_box`, `redeem_window_ms` | 10, 60, 60000 | Reset-code tries per address and per box in one window. Past a limit the try is refused and sealed. |
| `limits_max` | 10000 | Most names and addresses remembered by the limits. |
| `password_chars`, `password_bytes`, `name_chars`, `people_max`, `state_bytes` | 12, 256, 64, 10000, 4194304 | Bounds. |
| `frame_bytes`, `deadline_ms` | 4096, 5000 | Local channel: largest request, and how long one may take. |
| `local_admin` | `"root"` | Who may use `kyubi people`: `"root"` (root, or an elevated Administrator) or `"service-account"` (also the service's own account, for `kubectl exec`; weaker, said on start and in `kyubi people list`). |

The people store is `people.json` in the state folder, owned by the service account and written
only by the service (or by `kyubi people` while it is stopped). Every change is one record in the
access log; a store edited outside Kyubi holds password sign-in until `kyubi people` seals it again.
