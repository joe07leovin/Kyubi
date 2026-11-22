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
| Pictures made with Playwright against the same fake engine; Cypress gate step added | download.cypress.io is blocked here (proxy 403); the gate step runs on the laptop |

## Result
| Step | Commit | Proves (tests) |
|---|---|---|
| Brief | 8fb63f03 | — |
| 1-4 readers | 1fb0ff2a | DEXPI → machines/instruments/connections (high); datasheet rules → type/ranges/units/alarms with page and line; Ask keeps only on-page findings (recorded answers, no key); logbook events; P&ID labels with position; hostile XML/PDF (bomb, pages, size) refused; same bytes = one version |
| 0 foundation | 69da08fe | store: same bytes stored once, encrypted, a changed or moved file does not open; history of a name in order; folders as views over sealed links; rebuild from store = incremental; search finds a differently worded passage and names page 2; Ask answer quotes the page, a made-up quote refused |
| 5 engine + screen | see branch log | folder → kept encrypted → Look `documents` → search names the page → confirm via Context review/apply sealed → stale view refused → restart rebuilds read side and index from log and store; no data keys → refused with reason; Vitest (3) + contract; pictures 1280x720 / 1366x768 light and dark |

| Measured | Value |
|---|---|
| Passage index memory, 1,000 pages (2,000 passages, 256 dims) | 3.8 MB (3,813,780 bytes) |
| kyubi-documents tests | 14 pass, clippy -D warnings clean |
| kyubi-role-screen tests | 49 pass |
| web: tsc, eslint, stylelint, Vitest (model + api) | pass (40) |

### 0b one upload flow
| Part | What | Proof |
|---|---|---|
| Endpoint | `POST /v1/documents/upload` (Context apply group), body limit `limits.upload_bytes` (8 MiB) | front-door builds; contract samples `document_upload`/`document_uploaded` |
| Filing | writes into `documents/<kind>/<name>` (temp, fsync, rename), same bytes = `known`; proposes `kind:`, `from`, and machine/area/site names found in findings or name | `one_upload_flow_files_a_document_where_it_belongs_and_takes_over_ask_attachments`; filing unit tests (2) |
| Confirm | Context review/apply `documents.confirm.<version>` seals DocumentDecision + one DocumentLinked per proposed place | same test: link sealed after confirm |
| ask-setup takeover | scan adopts `<state>/uploads/<64-hex>` when SHA-256 = name, names from `index.jsonl`; same digest = same store version; damaged digest refused | same test |
| Web | one `Upload` part (From drawings, machine page, Ask panel) + `DropAnywhere` around every screen; "Files to: …" on From drawings | Vitest Upload (3) + all (189) pass; tsc, eslint clean |


| affected.py (base origin/main, 91 crates, head a403c989) | Outcome |
|---|---|
| fmt, clippy, architecture | ok |
| tests | only expected `run_kokonoe::...collector_delivery_follows_synced_appends...` (storage refusal) after rerun; kyubi-bin update_cli (6) and opcua expired-certificate failed with "No space left on device" in the run, pass on rerun after freeing disk (update_cli 5 of 6 reruns clean; untouched by this lane) |
| web | tsc, eslint, Vitest pass; Cypress gate cannot run here (binary not downloadable) — run it on the laptop |
