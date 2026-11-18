# Shared translation core

Proposed design; implementation awaits the provenance decision below.

## Three layers

Wire languages decode into and encode from the existing value model. Binary codecs
implement the same capability interface as the generic JSON/text profile interpreter.
Profiles declare paths, payload selectors, value types, time formats and quality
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
a failed seal leaves the old table active. Each operation captures one table handle
and retains it through completion, including after a concurrent pointer swap.
Compilation and ontology access stay off the message path. Unknown addresses retain
their raw identity and increment an unmapped counter. Resource bounds come from
settings, including profile size, expansion and channel counts.

The starter-kit proof checks round trips, malformed/conflicting profiles and packs,
loss/order/duplication across swaps, and measured codec cost against the adapter's
measured step costs. A 20,000-channel case reports compilation time and memory.

## Owner decision required: durable per-record provenance

The brief requires every record to name its translation-table digest while forbidding
changes to the reading record or log format. `RawReading` and `Envelope` have no
translation metadata field. `source_id` is the sender's resend identity; changing
the channel address changes its identity; wrapping the payload changes its encoding.
None is an appropriate substitute. `RuntimeConfigChange` records an activation
boundary, but a boundary alone cannot distinguish old-table work that finishes after
new-table work during the explicitly permitted overlap.

Recommended exception: keep `RawReading` unchanged and authorize a dedicated sealed
translation-evidence record containing the table digest, direction and exact subject
record references (or explicitly bounded contiguous ranges). The host must durably
seal the association before acknowledging translation. Evidence follows the captured
table handle, not whichever table happens to be current when append completes.
This requires a new log record type and owner approval under the brief. An in-memory
wrapper alone would lose the association after restart and does not meet the proof.
Until decided, no reading/log encoding or runtime behavior is changed.
