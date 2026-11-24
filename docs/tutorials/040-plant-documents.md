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
| any PDF above | annotations a person added (notes, comments, highlights, stamps) | the note's words, about the first tag they name (else its page), with page and position; searched with the page | low |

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

## Add a document (one upload flow)

Every place a document can be added uses the same button and the same endpoint,
`POST /v1/documents/upload` (`{ name, kind?, from?, content: base64 }`):

- Model › From drawings: **Add a document**.
- A machine's page (Model › Plant, pick a machine): the upload there remembers the machine.
- The Ask panel: **Add a document** under the question.
- Drop files anywhere on a screen; a status line links to From drawings.

Like a locked filing cabinet, Kyubi puts away the uploaded pages and their extracts before
returning a receipt. It stores uploaded bytes by their digest in the private encrypted store,
guessing the kind from the content and name (XML is DEXPI, a PDF whose
name says P&ID is a drawing, other PDFs are datasheets, text files are logbooks). The same bytes
are kept once: uploading them again verifies the stored copy and says "already kept". The
document's receipt and excerpts are sealed encrypted even when general telemetry encryption
is off. Operator-owned files in the watched folders above stay where they are. It proposes where the document
belongs: its kind, the machine or area it was added from, and any machine, area or site whose
name appears in the document's findings or file name. From drawings shows "Files to: …";
**Confirm** seals the decision and one link per proposed place (the folders are views over those
links); **Decline** files nothing.

Files the Ask panel attached before this store existed (`<state>/uploads/<sha256>` with names in
`<state>/uploads/index.jsonl`) are taken over on the next scan: a file is adopted only if its
SHA-256 matches its name, so the same digest addresses it in the store. A verified owned
plaintext duplicate is retired only after the encrypted content and sealed receipt exist.
An interrupted retirement is reconciled on the next scan. Damaged copies are retained and
reported for recovery; no watched original is removed.

An upload must fit `document_bytes` in `documents.toml` and the front door's
`limits.body_bytes`, including the base64 request overhead.
The owned store also has `store_versions` and `store_bytes` limits. They count encrypted
versions and unfinished files, including framing bytes; they do not silently delete old
evidence. A full store refuses a new version before a receipt is returned. An already-kept,
verified version can still be retried, even after a site lowers its storage policy.

## Try it

```sh
cargo test -p kyubi-documents
cargo test -p kyubi-role-screen documents_in_the_folder
cargo test -p kyubi-role-screen one_upload_flow
cargo test -p kyubi-role-screen --lib document_upload_refuses
cargo test -p kyubi-role-screen --lib encrypted_upload_and_sealed_excerpts
cargo test -p kyubi-role-screen --lib old_plain_document_records
cargo test -p kyubi-role-screen --lib two_same_name_receipts
```

The fixtures are in `testdata/documents` (all EXAMPLE): a DEXPI file of a small pumping area, a
two-page pump datasheet, a logbook and a P&ID text layer (`make_pdfs.py` rebuilds the PDFs).
The upload checks must pass: no keys or damaged keys refuse before content is kept; a real
fixture process is killed after a successful upload, reopened and killed again; every owned
persisted file is checked for the private fixture phrase. Encrypted content and excerpts
remain recoverable after restart, and earlier sealed records retain their original bytes.
The same-name check accepts two different versions of one filename, confirms both receipts,
kills the owned process, then checks both versions again after restart. Its explicit two-version
quota refuses the third before acknowledgement; retrying the first keeps its original ciphertext.

If upload reports unavailable keys, restore the site's keys before retrying. If storage or
sealing fails, success is not acknowledged; reconcile by the document digest before retrying.
The watched folders may contain historical copies with ambiguous ownership: review those
with the site owner rather than deleting them automatically.

## Settings

`config/documents.toml` (or `documents.toml` beside the site's configuration): largest document,
pages, characters per page, XML elements and depth, PDF inflate ratio and stream size, findings
per document, logbook lines, the tag pattern, documents kept by the read side, and the passage
index (model, dimensions, passage size, passages kept).
`store_versions` and `store_bytes` bound the owned encrypted store independently of the
read-side cache. Older site copies inherit those two values from the shipped settings.
Zero is invalid. Storage accounting covers logical file bytes, not filesystem allocation
overhead or the sealed evidence log. Retention of that log follows its own storage policy.
`scan_entries` counts every directory entry and failed open in a turn, including invalid
names. `scan_bytes` bounds aggregate document and metadata reads in that turn. An owned
cursor resumes after the refresh interval rather than repeatedly scanning the first names.
A document too large for a fresh turn is refused with its cause; its original remains.
Folders provide snapshots, not a complete history of edits between scans.
`name_bytes` bounds manual-upload and attachment display names; they are never used as
content-store paths. Watched basenames retain the filesystem's existing naming rules.
`work_items` bounds queued uploads and sealing requests. One CPU preparer hands off one
document and waits for durable publication; parsing/embedding holds no live read-side lock.
A full queue returns "try later" before acceptance. Canceling a caller does not cancel
admitted work; shutdown drains it before closing the log. `hint_bytes` bounds filing hints,
which are retained only for versions in the bounded read side. Accepted versions are never
automatically deleted from the encrypted store; its quota refuses further versions.
Sealed identities are tracked independently of the smaller display cache, under
`store_versions`, and rebuilt from the existing log. Eviction from that cache never causes
an old file to be sealed again. If an older corpus exceeds today's receipt allowance,
unknown versions are refused until the owner raises it; historical evidence stays readable.
Ask attachment `metadata_bytes` and `directory_entries` separately bound receipt reads,
writes and physical inventory work, including invalid filenames. Old settings inherit only
the new policy fields from shipped data; explicit zero and malformed values still refuse.

Search uses `query_bytes`, `query_results`, `query_vector_ops` and `query_jobs` from the
same file. These bound one query and concurrent work, not the size of the plant. A search
over its captured work budget refuses explicitly; it never samples the index and presents
a partial ranking as complete. A busy reader says to try later. Its slot remains owned until
the computation ends, including when its caller disconnects. Ranking keeps borrowed best
matches and copies only their output text; immutable snapshots let document publication
continue without holding the global metadata lock for the ranking scan.
The regression compares exact scores/order with the preceding full-sort behavior at several
index sizes, checks concurrent snapshots and reports elapsed time. The index byte value is
an owned-payload estimate, excluding allocator/tree overhead; it is not measured resident RAM.

## Not read (yet)

Scans without a text layer (no OCR), annotations written inline in a page rather than as their own objects, links, form fields and pop-ups (not a person's note), drawing lines and symbols on a P&ID (graphics), PDFs with
composite (CID) fonts, and DEXPI elements beyond equipment, instruments, nozzles, piping
connections and associations. These are listed in tasks/known-holes.md.
