# Embeddings and the vector output

Status: design, 2026-12-01. Owner decision 2026-12-01: an embedding engine and a vector-database
output are in M1. Tech design only; no code here. Language: Rust. Measured on main 95775324c and
`main-work/hole-60-rest` 3e93ae2b5.

## Why

Plant knowledge sits in alarm texts, work orders, operator notes, document pages and decisions.
Today it is found by its words only. An embedding turns a text into a list of numbers so that
texts with the same meaning sit close together, even when worded differently ("pump tripped on
high current" and "motor overload stop"). Two uses: search inside Kyubi ("find similar"), and a
vector output so the site's own AI tools can search it too.

## What exists (reuse first, rule 11)

| Piece | Where | What it does today | What happens to it |
|---|---|---|---|
| `Embedder` trait (text in, unit vector of `dims` out, deterministic per version) | `crates/kyubi-documents/src/index.rs:13` | embeds document passages | moves to one shared contract crate; documents keeps using it |
| `hashed-ngram` model | same file `:33` | hashed word stems and trigrams; finds shared words, not shared meaning | stays as the built-in test and fallback model |
| Passage index, cosine search, `not_kept` count | same file `:222`, used by `kyubi-role-screen/src/front_door_documents.rs` | in memory, inside the front door, never sealed | becomes a reader of sealed embeddings; it stops embedding itself |
| Engine bus (`Engine`: subscribe, step, seal own kinds, `limits`, `behind`, `Class`) | `crates/kyubi-engine/src/lib.rs` | runs rules and learning | the embedding engine is one more engine on it |
| Named kinds (code 255 + name + version) | `config/kinds.toml` `[frame]`, `docs/designs/core-split.md` | learning and documents seal open records | the new records are named kinds |
| CLR writer, row profiles, `[native.<target>]` | `kyubi_clr` on hole-60-rest, `context/formats/` | readings, context sets and gaps to every output | the vector output is a profile over it |

## 1. The embedding engine

```
 sealed log ──► embedding engine (on the bus, pausable class)
   alarm text        │ text of record (owner's reader) ─► normalise ─► text hash
   work order        │ hash seen with this model? ── yes ─► seal EmbeddingRef (no vector)
   operator note     │                                no ─► model (CPU) ─► seal Embedding
   document page     ▼
   decision      own log ──► find similar (Look) · CLR vector profile ─► vector database
```

**What it embeds: pack data, no closed list.** An embedding pack (`context/embedding/*.toml`)
names record kinds by their kinds-table or named-kind name and, per kind, which text parts to
take (`[[source]] kind = "...", parts = [...], role = "passage"`). The starter pack lists alarm
texts, work orders, operator notes, document pages and decisions; a site adds or removes kinds
in data. An empty pack set embeds nothing and works. Numbers are never embedded: a pack naming
a kind no text reader serves is refused at load, with the kind named.

**How it reads text it does not own (rules 8, 10).** The engine knows no record kind. Each
owning crate offers one small `TextOf` reader for its kinds (record in, named text parts out),
registered at the `kyubi-bin` composition root, as engines are. The engine asks the registry;
a kind with no reader is a load-time refusal, never a guess.

**When: only what changes.** The engine subscribes to the pack's kinds and steps from its own
position. Per step it reads only records sealed since then; work is proportional to new
records of listed kinds, and inference runs only for text it has not seen. Alarm texts repeat
thousands of times: the text hash (SHA-256 of the normalised text plus the model digest) is
looked up in a bounded map; a known text seals a small `EmbeddingRef` pointing at the first
`Embedding`, with no inference. A full restart rebuilds that map from its own log (checkpoint
plus replay), not by re-embedding.

**What it seals.** Two named kinds owned by the new contract crate, in the engine's own log:

| Kind | Body (ADR 0002 primitives) |
|---|---|
| `Embedding` v1 | source (`RecordRef`), part name (text), text hash (`Hash32`), model id (text), model version (`u64`), model digest (`Hash32`), tokens kept (`u32`), tokens in text (`u32`), role (`u8`: passage 1, query 2), vector (bytes: `u32` dims, then each value as its IEEE 754 single bits, `u32` big-endian) |
| `EmbeddingRef` v1 | source (`RecordRef`), part name (text), text hash (`Hash32`), first `Embedding` (`RecordRef`) |

Check at seal: dims equal the model's, no NaN or infinity, unit length within 1e-4, tokens kept
no more than tokens in text. A text longer than the model's window is embedded on its first
window and the record says how much was kept: a counted cut, never silent. Writing the f32 rule
as a primitive and the two layouts is ADR 0002 amendment 18 (or the next free number when it
lands; 17 is `FormatProfile` on hole-60-rest), with known-answer fixtures from `tools/kat/kat.py`
(one `Embedding` of 4 dims, one `EmbeddingRef`, one with a cut), checked by the Rust tests and by
the architecture test that every kind has a fixture.

**Rules never run AI (Never break).** Rules may not subscribe to `Embedding` or `EmbeddingRef`:
the rules engine's subscription guard refuses them, with a test.

## 2. The model

**Local, CPU only, no network.** Inference with `candle-core`, `candle-nn` and
`candle-transformers` (MIT OR Apache-2.0, 0.11.1 checked on crates.io 2026-12-01) and
`tokenizers` (Apache-2.0, stable 0.23.2). Default features off: no `hf-hub`, no download
code. Proof: `cargo deny check` on the branch, plus an architecture test that the engine crate's
dependency closure holds no HTTP, TLS or socket crate. Every package the build adds is named in
the result with its licence.

**Proposed first model: `intfloat/multilingual-e5-small`.** MIT (model card tag, checked
2026-12-01), BERT architecture (`BertModel`, 12 layers, 384 dims, 512 tokens, 250,037-word
vocabulary), 93 languages, `model.safetensors` 470,641,600 bytes plus `tokenizer.json`. Chosen
because a plant's notes are in its own language (language packs). Smaller English-only option
as a second package: `BAAI/bge-small-en-v1.5` (MIT, 33.4M parameters, 384 dims, 512 tokens).
Each is data, not code: a third model is a third package.

**Weights as a signed, version-pinned package.** `packages/embedding-models/<name>/` holds a
manifest only: id, version, licence and the page it comes from, the source repository and exact
revision, the SHA-256 of each file, dims, window, pooling (mean), normalise, prefixes
(`query: `, `passage: ` for e5), memory and CPU budgets, threads, and known-answer vectors. The
installer brings the files (from the pinned revision, or carried in for an offline site) and
checks every digest; the runtime only loads, never fetches. Loading goes through the package
loader with signature and binding policy (hole 72); a file whose digest differs refuses the
model, the engine stays `Degraded` with the reason, and nothing is embedded with a wrong model.

**Deterministic output.** Same text, same model digest, same build, same machine: the same
bytes, every time (test runs it 1,000 times with 1 and with N threads; thread count is a
setting, matrix sums split the same way for every count). Across Windows, Linux and macOS the
CPU's vector instructions differ, so bit equality is not promised: the known-answer test checks
cosine at least 0.9999 against the package's reference vectors on all three. The sealed vector
is the truth: copies, standbys and Nexo copy sealed records and never re-embed them.

**Model change = new version, with a re-embedding plan.** A new model or version is a new
package beside the old. Activating it starts a background pass that embeds every source the old
model covered (pausable class, same budgets, progress as "re-embedded N of M"). Search and
outputs keep using the old version until the pass completes, then switch in one step; vectors of
two models are never compared or mixed in one table (dims may differ). The old records stay
sealed; the output writes the new version to its own table or collection (section 3).

**Resource bounds (data, in the package manifest and `config/embedding.toml`).** Declared
through `Limits`: resident memory (weights plus a batch; e5-small about 0.6 GB), CPU in ms per
second (default a quarter of one core), threads, batch size, longest text, entries in the
text-hash map, vectors held for search. Class: paused, catches up from the log.

**Overload: counted backlog, never a silent drop.** The log is the queue: when the engine falls
behind, nothing is lost; `behind()` reports the records still to embed, and the governor slows
or pauses it before the collector and rules feel it. The screen shows "N waiting to be made
searchable". When the text-hash map or the search set is full, the oldest entries leave memory
with a count ("not in search: N"); their records stay sealed and still go to outputs.

## 3. The vector output through the CLR

**Profile (data): `context/formats/vector-row.toml`, family `row`.** Columns: source log,
position and hash, the source's kind and part, plant words for where it is from (machine,
point, as the context fields of `readable-row`), source time, text hash, model id, version and
digest, tokens kept, and the vector. `[tables]` names one table per model version
(`embeddings_{model}_{version}` from the model's own fields, escaped as addressing already is).
`[native.postgresql]` maps the vector column to `vector({dims})`. Every other kind is in
`[not_sent]` with why.

**First transport: PostgreSQL with pgvector, through the existing `native-postgres`.** Checked
against the code: this is **not** profile-only today. Three shared changes are needed, each a
CLR fault fixed and merged on its own first (the document-store acceptance-test rule), each
named for what it is, never for embeddings:

| Fault | Found at | Generic fix |
|---|---|---|
| 2. Written shapes are a closed set | `kyubi_clr::output::Shape` is Reading, Context, Gap only | a profile may write a named record kind with its own field set (`[[record_field]] kind = ...`); the parts come from the owner's part reader, registered at the composition root; the CLR names no feature |
| 3. No list column type | `kyubi_clr::output::ColumnType` has scalars only | `f32_list` with fixed `dims`, checked at load (spectra and waveforms need it too) |
| 4. A server type the driver cannot bind | `native-postgres` `Bound::to_sql` refuses any type not in its match ("unsupported column type") | a `[native.<target>]` entry may say `send = "text"`: the cell goes as its canonical text with a cast in the statement built by `kyubi-sql-sink` (`[a,b,...]`, shortest exact f32 form); describe checks the server knows each named type and holds with "type vector not installed" when it does not |

After those three, pgvector is the profile plus its tutorial, with zero changes to the CLR, the
SQL sink or `native-postgres`; the fault count (3) is part of the result. Rows are written by
log genesis plus position, so a retry never writes twice. Creating the extension and its search
index is the database owner's job (or M2's generated install scripts), never the output's.
pgvector is under the PostgreSQL Licence (permissive; GitHub shows "Other"): a test target only,
never shipped or linked.

**The category: dedicated vector databases.** One later package each, never a per-vendor copy
(rule 13). First profile candidate: Qdrant (server Apache-2.0, `qdrant-client` 1.20.0
Apache-2.0, both checked 2026-12-01). Its upsert is HTTP and JSON (point id, vector, payload),
so it is tried first as a json-family profile with addressing over the existing HTTP output
(after fault 3, a list becomes a JSON array); the id is a UUID made from log genesis plus
position, so retries replace. A dedicated package is written only for what a profile cannot say
(gRPC, its login). Further members of the category (licence checked at their turn): Milvus,
Weaviate, Chroma, OpenSearch vector search.

## 4. Search inside Kyubi

- **Find similar (read-only).** The engine answers a Look question: a text or a sealed record
  in, the nearest sources out (cosine over the vectors it holds, newest model version only),
  each with its record ref and score. The query is embedded with the `query` role, never sealed.
  Budget per search and searches at once come from settings, as document search has them now.
- **Plant words.** A result is shown as the source shows it: machine and point names from the
  dictionary in the reader's language, the alarm or note text, the time. No ids, no scores as
  raw floats (shown as "close", "similar", "related" from a word table in the language pack).
- **Ask.** "Has this happened before?" calls find similar locally and gives the hits to the
  drafter as evidence, each with where it is from. Ask still only proposes. Whether that
  evidence may reach a cloud Ask provider follows the site's existing provider setting; with a
  local provider nothing leaves the box.
- **Documents.** The passage index reads sealed `Embedding` records of document pages instead of
  embedding them itself; `hashed-ngram` stays selectable for tests and very small boxes.

## 5. Security

- Nothing leaves the site except through signed outputs: the vector output is an output like any
  other, behind its signed agreement and pinned profile; the engine has no network dependency.
- An embedding can give back part of its text. So an `Embedding` inherits the source's
  protection: a source sealed encrypted under a person's key (ADR 0044) has its embedding sealed
  encrypted under the same key, and shredding the key makes the vector unreadable too. The
  output never sends an embedding whose source it may not send.
- Real plant text, notes and vectors never go to cloud builders; known-answer vectors are made
  from invented text only.
- Model files are checked by digest and signature before load; a model is never taken from a
  path a person types at run time.

## 6. Tests (rules 14 and determinism)

| Case | What happens | Test |
|---|---|---|
| Load: 20,000 alarm records a minute, 95 percent repeated text | keeps up; inference only for new texts; memory flat over an hour | bus load test with the hashed model, then the real model on the cloud runner |
| Load: backlog of 1 million texts after a restart | counted "waiting" falls steadily; collector and rules lag unchanged | governor test |
| Overload: CPU budget below need | backlog grows and is shown, nothing dropped; catches up when budget returns | bus test |
| Failure: model file missing, digest wrong, unsigned | model refused, engine `Degraded` with reason, logged once, nothing sealed | loader test |
| Failure: killed mid-batch | restart from checkpoint; no source embedded twice, none skipped | replay test |
| Failure: pgvector missing, server down, wrong dims | held with reason, or retry; never a silent drop; same row once after retry | shared sink contract suite plus the cases of section 3 |
| Hostile: oversized text, invalid UTF-8, NUL, 10 MB of one word, SQL, a query language, a prompt aimed at Ask | cut and counted, or refused; text is data only, never run or glued into a statement | engine and sink tests |
| Hostile: a pack naming an unknown kind or a reading kind | pack refused at load, kind named | pack test |
| Determinism | same bytes on one machine at 1 and N threads; cosine at least 0.9999 against reference vectors on Windows, Linux, macOS | known-answer test per model package |
| Records | `kat.py` fixtures match the Rust encoder; seal check refuses NaN, wrong dims, not unit length | known-answer and check tests |
| Rules guard | a rule subscribing to embeddings is refused | rules subscription test |

## 7. Not covered (stated, not assumed)

- Cross-machine bit equality of vectors: not promised (section 2); sealed vectors are the truth.
- The reference vectors in each model package come from the model's own reference code, which
  is Python and PyTorch. Making them once needs the owner's approval under rule 17, or another
  source of reference vectors.
- Very large search sets (millions of vectors) on one box: search here is exact and in memory
  within a budget; an approximate index is a later item, and large search is the vector
  database's job.
- Training or fine-tuning a model (WANT "Not now").
- Images, drawings as pictures, and audio: text only.
- Vector outputs other than pgvector and the Qdrant profile.
- The memory of the default model (about 0.6 GB) on the smallest edge boxes: the English model
  or `hashed-ngram` is the fallback; the installer picks by the box's memory.

## Order

1. Contract crate: `Embedder` moved, `TextOf`, the two kinds, ADR 0002 amendment and fixtures.
2. Engine on the bus with `hashed-ngram`: packs, only-what-changes, backlog, tests of section 6.
3. Model package and candle runtime: e5-small, digests, determinism tests.
4. CLR faults 2, 3, 4, each merged alone; then the vector-row profile and pgvector.
5. Find similar on Look, Ask evidence, documents reading sealed embeddings.
6. Qdrant as a profile over the HTTP output.
