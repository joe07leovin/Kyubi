# Machine observations over HTTP

Like reading a machine’s public status board, this source reads without changing device state.

Clean-room implementation follows MTConnect Parts 1–3, Devices and Streams XML namespaces 2.0 and 2.2; official C++ agent configuration documentation. No vendor SDK or protocol-library source was copied.

HTTP GET probe/current/sample. Browse uses probe DataItem IDs. Current seeds the snapshot; sample follows the global sequence. An instance change, expired cursor or sequence gap reports loss. XML DTDs and unsupported structured observations fail explicitly.

Assets, commands, authentication configuration, streaming multipart responses, DataSets/Tables and other schema versions are not implemented. The advertised version is the observed XML schema, not agent firmware.

Native timestamps, sequence numbers, attributes and text survive in JSON. RFC3339 timestamps populate source time. UNAVAILABLE is bad quality; native quality attributes remain available.

Limits are explicit in policy.toml: frame size, timeout, channel count and pending queue. Exceeding a bound is an error/loss, not successful truncation. Failed polling is surfaced to the host; event-session loss is reported. Setup and versions are package documents. Endpoint configuration must identify a trusted read-only peer.

The second smoke case uses the digest-pinned official MTConnect agent with an owned SHDR producer.

See [the tutorial](../../docs/tutorials/adapter-native-mtconnect.md) for the independent simulator probe. smoke.toml also wires the package into the host smoke runner. The installed shared source contract test stays enabled; an overlay WAL filesystem is correctly refused.

Runtime configuration uses the standard reviewed package data path. To replace setup, policy, versions, rating or a protocol fact table, inventory its exact bytes and SHA-256 in `adapter.toml`, map the logical filename under `[data]`, and review/install the updated package. The host pins those reviewed bytes; the adapter uses the compiled default only when no replacement is selected. Invalid or changed replacements fail closed. Fact tables such as `devices.toml`, `objects.toml` and `protocol.toml` use this same path; no executable-relative or arbitrary-path loader is involved.

## Real-agent outage and restart fixture

The real-agent smoke case uses the same pinned official agent behind a fixture-owned
TCP listener. This matters because smoke stops a process tree with a hard kill:
Docker's agent can survive that kill, but the source's published listener cannot.
The next fixture start removes its earlier container only after the standard
ownership-label check, and can reuse the same endpoint. A signal handler or a
`finally` block alone is not sufficient for this outage test.

```sh
python crates/kyubi-plant-source/tests/restart_probe.py connectors/native-mtconnect/smoke.toml --case native-mtconnect-server
```

Expect a real native reading, native loss after the exact smoke process-tree
kill, and recovery after restart with the same owner/address. The probe reopens
the native process after its failed operation, as the host does. It uses the
existing smoke ownership/readiness and native exchange helpers. This proves the
fixture outage; full short/deep durable host smoke still requires trusted disk.
