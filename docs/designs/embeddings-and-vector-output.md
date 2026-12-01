# Embeddings and the vector output

> (owner-approved) Delivery superseded by clr-boundary.md: the package receives finished packets from the host and never calls kyubi_clr.
>
> (owner-approved) What changes here: the vector output receives TypedRow packets with their ModelSchema; the row profile over `Shape` is applied host-side in kyubi-sink-translate, and the package only maps cells to its target's fields.

Status: design, revision 2, 2026-12-01. Owner decision 2026-12-01: an embedding engine and a
vector-database output are in M1. Tech design only; no code here. Language: Rust (the fixture
generator exception and the reference-vector question are in "Owner decisions"). Measured on
main 95775324c (`kyubi_clr` is on main: `crates/kyubi-clr/src/output.rs`).

Revision 2 answers the critic: person data (ADR 0044), what an output does with an
`EmbeddingRef`, the fixture language, the real package-signing item (hole 72), a rules guard
driven by kind data, measured throughput, and the Qdrant details.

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
| Engine bus (`Engine`: subscribe, step, seal own kinds, `limits`, `behind`; `Class::Keep / Essential / Deferrable`) | `crates/kyubi-engine/src/lib.rs:59`, `Bus::register` `:322` | runs rules and learning | the embedding engine is one more engine on it, `Class::Deferrable` |
| Kinds table | `config/kinds.toml`, read by `crates/kyubi-core/build.rs:38` | codes, names, owners, logs | gains a row type for named kinds with properties (section 1, rules guard) |
| Person keys, `PersonRef`, pseudonym, `PersonErased` | ADR 0044 (proposed, not built) | design only | the protection rule of section 5 |
| Data-key ring | `kyubi-security`, encryption (removed, in git history) | encryption at rest | derives the site's text-hash key |
| CLR writer, row profiles, `[native.<target>]`, `Shape` | `crates/kyubi-clr/src/output.rs:430`, `context/formats/` | readings, context sets and gaps to every output | the vector output is a profile over it, after the faults of section 3 |

## 1. The embedding engine

```
 sealed log ──► embedding engine (Class::Deferrable)
   alarm text        │ text part (owner's reader, person flag) ─► person part? refused until ADR 0044
   work order        │ normalise ─► text key = HMAC(scope key, text ‖ model digest)
   document page     │ (scope, text key) seen? ── yes ─► seal EmbeddingRef (no vector)
   decision          │                          no ─► model (CPU) ─► seal Embedding
                     ▼
                 own log ──► find similar (Look) · CLR vector profile ─► vector database
```

**What it embeds: pack data, no closed list.** An embedding pack (`context/embedding/*.toml`)
names record kinds by their kinds-table or named-kind name and, per kind, which text parts to
take (`[[source]] kind = "...", parts = [...], role = "passage"`). The starter pack lists alarm
texts, work-order descriptions, document pages and decision texts; a site adds or removes kinds
in data. An empty pack set embeds nothing and works. Numbers are never embedded: a pack naming
a kind no text reader serves is refused at load, with the kind named. Operator notes are a
second starter pack (`operator-notes.toml`) that loads only once person keys exist (section 5).

**How it reads text it does not own (rules 8, 10).** The engine knows no record kind. Each
owning crate offers one small `TextOf` reader for its kinds: record in, named text parts out,
and per part a person flag (the part names or quotes a person, ADR 0044's test). It is
registered at the `kyubi-bin` composition root, as engines are. A kind with no reader is a
load-time refusal, never a guess.

**When: only what changes.** The engine subscribes to the pack's kinds and steps from its own
position. Per step it reads only records sealed since then; work is proportional to new
records of listed kinds, and inference runs only for text not seen in its scope. Alarm texts
repeat thousands of times: the text key is looked up in a bounded map keyed by (protection
scope, text key); a hit seals a small `EmbeddingRef` naming the first `Embedding`, with no
inference. A full restart rebuilds the map from its own log (checkpoint plus replay), not by
re-embedding. When the map is full the oldest entries leave it, counted; a text seen again
after that is embedded again and sealed as a new `Embedding` (counted as "embedded again: N").

**The text key is keyed, never a global fingerprint.** A plain SHA-256 of an alarm text would
let anyone holding the output confirm a guessed text, and would link the same text across
sites. So the key is HMAC-SHA-256 under the scope's key over the normalised text and the model
digest: the site scope uses a key derived from the data-key ring (label
`kyubi-embedding-text-v1`; the same on a standby and on Nexo, which hold the ring), a person
scope uses that person's key (section 5). Dedup never crosses scopes: the same words written
by two people, or by a person and the site, are two texts.

**What it seals.** Two named kinds owned by the new contract crate, in the engine's own log:

| Kind | Body (ADR 0002 primitives) |
|---|---|
| `Embedding` v1 | source (`RecordRef`), part name (text), scope (`u8`: site 1, person 2) and for a person the pseudonym (`Hash32`), text key (`Hash32`), model id (text), model version (`u64`), model digest (`Hash32`), tokens kept (`u32`), tokens in text (`u32`), role (`u8`: passage 1, query 2), vector (bytes: `u32` dims, then each value as its IEEE 754 single bits, `u32` big-endian; for a person scope this field is a `PersonRef` holding those bytes) |
| `EmbeddingRef` v1 | source (`RecordRef`), part name (text), scope and pseudonym as above, text key (`Hash32`), first `Embedding` (`RecordRef`) |

Check at seal: dims equal the model's, no NaN or infinity, unit length within 1e-4, tokens kept
no more than tokens in text. A text longer than the model's window is embedded on its first
window and the record says how much was kept: a counted cut, never silent. Writing the f32 rule
as a primitive and the two layouts is ADR 0002 amendment 18 (or the next free number when it
lands).

**Known-answer fixtures for the two layouts: `tools/kat/kat.py`, the repo's existing
practice.** It is the independent encoder the Rust tests are checked against (ADR 0002 line
105); docs/designs/core-slim.md:310 records that it and the other known-answer generators stay
Python because they predate rule 17, and amendment 16 (`DataGapCounted`, 49a1586c0,
2026-11-30, after rule 17) added its vectors there. Fixtures: one `Embedding` of 4 dims, one
person-scoped `Embedding` with a fixed test key, one `EmbeddingRef`, one with a cut; checked by
the Rust tests and by the architecture test that every kind has a fixture. The brief names this
exception per rule 17; if the owner withdraws it, the fixtures come from a small Rust
generator in `tools/` written from the ADR text alone (no `kyubi-*` encoder dependency, so it
stays independent).

**Rules never run AI (Never break): a guard from kind data, not a deny list.** Today
`crates/kyubi-rules-engine/src/engine.rs:122` builds the rules engine's subscription in code
(`RawPayload`, every `DataGap` name, every `FoldedReadings` name, owner
`kyubi-rules-contract`), and `Bus::register` (`kyubi-engine/src/lib.rs:322`) checks only for a
duplicate name. Changes:

- `config/kinds.toml` gains `[[named_kind]]` rows for named kinds that carry properties:
  `name`, `owner`, `ai_derived = true` for `Embedding` and `EmbeddingRef`. `kyubi-core/build.rs`
  generates them beside `TABLE`; the architecture test checks each row's owner registers that
  name. `ai_derived` is also allowed on `[[kind]]` rows, so a later model output with a code
  needs no new code.
- `Bus::register` refuses an engine whose `limits().class` is `Keep` or `Essential` when its
  subscription names, or reaches by owner, any `ai_derived` kind (`EngineError::AiDerived` with
  the engine and kind named). Reason in one line: AI output is `Deferrable` and may be behind or
  absent, so the never-paused work (collector, rules, writes) must not depend on it.
- The list at `engine.rs:122` is not edited: it is the engine's own statement of what it reads,
  and it is now checked at every start. Adding `Embedding` to it fails registration and the
  test `rules_refuse_ai_derived_kinds`; a new `ai_derived` kind is covered with no edit to the
  rules engine or the bus.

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
because a plant's notes are in its own language (language packs). The word table alone is
250,037 × 384 × 4 bytes = 384 MB of the 470 MB; the 12 layers are the rest. Smaller
English-only option as a second package: `BAAI/bge-small-en-v1.5` (MIT, 33.4M parameters, 384
dims, 512 tokens, word table about 47 MB). Each is data, not code: a third model is a third
package.

**f16 option for small boxes.** A package variant `multilingual-e5-small-f16` stores the word
table in f16 (192 MB, total about 280 MB) and widens each looked-up row to f32 before the
layers. Its vectors differ slightly from the f32 package, so it is a separate package with its
own digest and its own table or collection; the two are never mixed. The installer offers it
by the box's memory, beside the English model and `hashed-ngram`.

**Weights as a version-pinned package.** `packages/embedding-models/<name>/` holds a manifest
only: id, version, licence and the page it comes from, the source repository and exact
revision, the SHA-256 of each file, dims, window, pooling (mean), normalise, prefixes
(`query: `, `passage: ` for e5), the fixed run settings (threads, batch, longest text) and
known-answer vectors. The installer brings the files (from the pinned revision, or carried in
for an offline site) and checks every digest; the runtime only loads, never fetches, and never
takes a model from a path a person types at run time. A file whose digest differs refuses the
model; the engine stays `Degraded` with the reason, and nothing is embedded with a wrong model.

**Signature: hole 72, stated honestly.** Package signing does not exist yet:
docs/designs/architecture.md row 72 (OPEN on main) "Packages are not signed and there is no
loader with binding policy; fix: package signing, strong identity, pin store, binding package
version ↔ agreement ↔ ABI range". This work does not build a model-only signing scheme beside
it (that would be a second copy of hole 72's fix). Until hole 72 lands, what holds is the digest
check against the manifest; what does not hold is the manifest itself: a process that can write
both the package folder and its manifest can swap the model. That gap is named in "Not
covered" and in the result. When hole 72 lands, the model package loads through its loader
with no change to this engine (the engine takes a loaded, checked package, never a path).

**Deterministic output.** Same text, same model digest, same build, same machine: the same
bytes, every time. The step-3 test proves it at thread counts 1, 2 and the box's core count:
1,000 invented texts each, byte-compared across the counts. If any count differs, the thread
count leaves the settings and becomes a fixed field of the package manifest (a different count
is a different package). Across Windows, Linux and macOS the CPU's vector instructions differ,
so bit equality is not promised: the known-answer test checks cosine at least 0.9999 against
the package's reference vectors on all three (where those vectors come from is an owner
decision, below). The sealed vector is the truth: copies, standbys and Nexo copy sealed records
and never re-embed them.

**Model change = new version, with a re-embedding plan.** A new model or version is a new
package beside the old. Activating it starts a background pass that embeds every source the old
model covered (`Class::Deferrable`, same budgets, progress as "re-embedded N of M"). Search
and outputs keep using the old version until the pass completes, then switch in one step;
vectors of two models are never compared or mixed in one table (dims may differ). The old
records stay sealed; the output writes the new version to its own tables (section 3).

**Resource bounds (data).** Through `Limits`, which holds only class, memory, CPU and pools
(`kyubi-engine/src/lib.rs:71`): `Class::Deferrable`, resident memory (weights plus a batch;
e5-small about 0.6 GB, f16 about 0.4 GB), CPU in ms per second (default 250, a quarter of one
core). Everything else is settings in `config/embedding.toml`, bounded by the package
manifest: threads, batch size, longest text, entries in the text-key map, vectors held for
search, sources kept per text in search.

**Throughput: measured, not assumed.** A rough count says the default budget is slow: about 21
million weights outside the word table, about 0.7 GFLOP for a 16-token alarm text, so a quarter
core gives single-digit texts per second. Step 3 measures it and writes the numbers into this
design before the engine merges:

- Texts per second at the default budget (1 thread, 250 ms/s) and at one full core, on the
  cloud runner and on the mini, for three invented sets: alarm texts (8 to 32 tokens), work
  orders (64 to 256), document pages (512, cut). Command and output pasted in the result.
- Backlog drain time = unique texts in the backlog ÷ measured texts per second (repeats cost
  only an `EmbeddingRef`, measured separately in records per second). Worked for the section-6
  case: 1 million records with 95 percent repeats is 50,000 unique texts; at 5 texts/s that is
  about 2.8 hours. The screen shows the drain estimate from the live rate, not a fixed number.
- If the measured drain for that case exceeds 8 hours at the default budget, the result says so
  and proposes the budget or the model change; it does not lower the test.

**Overload: counted backlog, never a silent drop.** The log is the queue: when the engine falls
behind, nothing is lost; `behind()` reports the records still to embed, and the governor slows
or pauses it before the collector and rules feel it. The screen shows "N waiting to be made
searchable" and the estimate. When the text-key map or the search set is full, the oldest
entries leave memory with a count ("not in search: N"); their records stay sealed and still go
to outputs.

## 3. The vector output through the CLR

**What the output does with an `EmbeddingRef`: one row per text, one row per source.** The
output never resolves a ref and keeps no state. Each model version writes two tables:

| Table | One row per | Key (a retry replaces) | Columns |
|---|---|---|---|
| `embedding_texts_{model}_{version}` | text in a scope (`Embedding` only) | scope, pseudonym, text key | model id, version, digest, tokens kept, tokens in text, first source time, the vector |
| `embedding_sources_{model}_{version}` | source part (`Embedding` and `EmbeddingRef` each write one) | source log genesis, position, part | scope, pseudonym, text key, the source's kind and part, plant words for where it is from (machine, point, as the context fields of `readable-row`), source time |

A search runs over the texts table and joins sources by (scope, pseudonym, text key). Repeated
alarms cost one small source row each, never a second vector. Each sealed record maps to its
rows alone, so replay from any position writes the same rows.

**Profile (data): `context/formats/vector-row.toml`, family `row`.** The two field sets above,
`[tables]` naming both per model version (from the model's own fields, escaped as addressing
already is), `[native.postgresql]` mapping the vector column to `vector({dims})`, a delete rule
for `PersonErased` (section 5), and every other kind in `[not_sent]` with why.

**First transport: PostgreSQL with pgvector, through the existing `native-postgres`.** Checked
against the code: this is **not** profile-only today. Four shared changes are needed, each a CLR
fault fixed and merged on its own first (the document-store acceptance-test rule), each named
for what it is, never for embeddings:

| Fault | Found at | Generic fix |
|---|---|---|
| 2. Written shapes are a closed set | `Shape` is Reading, Context, Gap only (`crates/kyubi-clr/src/output.rs:430`) | a profile may write a named record kind with its own field sets, one kind to one or more tables (`[[record_field]] kind = ..., table = ...`); parts come from the owner's part reader, registered at the composition root; the CLR names no feature |
| 3. No list column type | `ColumnType` has scalars only (same file) | `f32_list` with fixed `dims`, checked at load (spectra and waveforms need it too) |
| 4. A server type the driver cannot bind | `native-postgres` `Bound::to_sql` refuses any type not in its match ("unsupported column type") | a `[native.<target>]` entry may say `send = "text"`: the cell goes as its canonical text with a cast in the statement built by `kyubi-sql-sink` (`[a,b,...]`, shortest exact f32 form); describe checks the server knows each named type and holds with "type vector not installed" when it does not |
| 5. Outputs only add | the writer has no delete | a profile may map a record kind to a delete by key columns (`[[delete]] kind = "PersonErased", match = { pseudonym = "pseudonym" }`); the sink runs it as a bound statement; idempotent, so a retry deletes nothing more |

After those four, pgvector is the profile plus its tutorial, with zero changes to the CLR, the
SQL sink or `native-postgres`; the fault count (4) is part of the result. Tables are made by
the writer before the first row, the rule of architecture.md row 30 (assigned, not yet on
main; this work waits for it or builds on it, never a second copy).
Creating the `vector` extension and any search index is the database owner's job (or M2's
generated install scripts), never the output's. pgvector is under the PostgreSQL Licence
(permissive; GitHub shows "Other"): a test target only, never shipped or linked.

**The category: dedicated vector databases.** One later package each, never a per-vendor copy
(rule 13). First profile candidate: Qdrant (server Apache-2.0, `qdrant-client` 1.20.0
Apache-2.0, both checked 2026-12-01), tried as a json-family profile over the existing HTTP
output. What that needs, decided here:

- **Shape.** One point per text (id = UUID made from scope, pseudonym and text key, so a retry
  or a repeat replaces), payload = the texts-table columns plus the first source. Qdrant has no
  join, so the per-source rows go to a second collection `embedding_sources_...` whose points
  carry no vector and the sources-table payload; id from source log genesis, position and part.
  Assumed, not checked: that the pinned Qdrant version accepts a collection with no vectors
  configured. Step 6 checks it first; if refused, the sources stay in Kyubi (find similar) and
  the result says so.
- **Who creates collections.** The output, before the first point, as it makes SQL tables:
  `PUT /collections/{name}` with size = dims and distance Cosine from the model's fields; an
  existing collection with other dims or distance holds the output with that reason, never
  overwrites it.
- **Batch wrapper.** Qdrant takes `{"points": [ ... ]}` per request. If the json family cannot
  wrap a batch's rows under a key, that is CLR fault 6, fixed generically (`[batch] wrap =
  "points"`, any JSON API that takes arrays uses it), merged alone first.
- **Deletes.** `PersonErased` maps to `POST /collections/{name}/points/delete` with a filter on
  the pseudonym, through fault 5's delete rule.
- **API key.** Sent as the `api-key` header from a secret reference in the output's settings,
  resolved through the credential port (`kyubi-credentials`), never a value in a profile,
  agreement or log.
- A dedicated package is written only for what a profile cannot say (gRPC). Further members of
  the category (licence checked at their turn): Milvus, Weaviate, Chroma, OpenSearch vector
  search.

## 4. Search inside Kyubi

- **Find similar (read-only).** The engine answers a Look question: a text or a sealed record
  in, the nearest texts out (cosine over the vectors it holds, newest model version only), each
  with its newest sources (bounded per text, the rest counted) and a score. The query is
  embedded with the `query` role, never sealed. Budget per search and searches at once come from
  settings, as document search has them now.
- **Plant words.** A result is shown as the source shows it: machine and point names from the
  dictionary in the reader's language, the alarm or note text, the time. No ids, no scores as
  raw floats (shown as "close", "similar", "related" from a word table in the language pack).
- **Ask.** "Has this happened before?" calls find similar locally and gives the hits to the
  drafter as evidence, each with where it is from. Ask still only proposes. Whether that
  evidence may reach a cloud Ask provider follows the site's existing provider setting; with a
  local provider nothing leaves the box.
- **Documents.** The passage index reads sealed `Embedding` records of document pages instead of
  embedding them itself; `hashed-ngram` stays selectable for tests and very small boxes.

## 5. Security and person data (ADR 0044)

- Nothing leaves the site except through signed outputs: the vector output is an output like any
  other, behind its signed agreement and pinned profile; the engine has no network dependency.
- **Person parts.** An embedding can give back part of its text, so a part the owner's reader
  flags as naming or quoting a person is never embedded in the clear. Until ADR 0044 is built
  (it is proposed, not built), a pack naming a person part is refused at load: "needs person
  keys (ADR 0044)". Once built, a person part is embedded in that person's scope: text key
  under the person key, vector sealed as a `PersonRef` under the same key, dedup only within
  that person's texts. Parts with no person flag use the site scope.
- **Erasure reaches vectors.** On `PersonErased` the engine drops that pseudonym's entries from
  its text-key map and its search set at once; the sealed vectors are unreadable once the key
  is deleted. Every vector output receives the delete of fault 5 for that pseudonym, in both
  tables or collections. Test: erase a person, then search inside Kyubi and query pgvector and
  Qdrant: no row, point or hit of that person remains; the chain still verifies.
- **Outputs and names.** Per ADR 0044 point 6, a person-scope row is sent only by an output
  whose sealed setting allows names; by default it is not sent (counted as "kept on site: N").
  The output never sends an embedding whose source it may not send.
- Real plant text, notes and vectors never go to cloud builders; fixtures and measurements use
  invented text only.

## 6. Tests (rules 14 and determinism)

| Case | What happens | Test |
|---|---|---|
| Load: 20,000 alarm records a minute, 95 percent repeated text | keeps up; inference only for new texts; memory flat over an hour | bus load test with the hashed model, then the real model on the cloud runner |
| Load: backlog of 1 million records after a restart | counted "waiting" falls steadily; drain time matches the step-3 estimate within 20 percent; collector and rules lag unchanged | governor test |
| Overload: CPU budget below need | backlog grows and is shown, nothing dropped; catches up when budget returns | bus test |
| Failure: model file missing, digest wrong | model refused, engine `Degraded` with reason, logged once, nothing sealed | loader test |
| Failure: killed mid-batch | restart from checkpoint; no source embedded twice, none skipped | replay test |
| Failure: pgvector missing, server down, wrong dims, Qdrant collection with other dims | held with reason, or retry; never a silent drop; same row once after retry | shared sink contract suite plus the cases of section 3 |
| Hostile: oversized text, invalid UTF-8, NUL, 10 MB of one word, SQL, a query language, a prompt aimed at Ask | cut and counted, or refused; text is data only, never run or glued into a statement | engine and sink tests |
| Hostile: a pack naming an unknown kind, a reading kind, or a person part before ADR 0044 | pack refused at load, kind or part named | pack test |
| Privacy: same text in two scopes, two sites | two text keys; no key equals SHA-256 of the text | engine test |
| Privacy: person erased | engine search, pgvector and Qdrant hold nothing of that pseudonym | erase test (after ADR 0044) |
| Determinism | same bytes at 1, 2 and N threads on one machine; cosine at least 0.9999 against reference vectors on Windows, Linux, macOS | step-3 test, known-answer test per model package |
| Records | `kat.py` fixtures match the Rust encoder; seal check refuses NaN, wrong dims, not unit length | known-answer and check tests |
| Rules guard | an `Essential` or `Keep` engine subscribing to an `ai_derived` kind, by name or by owner, is refused at `Bus::register` | `rules_refuse_ai_derived_kinds` and a bus test with a made-up kind |

## 7. Owner decisions

1. **Reference vectors from the model's own Python code.** The only source of vectors that
   proves the Rust runtime computes the model *correctly* is the model's reference code (Python
   and PyTorch), run once on invented text, the vectors stored in the package manifest. Rule 17
   needs the owner's approval for that. Fallback if not approved: vectors made by the Rust
   runtime itself, plus a ranking test (invented similar pairs, such as "pump tripped on high
   current" / "motor overload stop", must score above unrelated pairs). That proves the runtime
   is consistent across platforms and versions and ranks sensibly; it does not prove it matches
   the model, so a wrong pooling or tokenizer step could pass. Stated in the result either way.
2. **`kat.py` for the two record fixtures** (section 1): existing practice, recorded in
   core-slim.md:310; the brief names it. Withdrawing it means a Rust generator instead.

## 8. Not covered (stated, not assumed)

- Model package signature: depends on hole 72 (OPEN). Until then a process that can write the
  package folder and its manifest can swap the model; digests catch only a changed file under
  an unchanged manifest.
- Person parts before ADR 0044 is built: refused, so operator notes are not searchable until
  then. Free text in a part the owner did not flag as a person part (a name typed into an
  alarm comment) is embedded in the site scope; the flag is the owner reader's judgement.
- Qdrant sources: a site with Qdrant only reads sources from the vector-less collection; there
  is no join on the server side.
- Cross-machine bit equality of vectors: not promised (section 2); sealed vectors are the truth.
- Very large search sets (millions of vectors) on one box: search here is exact and in memory
  within a budget; an approximate index is a later item, and large search is the vector
  database's job.
- Training or fine-tuning a model (WANT "Not now").
- Images, drawings as pictures, and audio: text only.
- Vector outputs other than pgvector and the Qdrant profile.

## Order

1. Contract crate: `Embedder` moved, `TextOf` with person flags, the two kinds, ADR 0002
   amendment and `kat.py` fixtures; `[[named_kind]]` with `ai_derived` and the `Bus::register`
   guard.
2. Engine on the bus with `hashed-ngram`: packs, scopes and keyed text keys, only-what-changes,
   backlog, tests of section 6.
3. Model package and candle runtime: e5-small (and the f16 variant), digests, thread-count
   determinism, throughput and drain measurements written into this design.
4. CLR faults 2, 3, 4, 5 (and 6 if needed), each merged alone; then the vector-row profile and
   pgvector.
5. Find similar on Look, Ask evidence, documents reading sealed embeddings.
6. Qdrant as a profile over the HTTP output.
7. After ADR 0044: person scopes, operator-notes pack, erase test end to end.
