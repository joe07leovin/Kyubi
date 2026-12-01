# Shared translation core

Owner-approved revision-boundary design (2026-11-18).

## Three layers

Wire languages decode into and encode from the existing value model. Binary codecs
implement the same capability interface as the generic JSON/text profile interpreter.
Profiles declare paths, object-member JSON selectors or CSV columns, value types, time formats and quality
tables; reviewed bytes and configured bounds are checked before admission. The
existing confirmed mapping and schema packs supply meaning. Company UNS spellings
are data compiled from that meaning, not vocabulary embedded in adapters.

Reuse the sealed reading, mapping history, schema validation, package file pinning,
JSON selectors and existing publication paths. JSON-over-HTTP and CSV reference
profiles exercise the same interpreter. The HTTP adapter delegates translation to
the shared interface; adding another shape thereafter changes only profile data.

## Compile and swap

Capture the profile, confirmed mapping and schema-pack revisions together. Compile
immutable ingress and egress lookup tables, rejecting duplicate claims and path
collisions and reporting missing template inputs as gaps. Hash the canonical table
content and its input revisions. Seal the change before publishing the new pointer;
a failed seal leaves the old table active. Each outward operation captures one table handle
and retains it through completion, including after a concurrent pointer swap.
Ingress selection and durable append share the ordered writer boundary below.
Compilation and ontology access stay off the message path. Unknown addresses retain
their raw identity and increment an unmapped counter. Resource bounds come from
settings, including profile size, expansion and channel counts. The table digest
includes the captured mapping/schema bundle revision, resolved meanings, company
pack, profile digests and bounds. The caller rebuilds when any captured input changes.

The starter-kit proof checks round trips, malformed/conflicting profiles and packs,
loss/order/duplication across swaps, and measured codec cost against the adapter's
measured step costs. A 20,000-channel case reports compilation time and memory.

## Durable provenance and ordering

Each successful swap seals a TranslationTableRevision containing its digest, what
changed, author and time. Readings and existing encodings stay unchanged. The table
applying to a reading is the last revision before it in the same log, including
when the source time predates that revision.

Compilation runs concurrently with traffic. The single-writer append gate orders
translation and publication: already admitted old-table work seals before the
revision; new-table readings seal after it. Egress operations may retain immutable
old snapshots until they finish. A failed or uncertain append stops admission until
recovery verifies the durable boundary; no successful receipt is returned early.
This ordered boundary supersedes the original suggestion of a per-reading field.

## Integration scope

The shared host seam accepts the existing LogStore and the confirmed ContextResolver;
wire packages do not seal revisions themselves. The HTTP reference uses its existing
listener/receipt lifecycle and prepares an optional reviewed profile once per connection.
Default collectors, site-owned SQL mapping and MQTT/Sparkplug publication keep their
existing paths. Installing a profile decoder does not implicitly migrate a collector
to the new ordered host seam; MQTT/Sparkplug languages remain the following lane.

## Outputs and the guard

Every output sends only what the CLR writer builds. The guard
(`crates/kyubi-connectors/tests/architecture.rs`, `message_outputs_send_only_what_the_clr_writer_builds`)
works from the workspace, not from lists:

- An output is any package whose shipped code implements the sink host's `Backend`.
- The writer entry points are read from `kyubi_clr::writer`: every public `Writer` method that returns a
  `Batch` (`messages`, `messages_from`, `bodies`, `rows`, `model`, `documents`, `metrics`, `metrics_from`,
  `templates`, `templates_from`). A new one counts at once.
- Every shipped source file of an output is scanned. Which files are shipped comes from the package's
  module tree (each library and binary target's root, then every `mod x;` not gated by `cfg(test)` or
  `cfg(all(test, ..))`), never from a file's name: a `tests.rs`, `testing.rs` or `*_tests.rs` a shipped module
  declares without `cfg(test)` is scanned, and a file nothing declares is not compiled and not read. Inside a
  file, a `#[cfg(test)]` or `#[test]` module, function or impl is skipped.
  None builds a body itself: a layout's `reading_body`, `Row::from_envelope`, `kyubi_payload::encode`, and
  any `serde_json::to_*` or `json!` written in a function that names the model. A function names the model
  when its signature, body or a macro's tokens name `Envelope`, `Typed`, `TypedRow`, `Reading`, `RawReading`,
  `Readable`, `OutputRecord`, `Row` or `ScalarValue`, or the workspace's `Value` (by path, or by a `use`;
  `serde_json::Value` is JSON, not the model). So saving a setting or a request file is not a body on the
  wire, and a body built from an opened reading is, wherever its signature stops naming it. Nothing is
  exempt by name: a function the package defines itself called `from_envelope` is still a model encoder.
  One of the files calls a writer entry point. A package names no files.
- An output that is not on the CLR says why in its package metadata, `carries = "sealed-records"` (the log
  layer's records forwarded whole: `Envelope::to_bytes` or `to_wire`) or `carries = "no-model-data"` (a notice
  or a command). The guard checks the code: no model encoder, no JSON built from the model (the same
  detection as above, so a notice that serializes an opened `Reading` fails), no `Typed`, and the forwarding
  present or absent to match. Today: `template-sink` and `sealed-link` carry sealed records;
  `native-notify` and `native-write-suggest` carry no model data.
- The SQL outputs write every reading, gap and label as the typed rows of their format (`Writer::rows`;
  `readable-row@6`, `sql-row@6`), and the plant model's rows as the format's model rows (`Writer::model`,
  the profile's `model_field`s): the SQL crate maps the typed cells to SQL parameters and opens no reading
  and no context set itself. `kyubi_clr::record::Identity` holds identity only (site, position, evidence,
  whether it is a fold receipt); the context set never travels in it. The model rows
  (`kyubi_clr::output::ModelSet`: metadata cells by the profile's names, every attribute as text, the
  attributes a reference reaches resolved at the row's effective time, the row's signature, the removal
  meaning of a closed row) are the only form the SQL tables (`context_layout`, `current`, `derive`) read.
  Version 6 writes them; the version 4 and 5 tables keep their rows, read and never rewritten, and a saved
  format of either is carried to 6. The Sparkplug output likewise writes its metrics (`Writer::metrics`)
  and its template model (`Writer::templates`, `kyubi_clr::output::TemplateModel`: definitions, instances,
  engineering properties and each point's birth metric with no record yet, built from the sealed context
  set under `sparkplug-b@3`'s `[templates]`), and only converts them to its codec.
- The set of model types the guard names is read from the workspace (`model_types`): the types the CLR's
  record holds and the files that define them (the context set and its rows), the sample reading, the typed
  values, the forms the writer returns, and an output's own record that carries one. `Snapshot` and
  `Projection` are in it. A second test (`nothing_but_the_clr_writer_builds_bytes_from_the_model`) reads every
  workspace package, not only the outputs, with the types of readings and context sets (without the log
  layer's own envelope and gap) and fails on whatever builds bytes from them outside the writer. It reads
  three codec kinds too, by what a function builds and what it names, never by a list: a Sparkplug property
  or template value (`Property`, `TemplateValue`, `PropertyValue::..`) built anywhere but in a function that
  converts a CLR form and names no read model (the engineering properties, the point identity, template
  definitions and instances); any value of the Sparkplug codec (the package that defines `TemplateValue`
  and `PropertyValue`; its own conversions are not read) built in a function that names a reading or a
  context set (the template model built from the sealed set); and Arrow records (`RecordBatch`, an Arrow
  array or builder, in a file that uses an Arrow or Parquet crate) built in a function that names the read
  model, the log's records included (a Parquet file of readings). Each kind is proved red on a planted
  violation and quiet on the conversions the writer's forms need
  (`the_model_bytes_guard_catches_sparkplug_and_arrow_built_from_the_model`). Nothing is pending: there is no
  list of exceptions, and the test fails if `tests/model_bytes_pending.toml` comes back. The context documents
  the Sparkplug output publishes beside its metrics (one retained document per asset on
  `kyubi/context/<log>/<asset id>`) are `Writer::documents` under `context-documents@1`, laid out by the
  publication layout's `[context]` section (`Writer::laid_out`), byte for byte what the layout render in
  `kyubi-sink-context` wrote (`kokonoe_projection.rs`, against `tests/fixtures/context-documents-before.json`).
  The parquet export command (`kyubi-role-exports`, `kyubi-parquet`) writes the rows of `Writer::rows` (the
  shipped `readable-row` by default), one file per table with rows; `kyubi-parquet` only gives each typed cell
  its Arrow array (`encode.rs`, which names no model type) and keeps the envelope-reading loop in its own
  functions.
- A package that is no output and keeps such bytes inside Kyubi says why in its own manifest,
  `[package.metadata.kyubi] model-bytes = "<reason>"`, from a small set that is data
  (`crates/kyubi-connectors/tests/model_bytes_reasons.toml`, each with its meaning and the crates it
  must and must not depend on). The guard verifies the reason from the code and the dependencies, never
  trusts it (`a_declared_model_bytes_reason_has_to_hold` plants each violation): the package is no output
  and runs no wire encoder (`reading_body`, `Row::from_envelope`, `kyubi_payload::encode`), it does build
  such bytes (a reason nothing needs is a fault), and its dependencies are the
  reason's. Nothing here leaves Kyubi: shipping bytes out is the writer's, for every reason.
  - `screen-answer`: Kyubi's own screens and files, the UI and CLI answers through the engine API and the
    state files Kyubi reads back (`kyubi-collector`: log view, operations, reload state). Needs `kyubi-engine-api`.
  - `input-adapter`: the input side, parsing inbound data into a sealed payload, a status answer, or the
    request a source is asked with (`kyubi-push-source`, `native-graphql`, `native-telegraf-in`). Needs
    `kyubi-adapter-contract`, never `kyubi-sink-process`.
  - `rules-state`: the rules runtime's own state, checkpoints, instance keys and an action's parameters
    (`kyubi-rules-engine`, and `kyubi-role-central`'s replay key). Needs `kyubi-rules-contract`, never
    `kyubi-sink-process` or `kyubi-clr`.
  A package that can stop building such bytes does (`kyubi-role-generate` names a column type through
  `ColumnType::name`, no JSON), and a package declaring a reason it no longer needs fails the guard.
- An output whose CLR port is on a branch that has not merged is listed in
  `crates/kyubi-connectors/tests/clr_pending.toml` (Parquet, `main-work/parquet-clr`). The guard fails when
  such an output starts sending through the writer, so the entry goes in the merge that lands the port.

