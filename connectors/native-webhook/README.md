# native-webhook: destination format

## What a webhook posts

Every record is posted as the message its write profile writes (the CLR output layer,
`context/formats/`): the connection's one `format` setting names the profile and its version
(`readable-json@2`, the only one this package serves, `versions.toml`). Readings, context sets
and gaps are posted; every other record kind the format declares not sent, with why ("Will send"
shows each), and one it does not declare is refused and set aside. Every post goes to the
endpoint itself (`addressing.toml`) with the audit set as headers (`kyubi-log`, the log's name,
`kyubi-log-genesis`, `kyubi-position`, `kyubi-hash`, `kyubi-format`, `kyubi-contract`) and `Idempotency-Key`
`<log>:<position>`; the body holds the contract's name and version. The signed lines never
reshape the body: "describe yourself" answers a line only where the profile writes its field
(`context/edge/webhook-json.toml` version 4 takes the profile's fields from the one shared file
`context/edge/fields/readable-json.toml`), and with the
receiver's schema named, only where that schema has it too.

## SQL over HTTP: what it writes

The SQL-over-HTTP profile writes every post by the output's format too (the `format` setting,
`id@version`). A connection saved by an earlier version (`payload_shape`, `layout`) is carried
once onto `format` as a recorded upgrade revision (`versions.toml`); no setting picks a layout.
