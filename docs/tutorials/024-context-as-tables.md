# Put context in the site's tables

A schema is like a parts list: it names things, their attributes and their relationships.
Dictionary packs supply `is a`, `has part`, counts and exclusions. Children inherit
attributes; one member becomes a reference column, many become a link table. The layout
supplies physical names and joins. Adding a declared type or attribute needs data edits,
not an engine rebuild. An intentional duplicate selection needs a named `denormalization`.

Try the site-owned fixture against the PostgreSQL simulator from a clean checkout:

```powershell
python tools/build_setup.py -- cargo build -p native-postgres
python tools/build_setup.py -- cargo build -p kyubi-sql-sink --example context-fixture
python tools/build_setup.py -- python crates/kyubi-sql-sink/tests/profile_probe.py connectors/native-postgres --context --layout crates/kyubi-sql-sink/layouts/context-site.toml --seed crates/kyubi-sql-sink/tests/site-seed.sql
```

Expect `PASS: 5 exact remote rows after reconnect/replay`, a query joining the site's
renamed columns, `line 2 temperature join returns 21`, and `replay keeps exactly two
meanings`. The simulator owns and seeds the tables first. The destination account has
INSERT/SELECT only. The `lookups` in the layout name the site's table, key, unique natural
key and confirmed source attribute; `approved_by` records the person's review. Values such
as `site-equipment-51` are read from those tables; source identities are not substituted.
Catalog discovery exposes tables, columns, types and keys and produces unapproved name/type
matches for review. Save reviewed choices as layout settings in the installed package.

For the load, discovery, recovery and rejection examples:

```powershell
python tools/build_setup.py -- cargo test -p kyubi-sql-sink --test main -- site_mapping::
python tools/build_setup.py -- cargo test -p kyubi-context --test main -- dictionary::
```

Expect three site tests and nineteen dictionary tests to pass. The site suite delivers
10,000 readings, checks the site's own key join, replays, removes a meaning, renames a
column and repairs it, and checks a rejecting trigger. The dictionary fixture also refuses
a prohibited confirmed mapping, naming the offending rule.

Each site-owned mapping says `existing = true`. Append-only is the default: a new meaning
inserts `valid_from`; the next row implies the previous end. A removal inserts a tombstone
with `valid_to = valid_from`; it never deletes anything. For example, the site's renamed
point history can be read **as of** a bound time `$1` with:

```sql
SELECT p.* FROM kyubi_evidence_custom_points p
WHERE p.custom_valid_from <= $1 AND p.custom_valid_to IS NULL
AND NOT EXISTS (
  SELECT 1 FROM kyubi_evidence_custom_points n
  WHERE n.custom_log = p.custom_log AND n.custom_id = p.custom_id
    AND n.custom_valid_from > p.custom_valid_from AND n.custom_valid_from <= $1
);
```

For **current**, remove both `<= $1` conditions. To display implied ends, use
`LEAD(custom_valid_from) OVER (PARTITION BY custom_log, custom_id ORDER BY custom_valid_from)`.
If changes may share a start time, select the `sequence` metadata role into a numeric
column and order by `(valid_from, sequence)` in these queries; without that column an
ambiguous equal-time change is refused. A tombstone participates in ordering but is excluded
from the answer. A site requiring filled end times selects `history = "close_by_update"`;
a one-row-per-thing table selects `history = "current_state"`. Both require UPDATE permission
at connect. Managed tables retain close-and-insert behavior.

Missing or narrow columns and missing keys refuse delivery with the table, column/type or
key named; a missing natural key refuses before writes. Missing UPDATE permission names
that permission. A trigger rejection is set aside through the normal refused-row outcome;
a silently ignored removal also fails readback. Other schema errors remain pending and resume after repair. Identifiers containing SQL are
refused before connection, and values travel as parameters. No mapping drops or alters a
destination table. A changed managed shape gets a new table; removing a selection leaves
its old data intact. Reviewed layout changes restart the bounded delivery cursor to fill
new selections from sealed confirmed history.
