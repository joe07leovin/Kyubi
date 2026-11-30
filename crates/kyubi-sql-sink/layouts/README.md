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
existing evidence-table setting). Each `column` declares `name`, neutral `field`,
`type`, and `unit` for clock fields. `sql_type` optionally selects a reviewed type
alias from the destination's SQL plan; it is not an SQL fragment. Duplicate names,
unknown fields/types, invalid identifiers and missing evidence keys are refused
with a Layout cause. The evidence log and position columns must each occur once,
unconditionally. No context is inferred from a column name.

Neutral fields: `record_kind`, `source_time`, `observed_time`, `device`, `point`,
`encoding`, `signed_value`, `unsigned_value`, `floating_value`, `boolean_value`,
`text_value`, `value`, `quality`, `native_status`, `evidence_log`,
`evidence_position`, `evidence`, `log_name`. `value` selects the received scalar;
its declared type must represent that scalar exactly, otherwise delivery fails
without confirmation. An optional `point` selector makes a column apply only to
that native point; other records get NULL. Opaque/nonfinite payloads remain exact
text/hex and sealed evidence, never guessed numbers.

Types: `signed`, `unsigned`, `float`, `boolean`, `text`, `timestamp`. Clock fields
require a unit: `seconds`, `milliseconds`, `microseconds`, `nanoseconds`; conversion
must neither discard precision nor overflow. Native `timestamp` uses the neutral
millisecond clock, rendered as a UTC SQL timestamp with millisecond precision.
Missing clocks remain NULL. No integer is silently
rounded to a float. Use separate point selectors/type choices for mixed point types.

For webhook JSON, `json_scope` selects an object (empty means root); names are the
same `name` values. `json_text` requests an exact text representation (the shipped
position). `json_metadata` defines full-log, sequence and sealed-evidence fields.
Sealed evidence metadata is mandatory. InfluxDB takes no layout: it writes the rows of its
`format` (context/formats/influx-row.toml).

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
