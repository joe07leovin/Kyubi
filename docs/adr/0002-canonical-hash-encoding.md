# ADR 0002: Canonical hash encoding (v1)

> **Current development format (2026-11-10, task 002):** channels and command targets
> encode the adapter ID as length-prefixed UTF-8 text, replacing the closed protocol byte.
> Source origins bind that same adapter text. Native value decoding belongs to adapters;
> payload encodings are neutral and code 15 is not accepted. This is an intentional
> development-format break: old logs/IDs are not migrated or accepted through aliases.
> Independent reference fixtures were regenerated with `tools/kat/kat.py`.
> Historical amendments below describe their original rationale; this note supersedes
> their protocol-byte/native-payload representation.


- **Status:** Accepted
- **Date:** 2026-10-29
- **Amended:** 2026-10-29, amendments 1 to 5 (below), before any real data existed; 2026-11-01, amendments 6 to 8, additive only
- **Renamed:** 2026-10-29, the project was renamed from Rosetta to Kyubi; names in this ADR are updated, its number and history are kept.

## Context

Every envelope's hash is SHA-256 over its contents, and each envelope carries
the previous envelope's hash. The bytes fed to SHA-256 must therefore be
exactly reproducible forever: by this code after any refactor, by the WAL on
replay years later, and by an independent auditor. Serializers such as serde
formats or bincode do not promise a stable byte layout across versions, so a
library upgrade could silently change every hash and break every log.

## Decision

The hash input is a hand-written, versioned encoding, implemented once in
`kyubi-core/src/encoding.rs`.

### Primitives

| Value | Encoding |
|---|---|
| `u8` / enum | one byte; enums use their explicit `repr(u8)` code |
| `u32` | 4 bytes, big-endian |
| `u64`, `i64` | 8 bytes, big-endian (two's complement for `i64`) |
| hash (`Hash32`) | 32 raw bytes |
| bytes, text | `u64` big-endian length, then the bytes (text as UTF-8) |
| `Option<T>` | `0x00` for none; `0x01` followed by `T` for some |

Length prefixes are `u64`, not `u32`, so no length can overflow its prefix and
encoding can never fail.

### Layouts

Each hash input starts with a length-prefixed domain tag, so an envelope hash
can never equal a channel id hash.

- **ChannelId:** `"\x73elvedge.channel.v1"`, device (text), adapter ID (text), address (text).
- **Genesis** (the first envelope's `prev_hash`): `"\x73elvedge.genesis.v1"`, then the `LogId`.
- **LogId:** edge id (text), log kind (`u8`).
- **RecordRef:** `LogId`, then seq (`u64`).
- **Envelope:** `"\x73elvedge.envelope.v1"`, id (`u64`), prev_hash (32 bytes),
  record kind (`u8`), then the record body:

| Record (code) | Body |
|---|---|
| `RawPayload` (1) | device (text), adapter ID (text), address (text), payload encoding (`u8`), payload (bytes), run (`u64`), t_wall (`i64`), t_mono (`u64`), t_origin (`Option<i64>`), source_id (`Option<text>`), source_quality (`Option<SourceQuality>`: class (`u8`), then native (`Option<u32>`)), late (`Option<LateDelivery>`: operator (text), then reason (text)) |
| `DataGap` (2) | channel id (32 bytes), cause (`u8`), last_seen (`i64`), detected_at (`i64`) |
| `CheckResult` (3) | subject (`RecordRef`), check id (text), outcome (`u8`) |
| `Tombstone` (4) | subject (`RecordRef`), reason (`u8`), actor (text), note (text) |

### Enum codes

| Enum | Codes |
|---|---|
| `PayloadEncoding` | F32Be 1, I16Be 2, U16Be 3, Json 4, Bytes 5, F64Be 6, I32Be 7, U32Be 8, I64Be 9, U64Be 10, I8 11, U8 12, Bool 13, Utf8 14 |
| `RecordType` | RawPayload 1, DataGap 2, CheckResult 3, Tombstone 4 |
| `CheckOutcome` | Pass 1, Flagged 2 |
| `TombstoneReason` | OperatorCorrection 1, ConfigError 2, DuplicateDelivery 3, TestData 4 |
| `LogKind` | Raw 1, Derived 2 |
| `QualityClass` | Good 1, Uncertain 2, Bad 3 |
| `GapCause` | Disconnected 1, Silence 2, Overflow 3, Downtime 4, EncodeFailure 5 |

Codes are never renumbered or reused once real data exists, including codes of
retired variants. A new variant takes a new code; that is compatible with v1
because old records keep their bytes. `TombstoneReason` is `#[non_exhaustive]`.

### Channel identity

`ChannelId` covers device, protocol and address only:

- **Changing a channel's address creates a new `ChannelId`.** History under the
  old address stays under the old id; linking the two is a configuration
  concern, not a hash concern.
- **Changing a channel's payload encoding keeps its `ChannelId`** (so a
  misconfigured encoding can be fixed) but changes the hash of every envelope
  written afterwards, because the encoding is part of the `RawPayload` body.

### Changing the encoding

Any change to a primitive or layout above is a new encoding version: a new
domain tag (`kyubi.envelope.v2`), a new ADR, and a replay path that still
verifies v1 envelopes. It is never an edit to v1.

### Verification

- `crates/kyubi-core/tests/known_answer.rs` pins both genesis values of
  `pbg-salts-edge01`, the `ChannelId`, and six chained envelopes in
  `pbg-salts-edge01/raw` with their storage bytes: one of each record kind
  (the raw payload carrying both source fields), a raw payload with every
  optional field absent, and a late raw payload in `F64Be`.
- The expected values come from `tools/kat/kat.py`, an independent
  standard-library Python implementation of this ADR. `tools/kat/README.md`
  explains how to regenerate them and when not to.
- **The constants are frozen from the first real data onwards.** If a
  known-answer test fails, the encoding changed: fix the bug or start a new
  version. Never update the constant. The only regenerations are amendments
  1 to 4, all made before any real data existed.

### What the chain alone cannot detect

Rewriting an envelope and recomputing its hash breaks the link of the next
envelope, so `verify` reports it. Rewriting or truncating the **tail** leaves a
chain that is still valid. It is only detectable against a `ChainHead` (id and
hash) stored somewhere the attacker cannot reach. Therefore:

- `verify_from(head, envelopes)` checks a chain against a trusted head.
- The read-only API returns the current head with every response. Consumers
  such as KairOS store it with their bookmark; if a later head does not extend
  the stored one, the tail was rewritten or truncated.
- Stronger guarantees (signing, external anchoring) are out of scope for v1.

## Consequences

- Hashes are reproducible from this document alone, in any language.
- A chain verifies only as the log it was sealed for.
- Field order and codes are frozen; adding a field to an existing record kind
  requires v2.
- The encoder is a little more code than deriving a serializer, and every new
  record field must be added to the encoder, this ADR, `kat.py` and the
  known-answer test together.

## Amendment 1: logs, genesis and references (2026-10-29)

**Change.** Made together, so encoding v1 changed exactly once:

1. **Genesis is bound to the log.** The first envelope's `prev_hash` was 32
   zero bytes for every log. It is now
   `sha256(len-prefixed "\x73elvedge.genesis.v1" ‖ LogId)`.
2. **Logs have a structured identity.** `LogId { edge: EdgeId, kind: LogKind }`
   with `LogKind` codes Raw 1 and Derived 2, displayed as `<edge>/raw` and
   `<edge>/derived`.
3. **Subjects are references.** The `subject` of `CheckResult` and `Tombstone`
   changed from a bare `u64` id to a `RecordRef` (`LogId` and seq).

**Reason.** ADR 0004 gives each edge its own chain and the cloud one log per
edge plus a derived log per edge. With a shared all-zero genesis, any edge's
chain would verify as any other's, so logs could be swapped or spliced without
detection. A bare id is ambiguous once records in one log refer to records in
another.

**Effect.** All envelope hashes and storage bytes changed; the `ChannelId`
encoding did not. The known-answer constants were regenerated once with
`tools/kat/kat.py`, updated from this ADR. No real data existed, so no log was
affected. From the first real data onwards the constants are frozen.

## Amendment 2: source message id and source quality (2026-10-29)

**Change.** Two optional fields are added to the end of a `RawPayload`
body, after `t_origin`:

- **`source_id`** (`Option<text>`): the identity the sender gave the
  reading, 1 to 64 printable ASCII characters (`!` to `~`), unique within one
  edge's raw log (the sender's responsibility). UUIDs (36 characters) fit and
  are the front door's default.
- **`source_quality`** (`Option<SourceQuality>`): the class the source
  reported (`QualityClass`: Good 1, Uncertain 2, Bad 3), then the source's
  own code, `native` (`Option<u32>`), kept unchanged for traceability.

A new primitive, `u32`, is added (4 bytes, big-endian).

**Rules.**

- **Absent is distinct from every present value**, for both fields, by the
  option tag; a reading whose source said nothing has no quality, which is
  not the same as Good.
- **`QualityClass` codes are never renumbered or reused**, like every other
  enum code here; a new class takes a new code.
- **`native`'s meaning depends on the channel's protocol**, which the reading
  already records: an OPC UA `StatusCode` carried as is (its two severity
  bits give the class: `00` Good, `01` Uncertain, `10` and `11` Bad), a
  Modbus exception code, the optional `status` of a front-door message.

**Reason.** Deduplication of re-sent readings (front door, ADR 0005; MQTT
and Sparkplug redeliveries) must survive a restart, so the sender's id must
be in the log. Kyubi Host (ADR 0006) must publish the quality the source
reported, traceable to the sealed record. Both are properties of a reading,
so they belong in the reading, not in its payload (which stays exactly the
bytes received) or in a separate record.

**Effect.** Raw payloads grow by 2 bytes when both fields are absent (about
45 bytes with a UUID and a quality). All envelope hashes and storage bytes
in the known-answer tests changed once more, and so did the WAL's frame
fixture; genesis, the `ChannelId`, the segment header and the manifest did
not. A fifth fixture pins the encoding of both fields absent. No real data
existed. From the first real data onwards the constants are frozen.

## Amendment 3: payload encodings, gap cause, late readings (2026-10-29)

**Status.** Accepted and applied in M2 step 2: the layout and code tables
above include it, and the known-answer constants were regenerated.

**Change.** Made together, so the known-answer values are regenerated only
once more:

1. **New `PayloadEncoding` codes** (additive; existing codes and hashes are
   unchanged):

   | Code | Name | Payload bytes |
   |---|---|---|
   | 6 | `F64Be` | IEEE 754 64-bit float, big-endian, bit pattern kept |
   | 7 | `I32Be` | signed 32-bit integer, big-endian |
   | 8 | `U32Be` | unsigned 32-bit integer, big-endian |
   | 9 | `I64Be` | signed 64-bit integer, big-endian |
   | 10 | `U64Be` | unsigned 64-bit integer, big-endian |
   | 11 | `I8` | signed 8-bit integer |
   | 12 | `U8` | unsigned 8-bit integer |
   | 13 | `Bool` | one byte: `0x00` false, `0x01` true |
   | 14 | `Utf8` | UTF-8 text, no length prefix (the payload is already length-prefixed) |

2. **`DataGap` gains a cause.** Its body becomes: channel id (32 bytes),
   cause (`u8`), last_seen (`i64`), detected_at (`i64`). `GapCause` codes:
   Disconnected 1, Silence 2, Overflow 3, Downtime 4 (ADR 0007).

3. **`RawPayload` gains `late`** at the end of its body, after
   `source_quality`: `Option<LateDelivery>`, which is operator (text), then
   reason (text), both non-empty. It is present only on a reading an
   operator pushed in from a sidecar's dead-letter table, outside the
   front door's dedup window. It means "stored as new, but it may duplicate
   a reading stored earlier" (ADR 0005, open question 4).

**What "exactly as received" means.** A payload holds the value exactly as
the source sent it, re-encoded losslessly where the protocol's own form is
not one of our encodings. The value, its type and every bit (NaN payloads,
negative zero) survive. Only the byte layout may differ: OPC UA sends a
Double as eight little-endian bytes inside a Variant, and we store the same
eight bytes big-endian as `F64Be`. Where no lossless scalar form exists
(arrays, structures, dates, null values), the protocol's own bytes are
stored as opaque `Bytes`, interpreted only by the adapter. A front-door JSON value is stored as given in its
declared encoding. Nothing is rounded, scaled or converted between types.

**Reason.** OPC UA's most common types (Double, Int32, Boolean, String) had
no encoding. A gap must say whether the source was unreachable, quiet,
discarding data, or not being read because Kyubi was down, because each
calls for a different response. A late
reading must carry its flag in the sealed record, or the warning can be
lost.

**Effect.** Every `DataGap` hash and every `RawPayload` hash changes (one
more option tag per raw payload). The known-answer constants, `kat.py` and
the WAL frame fixture are regenerated once, in M2 step 2. Genesis, the
`ChannelId`, the segment header and the manifest do not change. Tagged
release `v0.1.0-m1` used the previous layout, but no real data was ever
written with it. From the first real plant data onwards the constants are
frozen.

## Amendment 4: project rename (2026-10-29)

**Change.** With the project rename (note at the top), the three domain
tags were renamed to carry the new name; nothing else in the encoding
changes. They are now `\x73elvedge.envelope.v1`, `\x73elvedge.channel.v1` and
`\x73elvedge.genesis.v1`. The WAL file magics changed at the same time to
`SWLF`, `SWLS`, `SWLM` and `SWLA` (ADR 0003).

**Reason.** A domain tag names the encoding it belongs to. Keeping the old
name would leave it in every hash forever; changing it later would need
encoding v2 and a replay path for v1. No real data exists yet, so renaming
now costs one regeneration and nothing else.

**Effect.** Every hash changes: both genesis values, the `ChannelId`, every
envelope hash, and the storage bytes that contain them. The WAL frame,
segment header and manifest fixtures change too (new magics). Layouts,
field order, enum codes and the version (`v1`) are unchanged. The
known-answer constants were regenerated once with `tools/kat/kat.py`,
updated to the new tags and magics. Logs written before the rename (tests
only) can no longer be opened. From the first real data onwards the
constants are frozen.

## Amendment 5: gap cause EncodeFailure (2026-10-29)

**Change.** A new `GapCause` code: EncodeFailure 5, for a value the
connector received but could not re-encode for storage (ADR 0008).

**Effect.** None on existing bytes: a new code is additive, like any new
enum variant here. No hash, fixture or known-answer value changes.


## Amendment 7: mapping provenance (2026-11-01)

**Change.** Additive. New `RecordType` code 7, `MappingChangeProvenance`: the body of a
`MappingChange` (code 5, unchanged) followed by transaction, bundle and content digest (SHA-256 of the
stored mapping, hex), each `text`. Code 5 records already sealed still decode and encode as before;
new imports seal code 7 (review W06). **Effect.** None on existing bytes.


## Amendment 6: late backfill and GapRecovery (2026-11-01)

**Change.** Additive only (ADR 0015, decisions 1 and 2):

1. **`late` gains a second kind.** The option tag of `late` may now be `2`:
   `0x02` followed by a `RecordRef` (the `DataGap` the value was recovered
   for), meaning source = backfill. Tag `1` (operator, reason) is unchanged.
2. **New `RecordType` code 6, `GapRecovery`.** (ADR 0015 says 5, but 5 has
   been `MappingChange` since ADR 0009; codes are never reused.) Body: gap
   (`RecordRef`), recovered (`Option`: count (`u64`, at least 1), first
   t_origin (`i64`), last t_origin (`i64`)), outcome (`u8`, then a reason
   `u8` unless Full).
3. **Enum codes.** Outcome: Full 1, Partial 2 (+ reason), NotRecoverable 3
   (+ reason). Partial reason: CutShort 1, BadResult 2, Failed 3.
   NotRecoverable reason: NoHistory 1, TooOld 2, Unencodable 3.

**Effect.** None on existing bytes: known-answer fixtures 1 to 6 are
unchanged, and three are added (7 backfilled raw payload, 8 `Partial`
recovery with values, 9 `NotRecoverable` with none), values from `kat.py`.
A decoder before this amendment rejects tag 2 and code 6; it never misreads
an old record.

## Amendment 8: durable dedupe conflicts in GapRecovery (2026-11-01)

(Asked for as "amendment 7"; 7 is mapping provenance, so this is 8.)

**Change.** Additive. New `RecordType` code 8, `GapRecoveryDedupe`: the
body of a `GapRecovery` (code 6, unchanged) followed by what dedupe saw
during that recovery (ADR 0015, decision 3):

- skew duplicates (`u64`): history values skipped because a stored value
  of the channel has the same payload at a source time up to
  `dedupe_skew_ms` away, but not the same one (exact matches are not
  counted);
- conflicts (`Option`): count (`u64`, at least 1), then the first conflict:
  channel id (32 bytes), the recovered value's payload encoding (`u8`),
  stored source time (`i64`), stored payload (bytes), recovered source
  time (`i64`), recovered payload (bytes).

**Rules.** A recovery that read history seals code 8, with conflicts
absent when there were none (0 is recorded, not left unknown). A gap
closed without reading (`NotRecoverable`) still seals code 6. Code 6
records already sealed decode as before, with no summary.

**Limits.** Only conflicts seen during that recovery: history values it
read, compared with the readings stored in the widened span and the
values sealed earlier by the same worker. A conflict that appears later
(a live value stored after the recovery) is not recorded. Only the first
conflict is kept in full; the rest are counted. The stored value's own
encoding is in its record; it differs from the recorded one only if the
channel's encoding was changed.

**Effect.** None on existing bytes: known-answer fixtures 1 to 9 are
unchanged; fixture 10 adds a code-8 recovery (`Full`, two values, one
skew duplicate, two conflicts), values from `kat.py`. A decoder before
this amendment rejects code 8; it never misreads an old record.

## Amendment 9: approval basis and ApprovedBy variants in MappingChange (2026-11-02)

**Change.** Additive. Two additions to the `approved` entry in a `MappingChange` (code 5) or `MappingChangeProvenance` (code 7) body, appended after the existing per-tag approval kind:

1. **`basis`** (`u8`): the approval basis the reviewer selected. Codes: PandId 1, LoopCheck 2, NameAndUnitMatch 3, VendorDocument 4, Other 5.
2. **`ApprovedBy` extended**: two new kind codes for the existing per-tag approval kind field: BulkFilter 6 (a filter other than the Equipment summary was applied to a bulk answer) and Template 7 (approval was made via a template reference asset). Codes 1 to 5 (row, equipment summary, site rule, declined via equipment summary, declined) are unchanged.

One new KAT vector covers a `MappingChange` body with each new code. The amendment is additive and must not change existing fixtures.

**Reason.** ADR 0009 decisions 3 (approval basis) and 4 (bulk_filter and template in ApprovedBy) were decided together and extend the same encoded approval entry; a single amendment keeps the encoding change atomic and the KAT regeneration to one pass.

**Effect.** None on existing bytes: codes are never renumbered or reused; the new fields are appended. A decoder before this amendment that does not expect trailing bytes ignores them and never misreads an old record.

## Amendment 9 (2026-11-03): protocol-neutral command audit

Add LogKind Write = 4, text `<edge>/write`, and RecordType CommandAudit = 9.
No existing code, field, domain tag or known-answer byte changes. The dedicated
command chain keeps these new records out of existing telemetry logs. The
record body starts with a command event subtype (`u8`):

| Subtype | Body after subtype |
|---|---|
| Requested (1) | command ID (text), target device (text), adapter ID (text), address (text), payload encoding (`u8`), native Int16 value represented as `i64`, requester (text), issued time (`i64`), expiry (`i64`), gateway receive time (`i64`), reason (text), requested policy digest (32 bytes) |
| Approved (2) | command ID (text), request (`RecordRef` in Write log), approver (text), review time (`i64`), policy digest (32 bytes), observation (`RecordRef` in same edge's Raw log), observed channel ID (32 bytes), observed Int16 value represented as `i64`, observation receive time (`i64`) |
| Rejected (3) | command ID (text), request (`RecordRef` in Write log), gateway actor (text), review time (`i64`), refusal (`u8`) |

The first typed value profile is Int16 (`I16Be` encoding code 2). Target protocol
is not restricted to OPC UA; native address syntax is validated by the adapter.
Request IDs are 1–64 printable ASCII characters. Target addresses are bounded
to 4096 bytes; device/actor names to 128 bytes; reason to 512 bytes without
control characters. An expiry must follow issue time. Native values decoded
from `i64` must fit Int16. Approval observation time cannot follow review time.

Refusal codes: KillSwitch 1, KillStateUnknown 2, Retained 3, NotAllowlisted 4,
RequesterDenied 5, PolicyChanged 6, Expired 7, FutureRequest 8,
LifetimeExceeded 9, ObservationUnavailable 10, ObservationStale 11,
OutOfRange 12, StepExceeded 13, RateLimited 14, ApprovalRequired 15,
ApproverDenied 16, SelfApproval 17, ObservationUnusable 18. Codes are never reused.
An approved observation is implicitly quality Good; unknown/uncertain/bad
quality cannot produce an approval. Raw RecordRef resolution verifies its provenance.

The policy digest identifies a retained, normalized policy revision; computing
and retaining it belongs to gateway configuration, not an untrusted sender.
Approval is a sealed review result, not evidence that a device was written.
Execution and confirmation subtypes are not reserved by this amendment.

The independent Python reference adds a Write genesis and four envelopes:
request demo-0001, its approval referencing Raw #12, request demo-0002 and its
kill-switch refusal. Expected bytes/hashes live separately in
`crates/kyubi-core/tests/fixtures/command-v1.txt`; existing vectors 1–10 stay
frozen and were checked unchanged. Unknown new types/subtypes fail closed in
readers that do not implement this amendment.


## Amendment 10 (2026-11-03): command execution and target ownership

Add `RecordType::CommandExecution = 10`. All existing codes, domain tags,
magic bytes and frozen raw/command known answers remain unchanged. Add
`CommandRefusal::TargetBusy = 19`; codes 1–18 retain their meanings.

After record type 10, encode `actor:text`, `at:i64`, then an event code:

| Code | Event | Remaining fields, in order |
|---|---|---|
| 1 | Attempt | id:text, approval:RecordRef, baseline:Observation |
| 2 | Result | id:text, previous:RecordRef, outcome:u8, optional native status:u32, note:text |
| 3 | Confirmed | id:text, previous:RecordRef, observation:Observation |
| 4 | IngressRefused | optional id (option tag + text if present), payload digest:hash32, reason:text |

Result outcome codes: Accepted=1 followed by native u32; Rejected=2 followed by
native u32; NotSent=3 and Uncertain=4 have no native field. Observation encodes
`raw RecordRef`, `ChannelId:hash32`, `native value:i64` (must fit Int16),
`received at:i64`. Good quality is implicit and required. Actor, note and reason
are nonempty, at most 128 UTF-8 bytes without control characters. Command IDs
retain amendment 9 bounds. References identify the Write chain and same-edge
Raw evidence; unknown codes, invalid references/values and extra bytes refuse.

The shared coordinator verifies predecessor references and lifecycle during
replay. Attempt persists one target claim; acceptance and uncertainty hold it.
Only a newer matching normal-source read-back or a definite NotSent/Rejected
result releases it. Missing native outcome after restart means Uncertain,
never permission to retry. Sequence defines order, not wall-clock monotonicity.

`tools/kat/kat.py` independently adds execution vectors 5–9 after the frozen
command vectors 1–4. `fixtures/execution-v1.txt` and its test cover stored bytes,
SHA-256 hashes, option encoding and native status without regenerating old data.

## Amendment 11 (2026-11-03): runtime configuration decisions

Add RecordType RuntimeConfig=11 in the raw chain. Existing encodings, domain
strings, magic bytes and known answers remain unchanged. Body fields in order:
`actor:text`, `at:i64`, optional previous digest (option tag + hash32), candidate
digest:hash32, optional bundle (option tag + text), optional import RecordRef
(option tag + RecordRef), outcome:u8, reason:text. Outcomes: Started=1,
Prepared=2, Activated=3, Rejected=4. Actor/reason are nonempty, at most 128 bytes,
without control characters; bundle is at most 64 nonempty bytes without controls.
An import ref must name a Mapping log. Unknown codes/invalid fields are refused.
The enclosing raw envelope is the decision's exact durable RecordRef.
An all-zero candidate digest on Rejected means unreadable/unknown input.

The runtime snapshot digest uses SHA-256 of `\x73elvedge-runtime-snapshot-v1\0`,
then five optional byte fields in order: configuration, mapping, site rules,
collection, bundle name. Each has a u8 presence tag, u64 BE byte length (zero
for absent), then bytes. Absent and present-empty are distinct. Credential
values never enter the audit record; config references/content contribute only
to its digest. The full revision remains in its existing immutable bundle.

Independent Python runtime vectors and `fixtures/runtime-v1.txt` cover the new
record's bytes/hashes without regenerating old fixtures. Older binaries cannot
decode type 11; readers must be upgraded with the collector.

## Amendment 12 (2026-11-03): source lifecycle and handover

RecordType SourceLifecycle=12: `actor:text`, `device:text`, `origin:hash32`,
`selected:hash32`, history:u8 (Legacy=0, ThisEpoch=1, Since=2 followed by raw
RecordRef), `at:i64`, transition:u8 (Opened=1, Closed=2 or Failed=3 followed by
raw opening RecordRef). Actor/device: 1..128 bytes, nonempty after trim, no
controls. Unknown codes or non-raw references are refused. The opening envelope
sequence identifies its worker RunId. RuntimeConfig adds Failed=5, Restored=6;
DataGap adds Reconfiguration=6. All existing codes and encodings are unchanged.

Source origin is SHA-256 of `\x73elvedge-source-origin-v1\0`, protocol:u8,
endpoint UTF-8 byte length:u64 BE, endpoint bytes. Independent Python fixtures
`source-v1.txt` cover origin, lifecycle/history, gap bytes and hashes; runtime
fixtures extend old vectors without changing their existing prefix. Readers must
be upgraded before using logs with type 12. Operational semantics: ADR 0024.

## Amendment 13: business observations (record code 13)

Code 13 is `BusinessObservation`, stored in the existing raw chain. Old record
codes, domain tags, genesis and envelope hashes are unchanged. This is not a
sensor channel, command or separate business WAL.

After the record code: scope, instance, entity kind, external ID (four ordinary
canonical text frames); source revision tag (0 = native text frame, 1 = raw
32-byte payload SHA-256); raw 32-byte config digest; optional source-update i64;
local receipt-time i64 milliseconds; operation u8 (0 upsert, 1 explicit deletion);
payload-kind u8 (0 JSON, 1 opaque bytes); canonical payload byte frame; raw
32-byte content digest. Text bounds are 1–512 UTF-8 bytes without controls;
payload bound is 1,048,576 bytes. Decoding validates revision/content hashes.
JSON syntax is validated at ingress, not by a JSON dependency in core.

Identity and content hashes retain the separate v1 submission domains from the
business wire contract. Configuration and receipt/advisory source times do not
create revisions. They remain sealed attribution of the first accepted delivery.

`tools/business-kat.py` independently emits native/JSON and content/opaque-byte
vectors; `tests/fixtures/business-v1.txt` freezes their canonical envelopes.
Existing vectors are neither regenerated nor changed.

## Amendment 14 (2026-11-05): business action request and review

RecordType BusinessActionAudit=14 introduces typed business decisions in a write
chain. Existing codes, domain tags and stored bytes stay unchanged. Older readers
cannot decode code 14 and must be upgraded before these records are written.
This adds no automatic business execution or migration of existing logs.

After code 14, the event tag is 1 (Requested), 2 (Approved), or 3 (Rejected).
Requested fields, in order: command ID text; scope, instance, entity kind and
external ID text; expected revision (0 + native text, or 1 + hash32); action text;
exact parameter byte frame; requester text; issued, exclusive expiry and local
receive time as i64; reason text; policy hash32. Resource/action identities use
the existing 1–512-byte bound without controls. Parameters use the existing
1,048,576-byte business bound; adapters validate their specific schemas and keep
credentials outside the parameters. Common command actor/reason/lifetime shape
rules apply. Retry comparison excludes only receive time.

Approved fields: original request RecordRef, reviewer text, decision time i64,
policy hash32, normal-source observation RecordRef. Rejected fields: original
request RecordRef, refusing gateway text, decision time i64, existing stable
CommandRefusal u8. Request references must name Write logs; approval observations
must name the same edge's Raw log. Decision actors use the existing command
1–128-byte bound, nonempty after trim and without controls. Unknown codes and
invalid references are refused. The application resolves referenced requests and
observations from verified WAL evidence and validates lifecycle ordering.

Approval records are produced by the pure local review rules; they are not
execution permits. Execution intent, ownership and vendor outcomes require the
separate business ledger milestone. The WAL engine already supports these typed
records without a new storage format or data directory migration.

`tools/business-action-kat.py` independently emits request, approval, refusal and
content-revision request vectors. `business-action-v1.txt` freezes their stored
bytes and envelope hashes. Existing known answers remain untouched.

## Amendment 15 (2026-11-05): business execution lifecycle

RecordType BusinessExecution=15 adds resource claims, outcomes and normal-source
confirmation in the separately owned business Write chain. Existing record
encodings and hashes stay fixed. Upgrade readers before writing code 15.

Common prefix after code 15: original request RecordRef, executor/reconciler text
(existing bounded command actor rules), local time i64, event u8. Events:

- Intent=1: approval RecordRef, baseline BusinessEvidence.
- Outcome=2: previous execution RecordRef, result u8. Accepted=1 carries an option
  tag and optional receipt text; Rejected=2 carries a fixed adapter code text;
  PreconditionFailed=3; Uncertain=4; NotSent=5 carries a fixed diagnostic text.
- Confirmed=3: previous execution RecordRef, independent BusinessEvidence.

BusinessEvidence fields: raw RecordRef, local received time i64, profile hash32,
revision (0 + native text or 1 + hash32), content hash32. Receipt/revision/code
text uses the existing business identity bound. References to predecessors must
name the request's Write log and follow its sequence; evidence must name the same
edge's Raw log and cannot have a receipt time later than this lifecycle event.
Unknown tags, invalid actors and invalid references fail decoding.

The application validates lifecycle transitions, resolves exact normal-source
records and resource ownership, and supplies the adapter's pure action-specific
readback matcher. Metadata alone does not prove WAL provenance or semantic
confirmation. Accepted and orphaned/uncertain attempts retain ownership. A newer
matching observation can reconcile an orphan intent; its confirmation must also
replay on subsequent restarts. No outcome causes automatic mutation retries.

`tools/business-execution-kat.py` and `business-execution-v1.txt` freeze independent
codec vectors for every event/result variant. They are encoding vectors rather
than a valid lifecycle transcript. Separate memory/WAL tests validate lifecycle
ordering, ownership, duplicate handling and close/reopen reconciliation.

## Amendment 16 (2026-11-30): counted gaps

**Change.** Additive. A `DataGap` (code 2) of cause `DiskLow` (gap cause 7, hole 57) carries
its count after the body: values (`u64`), receive time of the first and of the last value not
stored (`i64` each). New `RecordType` code 66, `DataGapCounted`: a `DataGap` body of any other
cause followed by the same count, for a gap that counted what it lost (the overflow gap of the
values set aside past `disk.set_aside_channels`).

**Rules.** A `DiskLow` gap is always sealed as code 2 with its count; code 66 with cause
`DiskLow` is refused (one value, one encoding). A gap of another cause with a count seals code
66; without one it seals code 2 exactly as before. Before this amendment an overflow gap's count
was dropped when sealed.

**Effect.** None on existing bytes: code-2 gaps of other causes keep their encoding and hash.
`kat.py` adds `counted_env1` (a code-2 `DiskLow` gap) and `counted_env2` (a code-66 `Overflow`
gap) on their own chain; earlier fixtures are unchanged. A decoder before this amendment keeps
code 66 as an unknown kind; it never misreads it as a gap without its count.

## Amendment 17 (2026-11-30): sealed write profiles

**Change.** Additive. New `RecordType` code 42, `FormatProfile` (owner kyubi-clr, the definitions
log only): the write profile an output writes under (hole 60), sealed when a signed contract
first pins it. Body: the profile's cite `id@version` (text), its digest (`hash32`, the SHA-256 of
the canonical form), then the canonical form (bytes, `u64` length then the bytes).

**The canonical encoding of a profile.** The profile document parsed (TOML) and written as JSON
in its declared field order (no whitespace, absent optional fields left out, maps sorted by key),
with its `label` emptied: the words a person reads never change what it means. A metrics profile
is followed, with no separator, by the quality table it writes from: the property name as a JSON
string, then `,<class>:<code>` per quality class in class order. The digest of that form is the
profile's fingerprint (`kyubi_clr::output::Compiled::digest`), which a contract pins and every
message cites (`kyubi-format`, `kyubi-contract`); the form is at most `max_canonical_bytes`
(config/output-formats.toml), so every profile that loads can be sealed.

**Rules.** A record whose digest is not its form's SHA-256, whose form does not open with a JSON
object whose `id` and `version` are its cite, or whose form is empty or over
`max_canonical_bytes` is refused by its owner; an oversized form is refused by its stated length,
before it is read. The digest is computed from the form, never taken from the writer.

**Effect.** None on existing bytes. `kat.py` adds `format_env1` and `format_stored1` (one
`FormatProfile` on its own chain in the definitions log); earlier fixtures are unchanged. A
decoder before this amendment keeps code 42 as an unknown kind.
