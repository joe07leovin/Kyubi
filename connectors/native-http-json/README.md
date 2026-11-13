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
inventory hashes the profile and runtime resolves it beside the executable.
`--package-manifest` emits the same metadata. Default operation uses the bundled
shipped profile. A profile cites its public format and declares each credential's
purpose; headers use `credential:<setup-field>`, optional Bearer prefixes or Basic
pairs through the same HTTP authorization implementation as record profiles.

The family still uses the existing engine transport, JSON mapping, source protocol
and package installer. Its source contract has no sealed-through acknowledgement;
consuming-source semantics/lifecycle consolidation is a separate joint lane task.
