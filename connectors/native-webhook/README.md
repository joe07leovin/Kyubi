# native-webhook: destination format

## What a webhook posts

Every record is posted as the message its write profile writes (the CLR output layer,
`context/formats/`): the connection's one `format` setting names the profile and its version
(`readable-json@2`, the only one this package serves, `versions.toml`). Readings, context sets
and gaps are posted; every other record kind the format declares not sent, with why ("Will send"
shows each), and one it does not declare is refused and set aside. Every post goes to the
endpoint itself (`addressing.toml`) with the audit set as headers (`kyubi-log`, the log's name,
`kyubi-log-genesis`, `kyubi-position`, `kyubi-hash`, `kyubi-format`, `kyubi-contract`) and `Idempotency-Key`
`<log>:<position>`; the body holds the contract's name and version. The signed lines never
reshape the body: "describe yourself" answers a line only where the profile writes its field
(`context/edge/webhook-json.toml` version 4 takes the profile's fields from the one shared file
`context/edge/fields/readable-json.toml`), and with the
receiver's schema named, only where that schema has it too.

## SQL over HTTP: select a site layout

The SQL-over-HTTP profile's `layout` setup field is a reviewed package data key, never a path: `shipped`
(evidence and readings tables) or `context` (the plant model's tables). The same
layout controls SQL identifiers/types/clock units, webhook JSON names, and Influx
field/tag names. The shipped file keeps the existing schema. See the
[layout format and validation rules](../../crates/kyubi-sql-sink/layouts/README.md)
and [renamed example](../../crates/kyubi-sql-sink/layouts/renamed.toml). Missing evidence
references, duplicate columns and unavailable neutral fields are refused with a
cause. A site may use fewer columns, a typed `value` column, point selectors, and a
native timestamp without code changes. A type mismatch remains unconfirmed.
Changing a layout does not migrate old tables; select fresh table names for a new
schema (also a fresh evidence table for the wide HTTP SQL profile).
