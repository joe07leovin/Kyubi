# Mitsubishi memory readings

Like reading numbered drawers without changing their contents, this source reads without changing device state.

Clean-room implementation follows Mitsubishi SLMP Reference Manual SH(NA)-080956ENG, 3E binary TCP frame and command 0401. No vendor SDK or protocol-library source was copied.

3E binary TCP batch-read command 0401 only: D decimal word addresses and M decimal bit addresses. Addresses are D:100 or M:7. Replies must match the fixed local route, length and successful end code. Browse lists the configured addresses because this memory protocol cannot enumerate symbolic points.

4E/ASCII/UDP, remote routes, other device types, block/random reads, writes, remote RUN/STOP and other control commands are not implemented. The observed version label identifies 3E binary framing, not firmware.

D values become unsigned 16-bit readings; M values become booleans. This protocol supplies no native time or quality; both remain absent.

Limits are explicit in policy.toml: frame size, timeout, channel count and pending queue. Exceeding a bound is an error/loss, not successful truncation. Failed polling is surfaced to the host; event-session loss is reported. Setup and versions are package documents. Endpoint configuration must identify a trusted read-only peer.

Loopback only; the brief specifies no external server image.

See [the tutorial](../../docs/tutorials/adapter-native-melsec-mc.md) for the independent simulator probe. smoke.toml also wires the package into the host smoke runner. The installed shared source contract test stays enabled; an overlay WAL filesystem is correctly refused.

## Device facts as data

`devices.toml` declares device prefix, numeric wire code, bit/word mode, address
radix and maximum offset, with its public reference. D and M retain their exact
existing frames. Another family using the same 3E read format is one data row,
not a Rust match arm; the unit example adds a hexadecimal X bit-device row.
Invalid radix/range facts fail validation. This does not implement another SLMP
framing variant or a write operation; only the existing read primitive is reused.

Runtime configuration uses the standard reviewed package data path. To replace setup, policy, versions, rating or a protocol fact table, inventory its exact bytes and SHA-256 in `adapter.toml`, map the logical filename under `[data]`, and review/install the updated package. The host pins those reviewed bytes; the adapter uses the compiled default only when no replacement is selected. Invalid or changed replacements fail closed. Fact tables such as `devices.toml`, `objects.toml` and `protocol.toml` use this same path; no executable-relative or arbitrary-path loader is involved.
