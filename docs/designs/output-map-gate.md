# Output map gate: rows 30 (technical design, 2026-11-29)

Status: design, to be built by Claude. Found on the plant: a database output stopped.

## What happened
1. An SQL output delivered for days with no signed map.
2. A set-up sign that only added another output signed a **first map for the database too**
   (`keep_contracts`), base `postgres-context@1` (since hole 42: `sql-context@2`, one field set for every SQL database).
3. Before each batch the gate asks the target to describe the map's fields. It asks for the
   map's **logical objects** (`area`, `machine`, `reading`), but a context-layout database
   writes **entity tables** (`assets_history`, `points_history`...). Nothing matches, every
   field "is gone", delivery pauses.
4. Even with the right names, a first map's tables do not exist until the writer creates
   them, and the gate pauses before the writer runs.

## Decisions
1. **The package translates, not the core.** Only the output package knows how a logical
   field (`area.name`) lands physically (which table, which column). `describe(objects)`
   answers in the map's own terms: for each logical field it reports the physical column's
   type when that column exists. The core gate keeps comparing logical fields only.
2. **A map is provisioned before it is checked.** When a map is cited for the first time (or
   a table is renamed), the package creates or adds what the map needs (`CREATE ... IF NOT
   EXISTS`, nullable new columns), then describes. "Gone" means something that existed and
   vanished, or a create the target refused.
3. **A set-up sign never signs another output's map.** An output the person did not add or
   edit in that draft keeps its signed map, or none, as it was. A first map for an existing
   output is proposed on the output's map page and signed there, by a person.
4. **An output package that delivers must describe its target.** A card check across all
   output packages fails the build when one cannot (the MQTT package cannot today: the
   live-values output waits on this).
5. **Consumers read the map, not a copy.** The FUXA pack takes its topic template and field
   names from the output's signed map, through the generator's `outputs` view (as Grafana
   does); a fixed topic format in a pack is refused by the pack check.

## Found while building (2026-11-29 04:00)
- Decision 3 is built (main-work/output-map-gate): a sign leaves a running, untouched output
  without a first map.
- Decisions 1 and 2 are bigger than a name lookup. The database map's fields are logical
  (`area.name`, `machine.name`, `reading.value`), but the context writer stores entity tables
  (`assets_*`, `parts_*`, `points_*`, `flows_*`): an area and a machine are rows of the asset
  tables at their level, a reading is a row of the readings table. There is no one-to-one
  field-to-column match to look up. So the check moves into the package: the writer already
  computes, from the signed lines, every table and column it will write (`Names::apply`,
  `layout.project`); the package checks those exist (creating the ones a first or renamed map
  needs), and answers the gate per logical field from that. The edge schema gains, per field,
  the entity and column it is written to, so the answer is data, not code. To build next, with
  the flow test below.

## Tests (flow tests with real parts, docs/designs/interop.md rule 4)
- An output delivering with no map; a set-up sign adds a second output: both keep delivering.
- The first output's map is signed on its page: its tables are created, delivery continues
  under it, rows land in the mapped columns.
- A mapped column dropped by hand: that output pauses with "gone"; the other keeps going.
- The MQTT output describes its topics; a screen generated from its map receives live values.
- Every output package passes the describe check (one test over all cards).
