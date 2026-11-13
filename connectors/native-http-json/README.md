# Shared HTTP JSON reader

`kyubi-http-json-reader` contains the existing business-lane record planner,
record decoder, login/header handling, fixed-origin transport and simulator,
plus the signal-source capability. The record implementation was extracted from
`adapters/business-systems-in` at 5fca2ac, not reimplemented. That lane can keep its
collection CLI and replace its library with `pub use kyubi_http_json_reader::*`.
On this older source branch the executable serves signal profiles over the existing
source-v4 contract; no newer engine helpers were transplanted or changed.

`connectors/native-rest-in/profile.toml` is the shipped signal profile: setup,
versions, policy, rating, explicit credential declarations and HTTP headers are
all data. `native-rest-in` is only a compatibility launcher, not a second reader.
Its smoke case builds and runs the generic `native-http-json` executable.

A new signal profile needs no crate: copy/edit the profile TOML, then use
`native-http-json --profile <file> --package <new-directory> <artifact-name> <sha256> <bytes>`.
The generic executable and exact profile bytes are captured in the package; its
inventory hashes and maps the profile so runtime reads the host-pinned document.
`--package-manifest` emits the same metadata. Default operation uses the bundled
shipped profile. A profile cites its public format and declares each credential's
purpose; headers use `credential:<setup-field>`, optional Bearer prefixes or Basic
pairs through the same HTTP authorization implementation as record profiles.

The family still uses the existing engine transport, JSON mapping, source protocol
and package installer. Its source contract has no sealed-through acknowledgement;
consuming-source semantics/lifecycle consolidation is a separate joint lane task.

Package setup, policy, versions, rating and profiles now use the standard reviewed runtime data API. Inventory each replacement file with its exact byte count and SHA-256, map its logical key (`setup.toml`, `policy.toml`, `versions.toml`, `rating.toml` or `profile.toml`) under `[data]` in `adapter.toml`, then review/install. Missing replacements use compiled defaults; malformed or changed reviewed bytes fail closed. `--profile PATH` is a metadata/package assembly input, not a second runtime loader. SQL captures that default in `--profile-data`; HTTP inventories `profile.toml` and uses the host-pinned document at runtime. CSV inputs remain watched source data, separate from package configuration. The SQL/CSV rule remains: may repeat after a crash, never skips; the source contract still has no sealed-through acknowledgement.
