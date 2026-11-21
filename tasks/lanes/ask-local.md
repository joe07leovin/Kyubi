# CPU benchmarks for local Ask
Branch `main-work/ask-local` starts at `26d90f1`. Use llama-server with zero GPU layers and the existing chat provider's generated response schema. Score every run on the 25 checked-in sentences, including refusals.

Compare Q4 GGUF builds of Llama 3.2 1B Instruct, Qwen2.5 1.5B Instruct and SmolLM2 1.7B Instruct. Verify each model's upstream licence and pin the artifact before recording measurements. Keep server build, CPU threads, sampling and context fixed. Restart the server between settings. Compare site and sentence slices, zero and a few similarity-selected approved examples, instruction variants, and explicit cache on/off. Keep benchmark answers out of the example pool.

Record correct out of 25, latency to first nonempty text, total time, peak server RSS and cached prompt tokens for every model and setting. Select by correctness first, then latency and memory. Ship the measured provider with a checksum-verifying fetch script.

## Candidate weights

All three use Bartowski Q4_K_M GGUF conversions. The licence below comes from the upstream model card. SHA-256 digests come from the conversion repositories' Git LFS metadata.

| Model | Upstream licence | GGUF SHA-256 |
| --- | --- | --- |
| SmolLM2 1.7B Instruct | Apache 2.0 | `77665ea4815999596525c636fbeb56ba8b080b46ae85efef4f0d986a139834d7` |
| Llama 3.2 1B Instruct | Llama 3.2 Community License | `6f85a640a97cf2bf5b8e764087b1e83da0fdb51d7c9fab7d0fece9385611df83` |
| Qwen2.5 1.5B Instruct | Apache 2.0 | `1adf0b11065d8ad2e8123ea110d1ec956dab4ab038eab665614adba04b6c3370` |

The baseline sends both schemas in the system message and the generated constraint in the API request. The compact setting keeps the caller's instructions and site context in the system message and sends the generated constraint once in response_format. Select a comparison with KYUBI_ASK_BENCH_SETTING=baseline, compact, site or nocache and KYUBI_ASK_BENCH=local. The existing bench counts guarded refusals toward correctness and reports first-text and cache usage only for returned drafts.

## Reviewer run

CPU llama-bench b12606, zero GPU layers, four threads, two repetitions. Standalone pp256 and tg32 throughput, in tokens per second:

| Model | Prompt | Generation |
| --- | ---: | ---: |
| Llama 3.2 | 211.7 | 27.8 |
| Qwen2.5 | 155.8 | 22.2 |
| SmolLM2 | 111.9 | 19.6 |

Use a sentence slice, compact instructions and prompt caching throughout. Restart between model/example-count combinations. Give the first provider call 300 seconds and keep the server warm for subsequent sentences. Compare zero and three retrieved examples from six held-out sample rules. Score all 25 with the original checker. Report cold wall time and warm median wall time separately. The acceptance threshold is 20/25 correct and at most 30 seconds warm.

Warm latency covers sentences 2–20, including failed drafts and retries. Sentences 21–25 are pre-provider guard cases. First text covers observed streams. Cache is the bench-reported percentage for returned calls.

| Model | Examples | Correct | Cold total s | Warm first text s | Warm total s | Peak RSS MiB | Cache |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| llama | 0 | 5/25 | 46.09 | 0.51 | 57.65 | 2142 | 0% |
