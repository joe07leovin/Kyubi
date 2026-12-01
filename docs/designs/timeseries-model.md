# The model in a time-series store (technical design, owner 2026-11-28)

Status: design for the builder (adapters lane, main-work/second-database). Nothing here is built.

## Why
Most plants keep their data in a time-series historian: readings and tag names, nothing else.
Hierarchy lives in tag naming or a hand-built asset tree; what feeds or drives what lives in
drawings. Kyubi already holds the model. This design delivers it, with its history, into the
store a plant already runs, so the store can answer questions by meaning and across a link.

## What exists (read before building)
- The central schema, `crates/kyubi-output-mapping/central.toml`: groups `tree` (site, area,
  machine), `reading`, `current`, `kind` (is a), `has_part`, `relationship` (feeds, drives, ...).
  An output maps the groups it can carry; the mapping is a signed contract
  (docs/designs/output-mapping.md).
- Edge schemas as data, `context/edge/*.toml` (`influx-series.toml` is the time-series one).
- The relational output: `asset`, `part`, `flow`, `drive`, `point` tables from the schema pack's
  shapes and link kinds; a point row carries `id`, `valid_from`, `version`.
- The definitions log (WANT 2a3a4): every change to the model is a signed record holding the
  previous hash, never deleted, only superseded. It is the master; Git is a two-way mirror.
- Stable ids: a point and a machine keep their id through a rename.

## Three kinds of series
All names below come from the edge schema; none is in Rust.

1. Readings. One entry per sealed reading: time, value, quality. Labels: the stable point id and
   machine id (always), then site, area, machine, kind, measure, sort, unit as known when written.
2. Links. One entry when a relationship starts to hold and one when it stops. Labels: link kind
   (the schema pack's word), from id, to id. Fields: holds (true or false) and the model version
   that said so. Time: when the signed change took effect. `has_part` and `kind` (is a) go here
   too: a machine getting a type is an entry.
3. Names. One entry when a thing's label, measure, unit or sort changes: the id, the field, the
   new value, the model version. So a store can show today's name for an old reading.

## How it is fed: from the definitions log, never from the current tables
The output reads the same sealed stream as every other output. A model change is a record in
the definitions log with a position; the time-series output turns each one into link and name
entries, in order, and remembers the position it reached (as the readings output does). So:
- nothing is rebuilt per reading; work is proportional to what changed;
- a restart resumes from the stored position: an entry is written once (the store's own
  upsert key is time + labels, so a resend overwrites itself);
- the history in the store is the log's history, not a guess.

## The birth
At first connection, and after each signed model edition, the output writes the whole current
set of links and names once, stamped with that edition (a snapshot), then only changes. A tool
that starts reading today sees the full plant without replaying years. Size is bounded by the
model, not by the readings: state the count for 20,000 points and 5,000 machines.

## What a rename does
- The id does not change. Readings before and after carry the same point id: one unbroken series.
- A name entry records the new label with its time and model version.
- Old readings keep the label they were written with. Nothing in the store is rewritten.
- A question "by today's names" reads the latest name entry per id, then the readings by id.
- The relational output: the `point` row gets a new `version` and `valid_from`; the previous
  version is kept in the definitions log (and in the versioned table where the layout keeps one).

## Questions that cross a link
"Flow of every pump that feeds tank X, last hour": read the links series for `feeds` into X
(holding now), then the readings of those machine ids. One query where the store can join, two
chained where it cannot; the generated dashboard does the chaining. "As wired last week": the
same, with the links read as of that date.

## What breaks, and the test for each
- Load: 20,000 points, readings and model changes together; rate, lag and the number of series.
- Cardinality: labels are bounded sets from the model; a free-text value is never a label.
- Late, out-of-order and resent readings: each stored once.
- A model change while the store is down: delivered in order afterwards, none lost or doubled.
- A link to a machine that was later removed: the link's end entry is written first.
- Hostile names: a label value with separators, quotes or control characters is escaped by the
  package, refused if over the edge schema's length.
- Proof: the two questions above, answered from the time-series store alone, before and after
  a made-up rewiring and a rename.

## Not in this slice
- Down-sampling and retention policies set from Kyubi (the store's own settings for now, stated).
- Alarms and commands into a SCADA (plant-walk-2026-11-27 (removed, in git history), G4).
