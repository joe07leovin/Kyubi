# Document engine (READ): plant documents into naming and model evidence
Status: BRIEF (owner 2026-11-21, via reviewer: "context is the core scope")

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
## Result
