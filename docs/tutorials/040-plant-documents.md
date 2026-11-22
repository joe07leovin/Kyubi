# Plant documents as evidence: DEXPI, datasheets, logbooks and P&IDs

Kyubi reads the documents a site is described by and turns what they say into evidence for
naming and the plant model, each finding with the page it is on. Nothing in the model changes
until a person confirms a document's findings on Model › From drawings; the decision goes
through the same review and apply as every other context change and is sealed.

## What is read

| Folder (beside the configuration) | Kind | What becomes evidence | Sure |
|---|---|---|---|
| `documents/dexpi` | DEXPI (Proteus) XML | machines with their class, instruments, connections (pipes through nozzles), instruments on machines | high |
| `documents/datasheets` | PDF with a text layer | machine type, ranges with units, alarm limits, each with page and line; optionally by Ask, kept only where the quote is on the cited page | medium |
| `documents/logbooks` | text | dated lines naming a tag, as events with their line | medium (dated), low |
| `documents/pids` | PDF with a text layer | tag labels matching the site's tag pattern, with page and position | low |

Every document is kept once per version (the SHA-256 of its bytes): the same file under another
name is the same version, a changed file is a new version of its name, and both versions stay.
The bytes are kept encrypted with the site's data keys (the same keys as encrypted logs); a site
without data keys reads no documents and says so on the screen. Documents are linked to
machines and sites by sealed records; "folders" on the screen are views over those links.

## Search

Every page is split into passages and indexed on this computer. Model › From drawings has
"Find in documents": each passage found names its document and page. Ask answers questions
from the passages the search finds and always quotes the page; an answer whose quote is not in
the passage is refused.

The shipped embedding is `hashed-ngram`, a deterministic CPU embedding: it finds a passage
worded differently when the words share stems or spelling (pressures and pressure, alarms and
alarm), not one that shares no words. A learned local model is a pack for later, behind the same
interface (`embedding` in `config/documents.toml`).

## Try it

```sh
cargo test -p kyubi-documents
cargo test -p kyubi-role-screen documents_in_the_folder
```

The fixtures are in `testdata/documents` (all EXAMPLE): a DEXPI file of a small pumping area, a
two-page pump datasheet, a logbook and a P&ID text layer (`make_pdfs.py` rebuilds the PDFs).

## Settings

`config/documents.toml` (or `documents.toml` beside the site's configuration): largest document,
pages, characters per page, XML elements and depth, PDF inflate ratio and stream size, findings
per document, logbook lines, the tag pattern, documents kept by the read side, and the passage
index (model, dimensions, passage size, passages kept).

## Not read (yet)

Scans without a text layer (no OCR), drawing lines and symbols on a P&ID (graphics), PDFs with
composite (CID) fonts, and DEXPI elements beyond equipment, instruments, nozzles, piping
connections and associations. These are listed in tasks/known-holes.md.
