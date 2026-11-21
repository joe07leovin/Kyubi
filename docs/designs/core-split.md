# Core split: a small contract, features in their own crates

Owner 2026-11-20: "we do the proper way". Chosen over fixing the CLR first (option a).

## Measured state (main eeb5a386, 72 crates)

A change to a crate reaches this many other crates (reverse dependency closure):

| Crate | Reached | Note |
|---|---|---|
| kyubi-core | 69 | 17,700 lines, 56 files |
| kyubi-fs | 63 | later lane, same method |
| kyubi-wal | 53 | later lane |
| kyubi-process | 53 | later lane |
| kyubi-config | 47 | later lane |

After the split (branch main-work/core-split, 83 crates; Result 3e has the full table): a change to
kyubi-core (7,958 lines, the contract only) reaches 77; a change to a feature reaches only that
feature's users: business 18, commands 23, rules 23, context 49, history 8-12.

Every night run tested 64-72 crates, because every lane touched kyubi-core and almost every
crate depends on it.

The knot: `record.rs` is one closed enum of every record kind (rules, business, commands,
context, gap recovery, source lifecycle, ...). The core must know every feature, and adding a
feature edits the core. Links measured between core modules (by `crate::` paths and root
re-exports): the contract points down into every feature group; three cycles between groups.

## Target

```
┌───────────────────────────────────────────────┐
│ roles · readers · sinks · screens · rules     │
│   depend only on what they use                │
├───────────────────────────────────────────────┤
│ feature crates (each owns its record kinds)   │
│   adapter contract (+ operations)             │
│   business ──► commands   (declared, one way) │
│   rules (+ alarm) · context · history         │
├───────────────────────────────────────────────┤
│ leaves: retry · credentials · presentation    │
├───────────────────────────────────────────────┤
│ kyubi-core: the contract (~4,600 lines)       │
│   ids · time · channel · reading · envelope · │
│   chain · log · gap · error · ports           │
│   kinds registry (data) · names no feature    │
└───────────────────────────────────────────────┘
```

Groups (module -> crate). Names of the new crates are the builder's, neutral, `kyubi-<what>`:

| Group | Modules |
|---|---|
| core (stays) | id, time, channel, reading, record (header only), envelope, log, event, gap, measurement, error, encoding, chain, ports, translation, testing, kinds, import (the log's own import plan and receipt; the `LogImport` port names it), source_lifecycle and source_position (the core's `Source` port events and the log's seal observer name them; their kinds 12 and 16 stay core records), alarm (the minimal damage report the core's own `AlarmSink` port carries; rule alarms with states, shifts and acknowledgement belong to the rules crate, never here) |
| adapter contract | kyubi-adapter-contract (its own tier: the core and leaves; features may use it): adapter, adapter_source, adapter_sink, adapter_write, adapter_capabilities, adapter_versions, connection_setup, configuration (with the host-defaults build step), installed_sources, device_identity, discovery, inspect, fault_control, operations, kokonoe_position (the delivery bookmark), submission (identity and delivery primitives of submitted entities), runtime_config (opened: it owns kind 11). credentials is the leaf kyubi-credentials it depends on |
| business | business, business_action, business_action_audit, business_execution, business_presentation |
| commands | command, command_execution |
| rules | rules |
| context | context, context_rows, context_audit, access_audit |
| history | kyubi-history-contract: gap_recovery and the planning and dedupe rules a source follows (sources and outputs depend on this, never on the feature); kyubi-history: pending gaps of a log, their plans, planner settings from the planning policy (host side). Import stays in the core (the core's `LogImport` port and the WAL use it); kokonoe_position is the delivery bookmark the sink host and the MQTT output keep, so it goes with the adapter contract, not history; `TimeSpan` is a core time type |
| leaves | kyubi-retry: retry; kyubi-presentation: presentation (quality words) and appearance. credentials and runtime_config are used by adapter-contract modules still in the core (adapter, adapter_source, connection_setup; operations), so they leave with the adapter contract: credentials as a leaf it depends on, runtime_config (it owns record kind 11) with it |

The builder confirms each module's group from its real uses before moving it; a module whose
uses say otherwise is moved where its uses say, and the table here is corrected in the same
commit.

## Step 1: open records (the post office)

Stored form today, unchanged by this design:

```
id(8) ‖ prev_hash(32) ‖ kind(u8) ‖ body ‖ [site ext] ‖ hash(32)
hash = SHA-256( ENVELOPE_TAG ‖ id ‖ prev_hash ‖ kind ‖ body ‖ [site ext] )
```

```
┌──────────────────────────────────────────────┐
│ log readers: kind() sorts without opening;   │
│              decode::<T>() opens, if asked   │
├──────────────────────────────────────────────┤
│ feature crates: RecordKind { code or name,   │
│   version, encode(body), decode(body) }      │
├──────────────────────────────────────────────┤
│ kinds table (data): code -> name, owner;     │
│   255 = named kind (name + version follow)   │
├──────────────────────────────────────────────┤
│ kyubi-core: seal · chain · verify over bytes │
│   never decodes a body; own kinds only:      │
│   reading, gap, tombstone, check             │
├──────────────────────────────────────────────┤
│ log on disk: bytes unchanged                 │
└──────────────────────────────────────────────┘
```

1. Seal: a feature encodes its body to bytes; the core seals kind + body and hashes exactly as
   today. Same bytes, same hashes.
2. Verify: the core hashes the stored bytes and checks the chain without decoding any body, so
   a log holding kinds this build does not have still verifies.
3. Read: `kind()` is free (filter without decoding: also a speed win for rules replay and
   screens). `decode::<T>()` runs the owning crate's decoder. An unknown kind is shown as
   "unknown kind N (not installed)", kept, copied on export unchanged, never dropped.
4. Site extension: it sits after the body today, so only a decoder knows where the body ends.
   New writes carry the site in the frame header before the body; the old layout stays
   readable through one reader of the old format (log data stays readable; this is not a
   config shim).
5. Codes: built-in kinds keep their u8 codes. The code -> owner table is data (`kinds.toml`),
   unique and owner-checked by a test. New features and packages use 255 + name + version: no
   central numbering, no closed list.
6. Versions: each kind carries its version; its own decoder reads older versions or refuses
   with a reason. The core does not decide.

## Step 2: the three cycles

| Cycle | What it is | Fix |
|---|---|---|
| adapter <-> operations | operations (status snapshots) uses adapter_sink and adapter_versions; adapter uses operations | operations moves into the adapter contract: it is the adapter's own evidence |
| configuration <-> backfill | configuration holds backfill sizes; backfill reads its default from configuration | backfill owns its settings and default; history converts the planning settings (`backfill::config_of`); one way, history -> configuration (revised 2026-11-21: the earlier direction blocked moving history before the adapter contract) |
| adapter -> business_presentation | adapter declarations carry an optional business section and its error type | adapter declarations carry an open list of sections; business registers its section the same way kinds register; adapter does not name business |

A crate above may use any number of feature crates. A feature may use another only one way and
only when listed (today: business -> commands; history -> history contract). Two features that
need each other mean a shared idea belongs lower (core or a leaf) or the joining belongs higher
(the role).

Adapters and infrastructure (reviewer, must-fix before merge): an adapter (native-*, installed
packages, the adapter crates) depends on the core and the adapter contract, and on a feature's
contract only where it speaks it as its own input or output (listed, may only shrink: outputs
rendering context and gap recovery, the OPC UA source recovering gaps, the write package taking
commands, the mapping screens showing context, the business packages speaking business). The
infrastructure hosts (fs, wal, process, config, security, protocol, the sink and source hosts,
the push and plant source families, the HTTP sink) depend on no feature crate. The delivery host
learns which kinds need which sink capability and version from the owners it is passed
(`KindOwner::gate`, data from each kind's owner); the context capability for packages
(declaration, reported versions, context documents) is kyubi-sink-context, an output-side
library. No crate re-exports a core-family crate; other re-exports are listed and may only
shrink.

## Step 3: order (green at every step, one commit each)

```
3a rules first: architecture tests + "still in the core" list that may only shrink
3b untangle the 3 cycles (still one crate)
3c open records (still one crate); old-log test byte for byte
3d move out, smallest reach first: business, commands, rules, context, history,
   leaves, adapter contract last; every import fixed in the same commit; no forwarding
   re-exports left behind
3e lock: list empty and required empty; core size cap; reach table measured
```

## Rules (architecture tests, written in 3a)

1. kyubi-core names no feature: no feature module, no feature record kind, no feature word in
   record.rs, ports.rs, envelope.rs.
2. Core size cap (lines of Rust, measured in 3e, set just above it); over the cap needs a brief.
3. Feature crates depend on the core and leaves only; feature -> feature only from a declared
   list in the test (business -> commands).
4. No cycles, from `cargo metadata`.
5. A record kind is decoded only by its owning crate.
6. `kinds.toml`: codes unique, every owner is a workspace crate that registers that kind.

## Proof

- Every existing test passes untouched, except import paths.
- A log written by main before the change reads back and verifies byte for byte, every record
  decodes to the same value.
- A log with a kind not installed verifies; the kind is shown unknown, kept, exported unchanged.
- Hostile: body that lies about its length -> refused, the log still verifies up to it; named
  kind with an oversized name -> refused at the limit; code collision in `kinds.toml` ->
  refused at load.
- Reach table measured after: target business ~7, rules ~4, retry ~5, adapter contract ~34.
- Rules replay on the laptop case, filtering by kind: before and after.
- Night run time before and after (tasks/lanes/rules-speed.md laptop section format).

## Later, same method

kyubi-fs (63), kyubi-wal (53), kyubi-process (53), kyubi-config (47); then the CLR fix (only
the CLR turns a wire value into a Kyubi value; readers and families carry bytes and a
language name).
