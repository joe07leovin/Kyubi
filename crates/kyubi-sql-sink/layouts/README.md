# Readable layouts

Every destination in this lane selects the same bounded TOML layout through its
`layout` setup field. `shipped` selects the standard `layout.toml` document with
`default.toml` as its compiled default. A different setup value selects a logical
package data key. Inventory the file and its exact size/hash in adapter.toml and
map that key under `[data]`, then review/install the package. The host pins the
reviewed file; the adapter never opens an arbitrary Setup path. A mapping for
`layout.toml` replaces the default directly. Invalid or modified documents fail
closed. `layout-policy.toml` is also a standard runtime document.
The shipped layout is compiled into the generic executables; its names, field types,
JSON scopes and Influx tag aliases reproduce the existing schema.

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
Missing clocks remain NULL. QuestDB's type map uses exact text where its nullable
numeric/boolean types cannot represent every input value. No integer is silently
rounded to a float. Use separate point selectors/type choices for mixed point types.

For webhook JSON, `json_scope` selects an object (empty means root); names are the
same `name` values. `json_text` requests an exact text representation (the shipped
position). `json_metadata` defines full-log, sequence and sealed-evidence fields.
Sealed evidence metadata is mandatory. For Influx, `influx` defines measurements,
the evidence field and timestamp sources; `tag` and optional `influx_name` define
the same columns' tag/field names. Evidence identity must be tags, and a non-null
field such as record kind must remain to represent gap/non-reading records too.

`renamed.toml` demonstrates a smaller `site_samples` table with `journal`, `ordinal`,
`event`, `sensor`, a native `at_utc` timestamp and one signed `reading` value. Each
adapter's `renamed-query.toml` is its corresponding point/time query and independent
observer data. Tutorials run the same three sealed records through both layouts,
replay them, and get 21, 22, 23 once each under each layout's names.

Layouts create missing tables; they do not migrate or rewrite existing tables.
Choose a new readable table for a changed schema. ClickHouse stores readable fields
in its wide evidence table: use a fresh evidence table setting as well when changing
its layout on an existing deployment. Keep the old layout/table for old data. This
preserves everything already written; no destructive migration is performed.
