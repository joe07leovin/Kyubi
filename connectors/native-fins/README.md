# Native FINS read package

Clean-room Rust polling adapter for Omron CJ/CS/CP FINS/UDP and FINS/TCP.
It is an installed source-v3/manifest-v1 package, not a driver compiled into the
collector. The package owns addresses, framing, node negotiation, read planning
and polling. Kyubi's existing host owns provenance and sealing into the WAL.
Only Memory Area Read, CPU Unit Data Read and CPU Unit Status Read are exposed.
No writes, mode changes, credentials, certificates or secure transport are supplied.

NX/NJ connections use the existing native OPC UA package. Proof against a real
NX/NJ controller is an owner step; this package's simulator is not that proof.
Host Link, EtherNet/IP and route-table administration are outside this package.

```powershell
cargo build -p kyubi-fins --bin kyubi-fins-adapter
.\connectors\native-fins\package.ps1 -Executable .\target\debug\kyubi-fins-adapter.exe -Output <new-package-directory>
```

Review/install that directory with the normal `kyubi adapters review` / `install`
flow, then `kyubi connections template candidate.toml --adapter kyubi-fins-native
--version <version> --id <source>`. Complete the package-declared connection
settings and selected channels; use `connections review`, `test` and explicitly
confirmed `apply`. Testing reads controller identity/status; it does not activate
collection or publish data. There is no protocol-specific collector configuration
or alternate plugin path. Packaging does not contact a controller or install code.

FINS has no authentication, signing or encryption. **Both UDP and TCP require
`acknowledge_insecure = "true"`**; Setup refuses to contact the source without it.
Operate on a suitably isolated controls network. TCP node negotiation grants no
authentication. No certificate action, login field or automatic security downgrade
is advertised. Do not place passwords in connection settings or endpoint strings.

`endpoint` is one numeric IPv4 address with an optional port; the protocol default
port is 9600. No broadcast or hostname-based discovery is performed. `transport`
chooses UDP or TCP. `da1` defaults to the IPv4 last octet; for TCP a blank value
uses the server's negotiated node instead. An explicit TCP destination must match
that node. `sa1 = 0` requests TCP automatic node allocation; over UDP it uses the
local IPv4 last octet, so set `sa1` explicitly if that is not the configured FINS
node. `dna`, `da2` (destination unit) and `sna` describe the existing one-hop source
network. Source unit is the host (zero). The adapter does not discover, provision
or manage multi-hop network routes.

`timeout_ms`, `retries` (additional attempts), `poll_ms`, `max_words`,
`browse_ranges`, and `browse_words` are explicit Setup settings. Defaults live in
the package's declarations; the saved revision is the runtime authority. Review
the source-process `request_timeout_ms` to cover a whole poll or discovery operation:
each memory request can take `(retries + 1) * timeout_ms`, and a connection may
include node negotiation. Large selections/probes need an appropriate host deadline.
The adapter does not silently raise it. Pending reads are bounded by the protocol's
frame size, selected point count, configured probe count and host response budgets.

Point Setup has `area`, `address` (word), optional `bit`, and `type`. Canonical
addresses include `DM100`, `CIO0.05`, `WR3`, `HR2`, `AR10`, and `EM1:200`.
Use `EM` for the current bank or `EM0` through `EM24` for an explicit **decimal**
bank number. Availability and address ranges depend on the CPU model; an end code
from the controller is a failure, not an implicit zero. No model capability is
inferred from a successful TCP connection.

`bit` type requires a bit number (0–15) and returns the exact one-byte bit value.
`word`, `signed`, and `unsigned` occupy one word; `dword` and `real` occupy two.
Type is mapping metadata and read extent: payloads remain exact wire bytes with
`bytes` encoding, including PLC word order and float bit patterns. No sign, scale,
endianness or float conversion is guessed. Every successful sample has Good
quality, native status 0000 and **no source timestamp**; receive time is assigned
by the host. This is sampled memory, not a complete device change history.

Polling is serialized. Selected words are coalesced into the fewest bounded spans
within each area/bank and access mode; unselected holes may be read but never
published. Bit and word commands remain separate. `max_words` caps the addressed
word span; the wire byte limit also bounds bit reads. Multiword points can span
requests and are reassembled without conversion. A poll reads status plus every
selected memory block. All results are retained until the entire poll succeeds;
otherwise no partial snapshot is emitted. Polling is paced by `poll_ms` and host
backpressure; it does not run overlapping polls or invent missed snapshots.

After timeout attempts are exhausted, every selected channel receives a Silence
gap. Nonzero end codes, connection loss or malformed responses cause Disconnected
gaps. Those gaps drain before the next poll's readings. TCP drops its owned socket
and negotiates again after a failed request. Timeouts use fresh attempts/SIDs;
late or mismatched replies cannot satisfy the active request. No write retry exists.
Stopping intake prevents further polls and drains already admitted observations.

`kyubi browse --device <source>` uses a separate session. It reads model/version
with CPU Unit Data Read and probes only configured inclusive `browse_ranges`,
for example `DM0-199,CIO0-99,EM1:200-210`, bounded by `browse_words`. Blank ranges
produce no discovered channels. FINS does not provide a tag directory: these are
probed addresses, not inferred engineering names. Each successful word is an
importable word channel with controller model/version properties. A refused block
is probed word by word within the same declared range so successful words still
appear. Refused words are omitted; transport/timeout failure refuses a complete
snapshot. Page/item and full response-byte limits are enforced independently.

`tests/conformance.rs` installs the built artifact into disposable storage and
populates `tests/cases.json` with UDP and TCP cases. It invokes the **unchanged**
shared source-process suite with `KYUBI_SOURCE_CONFORMANCE_CASES`, which exercises
Setup/discovery/collection, measured durable throughput and independent WAL reopen.
`rating.toml` names the loopback reference conditions; it is not a hardware rate
guarantee. The independent in-repo simulator covers node allocation, memory,
timeout/retry, wrong SID, nonzero end code and TCP disconnection. No external FINS
crate or implementation source is used; physical hardware, external interop,
Docker and non-Windows execution are not qualified by this fixture.

`package.ps1 -DistributionDefault` can produce a pinned catalogue alongside a new
package directory in a fresh release repository. It refuses existing catalogues.
Default-release bundling belongs to WANT 2a4; this task adds no engine registration.

Clean-room wire references: Omron's
[W342 communications command reference](https://assets.omron.eu/downloads/latest/manual/en/w342_cs_cj_cp_nsj_communications_commands_reference_manual_en.pdf)
and [W421 Ethernet applications manual](https://assets.omron.eu/downloads/latest/manual/en/w421_cj1w-etn21_cs1w-etn21_ethernet_units_-_construction_of_applications_operation_manual_en.pdf).
