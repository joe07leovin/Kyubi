# Source-names reader starter

Copy this directory and `crates/template-names`, then change the copied package
name, setup identity and format parser. Discovery uses Cargo metadata; no engine
catalogue edit is needed. Keep the unchanged `kyubi_names::conformance::contract`
invocation and declare your fixture and smoke case beside the package.

The template reads literal tab-separated columns declared in `columns.toml`:
address, name, comment, type, unit, scaling, sort, program/screen origin. Values
are not inferred or executed. Unknown columns remain in original evidence.
`policy.toml` owns extraction limits. The document setup field is an internal
JSON-escaped text value on the existing Browse transport, not a filename or
permission to write. Operators use `kyubi names import` or a configured folder.

The only capability is Browse. No Read, Subscribe or Write is advertised.
Local/mounted folders use operating-system access; no remote login protocol is
invented. A future remote reader must resolve credential references through the
existing credential resolver. Never put credentials in source documents.

`sample.tsv` is our synthetic source; `vanished.tsv` declares no points.
[Try file intake](../../docs/tutorials/021-names-from-files.md).
