# ClickHouse destination profile

`profile.toml` is data over the existing HTTP SQL sink (`native-webhook`), not a new
crate or copied driver. Only 24.8.4.13 and the declared readable shape are qualified.
The generic executable captures the exact profile in its signed/hash-reviewed package
inventory; installed runtime reads its inventoried profile.toml through the standard host-pinned data API. Editing the
source profile after packaging does not change an installed package.

The profile preserves the full sealed envelope as hex, its log genesis and exact
unsigned position. Readable fields are the received record kind, source/observation
time, device, point, typed value, quality and native status. Every logical row has
`log_id` and `position` back to evidence. Asset, semantic kind, measure, unit and sort
are absent from the raw contract; they are not invented. Opaque/nonfinite values
remain text/hex with original encoding and sealed evidence.

**May repeat.** One wide ReplacingMergeTree row contains sealed evidence and all
readable fields, so a confirmed insert cannot leave a missing readable companion.
`kyubi_evidence_readings` is a view over `kyubi_evidence FINAL`; always use that
view (or FINAL) for logical reads. ReplacingMergeTree does not enforce physical
uniqueness. The same record twice gives one logical row, while physical repeats
can persist until merges; concurrent/lost-response inserts can repeat outside the
bounded dedup window. The profile supplies a stable insert-deduplication token,
checks exact evidence before writes, skips a matching complete row and verifies it
afterwards. Use one writer per log/key and deny unrelated writers update access;
concurrent conflicting evidence has no atomic compare-and-insert guarantee.

HTTP Basic credentials are references. Use HTTPS outside the local fixture.
Requests set `async_insert=0`, `wait_end_of_query=1`, and inserts request dedup;
table settings enable `fsync_after_insert` and `fsync_part_directory`. The transport
reads the entire bounded response, requires final 2xx plus a declared success body,
and then reads back evidence. HTTP headers alone never advance the host prefix.
On any missing response/readback Kyubi retains the batch and replays it. There is
no transaction across a batch; earlier rows may already exist after a later failure.
Nullable Int64/UInt64/Bool and String columns preserve values and missing fields.

Dialect: [HTTP interface and buffered responses](https://clickhouse.com/docs/interfaces/http),
[ReplacingMergeTree and FINAL](https://clickhouse.com/docs/engines/table-engines/mergetree-family/replacingmergetree),
[insert deduplication](https://clickhouse.com/docs/guides/developer/deduplicating-inserts-on-retries),
[MergeTree settings](https://clickhouse.com/docs/operations/settings/merge-tree-settings).
Public documentation source checked: [SQL reference](https://github.com/ClickHouse/ClickHouse/blob/v24.8.4.13-lts/docs/en/interfaces/http.md).
Licence: [pinned ClickHouse Apache-2.0 licence](https://github.com/ClickHouse/ClickHouse/blob/v24.8.4.13-lts/LICENSE)
allows this separate network destination use; no ClickHouse server or SDK is shipped.

## Try and qualify

See [the tutorial](../../docs/tutorials/adapter-native-clickhouse.md).
`smoke.toml` supplies loopback and pinned real-server cases and their own public
fixture credentials, with no hand-set exports. `smoke-server.toml` owns only its
uniquely labelled disposable server. The common probe delivers three signed readings
twice, reconnects and independently checks exact evidence and a point/time query.
The fixture leaves three logical rows. Credentials for production remain `env:`
references resolved by the host, never literals in settings or profiles.

Build the existing `native-webhook` executable. To package a reviewed profile, invoke it
with `--profile <profile.toml> --package <new-directory> <artifact-name> <sha256> <bytes>`;
the artifact digest and size are those of that executable. The existing smoke runner
computes these and reviews/installs the resulting package through the normal host.
There are no engine edits or profile registry.

## Select a site layout

The `layout` setup field selects `shipped` or an absolute TOML file path. The same
file controls SQL identifiers/types/clock units, webhook JSON names, and Influx
field/tag names. The shipped file keeps the existing schema. See the
[layout format and validation rules](../../crates/kyubi-sql-sink/layouts/README.md)
and [renamed example](../../crates/kyubi-sql-sink/layouts/renamed.toml). Missing evidence
references, duplicate columns and unavailable neutral fields are refused with a
cause. A site may use fewer columns, a typed `value` column, point selectors, and a
native timestamp without code changes. A type mismatch remains unconfirmed.
Changing a layout does not migrate old tables; select fresh table names for a new
schema (also a fresh evidence table for the wide HTTP SQL profile).

Caught-up runtime data: `--profile PATH` only assembles/reviews package metadata; installed sessions use the host-pinned `profile.toml` document. Map a reviewed layout under `[data]` and inventory its exact bytes/hash. `layout = "shipped"` uses the `layout.toml` document (compiled default if absent); another value is a logical package data key, never an arbitrary filesystem path. Malformed or changed reviewed documents fail closed.

## Laptop deadline re-check

Reproduce a complete mixed-record batch through the same real-server fixture:

```sh
python crates/kyubi-sql-sink/tests/profile_probe.py connectors/native-clickhouse --real --batch-records 256
```

The independent reference supplies readings, gaps and audit records; every
position's exact evidence must appear once after reconnect/replay. The pinned
24.8.4.13 server passes this check and both layouts in the cloud re-check (a
separately timed 256-record delivery took 4.031 s). The earlier laptop host-smoke
deadline has **not** been reproduced or declared fixed. Short/deep host smoke on
trusted disk remains required; no timeout or confirmation check was relaxed.
