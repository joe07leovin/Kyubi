# Document engine (READ): plant documents into naming and model evidence
Status: BUILT, awaiting review (owner 2026-11-21, via reviewer: "context is the core scope")

Branch: main-work/document-engine, from main. Never push to main.

## Why
tasks/known-holes.md "Document engine, READ": DEXPI, P&IDs, manuals, datasheets, notes and
logbooks hold what a site's model is made of. Today they are read by people only.

## Covers / does not cover
Covers, in this order: (1) DEXPI XML → equipment, instruments and connections as model
proposals (structured, strongest); (2) manuals and datasheets (PDF text layer) → machine type,
ranges, units, alarms, each with its page, extracted by rules and by Ask through kyubi-ask (the
answer checked, a proposal only); (3) notes and logbooks → events per machine; (4) P&ID PDFs →
tag labels as proposals from the text layer (CPU only, a person confirms). Every finding is
evidence with its document, version and page; documents are sealed and versioned; the screen
Model › From drawings (docs/designs/v27/drawings.html); confirming goes through the Context
port's review and apply.
Not here: drawing lines and symbols on a P&ID (graphics, not text), scans without a text layer
(OCR), changing the model's confirmed set (the model's own approval does that from confirmed
evidence), the generate side.

## Build on
The open-records kinds as the maths engine owns them (kyubi-profiler/src/maths.rs: named kinds,
`owners()`), the Context port's review/apply (ContextResource::Model, prepared candidate), the
engine API Look, kyubi-ask (`ask`, `Drafter`, recorded answers in tests), quick-xml and flate2
already in Cargo.lock, the screens' tokens and components.

## Build (each step pushed)
0. Foundation (owner 2026-11-22, built first; steps 1-4 sit on it). Document store:
   content-addressed (the same bytes stored once), versioned (a name's versions in order), every
   version a sealed DocumentKept (metadata + SHA-256), the bytes encrypted at rest with the
   site's data keys (kyubi-security KeyRing, the same cipher as encrypted logs), linked to
   machines and sites by sealed DocumentLinked records; folders are views over those links, not
   paths. Vector index: a read side rebuilt from the store, one entry per passage of a page,
   embedded on the CPU on site behind an `Embedder` interface; the embedding model is a setting
   (a pack). Semantic search is a Look; Ask retrieves passages through it and quotes the source
   page. Proof: dedupe, version history, rebuild equals incremental, a paraphrased passage
   found, memory per 1,000 pages measured.
0b. One upload flow (owner 2026-11-22, with step 1): every upload (Ask, Model › From drawings,
   a machine's page, drag-and-drop anywhere) goes through one endpoint into the document store.
   The engine proposes where it belongs (a folder is a model view: site, area, machine, document
   kind) and which machines and relations it describes, from its content, names and tags, as
   evidence to the context engine; a person confirms the filing in one click through the
   existing review/decision path. The ask-setup lane's attached files (content-addressed in the
   state folder) are taken over by the store with the same digest addressing.
1. crate kyubi-documents: document identity and versions (SHA-256), sealed kinds
   (DocumentKept, DocumentEvidence, DocumentDecision), DEXPI reader → proposals (machine with
   class, instrument on machine, connection from → to), with the XML element as its place.
2. PDF text layer (pages, text operators over Flate streams, simple fonts) and datasheet rules
   (ranges with units, alarm limits, machine type words); Ask extraction through kyubi-ask with a
   checker that keeps only values found on the cited page.
3. Logbooks: dated lines naming a known machine → events with line numbers.
4. P&ID text layer → tag labels matching the site's naming pattern (setting), each a proposal
   with page and position; unknown tags flagged new.
5. Engine shape: a read side rebuilt from its log (checkpoint = log position), a declared
   budget, Look `documents`; documents folder beside the configuration; Context review/apply
   seals a decision; screen From drawings; tutorial.
6. Annotations (reviewer 2026-11-22: "manuals, notes, P&IDs, annotations"): the notes, comments
   and highlights a person added to any PDF → findings with page and position, about the first
   tag they name; searched with the page.

## What breaks (rules 14)
Hostile documents: oversized, deep XML, broken PDF streams, compressed bombs (bounded inflate),
text that is not UTF-8: refused with a reason, never a crash. A value Ask returns that is not on
the cited page is dropped. Re-adding the same document is one version, not two.

## Settings, not code
Bytes, pages, nodes, inflate ratio, proposals per document, tag pattern: config/documents.toml.

## Don't
Touch kyubi-core or the contract crates. A second evidence or approval path. Silent model
changes.

## Check
`python3 tools/affected.py`; fixture documents in testdata/documents; Vitest; Cypress gate step.

## Decisions taken as the safer option
| Decision | Why it is the safer option |
|---|---|
| Embedding: deterministic `hashed-ngram` (word stems + character trigrams, 256 dims) behind an `Embedder` interface, named as a pack in documents.toml | No local embedding model or crate could be fetched and checked here; nothing leaves the site, results are reproducible; a learned model is the follow-up (known-holes) |
| Document bytes only encrypted (kyubi-security KeyRing, the encrypted logs' cipher); a site without data keys reads no documents and says so | Never a plaintext copy of plant documents on disk |
| PDF text read by a small bounded reader over flate2 (already in Cargo.lock); no new PDF or OCR dependency | No new licence/advisory surface; scans (no text layer), CID fonts and P&ID graphics are known holes |
| One XML reader: kyubi-names' bounded `xml::document` | No second XML path |
| Ask findings kept only where the quote is on the cited page and every number is in the quote; Ask answers kept only when they quote a retrieved passage | A model cannot add a value a page does not say |
| Decisions go through Context review/apply (prepared Model candidate `documents.confirm/decline.<version>`, stale view refused) and are sealed; the model's confirmed set is not touched | No second approval path, no silent model change |
| Own documents log (`state/documents-log`, made only when the first document is kept) and own record kinds; no kyubi-core or contract change | Engine-bus shape without touching shared contracts |
| Steps 1-4 in one commit | The four readers share one entry point (`read`) and one record kind |
| Tutorial 040, not 039 | 039 is used by the learning branch; avoids a clash on merge |
| Upload kind guessed only from content and name (XML, PDF + P&ID in name, UTF-8 text); unknown kinds (images, Office files) refused | Nothing kept that no reader can read; no new parser dependency |
| The place an upload came from (`from`) kept in memory only, as a hint; proposals also come from findings and the name | No new sealed kind; a restart loses only the hint, never the filing |
| Proposed links sealed only on a person's confirm (DocumentLinked `to` widened to `<level or kind>:<label>`, bounded) | No silent filing; links still validated |
| ask-setup attachments adopted only when SHA-256 equals the file name | A damaged or renamed file is refused, not filed |
| Annotations: only annotation objects with a person's words (markup subtypes), low sure, within the page's character budget; inline ones are a known hole | No new parser path; a note never outweighs the document |
| Pictures made with Playwright against the same fake engine; Cypress gate step added | download.cypress.io is blocked here (proxy 403); the gate step runs on the laptop |

## Result
| Step | Commit | Proves |
|---|---|---|
| Brief | 8fb63f03, ada5c1cb | — |
| 0 store + index | 69da08fe | same bytes once, encrypted, history in order, folders = sealed links, rebuild = incremental, paraphrase found on page 2, Ask quotes the page; 1,000 pages = 3.8 MB index |
| 1-4 DEXPI, manuals/datasheets, notes/logbooks, P&IDs | 1fb0ff2a | machines/instruments/connections; type/ranges/alarms with page+line; Ask kept only on-page; dated events; tag labels with position; hostile XML/PDF refused |
| 5 engine + screen | 479be958 | Look `documents` + search; confirm/decline via Context review/apply sealed; stale refused; restart rebuilds; no keys → refused with reason |
| 0b one upload flow | a403c989 | one endpoint (8 MiB `upload_bytes`) from From drawings, machine page, Ask, drop anywhere; filed by kind; proposes kind/place/named machines; confirm seals links; ask-setup `<state>/uploads/<sha256>` adopted when digest = name |
| 6 annotations | 94ee720c | Text/FreeText/markup notes (Latin-1 and UTF-16) → findings with page, position, tag; links/pop-ups/widgets ignored; page budget bounds them; searchable |
| Tests | — | kyubi-documents 17, kyubi-role-screen 50, Vitest 194, clippy -D warnings clean |
| affected.py | 9a350a72 | fmt/clippy/architecture ok; only expected `run_kokonoe` refusal (+ disk-full failures, pass on rerun); Cypress gate runs on the laptop |
| affected.py | 94ee720c | 91 crates: fmt, clippy, architecture ok; tests: only the expected `run_kokonoe` refusal (`UnsafeStorage`, "ntfs" on Linux); web: typecheck, lint, build, Vitest 194 ok; Cypress binary download refused here (proxy 403), gate runs on the laptop |
