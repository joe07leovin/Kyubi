# Native Kafka delivery package

Build `kyubi-kafka-adapter` with the pinned toolchain, then create a new package directory.
Windows source builds require VS C++ tools, CMake and native Windows Perl for bundled OpenSSL.
Use build-shell environment settings only; installed binaries do not require those build tools.

```powershell
.\connectors\native-kafka\package.ps1 -Executable .\target\debug\kyubi-kafka-adapter.exe -Output <new-package-directory>
```

Review and install using `kyubi adapters review` / `kyubi adapters install`.
Use `kyubi connections template` with the installed ID/version and a unique destination ID.
Set its resource to `sink`, complete the declared broker/topic/security settings, then use
`connections review`, `connections test` and the exact confirmed `connections apply`.
Run the collector normally; `kyubi kokonoe run --replica <directory>` uses the same installed package
with independent progress and package state.

A reading's payload is the JSON body its edge schema describes (`context/edge/kafka-json.toml`).
The package writes it from the signed mapping's lines, which the host sends with every batch,
over the readings layout chosen in the `layout` setting; the shape is worked out again only when
the lines change. With no signed mapping the layout's own body is sent. Every message carries
the sealed record it came from in headers: `kyubi-log` (log identity), `kyubi-position` (its
position in the log) and `kyubi-hash` (its sealed hash), plus `kyubi-format`, the format its body
is written in: `kafka-json@2` for a reading written from a signed mapping, `layout:<name>` for
one written by the layout alone, the context capability's name and version for context messages.
So a consumer tells bodies apart and checks each against the log. `versions.json` declares
only the shape it serves under a signed mapping (`serves`: `kafka-json@2`); the same topic also
carries `layout:<name>` bodies, sent when no signed mapping gives lines, and the context topic
carries context messages in the context format (the context capability's name and version, as
in their `kyubi-format` header). A consumer reads `kyubi-format` before it reads a body. The key is the canonical
channel identity (or log identity for non-channel evidence). A message larger than
`max_message_bytes` (`connection.toml`), counted as Kafka counts it (key, header keys and values,
body, and Kafka's own record and header fields), is refused plainly with its size and record,
never cut. A signed mapping that cannot shape a body (a field naming no usable column) refuses
the delivery with that reason. The producer enables idempotence and `acks=all`.
It reports a batch delivered only after every broker delivery report succeeds. Reconnects can
republish confirmed data if progress was not saved: consumers should deduplicate by log/sequence.
There is no transaction spanning the destination broker and local progress file.

Approved context goes to its own topic, `kyubi-context` (the `[context] stream` of
`config/publication-layout.toml`). Create it beside the evidence topic on a broker without
automatic topic creation. If it is missing, the first batch holding context fails at once with
"context topic `kyubi-context` is missing on the broker", and nothing of that batch is sent.

TLS uses the configured public CA file. SASL supports PLAIN and SCRAM-SHA-256/512.
Username/password fields contain registered credential references only; resolved values travel
through the private Open frame and are never included in diagnostics or package state.
No consumer or command execution capability is present.

`delivery.toml` owns package operating budgets; host ceilings are in
`config/sink-process-defaults.toml`. `rating.toml` states qualification conditions rather than
an unconditional throughput guarantee. Bundled librdkafka is confined to this package.
