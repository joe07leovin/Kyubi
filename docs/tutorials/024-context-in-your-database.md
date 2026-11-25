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

## Readable table names and foreign keys

Like the labels on a filing cabinet: the drawers keep their papers when you relabel them.
A SQL output's contract names its tables: `assets_current`, `parts_history`, `points_ids`
and so on (the `_ids` tables give each history table real FOREIGN KEY constraints). A name
gets a short suffix only when another output's contract in the same database already holds
it, and the contract says why. An output signed before names keeps its old names until you
sign a contract that renames them; the rename keeps every row (never a drop), and delivery
resumes where it stopped. On a machine with PostgreSQL installed:

```text
cargo test -p native-postgres --test contract_walk -- --ignored --nocapture readable_names
```

Expect `names walk: example_n_assets -> assets_history (2 rows kept), resumed 3 -> 5, ...`
and the foreign keys Postgres holds. When it goes wrong: a name with quotes, spaces or a
reserved word (`select`) is refused before anything runs; a row already there that names an
id no row ever had is kept and reported first in "What arrived" (the key then holds for new
rows only).
