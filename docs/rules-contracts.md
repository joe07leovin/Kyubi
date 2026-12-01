# Frozen rules contracts

The field table and codes are [specification v1.4, section 8](designs/rules-engine.md#8-records).
`kyubi-core::rules` implements those fields in exactly that order, using the existing
big-endian encoder. Codes 18–26 belong to log kind 5; 27–30 to kind 6. `Chain::append`
refuses these records in any other log. The collector does not read `site.toml` or open
these folders. No evaluator, signature, activation, delivery bookmark or action executor
is introduced here.

`fixtures/rules/*.hex` contains complete record bytes (code plus fields, without the envelope).
`python tools/rules-kat.py` independently assembles these vectors using Python's big-endian
primitives and regenerates these vectors (`--rust` also regenerates their Rust checks).
Same-typed fields have distinct values. `fixtures/rules/identities.json` is independently
computed with Python hashlib for result, incident, action and lineage identities.
The tests also exercise truncated frames and changed definition payloads/digests.
The finite-number, Value, instance/window and identity tests live beside the core contract.
Named lists must already be sorted and unique: a decoder refuses noncanonical ordering,
rather than silently changing signed bytes. Lists are bounded by the remaining frame before
allocation. A frame includes its 72 envelope bytes and one record-code byte in the 16 MiB cap.

The language crate accepts proposals only. Its three published JSON Schemas include the
future keys with their shapes; the checker then refuses them with “not in this version”.
Settings files have `schema: kyubi.settings/v1` followed by the named entries shown in
section 2.3a; the filename supplies the site. `config/site.example.toml` illustrates the
separate commissioning contract. Paths are validated lexically; the future runtime must
also resolve symlinks before opening owned folders.

Canonical YAML uses explicit JSON Schema property order at every level, double-quoted keys,
one space after each root colon, JSON flow values, and one LF per field. Open names (inputs,
settings, bindings and action parameters) sort by UTF-8 bytes explicitly. Integer fields
refuse float text, quantities use shortest numeric text plus the canonical UCUM code, and
durations use only `s`, `m`, `h`, `d`. Empty optional containers are omitted after shape checking; unknown keys are always refused. JSON flow values are YAML.
Running `cargo test -p kyubi-rules-lang --features serde_json/preserve_order` repeats the contract tests with serde_json `preserve_order` (a command-line feature, so no manifest carries a second serde_json feature set).
Explicit `sort: reading` and `act: final` disappear, as do comments; absent optional keys
are never manufactured. The statement-view contract uses one keyword plus a JSON value
per line, with `rule`, `take`, and `do` for `id`, `inputs`, and `actions`.
Settings use `setting ["name", {...}]` so names containing spaces also round-trip. Both paths use the
same checker and round-trip to identical canonical YAML. The user-facing text view and its
commands remain in 1A2, as the design's piece table says.

The default catalogue is `rules-packs/default/pack.json`. All unit names, aliases, dimensions,
attribute units, kind values and state maps are data. An empty pack works. Annotated
currencies have different dimensions; a conversion requires the pack to declare a shared
dimension and factors. Quantities retain exact i64 integers. Rules-pack replay payloads carry
the full catalogue, attribute units, kind values and state maps; display names are presentation.
The pack digest hashes the four counted lists after the `kyubi.rules.pack/1` domain tag.
Records 27–30 validate their own stored hash/digest against their encoded payload.

`python tools/rules-rollback.py <older-binary>` reuses the real-WAL integration fixture to
start the supplied binary, read the same sealed raw record before and after `site.toml`,
and verify raw with actual rules and definitions logs beside it. It requires local/block
storage; an UnsafeStorage refusal is not a successful rollback check.

## Expression foundation decision

The pinned candidate `cel-interpreter = 0.10.0` (MIT) passed a deterministic expression probe,
but cargo-deny 0.20.2 rejected its `paste 1.0.15` dependency (RUSTSEC-2024-0436, unmaintained).
It is not a dependency of this implementation. The section 14 fallback is **Kyubi bounded
expressions**, a deterministic, budgeted syntax tree for the same file expressions, including
calls, named arguments, semantic paths, durations, arithmetic and boolean comparisons.
It executes nothing. Type/unit/cost checking and Kleene evaluation remain in 1A1.
The parser's byte and depth limits come from the caller. No wall clock, I/O or function
implementation is available to expressions here.

The new graph uses `serde-saphyr = 2.1.1` (MIT/Apache-2.0) with only deserialization enabled,
and the workspace JSON Schema implementation. Duplicate keys, merge keys, anchors, aliases,
tags, non-finite values, excessive nesting and oversized documents are refused. Includes and
property substitution are not enabled. MIT-0 (MIT without attribution) is added to the
permissive license list for JSON Schema's `borrow-or-share` dependency; no advisory exception
is added. The language-root cargo-deny scan passes. The workspace scan separately reports
existing `paste`, `rustls-pemfile`, and `unsafe-libyaml` paths outside this new graph.
