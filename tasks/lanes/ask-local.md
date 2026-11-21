# CPU benchmarks for local Ask
Branch `main-work/ask-local` starts at `26d90f1`. Use llama-server with zero GPU layers and the existing chat provider's generated response schema. Score every run on the 25 checked-in sentences, including refusals.

Compare Q4 GGUF builds of Llama 3.2 1B Instruct, Qwen2.5 1.5B Instruct and SmolLM2 1.7B Instruct. Verify each model's upstream licence and pin the artifact before recording measurements. Keep server build, CPU threads, sampling and context fixed. Restart the server between settings. Compare site and sentence slices, zero and a few similarity-selected approved examples, instruction variants, and explicit cache on/off. Keep benchmark answers out of the example pool.

Record correct out of 25, latency to first nonempty text, total time, peak server RSS and cached prompt tokens for every model and setting. Select by correctness first, then latency and memory. Ship the measured provider with a checksum-verifying fetch script.
