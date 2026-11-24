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
