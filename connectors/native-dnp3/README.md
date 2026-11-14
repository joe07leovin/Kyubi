# DNP3 outstation observations

Like collecting a station’s numbered event slips, this source reads without changing device state.

Clean-room implementation follows public DNP3 link, transport and application framing descriptions from the DNP Users Group and published IEEE 1815 object layouts. No vendor SDK or protocol-library source was copied.

TCP class-0 integrity followed by class-1/2/3 event reads. Link CRCs, routing, transport fragments and application sequence are checked. Addresses are analog:N, binary:N and counter:N. IIN overflow reports loss; unknown objects fail explicitly. Browse reflects the integrity catalog.

Unsolicited operation, application fragmentation, relative-time/CTO objects, packed binary static values, controls, writes and alarm acknowledgement are not implemented. Supported objects: g1v2; g2v1/2; g20v1/2; g22v1/2/5/6; g30v1/2/5/6; g32v1–8.

Native 48-bit timestamps, flags and raw value bytes survive. Online/restart/communication-lost/forced flags determine quality; untimed values have no fabricated clock. Application receipt confirmation is deferred to the next Read after the buffered batch drains, never Close. It is not an alarm acknowledgement.

Crash policy: may repeat after a crash, never skips. Event identity includes point index, native time, flags and value bytes; unchanged events replay identically. There is no persisted local cursor; the outstation must retain unconfirmed events. The source contract has no "sealed through" acknowledgement: next-Read confirmation cannot prove durable sealing, so exactly-once and a host-independent never-skip guarantee remain a contract gap. Do not use this as proof of durable event consumption.

Limits are explicit in policy.toml: frame size, timeout, channel count and pending queue. Exceeding a bound is an error/loss, not successful truncation. Failed polling is surfaced to the host; event-session loss is reported. Setup and versions are package documents. Endpoint configuration must identify a trusted read-only peer.

Loopback only: no independently verified permissive-licence outstation image was selected. No vendor SDK or GPL DNP3 library is included.

See [the tutorial](../../docs/tutorials/adapter-native-dnp3.md) for the independent simulator probe. smoke.toml also wires the package into the host smoke runner. The installed shared source contract test stays enabled; an overlay WAL filesystem is correctly refused.

## Object facts as data

`objects.toml` declares each supported group/variation, emitted point kind, wire
length, time presence and primitive coding, with the public specification source.
Point validation and decoding use that same table. The shipped rows preserve all
previous kinds and bytes; there is no group-to-kind name table in Rust. A matching
flagged scalar family/variation is a data row; the extension test uses a flagged
16-bit frozen counter. Duplicate group/variation pairs or impossible widths fail.
A data row cannot add a new wire primitive, qualifier, security mode or control
operation. Those remain explicit capabilities, and unsupported frames still fail.
No new equipment or real outstation qualification is claimed by moving these facts.

Runtime configuration uses the standard reviewed package data path. To replace setup, policy, versions, rating or a protocol fact table, inventory its exact bytes and SHA-256 in `adapter.toml`, map the logical filename under `[data]`, and review/install the updated package. The host pins those reviewed bytes; the adapter uses the compiled default only when no replacement is selected. Invalid or changed replacements fail closed. Fact tables such as `devices.toml`, `objects.toml` and `protocol.toml` use this same path; no executable-relative or arbitrary-path loader is involved.
