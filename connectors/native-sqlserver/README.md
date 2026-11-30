# native-sqlserver: destination tables

## What it writes

Every reading and gap is written by the output's format: the `format` setting (`id@version`,
one of the write profiles the package serves, [context/formats](../../context/formats/README.md))
names each row's table and typed columns. The `model` setting says whether the plant model's own
tables are kept too: `none` (readings only) or `tables` (the plant model's tables, the
[model layout](../../crates/kyubi-sql-sink/layouts/context.toml)). Table names are the output's
signed mapping contract's. A connection saved by an earlier version (`payload_shape`, `layout`)
is carried once onto `format` and `model` as a recorded upgrade revision (`versions.toml`).
Changing the format does not migrate old tables; select fresh table names for a new schema.
