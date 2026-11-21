# Query readings with their confirmed meaning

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

## Foreign keys

The context tables Kyubi creates carry real FOREIGN KEY constraints (layout option
`foreign_keys`, on by default). Because each table keeps every version of a meaning, an id is
not unique in it; so each entity also gets an identity table, `<table>_ids (log, id)`, one row
per id ever seen. Every versioned row points at its own identity row, and every reference
(`fixture_parts.parent`, `fixture_points.asset`) at the target's:

```sql
SELECT tc.table_name, kcu.column_name, ccu.table_name AS points_at
FROM information_schema.table_constraints tc
JOIN information_schema.key_column_usage kcu USING (constraint_name)
JOIN information_schema.constraint_column_usage ccu USING (constraint_name)
WHERE tc.constraint_type = 'FOREIGN KEY' AND kcu.column_name <> 'log';
```

A row naming an id no row ever had is refused by the database. On SQL Server the references
are NVARCHAR text and the ids VARCHAR, which SQL Server does not link: there each table points
at its own identity table, and the references stay plain columns. Tables you own (`existing`) and
tables created before this version keep their shape; set `foreign_keys = false` in the layout
for the earlier DDL.
