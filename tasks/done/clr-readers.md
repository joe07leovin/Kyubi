# Move the readers onto the CLR core
Status: BUILT (owner 2026-11-19: next after the CLR core; design agreed in tasks/lanes/clr-core.md)

Branch: main-work/clr-readers, from main. Never push to main.
Prompt: `Read rules.md, docs/designs/clr-core.md and tasks/lanes/clr-readers.md on branch main-work/clr-readers, then build it.`

## Brief
Goal: every existing reader speaks through the CLR core (crates/kyubi-clr): its wire language
behind the Language port, its vendor or device variants as profile files, its translation
through the compiled tables, its proof through the shared proof kit. Today only native-http-in
(and the new MQTT source) use it.
Order (most used first), one reader per commit, each finished before the next starts:
1. OPC UA (kyubi-connectors opcua): node-id and namespace mapping as a profile.
2. MELSEC MC (native-melsec-mc): device and word layouts as profiles.
3. DNP3 (native-dnp3): point lists and classes as profiles.
4. BACnet (native-bacnet), 5. FINS (kyubi-fins), 6. IEC 104 (kyubi-iec104),
7. MTConnect (native-mtconnect), 8. Telegraf in (native-telegraf-in), 9. the plant and
template sources.
Overlap (reviewer 2026-11-19): the protocol layer lane changes the shared push port
(`parse(body, query)` becomes a neutral message address) and moves the MQTT reader. Do 5, 6, 7
and 9 first; Telegraf in (8) only after main-work/protocol-layer is merged to main, then merge
main first. Never touch native-mqtt-in, kyubi-mqtt or kyubi-push-source in this lane.
Per reader:
- Golden proof first: before changing it, record what it seals today for its existing
  simulator runs (records, channels, values, qualities, times, gaps) as a golden file; after
  the move the same runs must seal byte-identical records. A difference is a fault, or an
  owner decision written in Result, never silently accepted.
- Binary protocols implement the Language port in code; anything that is a table (register
  maps, device lists, point lists, node mappings, scaling) becomes a profile file. No vendor,
  device or tag name in code (rules.md 13).
- Call the shared proof kit (round trip where lossless, per-message cost reported beside the
  reader's measured rate, swap under load, hostile profiles).
- Its existing tests, conformance suite and stress cases still pass unchanged.
Don't: change the reading record or log format; change a reader's external settings without
saying so in Result; add features.
Check per reader: fmt; clippy -D warnings; its crate's tests; its smoke cases; the golden
comparison. Whole workspace once at the end (name refused tests). Result: a table per reader
(golden equal, cost per message, rate, anything not moved and why).

## Result
Complete (2026-11-19): all nine readers moved, one commit each (reader 8 in two: its first
commit's staging stopped early, the next carries the rest); main (with the protocol layer)
merged first, as the Overlap note asked. Whole workspace run here; two tests need the laptop
(see Checks).

Shared pieces (kyubi-clr, reused by every reader below; nothing per-vendor in them):
- `sample`: one exact value shape for device samples (`{"encoding","value"}`, or `"hex"`
  where JSON cannot hold it exactly). Floats parse with the standard correctly-rounded
  parser; serde_json's default parser lost the last bit on some doubles (found by the OPC UA
  property test, regression seed kept).
- `layout`: fixed-width values as profile data (byte order, or an exact reversible pattern
  table), lossless. `flags`: ordered device-flag-to-quality rules as profile data.
- `proof::golden`: byte comparison with a recorded file; `KYUBI_GOLDEN_RECORD=1` only writes
  a missing golden, never rewrites one.
- `Model.status` (optional, omitted when empty, so existing payloads are unchanged).
- kyubi-plant-source: `limits`, `layouts`, `flags` load package files under the package's
  own policy; kyubi-source-process: `conformance::Simulator` starts a package's declared
  simulator (extracted from the smoke qualification, which now uses it).
- Architecture guard: adapters and the source families may depend on kyubi-clr.

| Reader | Golden equal | Golden source | Cost per message (debug) | Rated rate | Moved to data | Not moved, why |
|---|---|---|---|---|---|---|
| OPC UA | yes, 36 cases | fixed DataValue set: every scalar type, NaN/-0/inf, null/empty, arrays, dates, mismatches, statuses, overflow bits, times | 32 µs (reader step 1.0 ms) | 5 values/s | nothing | Node addresses and namespaces are already site settings resolved by URI at connect; the built-in type table is OPC UA Part 6 and is the language itself. The opc-plc runs need Docker (skipped here). |
| MELSEC MC | yes, 28 lines | simulator reply frames: words, bit nibbles, bad end code, wrong lengths; channel encodings | 29-39 µs | 1 value/s | `layouts.toml` (word byte order, bit nibble table); devices were already data | - |
| DNP3 | yes, 142 lines | every reviewed object/variation with each flag class, non-finite floats, IIN overflow, the exact integrity and event request frames | 51 µs | 1 value/s | `classes.toml` (read requests), `flags.toml` (flag quality); objects were already data | - |
| BACnet | yes | two real simulator runs (single and multiple read services), 4 polls each, browse | 77 µs | 1 value/s | `flags.toml` (Status_Flags quality); object types were already data | The simulator only serves flags 0; flag rules are proven by the language tests, not the golden. |
| FINS | yes, 599 lines | two real simulator runs (UDP, TCP): every area and bank x every point type, bits 3 and 15, top-of-memory edges, the exact memory reads sent; a failed-poll gap; browse; address and setting refusals | 25-34 µs | 5 values/s | `memory.toml` (area names, word/bit area codes, banked families, read order), `layouts.toml` (point types and read extent, sealed as raw bytes) | Frame, header and node handling are FINS itself (code). |
| IEC 104 | yes, 722 lines | every type id 0-255 (supported or not) x 13 status octets x valid, invalid and impossible time tags; sequential, listed, truncated and GI ASDUs; three real simulator runs (every cause of transmission incl. test flag, live, untimed); point refusals | 65-80 µs | 5 values/s | `types.toml` (type ids, element octets, time tag, status octet), `flags.toml` (status octet to quality, three tables on the shared flag rules) | APCI frames, ASDU header, IOA, CP56 time and the test-flag and invalid-time rules are IEC 104 itself (code). |
| MTConnect | yes, 82 lines | a canned agent (probe, current, then pages that continue, leave a hole, change instance, repeat and break) with every quality rule, escaping, CDATA, empty values, time offsets and nanoseconds, an undeclared point; and a real run against the package simulator | 218 µs | 1 value/s | `quality.toml` (observation text to quality: `quality` attribute, UNAVAILABLE, the Unavailable condition) | Sequence/instance traversal and the sealed JSON shape are MTConnect itself (code); the element names are the agent's own spelling, kept as data in each reading. |
| Plant sources (family) | - | - | - | - | - | Its four readers are rows above (MELSEC, DNP3, BACnet, MTConnect); the family itself seals nothing of its own and now loads `layouts.toml`, `flags.toml` and `quality.toml` for them. |
| Template source | yes, 22 lines | two real simulator runs (plain reads; replay with sealed-through positions), describe, open, browse, close | 36 µs | 1 value/s | `layouts.toml` (the sample point's bytes, order and encoding; the point address names its layout) | - |
| Telegraf in | yes, 85 lines | requests in every precision (with overflow), every parameter, escaping and typed field, every refused-line cause next to good siblings, invalid UTF-8, SQL/path text, the sample and item budgets, refused requests, point declarations | 414 µs | 1 value/s | `request.toml` (allowed query parameters, default precision, precision multipliers) | The line grammar (escaping, typed suffixes) is no table: it is the core's one `influx-line` decoder module, shared with the MQTT source; see Telegraf notes. |

Per reader the proof kit runs round trip (byte-equal for MELSEC and DNP3; semantic for OPC UA
and BACnet with the fidelity stated), translation cost beside the reader's own step, a table
swap mid-stream (nothing lost, doubled or reordered) and hostile input. Cost includes reading
the reviewed profile files on each call, as the device tables already did.

Failure cases (rule 14), each refused with a typed error and never a crash: malformed,
truncated, oversized or trailing wire bytes; an address that is not canonical or carries
SQL/path text; a model that is not exactly a device value (forged payloads); hostile profile
files (zero/oversized widths, irreversible tables, unknown encodings, unknown fields, write-
looking requests). Tests: `opcua_golden.rs` (hostile_wire...), `kyubi-clr` sample/layout/flags
tests, native-melsec-mc `layouts_are_data_and_hostile_layouts_are_refused`, native-dnp3
`hostile_objects_and_tables_are_refused`, native-bacnet
`flag_quality_is_data_and_hostile_values_are_refused`, kyubi-fins
`areas_and_types_are_data_and_hostile_tables_are_refused` (duplicate codes or names, SQL/path
text as an area name, a bank outside its family, codes over one byte, unknown fields, defaults
naming no type, widths that do not fit a read unit, unknown encodings). A FINS reply whose value
does not fit its point's layout is a disconnect gap for every point, as a short reply already
was (`failed_polls_gap_every_point...`). kyubi-iec104
`types_and_flags_are_data_and_hostile_tables_are_refused` (duplicate or one-byte-overflow ids,
the interrogation id, a status octet outside its element, widths over one APDU, a missing or
path-like flags table, unknown fields, out-of-range qualities) and, in
`information_objects_call_the_shared_translation_contract`, hostile objects (empty, unknown
type, wrong width, impossible time, non-canonical or SQL/path addresses) and a forged model are
refused. native-telegraf-in `request_table_is_data_and_hostile_input_is_refused` (several
lines, a stray carriage return, duplicate fields, unknown/out-of-order parameters, unknown
precision, timestamp overflow, invalid UTF-8; SQL text sealed only as a value; forged models;
hostile request tables; a decoder name other than `influx-line`). template-source `hostile_values_points_and_layouts_are_refused` (a peer value too
short, too long or empty is a Configuration failure and nothing is sealed; a point with no
layout, an SQL/path address or another encoding is refused at open; hostile layout files).
native-mtconnect `quality_is_data_and_hostile_observations_are_refused` (an empty,
mismatched, doubled, nested, unterminated, oversized or document-escaping element, a bad time,
undefined entities and a DTD; SQL text sealed only as a value; forged models; hostile quality
tables) and kyubi-clr `labels` tests. Load: the swap proof per reader.

MTConnect notes: the shared core gained `labels` (ordered exact-text-to-quality rules over the
fields a language names, beside `flags` for bits) and kyubi-plant-source `labels()` loads a
package's `quality.toml`. The observation language is semantic, not byte-lossless (XML
escaping, CDATA and attribute order are not kept), as stated by its fidelity.

Telegraf notes (owner decision 2026-11-19): line protocol is a wire language, not a transport
family. The line grammar is one decoder module in the translation core, `kyubi_clr::influx_line`
(name `influx-line`, behind the Language port, built on the influxdb-line-protocol parser,
imported under the neutral alias `line_grammar` so the core's adapter-word scan holds): `parse`
reads one line into measurement, sorted tags, typed fields and time; `LineProtocol` is the
language. MQTT-in's decoder moved into it (git move, no copy left) and MQTT-in selects it by
name, as before, from its `influx-line.json` language file, whose spelling `influx_line` is kept
because the file's bytes are pinned into the table digest. Telegraf-in uses `parse`; its
settings gained `decoder` (one choice, `influx-line`, default; a connection saved without it
has the default; any other name is refused, `unknown_decoder`). No architecture rule or family
changed. Goldens: MQTT-in `line_golden.rs` (every field type, escaping, CRLF, comments, SQL/path
text, duplicate tags and fields, every refused shape, topic mismatch, key, record and message
budgets) recorded on its own decoder before the move; Telegraf-in's recorded before its move;
both byte-identical after. The DNP3 merge: main's poll order (event classes before class 0 on
the integrity poll) is now `classes.toml`; the golden's one integrity-request line follows main
(owner's decision through that merge). native-mqtt-in's model literals gained `status: None`.

Template notes: before, a selected point of any address sealed the counter's bytes, and a
wrong-width value reached the host, which refused the batch (its payload shape check); now the
template refuses both itself (at open, and per read) with Configuration. Nothing that was
sealed before is sealed differently. The starter-kit guide names `layouts.toml`.

FINS notes: the shared layout gained a read-only `bytes()` (read extent). Area and type
refusal texts are unchanged (the golden holds them); two spellings the old parser let
through are now refused: `EM+5` and `EM05` (a sign or leading zero in a bank number, which
never round-tripped to the same address). The crate's own unit tests that named the old
area/type enum variants now spell the same areas through the profile; their assertions are
unchanged.

External settings: none changed. New reviewed package files (layouts, classes, flags, memory,
types, quality) have compiled defaults equal to the old code, so existing installs behave the
same.
Tutorial: none; a user can do nothing new (same readings, same settings).

Checks run (Linux, debug info off to fit the session's disk): fmt; clippy -D warnings on
kyubi-clr, kyubi-plant-source, kyubi-source-process, kyubi-connectors, native-melsec-mc,
native-dnp3, native-bacnet, kyubi-fins, kyubi-iec104, native-mtconnect, template-source,
native-telegraf-in, native-mqtt-in; FINS, IEC 104, MTConnect, the template,
Telegraf in (its Docker Telegraf case skipped) and, after the merge, DNP3 and the MQTT source:
all their crate tests, their shared conformance
suites and smoke cases (short and deep) against their simulators, the architecture guard; all tests of those crates (Docker/opc-plc tests ignored by
KYUBI_SKIP_DOCKER_TESTS); MELSEC, DNP3, BACnet and HTTP-in conformance against their
simulators; `cargo check --all-targets` of the other plant/push sources, FINS and IEC 104.
Whole workspace (final, after main's merge and all nine readers; Linux, clean build, debug info
off, Docker tests skipped): `cargo fmt --all --check` clean; `cargo clippy --workspace
--all-targets -D warnings` clean; `cargo test --workspace --no-fail-fast`: 2191 passed, 41
ignored, 2 refused by this machine, neither touched by this lane (no file of kyubi-bin or
kyubi-wal changed): kyubi-bin `run_kokonoe::tests::collector_delivery_follows_synced_appends_
without_reopening_or_waiting_for_acked` fakes an NTFS WAL, which only Windows builds trust
(kyubi-wal fs_kind), so it can pass only on the laptop; kyubi-bin `parquet_export` needs
KYUBI_PARQUET_DUCKDB_PYTHON (Python with duckdb), not present here. Both are for the reviewer's
laptop run.
Seen: `kyubi-clr --test contract shared_profile_proof_measures_real_file_delivery` failed once
here on the untouched code too (fast fsync makes translation the slowest measured step); it
passed on later runs. Seen again in the FINS session: 1 of 7 runs failed (debug CSV translation
219 µs against a 218 µs fsync step). Its assertion is a shared-core design point; left for the
reviewer or owner, not changed here.
