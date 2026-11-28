# Declared items: the model is built from knowledge, tags attach to it

Status: built on main-work/declared-items. "Built and proven" and "not built" are listed at the end.

## Why
A machine existed in Kyubi only because a tag was mapped to it: the plant tree was computed from
the mapping rows. A drawing with 42 items could attach to the 6 machines the tags happened to
describe, and the other 36 could not exist. The owner's rule: the model is built from what is
known (drawings, PLC files, documents) and live tags attach to it. A machine with no tag is
known and not measured; it is not missing.

## What exists (read before building)
- A document is kept as sealed records in the documents log (`DocumentKept`, `DocumentEvidence`),
  a person's decision on it is `DocumentDecision`, and each place it is filed is a
  `DocumentLinked`. An item matched to a machine of the plant is the link `item-machine:[item, owner]`.
- The plant tree, `kyubi_base::model_show::Model`: one node per level of a mapping row's path.
  A node's identity is its path (level and segment pairs from the top); the screens' node id is
  a hash of that path, and a confirmed relationship is kept by the two paths.
- The dictionary answers "which concept does this publication's word name" with a number
  (`Dictionary::concept_named_by`); no label takes part.
- The schema pack declares the levels, which one is the machine (the owner level) and how a
  segment is written.

## The record
Two sealed records, added to the documents log's own kinds (kind version 6):

- `ItemDeclared`: a stable id; the item's name as the source wrote it; the reader whose words
  they are and the source's own word for its type; the dictionary concept number when that word
  resolved when it was declared (none otherwise, never guessed); its place in the plant tree as
  level and segment pairs; the document version and the source item id that declared it; who
  confirmed and when.
- `DeclarationClosed`: the id, the document version it was open under, who and when.

Neither is ever edited. A later `ItemDeclared` with the same id supersedes the earlier one (a new
version of the document, a move); a `DeclarationClosed` ends it. The id is derived from the
document's name and the source item id, so it is the same through every version of a document.
The record names no document kind and no standard: any reader that gives its items an id and a
name declares the same way.

### Where it lives, and why
The documents log, not the definitions log and not the context hub.
- One writer, one order. The decision, the item links and the declarations of one confirmation
  are sealed through the same queue into the same log, and a withdrawal closes them there. There
  is no second log to fall out of step with, and a restart needs no repair across logs.
- It is the log that already carries the signed statement "this item is that machine"
  (`item-machine`). "This item is a machine nothing measures yet" is the same statement's other half.
- The definitions log takes only kinds with a code in the core table (`config/kinds.toml`). A
  code is part of the hash encoding and shared by every lane; adding one is the owner's or the
  reviewer's call, not a builder's. Because the record is source-neutral, moving it later is a
  replay of these records into that log.
- The context hub keeps one latest claim per subject and source. Two documents declaring one
  machine, or a declaration's own fields, do not fit it.

## What is declared, and when
After a decision is sealed, the declarations are brought in line with the confirmed documents
(one function, the same after a confirmation, a withdrawal and a restart):
- wanted: every item of every confirmed version that has an id used once in its document and
  that no sealed `item-machine` link gives to a machine of the plant; when several confirmed
  versions of one document hold the item, the newest;
- an open declaration that is not wanted any more is closed; a wanted one that is not open, or
  is open under another version, is declared.
A link gives an item to a machine only while that machine is there without the item: tags are
mapped to it, or another item's open declaration is at that place. So an item later matched, by
its name, to the machine its own declaration made stays declared; and a second document's item
matched to a machine the first document declared is one machine, and becomes declared in its own
right if the first document is withdrawn. Nothing is left pointing at a machine that is gone.
Name matching itself is unchanged (the same name, any letter case, one item and one machine): an
item it does not match is declared instead of dropped.

## The place
No reader gives a place yet, so every item takes the default one: under the site, in a group
named after its document, until a person moves it. The group's name is a setting
(`config/documents.toml`, `[declared]`, `group = "{document}"`); the rest is read from the schema
pack, with no level named in code (`Engine::declared_place`):
- a level the site was set up with keeps that value;
- a level with none, from the top down to the level the pack's card names as the site's, takes
  what every mapped machine of the plant shares;
- any other level that must be filled takes the group's name; one that may be empty stays empty;
- the machine level (the pack's owner level) takes the item's name.
The pack writes each segment as it does for a mapping row, so a row with the same names lands on
the same path. An item the schema cannot place (no owner level, a name its segment rule refuses)
is not declared; it is counted and said once. The place is sealed in the record: a later change
of schema or settings moves nothing. A person moving an item is a later `ItemDeclared` with the
same id (the record and the read side take it; no screen does it yet).

## The merged tree
`Model::build` from the mapping rows, then `Model::declare` with what the sources name: the open
declarations, and the mapped machines that items of confirmed documents were matched to (a
machine a drawing's item is linked to is named by that drawing as much as a declared one). A node
is in one or both. Each machine carries its presence as data, three codes: measured (named by a
source and mapped), declared only, and measured but named by no source. The screens' words for
the codes are labels in the strings file. The prepared tree is rebuilt when what the documents
say changes (a count the read side keeps), and its view digest covers it: a change reviewed on
one set of machines is refused on another.

## Attach later
The machine's identity is its path. A mapping row whose place and machine are the declared ones
lands on the same node: the id, the confirmed relationships and the position do not change, and
its presence turns from declared only to measured. A row that spells the machine differently or
puts it elsewhere makes a second machine: that is name matching, which this slice does not do.

## Withdrawing a source
Declining a version that was confirmed closes its declarations with the time and the person.
The log keeps both records; the read side keeps the latest closed ones up to a stated count.
A relationship confirmed to a machine that is then closed stays sealed and is not shown, as for
a machine whose tags are removed today.

## Downstream
- Relationships: a confirmed document's tie between two declared items, or a declared and a
  matched one, is proposed and confirmed like any other.
- Positions: any confirmed document that files a frame and positions gives them, for matched and
  declared items alike. The code that took them from one document kind by name is gone.
- The generator's view: declared machines are in `machines` with no signals, with their kind,
  and can be an end of a relation; every shipped pack still writes its set with them there.
- The output mapping's `tree` group: not built here. The sealed context that outputs read is
  still made from confirmed mapping rows only, so a declared-only machine, and a relationship
  to one, is left out of it until a tag is mapped (the relationship comes back with the machine).

## What breaks, and the test for each
- Load: 5,000 declared items and 20,000 tags; the time and memory are in the test's output, the
  limit (`[declared] items`) is a setting, and beyond it items are refused and counted.
- Duplicate item ids in one document: none of them is declared (which one is meant is unknown).
- An item tied to itself: no relationship is proposed.
- Control characters and very long names: the item is refused, never cut and never a crash.
- A document withdrawn while a relationship to its item is being confirmed: the confirmation is
  refused as a conflict; nothing is sealed for a machine that is gone.
- Two items under one name: one machine, and a tie between them proposes nothing.
- A restart: the declarations are the same from the log alone.
- The model code names no document kind: an architecture-style test reads the sources.

## Not in this slice
- The output mapping's `tree` group and the sealed context (above).
- Joining a declared machine and a mapped one that are spelled or placed differently (name
  matching; the reviewer's separate work). Until then a tag attaches only at the declared place.
- A screen to move a declared machine or to see the closed ones; `kyubi model show` (it reads
  the mapping only).
- A source that gives its own place for an item (no reader does; the record carries the place).
- Bringing declarations in line at start-up. It runs after each decision on a document; if the
  process dies between a decision and its declarations, the next decision completes them.
- Declarations from sources other than documents (a PLC program's instances have no source
  identifier yet, so they are evidence, not items).
