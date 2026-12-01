# Layouts: the plant model's tables

A SQL output writes every record as the rows of its `format` (context/formats, `../rows.toml`);
a layout no longer draws a readings table it writes. What a layout still says is the plant model's
own tables (`context`, `derive`), kept beside the rows when the `model` setup field chooses them
(`policy.toml`: `none` selects `default.toml`, no model tables; `tables` selects `context.toml`).
Another value is a logical package data key: inventory the file and its exact size/hash in
adapter.toml and map that key under `[data]`, then review/install the package. The host pins the
reviewed file; the adapter never opens an arbitrary Setup path. `layout-policy.toml` is also a
standard runtime document. A layout's readings columns are still read and checked (the plant
model's foreign keys name them) but no row is written to them.

`table` names the readable SQL table (the shipped `{table}_readings` expands the
existing evidence-table setting). Each `column` declares `name`, neutral `field` and `type`.
`sql_type` optionally selects a reviewed type
alias from the destination's SQL plan; it is not an SQL fragment. Duplicate names,
unknown fields/types, invalid identifiers and missing evidence keys are refused
with a Layout cause. The evidence log and position columns must each occur once,
unconditionally. No context is inferred from a column name.

Neutral fields: `record_kind`, `source_time`, `observed_time`, `device`, `point`,
`point_identity`, `encoding`, `signed_value`, `unsigned_value`, `floating_value`,
`boolean_value`, `text_value`, `value`, `quality`, `native_status`, `evidence_log`,
`evidence_position`, `evidence`, `log_name`. A field names what a column is for (the plant
model's foreign keys, a site-owned table's check, a signed contract's column rename); it never
gives a value. Every value of a reading is written by the CLR writer, as a typed cell of the
output's format.

Types: `signed`, `unsigned`, `float`, `boolean`, `text`, `timestamp`: the type a column is
created or checked as. A natural-key `lookup` on a column names the part of the record its key is
read from (`lookup_source`, the format's `point` or `point_id`): the cell the format wrote for that
part, never the record, is checked against the site's own table before anything is written.

An earlier layout may hold keys this version no longer reads (`json_metadata`, `json_scope`,
`json_text`, `point`, `unit`, an `[influx]` table, `tag` and `influx_name`): `carries.toml` lists
them, each is taken out when the layout is read and said once with why. A webhook, Kafka or
InfluxDB output takes no layout: it writes the messages or rows of its `format`
(context/formats). Sealed evidence is always kept under the log and position columns.

`renamed.toml` demonstrates a smaller `site_samples` table with `journal`, `ordinal`,
`event`, `sensor`, a native `at_utc` timestamp and one signed `reading` value. Each
adapter's `renamed-query.toml` is its corresponding point/time query and independent
observer data. Tutorials run the same three sealed records through both layouts,
replay them, and get 21, 22, 23 once each under each layout's names.

A layout saved by an earlier version may hold what this version no longer reads (an `[influx]`
table, `tag` and `influx_name` on its columns). `carries.toml` is the layout's upgrade path: each
entry is taken out when the layout is read, said once with why in the output's log and first in
"What arrived"; anything else unknown is still refused.

Layouts create missing tables; they do not migrate or rewrite existing tables.
Choose a new readable table for a changed schema. Keep the old layout/table for old data. This
preserves everything already written; no destructive migration is performed.

The plant model's tables use the `context` layouts in this folder: `context.toml`,
`context-site.toml` (with the site's name) and `context-renamed.toml` (a renamed example).
