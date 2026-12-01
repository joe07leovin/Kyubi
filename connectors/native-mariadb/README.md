# MariaDB destination profile

`profile.toml` is data over the existing MySQL sink (`native-mysql`), not a new
crate or copied driver. Only 11.4.4 and the declared readable shape are qualified.
The generic executable captures the exact profile in its signed/hash-reviewed package
inventory; installed runtime reads its inventoried profile.toml through the standard host-pinned data API. Editing the
source profile after packaging does not change an installed package.

The profile preserves the full sealed envelope as hex, its log genesis and exact
unsigned position. Readable fields are the received record kind, source/observation
time, device, point, typed value, quality and native status. Every logical row has
`log_id` and `position` back to evidence. Asset, semantic kind, measure, unit and sort
are absent from the raw contract; they are not invented. Opaque/nonfinite values
remain text/hex with original encoding and sealed evidence.

Both evidence and readable tables explicitly use InnoDB. A single START TRANSACTION /
COMMIT writes both under `(log_id,position)` primary keys. `INSERT ... ON DUPLICATE
KEY UPDATE log_id=log_id` leaves existing evidence alone; exact evidence comparisons
before and after inserts refuse conflicts. An identical replay leaves one row.
The session enables `NO_BACKSLASH_ESCAPES` so SQL text quoting preserves payloads.
Use normal durable InnoDB settings (`innodb_flush_log_at_trx_commit=1`); do not
configure asynchronous or nontransactional storage for confirmed deliveries.

Dialect: [INSERT ON DUPLICATE KEY UPDATE](https://mariadb.com/kb/en/insert-on-duplicate-key-update/),
[START TRANSACTION](https://mariadb.com/kb/en/start-transaction/),
[InnoDB system variables](https://mariadb.com/kb/en/innodb-system-variables/#innodb_flush_log_at_trx_commit).
Public documentation source checked: [SQL reference](https://github.com/mariadb-corporation/mariadb-docs/blob/main/server/reference/sql-statements/data-manipulation/inserting-loading-data/insert-on-duplicate-key-update.md).
Licence: [pinned MariaDB server COPYING](https://github.com/MariaDB/server/blob/mariadb-11.4.4/COPYING)
is GPLv2. A separate network client can connect to an unmodified database;
we ship no MariaDB server, client library or GPL code. The existing permissive
Rust MySQL wire driver is reused; there is no new dependency on MariaDB software.

## Try and qualify

See [the tutorial](../../docs/tutorials/adapter-native-postgres.md).
`smoke.toml` supplies loopback and pinned real-server cases and their own public
fixture credentials, with no hand-set exports. `smoke-server.toml` owns only its
uniquely labelled disposable server. The common probe delivers three signed readings
twice, reconnects and independently checks exact evidence and a point/time query.
The fixture leaves three logical rows. Credentials for production remain `env:`
references resolved by the host, never literals in settings or profiles.

Build the existing `native-mysql` executable. To package a reviewed profile, invoke it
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
