# BACnet building values

Like checking labels on a building’s control panel, this source reads without changing device state.

Clean-room implementation follows public BACnet/IP Annex J BVLL/NPDU descriptions and ASHRAE 135 ReadProperty and ReadPropertyMultiple encodings. No vendor SDK or protocol-library source was copied.

Local unicast BACnet/IP Who-Is/I-Am and unsegmented ReadProperty/ReadPropertyMultiple. Addresses are object-type:instance:property. Browse reads Device Object_List; the selected service can be single or multiple. Reply identity, invoke ID and primitive encodings are validated.

COV, segmentation, BBMD, routed networks, discovery broadcasts, writes, commands and alarm acknowledgement are not implemented. Only primitive application values and selected Present_Value objects are exposed.

Raw application bytes and status flags are retained. Fault/out-of-service is bad; overridden is uncertain. No timestamp is invented for Present_Value. Missing optional status flags remain unknown.

Limits are explicit in policy.toml: frame size, timeout, channel count and pending queue. Exceeding a bound is an error/loss, not successful truncation. Failed polling is surfaced to the host; event-session loss is reported. Setup and versions are package documents. Endpoint configuration must identify a trusted read-only peer.

Loopback only: no independently verified permissive-licence outstation image was selected. No GPL BACnet stack is included.

See [the tutorial](../../docs/tutorials/adapter-native-bacnet.md) for the independent simulator probe. smoke.toml also wires the package into the host smoke runner. The installed shared source contract test stays enabled; an overlay WAL filesystem is correctly refused.

## Object families as data

`objects.toml` holds the public object-type codes and aliases used by Browse.
The shipped set is unchanged. Named aliases such as `analog_input:7:85` and the
existing numeric `0:7:85` address the same object. Add a compatible object type as
a data row; duplicate or out-of-range codes fail validation. Explicit numeric
addresses keep their previous 10-bit object type admission. Browse still returns
native numeric identities, and all services remain read-only and unsegmented.

Runtime configuration uses the standard reviewed package data path. To replace setup, policy, versions, rating or a protocol fact table, inventory its exact bytes and SHA-256 in `adapter.toml`, map the logical filename under `[data]`, and review/install the updated package. The host pins those reviewed bytes; the adapter uses the compiled default only when no replacement is selected. Invalid or changed replacements fail closed. Fact tables such as `devices.toml`, `objects.toml` and `protocol.toml` use this same path; no executable-relative or arbitrary-path loader is involved.
