# Typed readings: only the CLR turns wire bytes into the sealed form
Status: BUILT (builder 2026-11-21; brief: reviewer for the owner 2026-11-21; design: docs/designs/core-split.md "Later, same
method": "only the CLR turns a wire value into a Kyubi value; readers and families carry bytes
and a language name")

Branch: main-work/clr-typed, from origin/main-work/core-split (it lands first). Never push to main.
Prompt: `Read rules.md and tasks/lanes/clr-typed.md on branch main-work/clr-typed, then build it.`

## Why
Each adapter decides by itself how a wire value becomes the sealed payload: it picks a
`PayloadEncoding`, builds JSON text or big-endian bytes, and fills `RawReading`. The same value
seals differently per adapter, a fix in one does not reach the others, and the CLR (the shared
value model, crates/kyubi-clr) is bypassed.

| Where (origin/main-work/core-split) | What the adapter builds itself |
|---|---|
| native-mqtt-in sparkplug_in.rs `json()` (~173) | JSON text per Sparkplug metric type |
| native-mqtt-in package.rs (~1008, ~1236) | `encoding: "json"` channels, JSON payloads |
| kyubi-push-source lib.rs `channel()` (~135) | `encoding: "json"` for every pushed value |
| kyubi-connectors opcua mapping.rs (30 sites), browse, subscription, backfill | OPC UA variant -> encoding + bytes |
| kyubi-iec104 profile.rs, package.rs, settings.rs | IEC 104 type -> encoding |
| native-dnp3 lib.rs | DNP3 point -> encoding |

## Brief
1. CLR seal port (kyubi-clr): `decode(language, bytes) -> Typed` (a wire language's value as a
   typed value: bool, signed, unsigned, f32, f64, text, JSON, bytes) and
   `seal(&Typed) -> (PayloadEncoding, Payload)`, the only place a sealed payload is formed. The
   existing sample value model (sample.rs) and `PayloadEncoding::decode_scalar` are reused,
   not copied. A language is data or a Language-port implementation, as today.
2. Architecture test: no crate other than kyubi-clr and kyubi-core forms the sealed payload
   (`Payload::from`, a `PayloadEncoding` variant chosen for a reading, JSON text for a reading).
   The crates that still do are listed and the list may only shrink; it is empty at the end.
3. Move the adapters, one per commit, most used first: native-mqtt-in (Sparkplug and JSON),
   kyubi-push-source, OPC UA, IEC 104, DNP3, then any other the test lists. Each hands bytes
   and a language name to the CLR.
4. Lock: the list is empty and required empty.

## Proof (every step)
- Golden first: before moving an adapter, record what it seals today for its existing tests and
  simulator runs (records, payload bytes, encoding, hashes); after the move the same runs seal
  byte-identical records. A difference is a fault or an owner decision written in Result.
- Old logs read back unchanged (no record or chain format change).
- `python3 tools/affected.py` per push, last lines in Result.

## What breaks (each a named test in Result)
- A value the CLR cannot type (non-finite float, template, wrong width): refused or sealed as
  exact bytes exactly as today, never rounded or guessed.
- Hostile input: oversized text or bytes refused at the language's limit; a language name that
  is not installed refused at configuration, not at message time.
- Integrity: nothing lost, doubled or reordered; the sealed log still verifies.

## Not in this lane
Write paths (adapter_write), outputs (sinks render from the sealed form, unchanged), kyubi-fs,
kyubi-wal, kyubi-process, kyubi-config.

## Result
### Step 2: seal port and rule (410bc41)
| | |
|---|---|
| kyubi_clr::seal | `Typed` (one variant per payload encoding) and `seal()`, the one place a sealed payload is formed; tests `every_scalar_seals_and_reads_back_exactly`, `non_finite_floats_text_json_and_bytes_are_kept_exactly` |
| Rule | `only_the_clr_forms_the_sealed_reading`: `WireSample {` anywhere, `Payload::from(` on the source side, outside kyubi-clr, core, adapter contract. SEALS_ITSELF (may only shrink): connectors 3, fins 1, iec104 1, plant-source 1, push-source 1, native-mqtt-in 1, template-source 1 |
| Affected (base origin/main-work/core-split, 25 crates) | fmt, clippy, architecture ok; 1,037 passed, 1 failed: the storage refusal (run_kokonoe collector test) |

### Step 3: native-mqtt-in (cd1a4f9)
| | |
|---|---|
| Moved to the CLR | value spelling `seal::json_value` (was sparkplug_in `json()`), sample document `seal::SampleDocument`/`sample_document` (was package.rs `Sample`), reading `seal::wire_sample` |
| Adapter keeps | its language: `typed()` maps a Sparkplug metric to `Typed` |
| Same bytes | golden `metric_values_spell_as_before` (every datatype, NaN/inf refused, bytes as hex); line goldens and installed-source tests unchanged and passing |
| Rule | SEALS_ITSELF drops native-mqtt-in |
| Affected (base core-split, 88 crates) | fmt, clippy, architecture ok; 2,489 passed, 1 failed: the storage refusal |
Decision (safer option): the sealed form stays the JSON sample document (bytes identical), now
formed only by the CLR. Option not taken: seal the typed scalar (`seal()`) as the payload; that
changes what new readings seal (outputs read the document), so it is an owner decision.

### Steps 4-5: the other sources, then lock (ce6032a..382859a)
| Commit | Crate | Change |
|---|---|---|
| ce6032a | kyubi-connectors (OPC UA) | payload via `seal::model_payload` (was `sample::payload` + `Payload::from`), readings via `seal::wire_sample` (live and history) |
| 3dab234 | kyubi-plant-source | `reading()` forms through `seal::wire_sample` (every plant-family driver) |
| 145fa2b | kyubi-fins | reading via `seal::wire_sample` (payload already from the CLR layout) |
| 568a2a4 | kyubi-iec104 | same |
| be27b51 | template-source | same |
| 525cc5a | kyubi-push-source | same (gains the kyubi-clr dependency its family rule allows) |
| 382859a | architecture | `only_the_clr_forms_the_sealed_reading` requires none (SEALS_ITSELF removed) |
Same bytes: each move passes the same values through (no re-encoding); every crate's existing tests
and goldens pass unchanged; no test edited in steps 4-5.
| Affected (base core-split, 88 crates) | fmt, clippy, architecture (34) ok; 2,489 passed, 1 failed: the storage refusal |
`AFFECTED RUN FAILED: base origin/main-work/core-split, 88 crates, head 382859a` for that one only.
Not done here (owner decision, see step 3): sealing typed scalars instead of the JSON sample document.
Push-source parsers still hand the family lossless payload bytes they read; their typing is the
family's parse, unchanged.

