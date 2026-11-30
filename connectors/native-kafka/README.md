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

Every record goes out as the message its write profile writes (the CLR output layer,
`context/formats/`): the connection's one `format` setting names the profile and its version
(`readable-json@2`, the only one this package serves, `versions.json`; `formats.toml` says it
sends the `json` family). Readings, context sets and gaps are written; every other record kind the
format declares not sent, with why ("Will send" shows each), and one it does not declare is
refused and set aside, never confirmed unsaid. A reading and a gap go to the `topic` setting,
keyed by their point's channel identity; a context set goes to the context stream, keyed by its
log's name (`addressing.toml`, the package's own data: Kafka's legal name bytes, its one topic part
and its 249-byte limit; a name Kafka cannot hold is refused when the output opens). After a
restart the host hands the output the context set in force where it resumes, so the readings it
sends next carry the same context they would have in one pass. The signed mapping's lines never reshape the body:
they say which of the profile's fields the contract maps (`context/edge/kafka-json.toml`
version 4 takes the profile's fields from the one shared file `context/edge/fields/readable-json.toml`), and "describe yourself" answers a line only where
the profile writes its field. Every message carries the audit set in headers: `kyubi-log` (the
log's name, as before), `kyubi-log-genesis` (which log of that name), `kyubi-position`, `kyubi-hash` (the sealed record), `kyubi-format` (the profile,
`readable-json@2`) and `kyubi-contract` (`name@version` of the signed contract); the body holds
the contract name and version too. A consumer checks each message against the log by them. A
message larger than `max_message_bytes` (`connection.toml`), counted as Kafka counts it (key,
header keys and values, body, and Kafka's own record and header fields), is refused plainly with
its size and record, never cut. A record the profile refuses (a value it cannot write) is set
aside by the host with the reason; every record before it is sent. The producer enables
idempotence and `acks=all`.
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
