# The drawing engine (technical design, owner 2026-11-28)

Status: design. Step 1 is being built on main-work/drawing-engine. Nothing here is proven yet.

## Why
An OT engineer reads a process diagram: a tank looks like a tank, pipes run straight with square
corners, each symbol has its tag under it. Kyubi could only show a drawing as a table. The one
place that arranged machines was 190 lines inside the SCADA generator
(`crates/kyubi-generator/src/process_areas.rs`), shaped for two packs and reachable by nothing
else. A second arrangement in the browser would have been a second answer to the same question.
The owner: "this is basically a drawing engine, it should be separate."

## What exists (read before building)
- `process_areas::layout`: per area, machines that a filed drawing placed are scaled from the
  drawing's own positions; with no drawing, every machine is put in one row in the order given
  and each tie is a straight line or a detour. It reads and writes the template context (JSON).
- `diagram.rs`: a tree diagram of the hierarchy (another view, not a process diagram).
- Symbols: the dictionary's representation pack (`context/dictionary/representations/<id>/pack.json`)
  holds cleared symbols with licence and digest, and each kind's parent; a kind without a symbol
  takes its nearest parent's (`crates/kyubi-generator/src/representation.rs`).
- Positions: any confirmed document that files a frame and positions (`drawing_points`).
- Link kinds are dictionary concepts with numbers; a tie's kind is a number, its key an alias.

## The engine
A crate of its own, `kyubi-drawing`. It depends on no feature crate, no generator, no screen, and
names no SCADA, no browser, no document kind and no standard (an architecture test says so).

```
 Scene (what to draw)                          Diagram (what was decided)
 ────────────────────                          ──────────────────────────
 things: id, name, symbol, group,      ──►     per group:
         place given by a source, if any         nodes: id, symbol, x, y, width, height
 ties:   from, to, link kind (number),           paths: from, to, link kind, corner points
         line style                              how it was arranged, what could not be placed
 settings: sizes and spacing (data)
```

- Scene and Diagram are plain data (serde). Lengths are whole numbers in the scene's own units.
- A thing's `symbol` is a name the caller resolved from the dictionary's pack; the engine never
  opens a pack. A thing with none is drawn with the pack's fallback symbol by the renderer.
- The same Scene and settings always give the same Diagram, and moving one thing moves only
  what depends on it.

## Arranging: a strategy, chosen by a setting
`trait Arrange { fn arrange(&self, group: &Group, settings: &Settings) -> Result<Arranged> }`
1. `given`: the source's own positions, scaled to the span. A thing the source did not place is
   listed as unplaced, never guessed into the source's picture.
2. `row`: today's behaviour (one row in the order given), kept so step 1 changes no output.
3. `layered`: for a source with ties and no positions. Columns along the ties (a thing sits one
   past the furthest thing leading to it), order in a column by where its leaders sit, loops
   broken by a bound, then pipes routed with square corners in the gaps between columns so no
   pipe crosses a symbol. This is the new work; it replaces `row` as the default when it is
   proven on the standard's public drawings and on made-up plants.
A site picks by name in the generate settings; a new strategy is a new implementation, with no
change to callers.

## Who draws it
```
                         ┌─► Kyubi preview (web): the engine API returns the Diagram, the page draws SVG
 model ─► Scene ─► ENGINE ─► Diagram ─┼─► SCADA packs (FUXA, Perspective): templates read the same Diagram
                         └─► export (SVG, PDF) later
```
A renderer decides nothing about place or route. So the preview a person approves in Kyubi and
the screen published to a SCADA are the same picture.

## Steps
1. The crate, with `given` and `row` moved out of the generator unchanged; the generator calls
   the engine; every pack writes byte-identical files (the existing pack tests are the proof).
2. The engine API look `drawing` for a document or an area, and the web preview on Model › From
   drawings: symbols from the pack, tags under them, the table below as the detail.
3. `layered` with square-corner routing, with tests for crossings, loops, 5,000 things and
   20,000 ties, hostile names and sizes.
4. The packs' default becomes `layered` where a source gives no positions.

## What breaks, and the test for each
- Same input, same picture; one thing moved, only its ties change.
- A loop, a thing tied to itself, a tie to something not in the scene.
- Load: 5,000 things and 20,000 ties; time and memory stated; limits are settings.
- Numbers that overflow, zero or negative sizes: refused with the reason, never wrapped.
- Two source frames in one group: refused, as today.
- The engine names no SCADA, document kind or standard (architecture test).

## Not in this design
- Editing a diagram by hand in Kyubi (dragging symbols). The record for a person's move exists
  in the declared items design; the screen does not.
- More symbols: a pack addition, not engine work.
- Live values on the preview (the published screen shows them).
