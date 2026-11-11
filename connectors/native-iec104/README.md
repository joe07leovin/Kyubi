# Native IEC 60870-5-104 read package

This clean-room Rust package owns IEC 104 transport, link supervision, discovery,
point declarations and certificates. The existing source-v3 host owns provenance,
sealing and the WAL. No engine driver registration, login credential, device write,
clock synchronisation or control command is introduced. General interrogation is
a read request, not an approved process write.

```powershell
cargo build -p kyubi-iec104 --bin kyubi-iec104-adapter
.\connectors\native-iec104\package.ps1 -Executable .\target\debug\kyubi-iec104-adapter.exe -Output <new-package-directory>
```

Use the normal `kyubi adapters` review/install commands, then
`kyubi connections template` for a candidate. The package supplies connection
and per-point Setup declarations. `endpoints` is an ordered comma-separated
`host:port` list (IPv6: `[address]:port`); one connection uses one CASDU and one
active STARTDT link. All timers, windows, reconnect/pull intervals and resource
bounds come from the package's Setup defaults and the reviewed candidate.
`t2 < t1 < t3` and `w <= k` are validated. TLS is the default; TCP requires both
`transport = "tcp"` and `acknowledge_insecure = "true"`. No automatic downgrade.

For commissioning, `kyubi connections prepare <candidate.toml> --id <source>`
lists the package actions. `--action client_identity` reviews creation or inspection
of the local client certificate. Repeat with `--confirm <review-digest>` for that
exact action. Send only the public certificate to the source owner for reciprocal
authorisation. A generated identity is self-signed; deployments can instead
provision an owner-issued certificate and matching PKCS#8 DER key securely in the
same locations. No key is exported by Setup.

Package state is `adapter-data/<package>/<source>`. Client identity is
`pki/own/cert.der` with its key at `pki/own/private/key.der`. Set `server_ca` to
the absolute path of an independently verified DER issuing CA, then review and
confirm `--action trust_server`. Shared certificate preparation binds settings,
actor, configuration and exact material, protects keys and keeps receipts in
`preparation-receipts`. Confirmation imports the CA into this connection's
`pki/trusted/<sha256>.der`; merely selecting a file or testing cannot trust it.
TLS uses rustls TLS 1.2/1.3 with mandatory client certificates, normal server chain,
hostname, validity and signature checks. An observed rejected server leaf goes
to the bounded diagnostic slot `pki/rejected/server.der` with a fingerprint notice;
it does not become a CA or get trusted. With no trusted CA, connection is refused
locally. Expired client identities prevent connection; near-expiry identities
emit the existing certificate notice. This implements the requested TLS transport;
it is not a claim of IEC 62351 certification or a complete deployment security profile.

`kyubi browse --device <source>` opens a separate session and performs one general
interrogation. Only COT 20 responses for this CASDU are listed, and activation
confirmation plus termination are required before the snapshot is complete.
Discovery is bounded by `browse_points` and `browse_timeout_ms`; exceeding either
fails visibly, without publishing a partial complete catalogue. Discovery pages
carry importable `casdu`, `ioa` and `type_id` settings. Manually declared points use
the same fields and canonical `casdu/ioa` address, with `bytes` payload encoding.
GI describes answering points, not a device-wide engineering database; points
that never answer GI must be declared from the source owner's point list.

Every connection/reconnection sends STARTDT and a new GI. Supported monitoring
objects for selected points retain wire arrival order for every cause of transmission,
including periodic, background, requested and group-interrogated values, multiple
objects and sequential IOAs. Test-flagged values are retained with Uncertain quality;
the raw quality/status octet and payload remain unchanged.
Supported monitoring types are 1/3/5/7/9/11/13/15 and their CP56Time2a variants
30–37. Payload byte zero is the actual ASDU type id; the remaining bytes are the
exact information element, including VTI/transient, BCR counter flags, floating
point bit patterns, quality and timestamp. No numeric rounding or value coercion
occurs. `status` retains the raw SIQ/DIQ/QDS/BCR octet. IV maps to Bad; NT/SB/BL/OV
to Uncertain. BCR uses its own carry/adjusted flags rather than treating counter
sequence bits as quality. CP56 timestamps use `clock_offset_minutes` (east of UTC;
default UTC); the summer-time bit is retained, never used to guess a timezone.
An invalid timestamp is not replaced by the receive clock.

Failed connects/disconnects generate Disconnected gaps for every selected point;
expired link confirmations/TESTFR supervision generate Silence gaps. Gaps drain
before failover/reconnect. A healthy idle link is probed at t3 and must answer
within t1; idle values alone do not imply a broken link. TCP backpressure bounds
intake to one APDU plus the selected-channel gap batch. Pending events are never
removed until admitted to a complete response frame. Unsupported ASDU types cannot
be selected through Setup. Collection ignores them without events or gaps, and GI
discovery skips them while continuing to list supported points. This is deliberate:
source-v3 has no nonfatal general notice, and ConnectionFailure would incorrectly
stop healthy collection. Actual connection failures still produce their existing
notices and gaps. No history capability is advertised, so a GI cannot close gaps
as if it were a historical event replay.

Qualification uses the independent clean-room in-repo Rust simulator. The
package-specific `tests/cases.json` is populated with disposable paths and pins;
`tests/conformance.rs` launches the **unchanged** shared capability/WAL runner
with `KYUBI_SOURCE_CONFORMANCE_CASES`. That runner installs the exact package,
checks discovery/setup and measured durable throughput, drains and independently
reopens the sealed WAL. `rating.toml` names the local reference conditions; it is
not a field-hardware throughput guarantee. Unit tests cover codec properties,
all requested monitoring types, loss, silence, failover, GI on reconnect, TLS and
wrong-client refusal. No Docker, GPL implementation, physical RTU or external
interoperability test is part of this task.

The packaging script's `-DistributionDefault` writes a pinned catalogue alongside
the package in a fresh repository directory. Existing catalogues are never
overwritten. Release composition combines reviewed package entries as data;
the engine has no IEC 104 names or switches.

Clean-room wire references: the IEC 60870-5-104/101 wire format and public
[Beckhoff type descriptions](https://infosys.beckhoff.com/content/1033/ts650x_tcplc_iec60870-5-10x/11766170635.html)
and [APCI descriptions](https://infosys.beckhoff.com/content/1031/ts650x_tcplc_iec60870-5-10x/11728916875.html).
No external IEC implementation source or protocol crate is used.
