# SNMP counters

Like a meter reader checking numbered counters, this source reads without changing device state.

Clean-room implementation follows RFC 3416 (GET, GETNEXT and response PDUs), RFC 2578 SMI types and X.690 BER. No vendor SDK or protocol-library source was copied.

SNMP v2c only. GET and GETNEXT, bounded subtree Browse, signed integers, unsigned counters, octet strings and OIDs. Exception values, wrong request IDs and error-status fail the poll. Community is an env:NAME credential reference, never a literal setup secret.

SNMPv3/authPriv, SET, traps, informs, bulk operations and MIB-name resolution are not implemented.

Counters and TimeTicks retain their native numeric type in JSON; TimeTicks is uptime, not an epoch clock. No source timestamp or quality is fabricated.

Limits are explicit in policy.toml: frame size, timeout, channel count and pending queue. Exceeding a bound is an error/loss, not successful truncation. Failed polling is surfaced to the host; event-session loss is reported. Setup and versions are package documents. Endpoint configuration must identify a trusted read-only peer.

The second smoke case uses a digest-pinned snmpd image; both native reads and Browse were checked against it.

See [the tutorial](../../docs/tutorials/adapter-native-snmp.md) for the independent simulator probe. smoke.toml also wires the package into the host smoke runner. The installed shared source contract test stays enabled; an overlay WAL filesystem is correctly refused.

## Message version as data

`protocol.toml` declares the public community-message version name, BER wire
integer and security format. Request encoding, response validation and advertised
version evidence all use those facts; there is no version integer/name in the
Rust implementation. The shipped and qualified profile remains v2c. Only the
existing community message format is implemented; selecting USM/v3 is refused,
not made to work by relabelling a packet. MIB/OID selection remains setup data.

Runtime configuration uses the standard reviewed package data path. To replace setup, policy, versions, rating or a protocol fact table, inventory its exact bytes and SHA-256 in `adapter.toml`, map the logical filename under `[data]`, and review/install the updated package. The host pins those reviewed bytes; the adapter uses the compiled default only when no replacement is selected. Invalid or changed replacements fail closed. Fact tables such as `devices.toml`, `objects.toml` and `protocol.toml` use this same path; no executable-relative or arbitrary-path loader is involved.
