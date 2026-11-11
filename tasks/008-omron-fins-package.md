# 008 — Omron FINS read as a native installed package
Status: BRIEF

## Brief
Goal: WANT.md Next #2a2. A clean-room Rust Omron FINS (UDP and TCP) polling client for CJ/CS/CP,
shipped as an installed package; engine, host and core do not change. Decided 2026-11-11: no
external FINS crate; the simulator is an in-repo Rust test server; NX/NJ go through the existing
OPC UA package (README states this; proof on a real controller is an owner step, not this task).

Change:
1. New crate `crates/kyubi-fins` (workspace member, binary `kyubi-fins-adapter`) built exactly like
   `crates/kyubi-iec104`: `--package-manifest`, `package::serve`, setup.toml / source-setup.toml /
   package-security.toml, namespace `fins`, contract source-v3 / manifest-v1, no credentials (FINS
   has none). FINS has no secure transport: a connection needs `acknowledge_insecure = "true"` or
   Setup refuses it, same wording as the OPC UA/104 insecure path. Only engine-side change: none.
2. Protocol from the FINS spec: 10-byte FINS header (ICF/RSV/GCT/DNA/DA1/DA2/SNA/SA1/SA2/SID);
   FINS/UDP on 9600; FINS/TCP frame header with node-address negotiation (client node 0 = auto).
   Commands: Memory Area Read 01 01 (word and bit access), Controller Data Read 05 01, Controller
   Status Read 06 01. Areas CIO, WR, HR, AR, DM, EM (bank). End codes mapped: 0000 Good; any other
   end code or timeout => failed poll. Lossless payload: raw words as read, `bytes` encoding, with
   point `type` (bit, word, dword, signed/unsigned, real) only as Setup metadata for mapping.
3. Behaviour: one poll per `poll_ms` reads all selected points, coalesced into the fewest reads per
   area within `max_words` per request, SID matched. Each poll's readings are emitted with no
   device time (`source_time_ms` None; FINS has no per-value timestamp). Every failed poll
   (timeout after `retries`, bad end code, TCP drop) emits `WireEvent::Gap` for every selected
   channel (Disconnected for transport, Silence for timeout) before the next poll; TCP reconnects.
   Settings: endpoint, transport (udp|tcp), dna, da1 (default: last IP octet), da2/unit, sna, sa1,
   timeout_ms, retries, poll_ms, max_words, browse_ranges, acknowledge_insecure.
4. Points through Setup: channel fields area, address (word), bit (optional), type; canonical
   address `AREA[bank:]word[.bit]` (e.g. `DM100`, `CIO0.05`, `EM1:200`). Browse = Controller Data
   Read (model/version as the device description) plus a bounded probe of `browse_ranges`
   (e.g. `DM0-199,CIO0-99`), listing each word that reads successfully as an importable channel.
5. Simulator: clean-room FINS server in the crate's tests (UDP and TCP, memory image, bad end
   codes, dropped replies, forced TCP close). Package qualified by the UNCHANGED shared suite with
   its own cases file; packaging `connectors/native-fins/{package.ps1,rating.toml,README.md}`.
6. Tests: header/frame round trips (proptest); address parse/format; coalescing respects
   `max_words` and area boundaries; gap per failed poll (timeout, end code, TCP drop) then recovery;
   Browse lists model + probed words; refusal without `acknowledge_insecure`; UDP and TCP paths.

Don't: writes (WANT #4), host/core/contract changes, UI, Docker, other Omron protocols (EtherNet/IP,
Host Link), FINS node/network routing beyond one hop, GPL code. Add no checks this Brief does not
list. Don't stop at a partial slice.

Check (rules.md env vars):
- `cargo fmt --check`; `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo test -p kyubi-fins -p kyubi-source-process -p kyubi-config`
- `cargo test -p kyubi-core --test adapter_agnostic`
- Shared conformance suite run with `KYUBI_SOURCE_CONFORMANCE_CASES` for the FINS package against
  the in-repo server (UDP and TCP) passes
- `git grep -n -i -E "fins =|omron" -- Cargo.toml 'crates/*/Cargo.toml'` empty

## Result
Commit:
Changed:
Check output:
Problems:

## Review
Verdict:
