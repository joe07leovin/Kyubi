# native-sqlserver: destination layout

## Select a site layout

The `layout` setup field is a reviewed package data key, never a path: `shipped`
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
