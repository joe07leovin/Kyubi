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

---

## Query readings with their confirmed meaning

Context is a dated address book beside your readings. Moving a signal closes its
old entry and adds a new one; it does not change what yesterday's reading meant.
Only approved fields are included. A suggestion is not a fact.

These commands use disposable evidence, test credentials and owned simulators.
They never open your workspace. In PowerShell, from the checkout, build once
with Docker Desktop stopped:

```powershell
$py = "$env:LOCALAPPDATA\Programs\Python\Python313\python.exe"
& $py tools/build_setup.py -- cargo build --locked -p native-postgres -p kyubi-sql-sink --bins --examples
```

Try the PostgreSQL protocol simulator:

```powershell
& $py tools/build_setup.py -- python crates/kyubi-sql-sink/tests/profile_probe.py connectors/native-postgres --context --layout crates/kyubi-sql-sink/layouts/context.toml
```

The fixture sends approved context, a temperature reading of `21`, an unmapped
reading of `99`, a remap to pressure, then `22`. It disconnects and replays the
same sealed evidence. The script prints the actual SQL join through points,
assets and containment, followed by:

```text
PASS: 5 exact remote rows after reconnect/replay
PASS: line 2 temperature join returns 21; unsure 99 and remapped 22 are absent
PASS: old point 1000..2000; new point 2000..open; replay keeps exactly two meanings
```

Start Docker Desktop. Run the same query against an owned PostgreSQL server:

```powershell
& $py tools/build_setup.py --docker -- python crates/kyubi-sql-sink/tests/profile_probe.py connectors/native-postgres --real --context --layout crates/kyubi-sql-sink/layouts/context.toml
```

Expect the same result. Its tables and container are removed afterwards. Rename
one reading column in a temporary layout and repeat; the join follows the layout:

```powershell
$layout = Join-Path $env:TEMP ('kyubi-context-' + [guid]::NewGuid() + '.toml')
$text = (Get-Content crates/kyubi-sql-sink/layouts/context.toml -Raw).Replace('name = "point_id"', 'name = "sensor_key"')
[IO.File]::WriteAllText($layout, $text, [Text.UTF8Encoding]::new($false))
& $py tools/build_setup.py --docker -- python crates/kyubi-sql-sink/tests/profile_probe.py connectors/native-postgres --real --context --layout $layout
Remove-Item -LiteralPath $layout
```

The printed query now uses `sensor_key`. The two dated point rows demonstrate
that remapping preserves the old meaning and replay creates no extra row.
For a configured destination, choose `context` as its readable layout, or select
a reviewed custom document. Existing `shipped` layouts retain their old shape;
this opt-in writes a separate reading companion and the three context tables.
All identifiers come from that document. Dropping point ownership is refused
before connecting. A down server or missing commit confirmation leaves delivery
pending; retry uses the same sealed positions. Older packages without the context
capability continue receiving their original record types only.

Broker context names come from `config/publication-layout.toml`. Kafka uses its
separate context stream, preserving the sealed-evidence topic representation.
