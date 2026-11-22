# Refactors R2 + R5: one safe-save, one bookmark store, settings for limits, one home for helpers
Status: BUILT (reviewer 2026-11-21, moved from Codex)

Branch: main-work/refactor-r2-r5, from main. Never push to main.

## Why
tasks/known-holes.md R2: "Save a file safely" is hand-written about 9 times and one copy already
skips a step; bookmarks are stored by two separate pieces of code. R5: limits, scoring weights and
small helpers fixed in code or copied (dates 5 times, hex 13). No behaviour change.

## Inventory (found on main d8bb271b)

Safe-save (temp file, write, fsync file, rename, fsync folder):

| Copy | Steps | Plan |
|---|---|---|
| kyubi-fs `write_atomically` (lib.rs:294) | no folder fsync | becomes the one safe-save (`save`), folder fsync added |
| kyubi-security first_run.rs:227 | **no file fsync, no folder fsync** (holds the admin's password hash) | `save_private` |
| kyubi-security secret_store.rs:217 | all steps; fixed temp name | `save_private` |
| kyubi-tui app.rs:625 | **no fsync at all, plain std rename** | `save` |
| kyubi-sink-process position.rs:44 (bookmarks) | all steps (tempfile crate) | `save` |
| kyubi-mqtt position.rs:81 (bookmarks) | all steps | `save` |
| kyubi-mqtt sparkplug.rs:95 (bdSeq) | all steps | `save` |
| kyubi-mqtt sparkplug.rs:165 (rebirths) | **no folder fsync** | `save` |
| kyubi-mqtt package.rs:712 | all steps | `save` |
| kyubi-base operations.rs:651 (status snapshot, every few seconds) | no fsync (rebuilt by the run) | `replace` (atomic, not flushed: same as today) |
| kyubi-base run_reload.rs:648 (context hint) | no fsync (a hint; the log is the truth) | `replace` |
| kyubi-base mapping_export.rs:536 wrapper | delegates | stays a thin anyhow wrapper |
| kyubi-config appearance.rs:256, packages.rs:649 | all steps + check between write and rename, `create_new` refusal kept as recovery evidence | stay: their extra step is the point; noted |
| kyubi-wal segment/recovery/storage | log-format code (segments, manifest) | stay: not the same safe-save |
| kyubi-host update/places.rs:164, kyubi-config packages.rs:629 | folder renames (staging trees) | stay: not a file save |

Bookmark stores: kyubi-sink-process `FilePositions` (the host's, per destination and log;
unreadable = stop and wait, hole 17) and kyubi-mqtt `PositionFile` (the MQTT package's own
`confirmed.position`; unreadable = republish from the first record).

Dates (civil date from days, Hinnant): kyubi-wal names.rs:86, kyubi-mqtt kokonoe_payload.rs:591,
kyubi-base log_view.rs:1325, kyubi-base mapping_export.rs:542, kyubi-clr time.rs:10-20 (both
ways), kyubi-iec104 codec.rs:278 (days from civil).

Hex: kyubi-clr layout.rs:75, sample.rs:106/118; kyubi-security first_run.rs:145/149,
keyring.rs:122/126, keys.rs:166/170, release.rs:328/332; kyubi-ingest-json snapshot.rs:134;
kyubi-plant-source lib.rs:225; kyubi-sql-sink lib.rs:58; native-mqtt-in sparkplug_in.rs:168,
recording.rs:82/85; native-dnp3 language.rs:37.

Scoring weights fixed in code: kyubi-context mapping_evidence.rs:408-410 (missing 0.6,
unexpected 0.4, expected 0.5), :456 (common 0.3), mapping_confidence.rs:69 (rare 0.05).

## Build (each step pushed)
1. kyubi-fs: one `publish` behind `save` (durable), `save_private` (owner-only before the bytes)
   and `replace` (atomic, not flushed); every copy above moved to it.
2. Bookmarks: both stores write through `save`; one bookmark store (see Decisions).
3. Helpers: `kyubi_fs::calendar` (civil date both ways, UTC text forms used today) and
   `kyubi_fs::hex` (encode, decode); every copy replaced, outputs byte-identical (tests compare).
4. Scoring weights into config/evidence-policy.toml (shipped values = today's), read the same way
   as the existing evidence defaults.
5. Architecture test: a source scan that fails on a new hand-written safe-save (`rename` of a
   temporary outside kyubi-fs and the listed exceptions), civil-date arithmetic (`719_468` /
   `146_097`) or a `fn hex`/`fn unhex` outside their home.

## What breaks (rules 14)
- A helper's output differs by one byte: every replaced copy keeps a test comparing old and new
  output over ranges (dates: years 0..9999 and negatives; hex: all byte values).
- A slower save on a hot path: only the status snapshot and the context hint are hot; they keep
  today's not-flushed `replace`.

## Don't
Change a file format or what a damaged file does. Touch kyubi-core or the contract crates. Move
log-format code.

## Check
`python3 tools/affected.py`; the new architecture test; equality tests for helpers.

## Decisions taken as the safer option
- Helpers live in kyubi-fs (the leaf every adapter may depend on), not kyubi-core.
- Bookmarks: the two stores differ in what a damaged file does (the host stops and waits, the
  MQTT package republishes). Merging them changes that behaviour, so here both go through the one
  safe-save and the MQTT package's own file is listed as a follow-up for the owner (R2 rest).
- Scoring weights: shipped values come from the settings file (data); a site-level override needs
  the weights threaded through every evidence caller and is a follow-up.

## Result

| Step | Commit | What |
|---|---|---|
| brief | 50bf9fe2 | inventory |
| R2 | 23e98390 | `kyubi_fs::{save, save_private, replace}`; 9 hand-written saves replaced (security first_run + secret store, tui draft, sink bookmarks, MQTT bookmark/bdSeq/rebirths/package state, status snapshot and context hint as `replace`) |
| R5 | cfc98bdb | `kyubi_fs::calendar` (6 date copies) and `kyubi_fs::hex` (14 helpers, ~60 call sites); 5 scoring weights to config/evidence-policy.toml |
| test | e29a9a05 | architecture scan: safe-save, calendar, hex outside their home fail (probe proved it) |
| merge | b5dc045c, ce7ecd4d | origin/main in; a new hex copy from main (kyubi-clr seal.rs) moved home; kyubi-tui may use kyubi-fs |

| Behaviour | Change |
|---|---|
| first-run state, TUI draft, rebirths | now flushed (they skipped steps); same bytes, same names |
| hex decoding | stricter: a `+` sign or a non-ASCII pair is refused (from_str_radix accepted `+f`; one copy could panic on non-ASCII) |
| dates, hex encoding | byte-identical (equality tests over all bytes and 3.8 M days) |
| status snapshot, context hint | unchanged (atomic, not flushed) |

Follow-ups for the owner: the MQTT package's own bookmark file (republish on damage) vs the host's
(stop and wait) — merging them is a behaviour choice; site-level override of the scoring weights.

| Affected run (head ce7ecd4d, 1417 s) | Result |
|---|---|
| scope | 110 files, 88 crates |
| fmt, clippy, architecture (incl. the new scan) | ok |
| tests | only `run_kokonoe::tests::collector_delivery_follows_synced_appends_without_reopening_or_waiting_for_acked` (expected storage refusal) |
| web | Cypress binary not downloadable here |
| note | the kyubi-mqtt installed tests need this container's broker; they fail the same way on main |

| After merging main (5fbbd215 + fix) | Result |
|---|---|
| conflicts | kyubi-clr seal.rs and the architecture test: kept the shared helpers and the scan; main's new keyring line uses kyubi_fs::hex |
| the scan found 3 new copies from main | native-notify: ledger compaction → kyubi_fs::save, a hex helper → kyubi_fs::hex, the mail date → kyubi_fs::calendar |
| checks | fmt, clippy ok; architecture 35 passed; native-notify tests pass; affected run's other failure only the expected storage refusal |

### Limits into settings (after merging main c8c8bd14)

Commits: 2051352e (move), a744eeff (architecture test). Today's values are the defaults; each
shipped file is checked equal to its defaults; no behaviour change. No kyubi-core or contract
crate touched.

| Const | Setting | File |
|---|---|---|
| CANNOT_CHARS (kyubi-ask) | `Limits.cannot_chars`; ask `[limits] cannot_chars` | rules ask settings; screens `AskLimits` |
| REASON_CHARS (rules ask) | `[limits] reason_chars` | rules ask settings (`slice.rs` Limits) |
| SENTENCE_BYTES, DRAFTS, FOUND (front door) | `sentence_bytes`, `drafts`, `found` | config/screens.toml |
| MAX_BUCKETS_PER_SIGNAL, NAME_CHARS → MAX_NAME_BYTES (trend) | `[limits] max_buckets_per_signal`, `max_name_bytes` | config/trend.toml |
| MAX_SIGNALS, MAX_POINTS, MAX_SPAN_MS (simulated plant) | read from `[limits]` max_signals_per_query, max_points, max_range_days | config/trend.toml |
| CODE_DIGITS, CODE_LIFE_MS, TRIES, TRY_WINDOW_MS, PASSWORD_CHARS, PASSWORD_BYTES, NAME_CHARS, STATE_BYTES (first run) | `Policy` fields of the same names | config/first-run.toml (beside the configuration) |
| DEPTH (template), FILE_BYTES, FILES, NAME_CHARS, ITEMS (deploy) | `template_depth`, `file_bytes`, `files`, `name_chars`, `items` | deploy/limits.toml (beside the packs) |
| DEPTH (native-http-json canonical) | `[page] json_depth` | connection settings (`PageLimits`) |

Left in code, accepted with a reason in `crates/kyubi-connectors/tests/numeric_consts.toml`:
CHUNK (encrypted file format), SLICE (stop-check tick; moving it needs an adapter-contract field),
units, versions, encodings, crypto sizes and rounds. CAP and PROGRAM_BYTES are in test files.
Nine older limits (kyubi-config, kyubi-base, kyubi-host, kyubi-kafka, kyubi-ingest-json,
kyubi-context, kyubi-fins) are accepted as "predates this check; to move with its own lane".

| Check | Result |
|---|---|
| touched crates' tests (with KYUBI_TEST_PLUGIN_PYTHON) | all pass |
| `numeric_consts_are_units_formats_or_accepted` | passes; failed naming CODE_LIFE_MS when it was copied back, copy removed |
| architecture | 36 passed |

| Affected run, head 51c13e8f (1130 s, 90 crates) | Result |
|---|---|
| fmt, clippy | ok |
| architecture | failed to compile in the shared build folder while another lane rebuilt kyubi-fs; rerun alone in its own folder: 36 passed |
| tests | only `collector_delivery_follows_synced_appends_without_reopening_or_waiting_for_acked` (expected storage refusal) |
