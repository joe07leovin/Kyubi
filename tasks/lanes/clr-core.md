# CLR core: one model, many languages (shared by every adapter)
Status: STUCK (2026-11-18: owner decision required for durable translation provenance)

Branch: main-work/clr-core, from main. Never push to main.
Prompt: `Read rules.md and tasks/lanes/clr-core.md on branch main-work/clr-core, then build it.`

## Brief
Goal: the shared layer every adapter plugs into, so an adapter only supplies its wire
languages. Three layers, each a two-way translator into the one below:
1. wire language (a protocol dialect) <-> 2. value model (the sealed reading: channel, value,
time, quality, unit, source names; exists, unchanged) <-> 3. meaning (ontology via the
confirmed mapping; exists) <-> outward dialects (a company UNS, a site's own tables).
Exists and is reused, not rewritten: the reading record and sealed log, the confirmed mapping
with history, the context schema and company packs, writing into a site's own tables
(kyubi-sink-process context_publication), the MQTT output layout (kyubi-mqtt layout.rs) and
Sparkplug codec, the adapter starter kit (018).

Build:
1. Profile contract: one interface for a wire language: decode wire -> value-model records
   and encode value-model records -> wire, plus what it can do (read, write, both). Binary
   languages implement it in code (decoder modules); text and JSON languages are profile
   files run by one generic engine: topic or path pattern segments, payload paths for value,
   time, quality and unit, time format, quality table, value type rules. A profile file is
   data reviewed like a package file (digest), never code. Errors are typed; a bad profile is
   refused when loaded, never at message time.
2. Compiled translation tables: on any change to a profile, the mapping or a schema pack,
   build an immutable table per direction (ingress: wire key -> channel; egress: channel ->
   path, key, encoder), validate it (no duplicates, required slots filled or listed as gaps),
   seal its digest with the change, and swap it in atomically (one pointer swap; in-flight
   work finishes on the old table; nothing pauses). Per message: one lookup plus decode or
   encode; nothing reads the ontology at message time. Every record names the table digest
   it was translated with. An unknown wire key on ingress is sealed under its raw address as
   not mapped yet and counted; never dropped, never blocking.
3. Schema-pack runtime for a company UNS: per ontology kind and measure, a path template from
   the thing's place (enterprise, site, area, line, thing, measure) and name/key spellings;
   outward (publish at the company's path) and inward (map an existing UNS path back to kind
   and measure). Whatever the pack demands that the model cannot fill is a listed gap, never
   guessed. Settings and templates are data; no names of kinds, sites or vendors in code.
4. Shared proof kit in the starter kit, which every adapter's tests call in one line: round
   trip per profile (wire -> model -> wire byte-equal where the language is lossless, stated
   per language where not); translation cost per message measured and reported beside the
   adapter's top rate (fails only if translation is the slowest step, measured, never against
   a fixed number); swap under load (change the mapping while values flow at the adapter's
   measured rate: nothing lost, doubled or reordered, each record carries its table digest);
   hostile profile and pack (malformed, huge, conflicting) refused at load.
5. Prove it is generic with two reference profiles in two unlike families and no adapter
   change: a JSON-over-HTTP shape (native-http-in) and a CSV column layout, each a profile
   file. The MQTT languages and the Sparkplug decoder come in the next lane on top of this.
Don't: change the reading record or the log format (a new field is an owner decision); copy
mapping or schema logic into an adapter; add per-vendor code; hard-code limits (settings).
What breaks (tests): every item above; a profile change mid-run; two profiles claiming one
wire key; a pack whose path template collides; 20,000 channels compiled and swapped with the
compile time and memory reported.
Check: fmt; clippy -D warnings; the affected crates' tests; `cargo test --workspace` (name
refused tests); a short design note in docs/designs/ (one page, the three layers and the
compile-and-swap) and the tutorial step that adds a new JSON shape with only a file.

## Result
Not built. Checked out main-work/clr-core and inspected the existing reading, envelope, channel identity, runtime activation and source-position contracts.
Blocked by Build 2 (every record names its table digest) together with Don't (no reading/log format change; new fields are an owner decision).
RawReading and Envelope have no translation-digest field. Source IDs, channel addresses and source positions already have distinct meanings and cannot safely carry it.
An activation boundary alone is ambiguous when old-table work finishes after new-table work; an in-memory wrapper loses the association on restart.
Proposed resolution: authorize a new sealed translation-evidence record referencing unchanged readings and their table digest; no encoding changes made without that decision.
Design note: docs/designs/clr-core.md describes the three layers, compile-and-swap and the proposed provenance exception.
Checks: git diff --check; no implementation/build/tests claimed. Tutorial, load/security proofs and implementation remain pending the contract decision.
