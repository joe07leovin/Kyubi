# Lane: relationships

Branch `main-work/relationships` from `main-work/design-system-green`. Owner-approved
docs/designs/relationships.html: Model › a machine › Relationships.

## Engine (c3eb485d)

Look op `relationships {machine}` (crates/kyubi-role-screen/src/front_door_relationships.rs), from the
stored mapping's plant tree and the context engine's packs; a read, it changes nothing:
- is a: the machine's kind, then what the packs say it is a kind of ("tank › vessel");
- part of: its containers, nearest first; has part: what it holds, folded past the page (+N more);
- its kind's rules (must, usually, can, must not) from the dictionary pack, each with the machine's own
  bound signals that answer it (measure, and sort when the pack gives one);
- the model's entities as a SQL output lays them out (the schema pack's shape: columns, references).
- Fixed on the way: the plant tree put a row's kind only on the signal's node, never on the machine's,
  so every machine showed no kind.
Test: role-screen `a_confirmed_machine_shows_where_it_sits…` (a tank's temperature on a real
workspace: is a tank › vessel, part of its place, the "tank can have temperature" rule answered by the
confirmed tag, tables with references, an unknown machine not found).

## Screen

Model › Plant › a machine now has tabs (TabPanel): Signals N (the table as before) and
Relationships: "Around <machine>" (each neighbour a button that opens it; lines under, boxes over;
a missing must-have drawn tinted with "(not found)"), In words (the graph's text alternative), What a
<kind> should have (found ✓ with the signal, ! with Find it → Site › Tags searched for the machine,
○ optional, ✕ none, good), In the database. The disposable engine answers for its simulated press.
Pictures: docs/designs/relationships.built-{1280x720,1366x768}-{light,dark}.png; layout check clean.

## Not here, and why

- Feeds / fed by: no confirmed machine-to-machine flow exists in the model (no dictionary verb, no
  schema relation, no snapshot row); the lists are empty and hidden until the model holds flows.
- Change a relationship (sentence → Ask drafts → Decisions): needs an Ask relationship draft and a
  relationship proposal change in the engine; hidden until they exist.
- Per-kind SQL tables (pumps(id, line_id → lines.id)) and real FOREIGN KEY constraints: the SQL output
  writes per entity (assets, parts, points) with logical references; the panel names those.
- Now / Documents / History machine tabs: not built (hidden).
