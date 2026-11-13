# QuestDB destination profile

`profile.toml` is data over the existing PostgreSQL wire sink (`native-postgres`), not a new
crate or copied driver. Only 8.2.2 and the declared readable shape are qualified.
The generic executable captures the exact profile in its signed/hash-reviewed package
inventory; installed runtime reads its inventoried profile.toml through the standard host-pinned data API. Editing the
source profile after packaging does not change an installed package.

The profile preserves the full sealed envelope as hex, its log genesis and exact
unsigned position. Readable fields are the received record kind, source/observation
time, device, point, typed value, quality and native status. Every logical row has
`log_id` and `position` back to evidence. Asset, semantic kind, measure, unit and sort
are absent from the raw contract; they are not invented. Opaque/nonfinite values
remain text/hex with original encoding and sealed evidence.

**May repeat.** QuestDB has no transaction covering the evidence and readable WAL
tables together. Each INSERT must complete, and evidence must be read back before
confirmation. A partial delivery receives no through-prefix; Kyubi retains and
replays it. Exact evidence is checked before writes, and replay reissues both writes
to repair a partially written pair. A bounded 3-second readback wait covers WAL apply
lag; timeout refuses confirmation. Configure server `cairo.commit.mode=sync`
(the owned Docker fixture does), otherwise a server acknowledgement is not a disk
flush guarantee. Dedup on `(partition_time,log_id,sequence_key)` eventually leaves
one logical row in each WAL table for an identical replay. Tables are not an atomic
pair, so visibility can differ temporarily. Use one writer for a log/key and deny
unrelated writers update access: the engine has no atomic compare-evidence insert.
Concurrent conflicting evidence cannot be made immutable by this profile.

`position` is an exact unsigned decimal STRING; `sequence_key` is the one-to-one
bit representation as signed LONG. The physical designated timestamp is the recorded
source time, else observation time, else zero, converted to microseconds with checked
arithmetic. Values outside the engine timestamp range are refused, never silently
clamped or acknowledged. Original clocks remain separate columns. QuestDB LONG uses
its minimum value as NULL and BOOLEAN cannot represent SQL NULL, so `value_i64`,
`value_u64`, both original clock columns and `value_bool` are stored as exact text
(or NULL), with the original `value_type`. This preserves i64::MIN, u64::MAX, false
and absence. Cast text when selecting numeric/time values. Other numeric fields
fit the native engine ranges. No missing context is fabricated.
The OSS PG-wire endpoint is plaintext by default; use a trusted local network or
TLS gateway in production. The profile declares that choice explicitly.

Dialect: [PostgreSQL wire](https://questdb.com/docs/reference/api/postgres/),
[WAL and DEDUP UPSERT KEYS](https://github.com/questdb/documentation/blob/main/documentation/query/sql/create-table.md),
[data types and NULL](https://github.com/questdb/documentation/blob/main/documentation/query/datatypes/overview.md),
[server configuration](https://questdb.com/docs/configuration/).
Licence: [pinned QuestDB Apache-2.0 licence](https://github.com/questdb/questdb/blob/8.2.2/LICENSE.txt)
allows this separate network destination use; we ship no server code.

## Try and qualify

See [the tutorial](../../docs/tutorials/adapter-native-questdb.md).
`smoke.toml` supplies loopback and pinned real-server cases and their own public
fixture credentials, with no hand-set exports. `smoke-server.toml` owns only its
uniquely labelled disposable server. The common probe delivers three signed readings
twice, reconnects and independently checks exact evidence and a point/time query.
The fixture leaves three logical rows. Credentials for production remain `env:`
references resolved by the host, never literals in settings or profiles.

Build the existing `native-postgres` executable. To package a reviewed profile, invoke it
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

## Re-check of asynchronous visibility

The existing real-server probe can also deliver a complete mixed-record batch:

```sh
python crates/kyubi-sql-sink/tests/profile_probe.py connectors/native-questdb --real --batch-records 256
```

It uses the independent canonical reference to supply readings, gaps and audit
records, then requires exact evidence for every position after reconnect/replay.
This exercises the WAL apply/readback path rather than accepting an INSERT alone.
On the cloud re-check, both layouts and the 256-record batch pass on 8.2.2;
the laptop's host delivery deadline failure is **not reproduced or declared fixed**.
The normal host smoke is still required on trusted local storage. No readback,
confirmation or storage check has been weakened, and no timeout was raised.
