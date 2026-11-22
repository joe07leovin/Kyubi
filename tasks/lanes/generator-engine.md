# Generator engine (GENERATE): the model into documents, diagrams and SCADA files, kept current
Status: IN PROGRESS, brief approved by the owner 2026-11-22 (reviewer for the owner 2026-11-22, tasks/known-holes.md item 22; owner 2026-11-21:
"one engine on the bus turning model + template packs into artifacts"; the document engine is the
READ side, this is the GENERATE side)

Branch: main-work/generator-engine, from origin/main. The engine core comes from R1
(tasks/lanes/refactor-r1.md "Engine core"): steps 1–4 below need no bus and start now; step 5
plugs the engine in once R1 lands. Never push to main.
Prompt: `Read rules.md and tasks/lanes/generator-engine.md on branch main-work/generator-engine, then build it.`

## Why
A site's model (machines, signals, relations, names, units, alarms) lives in Kyubi, sealed.
Everyone around the plant needs it in their own shape: a handbook and a tag list for people, a
data dictionary for the data team, diagrams for engineers, and tag and alarm imports for the
SCADA (Ignition, WinCC, FactoryTalk…). Written by hand, these drift from the plant within weeks.
Generated from the model, they stay current, and each version says what changed.

## What already exists (reused, not copied)
| Piece | Where | Used for |
|---|---|---|
| A small, safe template language (quoted values, checked identifiers, numbers, lists, conditions, output cap) | kyubi-role-deploy `render.rs` | the generator's templates: the same language, moved to a shared crate, not a second one |
| Template packs as folders of data (`pack.toml`: template → out file) | deploy/packs/kyubi-standard | the pack format: generator packs are the same shape |
| The model and names (machines, signals, relations, units, confirmed names, schemas) | kyubi-context, the read sides, the engine API | the input |
| Document engine (READ): DEXPI, P&ID text, manuals into naming evidence | kyubi-documents | the reverse of SCADA import feeds the same evidence path |
| Git sync of settings, sealed bundles, download from the screens | workspace, front door | getting artifacts out |

## Target
1. **One engine, packs as data.** The engine takes the model at a log position and one or more
   generator packs, and writes artifacts. A pack is a folder: `pack.toml` (name, version,
   licence, which model views it needs, files: template → out path), its templates, and, for a
   binary format, a declared *writer* (below). No vendor, file format or KPI name in the
   engine's code (architecture test, as for the adapters).
2. **Model views, not the log.** Templates see a small set of read-only views (a site, its
   machines with their kind, signals with name, unit, address, alarms, relations; schemas and
   their fields; documents' links), each versioned (`view.machines.v1`). A pack names the views
   and versions it reads; a view change that breaks a pack is refused at load, never rendered
   half.
3. **Kept current, versioned, sealed, diffable.** The engine renders when the model changes
   (on the bus: it subscribes to the model's record kinds; before the bus, on request), and
   seals a `GeneratedSet` record: pack name and version, model position, each file's path and
   digest. The files themselves are kept beside the log (bounded store, oldest versions pruned
   by a setting); a person sees what changed between two versions as a text diff (for text
   formats) or a list of changed entries.
4. **Out.** Download from the screen (one file or the set as a zip), and Git sync: the set is
   committed to the site's configured repository by the existing Git sync, one commit per
   `GeneratedSet`, message naming the model change.
5. **Diagrams** are text formats rendered from the model: the plant graph and flows as SVG
   (laid out by a small, deterministic layered layout in the engine, no browser), and as
   Mermaid/Graphviz text for people who keep their own; P&ID-style views as DEXPI XML (the same
   standard the READ side imports, so a round trip is testable).
6. **SCADA artifacts** are packs: tag exports (Ignition tag JSON, WinCC tag CSV/XML,
   FactoryTalk tag import CSV), alarm lists, faceplate/screen definitions from machine types.
   Each pack cites the vendor's own published import format (as the business profiles cite
   theirs) and ships a fixture checked by a test; the first one is Ignition's tag JSON.
7. **The reverse: SCADA project import becomes naming evidence**, through the document
   engine's evidence path (never a silent change to the model): an Ignition tag export read
   by the same pack's declared reader gives proposed names, units and addresses, with their
   source file and line, for a person to confirm.
8. **Limits are settings** (`generator.toml`): largest output per file and per set, files per
   set, versions kept, render time per set; a pack that exceeds them is refused with the reason.

## Steps (one commit each, each passes `python3 tools/affected.py`)
1. This brief (owner sees it first).
2. The template language moves from kyubi-role-deploy to a shared crate (`kyubi-templates`)
   with its tests, deploy plan unchanged (its golden output identical).
3. Model views v1 and the pack format (`pack.toml` with views and versions); the engine as a
   library: model at a position + pack → files and a `GeneratedSet` (new record kind, owner in
   kinds.toml, known-answer test). First packs: site handbook (Markdown), tag list (CSV), data
   dictionary per schema (Markdown).
4. Diagrams: plant graph and flows as SVG (deterministic layout, golden tests) and
   Mermaid; DEXPI export with a round-trip test through the document engine's DEXPI reader.
5. On the bus (after R1): subscribe to the model's kinds, render on change, budgets declared,
   class `deferrable` (the health guard may pause it).
6. Store, versions, diff, download, Git sync; Engine API answers and the screen
   (Model › Generated: sets, versions, what changed, download).
7. SCADA packs: Ignition tag JSON (export and import-as-evidence), then WinCC and FactoryTalk
   tag CSV, alarm list; each with its cited format and fixture.
8. Tutorial, Result, proof.

## Proof
- Golden: each shipped pack on the demo site model renders byte-identical output; the same
  model position always gives the same digests.
- Round trip: DEXPI export → document engine import gives the same machines and relations.
- Ignition: the exported tag JSON is accepted by Ignition's import (laptop, the owner's Mac mini,
  when available) and the shipped fixture matches the cited format; the import of an Ignition
  export yields evidence, never a model change.
- Change: a confirmed rename makes exactly one new `GeneratedSet`; its diff shows that tag only.
- Security: a template cannot run code, read files or reach the network (the language has no
  such construct); a hostile model value (quotes, `{{`, control characters, a path) cannot
  escape its quoting or the output folder (fuzzed with the CLR's hostile-bytes rounds).

## What breaks (rule 14; each a named test in Result)
| Case | Expected |
|---|---|
| A pack naming a view version Kyubi does not have | refused at load, with the version it needs |
| An output path leaving the set's folder (`../`, absolute, drive letter) | refused |
| An output larger than its limit, or too many files | refused, nothing written |
| A model that changes while rendering | the set is rendered at one model position, sealed with it |
| The same model position twice | the same set (same digests), not a second version |
| Git sync failing | the set is still sealed and kept; the sync retries and says why |
| A SCADA import file that is hostile or not the declared format | refused by the reader, nothing proposed (fuzzed) |

## Design (decisions, the safer option)
| # | Decision |
|---|---|
| 1 | One template language for deploy and generator packs (moved, not copied): one place to make it safe. |
| 2 | Text formats first; a binary format (a vendor project file) only through a pack's declared writer that runs as a sandboxed package (kyubi-sandbox), never in the engine. |
| 3 | Generated files are outputs, never inputs: nothing reads them back into the model except through the import-as-evidence path a person confirms. |
| 4 | SVG diagrams are laid out by the engine deterministically (same model, same picture), so they diff and seal; no browser, no outside layout service. |
| 5 | Packs are data with a licence and version, like deploy packs; vendor formats live only in packs. |
| 6 | The shared template language gains three output encodings, each a format rule, not a vendor: `csv` (RFC 4180, formulas made inert), `md` (one line, markup escaped), `xml` (escaped; a control character refused). JSON quoting stays the default. |
| 7 | A pack carries its own words (`[values]`, e.g. Ignition's OPC connection name) and tables from model values to the target's words (`[[map]]`, e.g. Kyubi encoding → Ignition data type, with a declared default or a refusal). |
| 8 | The model views are built by the caller from the log (step 6 wires it); the engine crate reads no log and no file but its packs. Views: site, machines (with their signals and a `flat` name for targets that cannot hold `/`), signals (with `range` when both ends are known), schemas. |
| 10 | Diagrams are laid out by the engine (the `diagram` view: a tree of the site's levels left to right, one row per machine, parents level with the middle of their children, relations as curves); the sizes are the pack's own `[grid]`, checked (cells larger than nodes). Mermaid was dropped for Graphviz DOT: its labels need an escaping the language does not have, DOT's quoted strings are the language's default quoting. |
| 11 | DEXPI: each machine as Equipment with one nozzle, each signal as a process instrumentation function located on its machine (Association), each relation as a piping connection between nozzles; machine kinds map to DEXPI classes in the pack (default plain Equipment). |
| 12 | SCADA import is declared in the pack that exports the format (`[import]`: children, name and folder keys, evidence fields, a map read backwards), read by one generic JSON tree reader. It gives evidence items (kind, subject, value, place) of the document engine's finding shape; the generator does not depend on the document engine (engines never depend on each other), the composition hands the evidence to its evidence path when it is wired (step 6). A target word two Kyubi values share (Int2: i16be and u8) gives no evidence: never a guess. |
| 13 | `kyubi generate` is an optional role (`generate`, in the everything and central profiles), like `deploy`: `generate set --pack <name or folder> --out <new folder>` writes a pack's files and `generated-set.json` (each file's SHA-256); `generate import --pack <name> <file>` prints an export's evidence and changes nothing. generate/ ships beside the program (release archive and Windows package copy it, as deploy/). Until the engine is on the bus (step 5) the set is read from the confirmed files (position 0) and not sealed; machine kinds, relations and schemas reach the views with the bus too (today: signals and machines from the confirmed mapping, encodings from the channels). |
| 14 | FUXA (reviewer 2026-11-22): the pack cites FUXA's own source (device.ts, project.service.ts), there is no separate published format. The import file is FUXA's device export shape; ids carry the site so two sites' imports never replace each other's devices. |
| 9 | Ignition first (owner via the reviewer): the tag export follows Inductive Automation's 8.1 documentation (cited in its pack); not yet imported into a running Ignition here (the owner's Mac mini, when available). A signal with no machine is not exported. |

## Not in this lane
Editing artifacts in Kyubi; live SCADA connections (those are adapters); drawing P&ID graphics
from scratch beyond DEXPI and the model's own diagrams; the formula engine's KPI outputs.

## Result
| Piece | Proof | Commit |
| --- | --- | --- |
| The template language moved to `kyubi-templates` (no Kyubi dependency, its own error type: libraries carry no anyhow); bounds (block depth, identifier length) are the caller's settings; deploy plan unchanged | templates 5 ok (hostile values stay quoted, identifiers, lists, conditions, broken templates, bounds); deploy role tests unchanged and passing; architecture 36 ok | step 2 |
| `kyubi-generator`: packs (views and versions, maps, values, files), output paths kept inside the set, `GeneratedSet` record (open kind, round trip); shared language gains `csv`/`md`/`xml`; first packs: tag list (CSV), site handbook and data dictionary (Markdown), Ignition tag export (JSON) | packs 5 ok (golden for each pack, same set twice, Ignition structure and types, hostile values inert in all four formats, refusals: unknown view version, paths leaving the set, duplicate outputs, unclosed block, map without a word, set and item limits); templates 6 ok; architecture and numeric-constant scan ok | step 3 |
| Diagrams: `relations` and `diagram` views (deterministic layout), plant graph as SVG and Graphviz DOT, DEXPI model export | packs 7 ok: golden for 6 packs, the DEXPI export read back by the document engine's own DEXPI reader gives the same machines (with classes), instruments on their machines and the connection; layout the same every time, nothing outside the picture, parents centred; hostile values stay text in SVG and XML; the SVG rendered and looked at | step 4 |
| Ignition import as evidence: the pack's `[import]`, a generic JSON tree reader, limits as settings (`import_depth`, `import_items`) | packs 9 ok: export → import round trip (tag, address, unit, range, encoding; no encoding where the type is ambiguous), broken and hostile exports refused (not JSON, nameless, '/' in a name, children not a list, too deep, too many), the shared hostile-bytes rounds never crash the reader | step 7 (Ignition) |
| `kyubi generate set` / `generate import` (role `generate`), generate/ shipped beside the program | kyubi-bin `generate` 1 ok (set written with its digests, existing folder and unknown pack refused, Ignition export read back as evidence); kyubi-bin all tests, architecture, clippy workspace ok | step 6 (part: command; store, diff, Git sync and screen still to do) |
| FUXA device import (pack `fuxa-devices`): one FUXA device per Kyubi source device (new `devices` view, v1), one tag per signal keyed by its id (`t_<site>_<key>`), OPC UA tag types mapped from the encoding, unit as the tag's description; the connection type is the pack's `device_type` value and the endpoint is filled in FUXA; views gain `key` (the lower-case `xid`) for ids built inside a template | packs 10 ok (golden, the import's shape as FUXA's importDevices reads it: an array of devices with id and name, tags keyed by id, types; hostile values stay JSON text); clippy ok. Not imported into a running FUXA here; no reader back yet (FUXA's tags are an object keyed by id, the generic reader walks lists). Merged origin/main: generate/ is a data folder (packaging/data-folders.toml, the one lookup); affected.py ok but the two known collector failures; tools/tests/test_data_folders.py fails on origin/main too (collector ontology.rs), untouched | step 7 (FUXA) |
