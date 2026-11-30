# Dedupe, top 5

Source: `docs/audits/duplicates-2026-11-30.md` (top 5). Language: Rust; item 3 also Python
(`tools/package_adapters.py`). Each item is its own branch and merge. Inside an item, the order is:
add the one home and its tests, switch callers one crate per commit, delete the copies last. Each
commit builds and passes `tools/affected.py`. No `#[allow]`, no new hole rows, no compatibility
shims. SOLID: one reason to change per home, callers depend on a trait or a function, never on a
copy.

---

## 1. "Is this a plain file name?" (5 copies + 13 inline checks)

**Home.** `kyubi-core`, new module `file_name` (pure string rules, no I/O, no new dependency).
Why core: `kyubi-adapter-contract` is a core-family crate (tier Adapter); by
`core_family_tiers_depend_only_downward` it may use only `kyubi-core` or Leaf-tier family crates,
never `kyubi-fs`. So core is the lowest crate every caller may use. Cost: about 60 lines, core is at
5 909 of its 6 100 cap; the hostile tests live in `kyubi-core/tests/file_name.rs` (not counted).
`CORE_CONTRACT_MODULES` gains `file_name` in the same commit.

**The rule (strictest of the copies, plus the Windows rules only `package_path` had).** A file name:
- not empty, not only spaces; at most 255 bytes (the file-system limit: 255 bytes on ext4/APFS,
  255 UTF-16 units on NTFS; bytes are never fewer). A caller with a tighter cap from its own
  settings checks that cap on top; the safety rule is the same everywhere.
- not `.` or `..`; does not start with `.` (hidden files: role-screen and promotion already refused).
- does not end in `.` or space (Windows drops them, so `a.txt.` opens `a.txt`).
- no `/ \ : * ? " < > |`, no control character (NUL included).
- no separator or colon lookalike: U+2215, U+2044, U+FF0F, U+29F8, U+FF3C, U+FE68, U+2216,
  U+FF1A, U+A789; no invisible format character: U+200B-U+200F, U+202A-U+202E, U+2060-U+2064,
  U+2066-U+2069, U+FEFF. One named table in the module; each entry has a test.
- stem (text before the first `.`, any case) is not a Windows device name: CON, PRN, AUX, NUL,
  COM1-9, LPT1-9, and COM/LPT with superscript ¹ ² ³.

Four entry points, one rule:
- `plain_file_name(name)`: the rule above.
- `portable_file_name(name)`: the rule plus only `A-Z a-z 0-9 . _ -` (POSIX portable set). For ids
  and shipped paths, which already demanded ASCII.
- `plain_relative_path(path)` / `portable_relative_path(path)`: split on `/`, every segment passes.
- `plain_url_segment(segment)`: for URL paths, which are not file names (no device or trailing-dot
  rule): not empty, not `.`/`..`, no `/ \ % ? # :`, no control or format character. Callers pass
  the parsed URL path, never the whole URL.

**Callers that switch, and what changes for them.**

| Caller | Was | Now refuses in addition |
|---|---|---|
| `kyubi-security/src/release.rs:315 plain_name` (used at `:210`, `kyubi-host/src/update.rs:171`, `kyubi-host/src/update/fetch_storage.rs:151`) | 255, `.`/`..`, `/ \ :`, controls | leading dot, trailing dot/space, `* ? " < > \|`, lookalikes, device names |
| `kyubi-engine-api/src/views.rs:1478 plain_file_name` (`:2290`) | no `:` check | `:`, leading dot, trailing dot/space, Windows set, lookalikes, device names |
| `kyubi-role-screen/src/front_door_documents.rs:232` (`:717`, `:749`, `:831`) | already refuses leading dot | trailing dot/space, Windows set, lookalikes, device names |
| `kyubi-role-screen/src/ask_setup.rs:392` (`:408`) | char cap from settings, `/ \`, controls | everything above; keeps its own `name_chars` setting as a display cap |
| `kyubi-promotion/src/file.rs:106` (`:143`, `:230`) | ASCII id, 128 bytes | `portable_file_name` + its 128-byte id cap: adds device names and trailing dot |
| `kyubi-adapter-contract/src/adapter.rs:346 package_path` (`:383`, `:468`, `:500`, `:596`, `kyubi-config` `packages.rs:326`, `:553`, `qualification.rs:75`) | ASCII, Windows set, device names, trailing dot | becomes `portable_relative_path`: refuses space, `!`, `'`, other ASCII punctuation and leading-dot segments. Checked: no shipped connector file name has any of these |
| `native-mqtt-in/src/package.rs:272 language` | substring `..` anywhere | `plain_file_name` + ends in `.json`. `a..b.json` is now admitted: it cannot climb out of the folder (no separator), and the name must still match a shipped or data file. The only loosening; named so the reviewer sees it |
| `kyubi-context/src/dictionary_pack.rs:298`, `dictionary_pack/base_language.rs:91` | own ASCII segment loop | `portable_relative_path`: adds device names, trailing dot |
| `kyubi-front-door/src/server.rs:398`, `web.rs:29`, `kyubi-generator/src/representation.rs:38`, `kyubi-ingest-json/src/plugin/read.rs:109`, `native-http-json/src/host.rs:137`, `native-http-json-write/src/profile.rs:331` | own `.`/`..` + some of `% \ ? # :` | `plain_url_segment` per segment: all of `% \ ? # :`, control and format characters |
| `kyubi-http-common/src/client.rs:207`, `kyubi-ingest-json/src/http_read.rs:166` | split the whole URL string | split `url.path()`; a base URL path with `%` escapes is now refused (otherwise `%2e%2e` hides `..`) |
| `native-parquet/src/storage.rs:159` | decoded prefix, controls, `.`/`..` | `plain_url_segment` on each decoded segment |

**Tests.** `kyubi-core/tests/file_name.rs`, one table, each case named:
`.`, `..`, `...`, `.hidden`, `a/b`, `a\b`, `C:`, `C:a`, `a:stream`, `\\?\C:\x`, `a\0b`, `a\nb`, tab,
`CON`, `con.txt`, `Nul.tar.gz`, `COM1`, `COM¹`, `LPT9.log`, `COM0` (allowed), `CONSOLE` (allowed),
`a.`, `a `, ` ` , `""`, U+2215 / U+FF0F / U+FF3C / U+2044 / U+FF1A in the middle, U+202E
(right-to-left override: `exe.txt` that reads as `txt.exe`), U+200B, U+FEFF, 255 bytes (allowed),
256 bytes, 128 two-byte chars (256 bytes, refused), 85 three-byte chars (255, allowed); good names:
`Pumpe Übersicht.pdf`, `日本語.csv`, `a.b.c`. Same table run through `portable_*` (non-ASCII
refused) and `plain_url_segment` (device names allowed, `%2e%2e` and `%` refused). A property test
(proptest, already in the workspace) feeds random strings: anything admitted joined under a temp
dir stays a direct child of it, on all three OSes. Each switched crate keeps one test that its
endpoint refuses `..` and `CON` with its own error text.

**Order.** 1) core module + tests. 2) one commit per caller crate (security+host together, then
engine-api, role-screen, promotion, adapter-contract+config, context, the URL callers, mqtt-in,
parquet), deleting that crate's copy in the same commit. 3) an architecture test: no
`fn plain_name`, `fn plain_file_name`, `fn package_path` or `"." | ".."` match outside
`kyubi-core/src/file_name.rs`.

---

## 2. Gap recovery worker (`run_recovery.rs` copy of `opcua/backfill.rs`)

**Home.** `kyubi-collector/src/run_recovery.rs` `BackfillWorker`, engine-owned (ADR 0015). It
reads only through the history port: `kyubi-adapter-contract` `HistoryFactory`/`History`,
adapted by `run_history.rs`. It is the stricter copy: its `HistoryReader` has `close()`, so an
owned history session is released.

**Rule kept.** The collector copy, unchanged. The OPC UA copy has no production caller: nothing
calls `with_backfill_hub` or builds a `BackfillHub`; OPC UA history already reaches the engine
through `opcua::PackageHistory`. So no running behaviour changes.

**Callers that switch.** None in production. Removed from `kyubi-connectors`: `opcua/backfill.rs`,
`opcua/backfill_hub.rs`, the `pub use` lines in `opcua/mod.rs:49-53`, the `hub` field,
`with_backfill_hub`, `publish_backfill`, `withdraw_backfill` and `backfill_tags` in
`opcua/source.rs`. `HistorySupportLookup`, if still needed by `PackageHistory`, moves next to it.

**Tests.** Before deleting, every case in `backfill.rs`'s test module is matched to a case in
`run_recovery/tests.rs`; a case with no twin is ported there over the fake `HistoryReader` (same
planner, dedupe, seal-order and pause-on-busy assertions). One OPC UA test proves `PackageHistory`
answers a raw history read through the port, including `Truncated` and `Stopped`. Load: the
existing bounded-channel and rate-limit tests run against the one worker. Hostile: a history
reply larger than the chunk, out of span, or with duplicate timestamps is refused or deduped.

**Order.** 1) port missing cases to the collector tests. 2) delete the OPC UA worker and its
wiring in one commit. 3) `SPOKEN_CONTRACTS` keeps `("kyubi-connectors",
"kyubi-history-contract")` only if `PackageHistory` still uses it; otherwise the row is removed
(the list may only shrink).

---

## 3. Adapter package shells (9 read, 6 write, 5 `package.ps1`)

**Homes.**
- Read: `kyubi-plant-source`. A trait `PlantPackage { const DOCUMENTS: &'static Documents; type Peer: Driver; }`
  and one generic `package::<P>() -> kyubi_package::Package` (manifest, runtime threads from
  policy, stop text, serve). Each read package keeps only its `DOCUMENTS` (data paths) and its
  `Peer`; its `main.rs` is one call. Packages: `native-cip-read`, `native-s7-read`,
  `native-opcda-read`, `native-modbus-read`, `native-bacnet`, `native-dnp3`, `native-melsec-mc`,
  `native-mtconnect`, `native-sql-in`.
- Write: `kyubi-write-process`. A trait `WritePackage { const SETUP: &str; const POLICY: &str;
  const TABLE: &str; type Policy: DeserializeOwned; }` with one `manifest::<W>()` and
  `policy::<W>()` (parse + `validate`). Packages: `native-modbus-write`, `native-http-json-write`,
  `kyubi-opcua-write`, `kyubi-sparkplug-write`, `kyubi-command-inbox`, `kyubi-command-mqtt`.
- Packaging: `tools/package_adapters.py`, the one cross-platform script; per-package facts stay in
  `connectors/*/card.toml`. The five `connectors/native-{opcua,fins,iec104,kafka,mqtt}/package.ps1`
  are deleted (Windows-only, three byte-identical).

**Rule kept.** Read/write manifest and policy: identical in all copies; the one difference is
doc comments. Write `policy()`: the strictest copy also calls the setup `validate()`; all six now do
(a write package whose setup does not validate no longer emits a manifest). Packaging: the Python
script's, which also checks card id against manifest id and writes the full catalogue; the
`.ps1` checks that the output is new and the artifact name portable are kept (the script already
refuses a non-empty `--out`; the artifact name goes through item 1's `portable_file_name`). Change:
the packaged artifact is named after the card's `binary`, not `source-adapter`/`sink-adapter`; the
catalogue already reads the name from the manifest.

**Callers that switch.** Each package's `main.rs` and `tests/conformance.rs` (they call
`<crate>::manifest`; they call `kyubi_plant_source::manifest::<Pkg>` or the write twin).
`connectors/native-opcua/tests/rehearsal.py:169` and `connectors/tests/conformance.py:133` call
`python tools/package_adapters.py --only kyubi-opcua-native --built target/debug --out <dir>`.
The five connector READMEs say the same command. `kyubi-plant-source` gains a `kyubi-package`
dependency; if the architecture test lists its allowed set, `PACKAGE` is added there in the same
commit.

**Tests.** A contract test in each shared crate runs every package through the generic shell:
manifest is deterministic for the same bytes, a broken shipped document is refused with the
document's name, the runtime thread count comes from policy. Packaging: `tools/tests/test_package_adapters.py` (extended)
packs one source and one sink on each OS in CI, checks the catalogue digest, refuses a non-empty
output, a card whose id differs from the manifest, and a binary name that is not portable.

**Order.** 1) traits + generic fns + contract tests. 2) read packages, one commit each. 3) write
packages, one commit each. 4) switch the two Python test callers, then delete the five `.ps1`.

---

## 4. `kyubi-fins` + `kyubi-iec104` (+ `native-mqtt-in`) package code (142 lines)

**Home.** `kyubi-source-process`:
- `package::NativeSource::from_documents(id, protocol, versions, rating, capabilities)`: the
  manifest block (versions.json, rating.toml, setup/channel declarations, the shared argument
  template as one const, see audit class 3 row 6).
- `package::serve::<B: Backend>(limits, build: fn(String) -> B)`: the `arguments` + reviewed
  invocation + stdin/stdout serve shell.
- `server::browse_page(rows, cursor, limit, ctx) -> Result<SourceResult, SourceFailure>`: the
  paged browse under `ReplyBudget`.

**Rule kept.** Paged browse: the same code in all three (the audit's exact clone). Kept rule: an empty first page that does not fit
the budget is `SourceFailure::Budget`; a cursor past the end is a complete empty page. No caller
changes behaviour.

**Callers that switch.** `kyubi-fins/src/package.rs` (`compatibility`, `capabilities`,
`manifest`, `arguments`, `serve`, browse at `:330`), `kyubi-iec104/src/package.rs` (same, browse
in `Active::browse`), `native-mqtt-in/src/package.rs:1050`.

**Tests.** `kyubi-source-process` unit tests for `browse_page`: zero rows, one row larger than the
reply budget, exact fit, cursor at end, cursor past end, non-number cursor, 100 000 rows paged to
the end with no repeat and no gap (load). Fins and iec104 conformance suites run unchanged.

**Order.** 1) home + tests. 2) fins. 3) iec104. 4) mqtt-in.

---

## 5. MQTT `publisher.rs` + `sparkplug.rs` (110 lines)

**Home.** `kyubi-mqtt`, new module `publish_core`: `struct PublishCore<T: KokonoeTransport>`
holding transport, position file, log id, config, idle-ack, window, ack tracker, tokens,
persisted position, last progress and context messages. Methods: `set_context`,
`publish_context`, `with_idle_ack`, `set_window`/`window`, `transport(_mut)`, `apply`,
`drain_acks() -> Option<SeqId>` (the newly persisted position), `wait_for_ack`,
`rewind_if_stalled`, `rewind`. `KokonoePublisher` and `SparkplugPublisher` each hold one
`PublishCore` (composition) and keep only their face: encoder and status for Kokonoe; birth, bdSeq,
rebirth and commands for Sparkplug.

**Rule kept (strictest).**
- Stall: `rewind_if_stalled` (Kokonoe) is the one rule; Sparkplug's inline check in `turn` (`:658`)
  calls it. Same condition, now one place.
- Persist: Kokonoe's, which tells the encoder what was delivered; Sparkplug receives the new
  position from `drain_acks` and ignores it. Log text becomes one ("could not persist its
  position") with the publisher kind as a field.
- Context acks go through `apply`, so they count as progress. Changes both: a context publish no
  longer leaves `last_progress` old, so a slow context round can no longer cause a needless
  republish.

**Callers that switch.** Inside `kyubi-mqtt` only: `publisher.rs:341-378`, `:583-647`;
`sparkplug.rs:309-345`, `:579-608`, `:654-666`. Public methods keep their names on both
publishers (thin forwards), so `package.rs` and tests do not change.

**Tests.** `publish_core` unit tests over the fake transport: acks out of order, duplicate ack,
unknown token, no ack for `ack_timeout` then rewind, persist failure then retry, context ack
counts as progress, window 1 and window at its cap with 10 000 queued (load). The existing
Kokonoe and Sparkplug suites run unchanged.

**Order.** 1) `publish_core` + tests. 2) Kokonoe uses it. 3) Sparkplug uses it.
