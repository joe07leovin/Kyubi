# Sparkplug readings as typed values
Status: BUILT (reviewer for the owner 2026-11-23, pilot; engine, from main-work/test)

Branch: main-work/sparkplug-typed. Never push to main.

## Result
| Item | Commit | What |
|---|---|---|
| typed reading | 36a6f7b1 | `kyubi_adapter_contract::sample_reading`: the sealed sample document read back as value + type, unit, quality, source time, key (raw address); 3 tests |
| outputs | 36a6f7b1 | readable projection (webhook, SQL sinks) fills point, value_*, value_type, quality, source time, unit (`unit` layout field) from it |
| trends | 36a6f7b1 | `kyubi_profiler::read::scalar` reads its number (trends, learning); `a_sample_documents_value_is_a_number_for_trends` |
| births | 36a6f7b1 | named DDATA before birth read at once (uncertain, `no_birth_seen`); alias-only held raw, status `waiting_for_birth` per node, read on birth with its own topic; `sparkplug_readings_seal_as_typed_values_with_and_without_births` (golden `tests/fixtures/sparkplug_typed.txt`) |
| e2e | 36a6f7b1 | `sparkplug_readings_reach_the_webhook_as_point_value_and_time`: the recording sealed, delivered to a local receiver |
| affected (base origin/main, 113 crates, head 36a6f7b1) | | fmt, clippy, architecture ok; 1 failed: the storage refusal; web: vitest 309 passed, Cypress binary not installed here |
| DDATA only | 20cf8f8e | real-broker case: no birth ever; metric quality kept (no downgrade), `no_birth_seen` as status; Look shows typed value and unit; `ddata_without_any_birth_seals_typed_readings_by_metric_name`, `ddata_without_any_birth_reaches_the_webhook_with_its_values`, `a_sample_document_shows_as_its_typed_value_and_unit` |
| kept kinds | | the sealed record stays RawPayload (exact evidence); typed is the one read-back every read side uses. An installed output package must be rebuilt from this branch to read it |
| test regression | 69e3a30b | 20cf8f8e sent status bits without a quality; the host refused every reading (Test: 7 of 7 unread). Bits now only beside a quality; channel identity unchanged. `installed_sparkplug_ddata_without_births_passes_the_host` (fails without the fix) |
| encryption at rest | (this commit) | outputs got Encrypted (kind 36) records: the host's replay opens them, but the wire form kept only sealed bytes. Now the host passes each opened inner record beside its sealed bytes (`Deliver.opened`; `host_wire` inside the engine); evidence, hashes and chain stay the encrypted original; no key leaves the host. `an_output_is_given_the_opened_record_beside_its_encrypted_evidence` (real cipher), `an_opened_record_reaches_the_output_with_its_sealed_evidence`, `with_encryption_at_rest_the_webhook_still_carries_values`. Records set aside and resent later go sealed |
