# Ask as one shared service
Status: BRIEF (owner-approved 2026-11-21: tasks/known-holes.md, first item, with its speed, offline
and small-model notes; designs docs/designs/v27/ask-rules-live.html and ask-setup.html; requested
by the reviewer on the owner's behalf, 2026-11-21)

Branch: main-work/ask-service, from origin/main. Never push to main.
Prompt: `Read rules.md, tasks/known-holes.md (Ask as one shared service),
docs/designs/v27/ask-rules-live.html and tasks/lanes/ask-service.md on branch main-work/ask-service,
then build it.`

## Goal
One Ask, used by everything that turns a person's sentence into a checked draft: rules first,
then set-up, model and naming. Providers are data. A wrong answer is checked by the caller's own
checker and retried once on another provider. The answer streams into the rule review screen as
For each / When / Only if / Do cards, with the assumptions to confirm. Nothing runs until a person
approves it.

## Covers / does not cover
Covers:
- the kyubi-ask crate (port, provider profiles, Drafter contract, model slice, limits,
  assumptions, retry on another provider);
- rules moved onto it;
- the Claude provider with every knob in its file (effort, thinking, cache, stream);
- an offline local chat provider (llama.cpp-compatible, CPU only, output forced by the server's
  grammar from the caller's schema);
- caching proven from usage counts;
- site examples picked by similarity;
- the rule review screen from the live draft;
- a 20+ sentence test set and the measured provider table that picks the default.

Does not cover: set-up, model and naming Ask screens (they plug into the port later; the port
is shaped for them now); LoRA fine-tuning (parked, owner).

## Build on
- kyubi-role-rules/src/rules_ask (today's Ask: slice, draft, provider, checker), the rules
  language (kyubi-rules-lang), connectors/ask-claude and ask-local provider files;
- the front door's job progress (`/v1/jobs/progress`) for streaming to the screen;
- the Claude Messages API over HTTPS: raw HTTP, because Rust has no official SDK; SSE streaming;
  `cache_control` breakpoints; `usage.cache_read_input_tokens` and `cache_creation_input_tokens`.

## Build
1. kyubi-ask: `Drafter` (one provider: request in, text and usage out, partial text as it streams),
   `Profile` (provider file: protocol, url, model, effort, thinking, max_tokens, cache, stream,
   slice scope, credential reference), `ask()` (bounded request, caller's schema and checker,
   corrections within `retries`, then once on the next provider), `Usage`, `Limits`. Rules keeps
   its schema, slice and checker and calls `ask()`. No provider word fixed in code; the
   hard-coded effort "high" moves to the provider file.
2. Providers: Claude (messages, streaming) and local chat (llama.cpp server, `response_format`
   JSON schema turned into the server's grammar; CPU only is the server's setting, stated in the
   file). Caching: fixed instructions and the frozen schema first (one breakpoint), the site's
   slice and site schema next (a second breakpoint, per site), the sentence and examples last.
3. Site examples: approved rules of the same site, the few most similar to the sentence (word
   overlap), sent after the cached prefix.
4. Rule review screen from the live draft: the asked sentence on top, cards as the answer
   streams in, the assumptions to confirm in the Ask panel, approve/reject; nothing runs until
   approved.
5. Proof: a 20+ sentence set (data, sample names only) with what each must produce. It runs per
   provider (Claude Opus, Claude Sonnet, the local model) with time to first card, total time,
   correctness, and cache-read share. The table goes in Result; the default provider is chosen
   from it. Live Claude runs only with KYUBI_ASK_LIVE_TEST_KEY (the laptop). Hostile sentences
   and answers are refused, and the key never appears in output.

## What breaks (rules 14), each with its test
- Hostile sentence (instructions in it, oversized, control characters): treated as data,
  bounded, refused when over limits.
- Hostile answer (extra fields, wrong kind, unknown reading, the key echoed, oversized, cut off,
  refused): refused by the checker, retried within limits, then the next provider, then a plain
  failure.
- Provider down, slow or rate-limited: timeout, next provider, a plain failure; never a hang.
- Streaming cut mid-answer: nothing partial is ever approvable.
- Cache: a site change gives a new site block; other sites never share a site block.

## Result
(builder fills in)
