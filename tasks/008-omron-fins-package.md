# 008 — Omron FINS read as a native installed package
Status: DONE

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
Commit: task-008-fins-read (stable Git tag for this single task commit).
Changed: Clean-room native source-v3/manifest-v1 FINS package; UDP and TCP node negotiation, strict route/command/SID correlation, bounded frames, read-only commands, declared connection/point Setup and mandatory insecure acknowledgement. No host/core/bin or engine catalogue changes.
Changed: CIO/WR/HR/AR/DM/EM word/bit addressing, coalesced bounded reads and raw multiword reassembly; all-or-gap polls, no device time, timeout/end-code/drop/malformed-reply gaps for every selection before recovery; intake stop drains admitted events.
Changed: Independent Browse session reads controller model/version and probes bounded ranges, pages importable successful words, and isolates per-word end-code refusals. Added packaging script, reference rating and README including NX/NJ via existing OPC UA (hardware proof remains an owner step).
Check output: cargo fmt --check PASS; cargo clippy --workspace --all-targets -- -D warnings PASS.
Check output: cargo test -p kyubi-fins -p kyubi-source-process -p kyubi-config PASS (104 passed, 0 ignored; 13 adapter tests plus package qualification/consumer suites).
Check output: Unchanged shared conformance PASS with UDP and TCP cases supplied via KYUBI_SOURCE_CONFORMANCE_CASES; real installed executable, durable throughput above 5 values/s and independent sealed-WAL readback. Focused run measured UDP 9.65 / TCP 9.45 sealed values/s.
Check output: cargo test -p kyubi-core --test adapter_agnostic PASS; forbidden dependency grep empty (exit 1). Logs: TEMP/kyubi-008-{fmt,clippy-2,scoped,boundary,adapter-2}.log.
Problems: None blocking. Real CJ/CS/CP/NX/NJ hardware, external interop, Docker and non-Windows execution unverified/outside this task; default-release catalogue remains WANT 2a4.

## Review
Verdict: DONE
Checked 2e6d6ad against the Brief: clean-room codec (header, TCP frame, node negotiation), 01 01 / 05 01 /
06 01 only, CIO/WR/HR/AR/DM/EM incl. banks, coalescing within max_words, all-or-gap polls with no device
time, Browse = model/version + bounded probe, insecure refused without acknowledgement. No host/core change.
Re-ran all Check commands: fmt, clippy -D warnings, kyubi-fins/source-process/config tests, adapter_agnostic,
shared conformance (UDP+TCP) PASS; dependency grep empty.
Minor, not blocking: Browse display_name uses a mis-encoded "Â·" separator (same pre-existing issue in
kyubi-bin connections.rs output); fix in a later cleanup.
