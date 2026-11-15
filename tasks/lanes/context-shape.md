# The shape of context and of destination tables is data, and Kyubi can write into tables a site already has
Status: BRIEF

Branch: main-work/context-shape, from origin/main. One commit per part. Never push to main.
Prompt: `Read rules.md and tasks/lanes/context-shape.md and build it.`

## Brief
Goal: the REDO of task 024 (owner, many times: no fixed data; "we must be able to add and
remove tables as required"), then the owner's next ask: write into tables a plant already
has, in its layout, so its own reports keep working.
Covers: shared context code, the layout, the generic SQL destination, webhook, InfluxDB and
the broker context messages, the shared sink suite. Does not cover: reading from databases,
signed cross-references (WANT item 3), the log, sources.
Build on: tasks/024-context-as-tables.md (read the Brief, the Result and the Review: this
lane does Review items 1 to 6; item 7 is already done on main), ContextResolver and the
schema and dictionary packs, config/publication-layout.toml, crates/kyubi-sql-sink
(context_layout.rs, layout.rs, profile.rs), the per-database profiles in connectors/native-*.

Part 1 = task 024 Review items 1 to 6, as written there. In short: the engine knows three
ideas and no names (a thing of some type, a relation of some type, an attribute); which
types, relations and attributes exist is declared in packs; a table is a selection declared
in the layout; adding or removing a table or a column is a data change, no engine edit, no
rebuild; keys make joins work and a layout without a join path is refused with the cause;
removing a table never drops or alters anything at the destination; a table added later is
filled from the confirmed context history; the shipped packs declare today's three types
and every golden, table and payload stays byte-identical.
Part 2, tables the site already has:
1. A layout table may say it already exists at the destination. Then Kyubi never creates,
   alters or drops it. At connect it reads the table's columns and checks that every column
   the layout fills exists with a type the value fits; anything missing or narrower is
   refused before the first row, with table, column and expected type named.
2. Column names, which of them are keys, and how a thing or relation maps onto them come
   from the layout, so a site's own names and joins are used as they are.
3. With only existing tables, Kyubi needs no right to create tables; the destination works
   with an account that can only insert (and read, for the confirmation it already does).
4. The delivery guarantees stay exactly as on main: nothing marked sent before confirmed,
   no duplicate on resend, refused rows set aside, values bound as parameters.
What breaks (each needs a test in the shared sink suite unless said):
- load: 10,000 readings into a site-owned table with a site-owned join to assets: all arrive,
  the site's own join query returns them.
- far side: the site's table lacks a column, has a narrower type, or is renamed while Kyubi
  runs: refused with the cause, nothing half-written, delivery resumes when fixed.
- far side: an account without CREATE rights: works with existing tables; a layout that needs
  a new table says so plainly.
- hostile: a layout whose table or column names try to be SQL; a site table with a trigger
  that rejects rows: refused, set aside, never run as text.
- a month of running: nothing per table or per thing grows without a limit in memory.
Settings, not code: every table, column, key, type and relation; nothing about a vendor.
Don't: put a type, table or column name in shared code; drop or alter anything at a
destination; change the log; add per-database code beyond the profile data.
Check: python tools/build_setup.py -- cargo fmt --check; clippy -D warnings;
`cargo test --workspace` before BUILT (name every test your storage refuses); the tutorial
docs/tutorials/024-context-as-tables.md extended with a site-owned table, run against the
PostgreSQL simulator. The reviewer runs the real servers.

## Added 2026-11-15 22:45 (owner): derived from the schema, normalised by default
- The tables are derived from the declared schema, not written by hand: by default one table
  per thing type (its own attributes, one key), one table per relation type between two
  types (the two keys, plus the relation's own attributes), readings refer to points by key
  only. No attribute is stored twice; no repeating groups; every non-key column depends on
  the whole key (third normal form). A change in the schema changes the derived tables with
  no hand edit.
- The layout may then rename, select or merge for a site (for example a site's existing
  wide table), but anything that breaks the normal form is an explicit, named choice in the
  layout, never the default.
- Tests: from a test schema with four types and two relations, the derived tables, keys and
  joins are as above; adding an attribute or a relation in the schema changes the derived
  tables; a layout that would store one attribute in two tables without saying so is
  refused with the cause.

## Added 2026-11-15 23:10 (owner): the relationship rules come first, and they are already decided
- WANT.md 2a3a3b is the owner's decided grammar: `is a`, `has part`, and the verbs must have /
  usually has / can have / must not have, `one of`, then how many and not both. Today only
  six `parent` links exist in ontology/ont-001.json and the ISA-95 levels are a plain list.
  Build that grammar as data packs first (the dictionary as packs, read through
  ContextResolver; children add and never contradict; a contradicting pack is refused).
- The derived tables follow it: has part -> a relation (link) table or a key on the child;
  is a -> the child type shares the parent's attributes; how many (one) -> a column, (many)
  -> its own table; must not have -> a mapping that tries it is refused with the cause.
- Mapping into a site's own schema (part 2) also: read the site's tables, columns, types and
  keys from the database itself; propose a mapping (names and types matched) that a person
  reviews and approves, stored as settings; write the site's own keys, looked up by a
  natural key the mapping names (for example the equipment tag), never Kyubi's ids.

## Result
Rules part: pack-defined member counts and exclusions; inherited relationship assertions
are exposed through ContextResolver. Contradicting inherited counts/exclusions are refused
with source sentences; prohibited confirmed mappings are refused before projection.
Checks: core/context suites PASS; dictionary fixtures 19 PASS; formatting and touched-crate
Clippy with warnings denied PASS. No dependency or Rust pin changes.
Tutorial: initial dictionary fixture in docs/tutorials/024-context-as-tables.md exercised.
Remaining: generic shapes, derived tables, existing-table mapping, simulator tutorial,
shared sink failure/load/security cases and full-workspace gate. Not BUILT.
