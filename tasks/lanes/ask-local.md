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

## Result

### Llama failure diagnosis before capping

The zero-example 25-sentence run scored 5/25. The five guard refusals made no HTTP requests. Each remaining sentence is identified by its one-based position in sentences.toml. Values separated by a slash are the initial request and correction retry. Prompt includes reused tokens, reconstructed from final slot tokens minus generated tokens plus the final sampled token. A hit denotes observed prefix reuse. Cancelled requests lack final timings, so output is the last logged generation count and prompt length is unavailable. Errors below are Kyubi's final reason. Original raw responses and intermediate checker messages were not logged.

| Sentence | Prompt tokens | Output tokens | Cache | Exact final reason |
| ---: | --- | --- | --- | --- |
| 1 | 190 / 235 | 406 / 513 | miss / hit | `The rule failed Kyubi's check: /id: "TK-201" does not match "^[a-z0-9]([a-z0-9-]*[a-z0-9])?$"` |
| 2 | 189 / 234 | 476 / 725 | hit / hit | `The rule failed Kyubi's check: /id: "R-103" does not match "^[a-z0-9]([a-z0-9-]*[a-z0-9])?$"` |
| 3 | 192 / 235 | 541 / 731 | hit / hit | `The rule failed Kyubi's check: /id: "TK-201, TK-202" does not match "^[a-z0-9]([a-z0-9-]*[a-z0-9])?$"` |
| 4 | 193 / 236 | 408 / 689 | hit / hit | `The rule failed Kyubi's check: /id: "TK-201, TK-202" does not match "^[a-z0-9]([a-z0-9-]*[a-z0-9])?$"` |
| 5 | 189 / 232 | 547 / 707 | hit / hit | `The rule failed Kyubi's check: /id: "R-103" does not match "^[a-z0-9]([a-z0-9-]*[a-z0-9])?$"` |
| 6 | 193 / unreported | 278 / ≥2249 | hit / hit | `The drafting provider is unavailable` |
| 7 | 188 / 231 | 397 / 525 | hit / hit | `The rule failed Kyubi's check: /id: "C-1" does not match "^[a-z0-9]([a-z0-9-]*[a-z0-9])?$"` |
| 8 | 192 / 235 | 409 / 701 | hit / hit | `The rule failed Kyubi's check: /id: "B-1" does not match "^[a-z0-9]([a-z0-9-]*[a-z0-9])?$"` |
| 9 | 190 / 233 | 403 / 521 | hit / hit | `The rule failed Kyubi's check: /id: "B-1" does not match "^[a-z0-9]([a-z0-9-]*[a-z0-9])?$"` |
| 10 | 228 / 273 | 400 / 702 | hit / hit | `The rule failed Kyubi's check: /id: "P-101" does not match "^[a-z0-9]([a-z0-9-]*[a-z0-9])?$"` |
| 11 | 202 / 245 | 434 / 373 | hit / hit | `The rule failed Kyubi's check: /id: "P-101" does not match "^[a-z0-9]([a-z0-9-]*[a-z0-9])?$"` |
| 12 | 199 / 242 | 504 / 632 | hit / hit | `The rule failed Kyubi's check: /id: "P-101" does not match "^[a-z0-9]([a-z0-9-]*[a-z0-9])?$"` |
| 13 | 199 / 242 | 245 / 392 | hit / hit | `The rule failed Kyubi's check: /id: "TK-202" does not match "^[a-z0-9]([a-z0-9-]*[a-z0-9])?$"` |
| 14 | 187 / 230 | 411 / 502 | hit / hit | `The rule failed Kyubi's check: /id: "TK-201" does not match "^[a-z0-9]([a-z0-9-]*[a-z0-9])?$"` |
| 15 | unreported | ≥2138 | hit | `The drafting provider is unavailable` |
| 16 | 191 / 234 | 263 / 590 | hit / hit | `The rule failed Kyubi's check: /id: "R-103" does not match "^[a-z0-9]([a-z0-9-]*[a-z0-9])?$"` |
| 17 | 227 / 270 | 362 / 522 | hit / hit | `The rule failed Kyubi's check: /id: "P-101" does not match "^[a-z0-9]([a-z0-9-]*[a-z0-9])?$"` |
| 18 | unreported | ≥2258 | hit | `The drafting provider is unavailable` |
| 19 | 186 / 229 | 499 / 633 | hit / hit | `The rule failed Kyubi's check: /id: "TK-201,TK-202" does not match "^[a-z0-9]([a-z0-9-]*[a-z0-9])?$"` |
| 20 | 187 / 230 | 375 / 536 | hit / hit | `The rule failed Kyubi's check: /id: "B-1" does not match "^[a-z0-9]([a-z0-9-]*[a-z0-9])?$"` |

Sentence 1 used 1.58 s evaluating its two prompts and 44.42 s generating 919 tokens. Sentence 2 used 0.89 s evaluating prompts and 56.34 s generating 1,201 tokens. Sentence 3 used 0.59 s evaluating prompts and 62.76 s generating 1,272 tokens. Actual decode throughput for these six attempts was 19.9–21.7 tokens/s. Warm cache reduced prompt evaluation, while correcting another long output dominated wall time.

The initial server already received a JSON schema, but the shared provider transformation dropped the rule ID pattern. The local schema now retains the original ID constraint, limits test and assumption counts, and supports a separate refusal object. The response limit is 384 tokens per attempt. The chat stop list includes the Llama and ChatML end-of-turn tokens. llama.cpp's JSON grammar completes the entire envelope, including assumptions and tests.

### Replay of the three reported failures

A greedy replay on the original branch revision reproduced the original prompt and output token counts and all three final errors. All six outputs parsed as complete JSON envelopes. The model spent tokens inside the rule: it wrote optional windows, repeated the sentence inside assumptions and test inputs, and used sentence text as an expected result. On retry it copied the checker message into assumptions and, for the reactor and tank-level cases, into test fields. There was no trailing prose to remove. An end-of-turn stop alone cannot shorten those fields.

| Sentence | Exact checker reason sent on retry | Cached tokens, initial / retry |
| ---: | --- | ---: |
| 1 | `The rule failed Kyubi's check: /inputs/input_1/hold_up_to: "80" does not match "^[0-9]+(\.[0-9]+)?(s|m|h|d)$"` | 0 / 166 |
| 2 | `The rule failed Kyubi's check: /inputs/input_1/hold_up_to: "20" does not match "^[0-9]+(\.[0-9]+)?(s|m|h|d)$"` | 101 / 165 |
| 3 | `The rule failed Kyubi's check: /id: "TK-201" does not match "^[a-z0-9]([a-z0-9-]*[a-z0-9])?$"` | 174 / 166 |

### Six held-out sentences, capped output

All six are positive rules. No gold drafts were included in the prompts. Times are wall seconds per sentence, including the cold call and any retries. Tokens are totals from streamed usage across all six, including failed answers and cached input. The server used four CPU threads, one slot and greedy decoding. Some local build activity overlapped this run.

| Model | Passed / 6 | Median s | Worst s | Tokens in | Tokens out | Cached input |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| llama | 0/6 | 2.62 | 17.82 | 1338 | 886 | 738 |
| qwen | 0/6 | 2.63 | 3.44 | 1223 | 194 | 632 |
| smol | 0/6 | 3.32 | 5.02 | 1367 | 146 | 684 |

Every model selected the refusal alternative on answerable sentences. Llama hit the 384-token cap twice while repeating refusal text. Faster refusals do not count as correct drafts. No model qualified on this six-case check.

### Full 25-sentence benchmark with capped output

Warm latency covers sentences 2–20, including failed drafts and retries. Sentences 21–25 are pre-provider guard cases. First text covers observed streams. Cache is the bench-reported percentage for returned calls.

| Model | Examples | Correct | Cold total s | Warm first text s | Warm total s | Peak RSS MiB | Cache |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| llama | 0 | 5/25 | 2.20 | 0.5 | 1.89 | 1560 | 0% |
| qwen | 0 | 5/25 | 2.71 | 0.69 | 1.95 | 1860 | 0% |
| smol | 0 | 5/25 | 3.20 | 0.3 | 1.69 | 2874 | 0% |
| llama | 3 | 5/25 | 6.69 | 1.46 | 3.21 | 1705 | 0% |
| qwen | 3 | 5/25 | 22.16 | 2.67 | 27.98 | 2198 | 0% |
| smol | 3 | 5/25 | 7.77 | 2.69 | 3.58 | 3517 | 0% |

No candidate reached 20/25 correct within 30 seconds median warm latency.
