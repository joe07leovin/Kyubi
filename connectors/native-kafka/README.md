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

A reading's payload is the JSON body its edge schema describes (`context/edge/kafka-json.toml`,
written by the readings layout chosen in the `layout` setting under the signed mapping). Every
message carries the sealed record it came from in headers: `kyubi-log` (log identity),
`kyubi-position` (its position in the log) and `kyubi-hash` (its sealed hash), plus
`kyubi-format`, the format its body is written in (`kafka-json@2` for readings, the context
capability's name and version for context messages), so a consumer tells bodies apart and checks
each against the log. The key is the canonical channel identity (or log identity for non-channel
evidence). A message larger than the configured cap is refused plainly, never cut. The producer enables idempotence and `acks=all`.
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
