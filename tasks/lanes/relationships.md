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

## Relationship proposals (reviewer 2026-11-23: "unblock it yourself")

- Pack data, never a list in code: `[links.<id>]` in a schema pack names a relation shape (two
  endpoints of one kind) and its words both ways. common.toml declares `[shape.flow]` (from, to →
  asset) and `[links.feeds]` (forward "feeds", back "fed by"); a link to a shape without two such
  endpoints is refused at pack load.
- Change op on the context port: `ContextChange { resource: model, candidate: relationships@digest,
  relationship: propose_relationship {from, relation, to, why} | decide_relationship {proposal,
  approve} }`. Refused at review: a relation the packs do not declare, an unknown machine, the same
  machine twice, an empty or over-long why, one already waiting or confirmed, a full queue
  (`link_proposals` in screens.toml), a change on an older list (digest of the model, the waiting
  and the confirmed).
- A proposal waits as a decision (state `link-proposals.json`). Approving seals a person's Relation
  claim in the context hub (subject kind `link`, with who, why and who proposed) and rewrites
  `context-links.json` beside the stored mapping from the hub's confirmed links. The collector
  watches that file: a change reseals the context with a version of its own (`<mapping>+<links>`),
  and `snapshot_with_links` adds one row of the link's shape per confirmed link whose two machines
  are in the context, so a SQL output's derived `flow` table holds it.
- Ask drafts it: look op `link_draft {sentence}` reads "<machine> <words> <machine>" with the packs'
  words, either way round ("the tank is fed by the pump"); a draft is never applied by itself.
- Look op `link_proposals`; the Relationships view carries `links_out`/`links_in` (with the pack's
  words), `link_kinds` and what waits on the machine.
- Screens: Relationships › Change a relationship (the mockup's sentence + Propose; the sentence is
  the why; refusals in plain words; what waits listed); Decisions › Relationships (Approve / Turn
  down, counted in All and the rail); the graph and In words draw confirmed links with the pack's words.
- Tests: role-screen `a_proposed_relation_waits_for_a_person_and_once_approved_is_in_the_graph_and_the_context`
  (draft both ways, undeclared kind refused at draft and review, duplicate and stale refused, approve
  by another person, graph both ways, hub and links file, snapshot flow row); sql-sink
  `context_links` (flow table row with both endpoints, undeclared link left out); collector
  `context_uses_the_sealed_approval_time…` (a links change reloads and versions the context);
  collector `context_links` (file round trip, bounded); web Relationships and Decisions tests.

## Design standard 2026-11-23 (reviewer: apply to Relationships now)

- Flat canvas: no plates. The diagram leads ("Around <machine>"), with the one exception a person can
  act on above it (the first must-have no signal answers: "press-1 must have pressure, and no signal
  of it was found." · Find it), the only tinted notice. In words, What a <kind> should have and Change
  a relationship are sections on the canvas, apart by whitespace and one fine rule; rule rows are
  flat rows with a mark (✓ ! ○ ✕) and neutral text, no tinted rows; the missing must-have node is
  neutral with its dashed line and "(not found)". In the database (implementation detail) sits
  behind a labelled disclosure.
- Long text: the screen is at 0 (Panel titles, the machine list, "Around …", In words links and the
  rule lines are one line with an ellipsis and the whole text on hover).
- Receipts: a proposal's and a decision's receipt shows as soon as the engine answers; the views
  refresh after (a decision on the last waiting relationship keeps its receipt).
- Journey on a served build (fake front door, embedded web): proposed on the machine, waiting on
  Decisions › Relationships, approved there, drawn as "feeds"/"fed by". Pictures:
  docs/designs/relationships.built-*, docs/designs/v27/{relationships-proposed,decisions-relationships,
  relationships-confirmed}.built-*; layout check and long-text check clean.

## Not here, and why

- The Ask panel (Claude) does not draft relationships: the draft is the engine's own reading with the
  packs' words, so it works without a provider.
- Per-kind SQL tables (pumps(id, line_id → lines.id)) and real FOREIGN KEY constraints: the SQL output
  writes per entity (assets, parts, points, flow) with logical references; the panel names those.
- Now / Documents / History machine tabs: not built (hidden).

## Result (lane closed 2026-11-23: UI work moves to Codex)

Done and pushed on `main-work/relationships`:
- Model › a machine › Relationships, built from docs/designs/relationships.html and the 2026-11-23
  design standard: the diagram first with one actionable exception, In words, the kind's rules
  checked on the machine's own signals with Find it, Change a relationship, and In the database
  behind a disclosure.
- The relationship proposal end to end: relation kinds as pack data; propose → a decision on
  Decisions › Relationships → approved and sealed in the context hub with who and why → a confirmed
  link the collector seals into the context (a new context version) → a SQL output's `flow` table
  row. The engine reads a sentence ("Pump 1 feeds Tank 2", "Tank 2 is fed by Pump 1") with the
  packs' words.
- Fixed on the way: a machine's kind sat only on its signal's node; a decision's receipt was lost
  when the views reloaded; long names widened the page.

Questioned and changed: the mockup's "Propose" has no field for why; the sentence itself is kept as
the why (the person's own words).

Open for the next owner of this screen:
- Removing a confirmed relationship: engine done on main-work/relationship-remove (see below);
  the Relationships screen has no Remove control yet (Codex).
- The Claude Ask panel does not draft relationships; the engine's own reading does.
- Per-kind SQL tables and real FOREIGN KEY constraints are not built (the SQL output writes per
  entity with logical references).
- Machine tabs Now / Documents / History are not built.
- Proof (rule 16): affected run at 10a04693, base origin/main-work/test, 113 crates: fmt, clippy,
  architecture and web (design-system Cypress) ok; tests fail only on the known collector
  `collector_delivery_follows_synced_appends…`.

## Removing a confirmed relationship (engine, main-work/relationship-remove)

- Change op `remove_relationship {from, relation, to, why}`: refused unless that relation is
  confirmed (not found), or while a change to it already waits (conflict), or with an empty or
  over-long why. It waits on Decisions like a proposal (`LinkProposalView.remove = true`; Decisions
  names it "Remove: A feeds B" so it is never approved as an addition).
- Approved: sealed in the context hub as the approver's claim that the relation is removed, with why
  and who proposed it; the confirmed set and the sealed context drop it (the collector reseals with
  a new version), and it can be proposed again later.
- Hub subjects are now one per relation kind (`relation<TAB>from<TAB>to`, value `confirmed` or
  `removed`): two kinds between the same two machines never overwrite each other.
- For Codex: a Remove control on the Relationships screen sends `remove_relationship` with the
  person's why; the fake front door answers it.
- Test: role-screen `a_proposed_relation_waits_for_a_person_and_once_approved…` now also removes it
  (not-confirmed refused, waits, stands while waiting, approved, gone from graph, set and context,
  hub says removed, proposable again); web Decisions removal label.
- Fixed: the flow shape's endpoints were named `from` and `to`, SQL words: a SQL output creating the
  derived flow table would fail. Now `upstream` / `downstream`; a test refuses a SQL word as any
  shipped pack's column (sql-sink `no_shipped_schema_pack_names_a_column_with_a_sql_word`).
- Proof: affected run at a9801159 (base origin/main-work/test, 113 crates): fmt, clippy,
  architecture, web ok; tests fail only on the known collector test and on
  kyubi-source-process `a_package_that_stops_before_answering…` (passes alone: load). The rename
  commit re-ran kyubi-context, kyubi-sql-sink context_links and the role-screen relationship tests.

## The SQL names on Relationships (Codex: "Relationships Look lacks actual SQL table, foreign key, and view metadata")

Branch main-work/relationships-sql-names (from main-work/source-connect-engine).
- RelationshipsView.kinds: the machine kinds in the model (a SQL output on the model layout keeps a
  view per kind).
- RelationshipsView.outputs: each configured output that writes the model to SQL (a sink with a
  `layout` setting): its id, base table, layout; for one on the shipped model layout (`context`), the
  exact point register name and the exact view per kind (`plant_kind_centrifugal_pump`), read from
  that layout's data file, never from the output's code (the architecture keeps the core off the
  output packages). Another layout's names are its own: none are claimed.
- Not given: the current tables' exact names. They carry the entity's shape code, which only the
  output computes; the screen says "current tables, named by shape". The tables, their columns and
  their references (the foreign keys) are RelationshipsView.tables, as before.
- Test: role-screen `an_output_on_the_model_layout_names_its_register_and_a_view_per_kind`.
- Proof: affected run at 27bb265e (base origin/main-work/test, 113 crates): fmt, clippy,
  architecture, web ok; tests fail only on the collector NTFS test (fixed on
  main-work/collector-test-fs).
