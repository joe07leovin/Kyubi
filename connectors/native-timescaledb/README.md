# TimescaleDB destination profile

`profile.toml` is data over the existing PostgreSQL sink (`native-postgres`), not a new
crate or copied driver. Only 2.17.2 and the declared readable shape are qualified.
The generic executable captures the exact profile in its signed/hash-reviewed package
inventory; installed runtime reads its inventoried profile.toml through the standard host-pinned data API. Editing the
source profile after packaging does not change an installed package.

The profile preserves the full sealed envelope as hex, its log genesis and exact
unsigned position. Readable fields are the received record kind, source/observation
time, device, point, typed value, quality and native status. Every logical row has
`log_id` and `position` back to evidence. Asset, semantic kind, measure, unit and sort
are absent from the raw contract; they are not invented. Opaque/nonfinite values
remain text/hex with original encoding and sealed evidence.

A transaction writes the immutable `kyubi_evidence` table and its readable companion
`kyubi_evidence_readings`. The latter is a real hypertable, checked through
`timescaledb_information.hypertables` by the real-server probe. PostgreSQL
`ON CONFLICT DO NOTHING`, global `(log_id,position)` evidence uniqueness and
exact pre/post evidence comparisons make identical sequential replays one row.
Hypertable uniqueness includes its partition dimension, as Timescale requires.
`partition_time_ms` is a physical integer partition key: source time, else recorded
observation time, else zero for timeless records. Original source time remains NULL
when absent. The partition key is deterministic for identical evidence. COMMIT with
`synchronous_commit=on` confirms both rows together; a lost reply is safe to replay.
The server must already have the TimescaleDB extension installed in this database.

Dialect: [hypertable API](https://docs.timescale.com/api/latest/hypertable/create_hypertable/),
[unique indexes include partition columns](https://docs.timescale.com/use-timescale/latest/hypertables/hypertables-and-unique-indexes/),
[PostgreSQL INSERT](https://www.postgresql.org/docs/16/sql-insert.html).
Public documentation source checked: [SQL reference](https://github.com/timescale/docs/blob/master/api/create_hypertable.md).
Licence: [the pinned server's licence](https://github.com/timescale/timescaledb/blob/2.17.2/LICENSE)
is Apache-2.0 for core code with separate Timescale License terms for `tsl` code.
This client ships neither server nor extension and connects to an operator-owned
server; this destination use is permitted. It does not provide TimescaleDB as a
hosted database service. Operators remain responsible for their server deployment
and any additional features' licence terms.

## Try and qualify

See [the tutorial](../../docs/tutorials/adapter-native-timescaledb.md).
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

## What it writes

Every reading and gap is written by the output's format: the `format` setting (`id@version`,
one of the write profiles the package serves, [context/formats](../../context/formats/README.md))
names each row's table and typed columns. The `model` setting says whether the plant model's own
tables are kept too: `none` (readings only) or `tables` (the plant model's tables, the
[model layout](../../crates/kyubi-sql-sink/layouts/context.toml)). A connection saved by an
earlier version (`payload_shape`, `layout`) is carried once onto `format` and `model` as a
recorded upgrade revision (the profile's `[[compatibility.carries]]`). Changing the format does
not migrate old tables; select fresh table names for a new schema.

Caught-up runtime data: `--profile PATH` only assembles/reviews package metadata; installed
sessions use the host-pinned `profile.toml` document. Malformed or changed reviewed documents
fail closed.
