# Rules, Ask: a sentence becomes a checked draft rule
Status: DONE (merged 2026-11-19; reviewer fixed the live Claude call, see Review 1)
when the engine fix (1A1) lands)

Branch: main-work/rules-ask, from main. Never push to main.
Prompt: `Read rules.md, docs/designs/rules-engine.md and tasks/lanes/rules-ask.md on branch main-work/rules-ask, then build it.`

## Brief
Goal: `kyubi rules draft "<sentence>"` turns a person's sentence into a draft rule in the
frozen rule format (docs/designs/rules-engine.md sections 2-3, schema `kyubi.rule/v1` from
1A0, crate kyubi-rules-lang), checked by Kyubi, and prints a plain-English summary, the
assumptions the model made, and the check result. Nothing runs and nothing is sealed as
active: a draft is a proposal (section 10 states: draft -> checked). Users never see YAML.

How (four steps, each its own small part with tests):
1. Context slice: from the sentence, find the matching things in the site's context (names,
   kinds, word dictionary), follow relations one or two steps (is on, has part), and collect
   their readings with units, the site settings by name, and the actions this site has
   configured. Bounded by settings (items and bytes). If nothing matches, stop and say which
   words were not found; never call the model. Keep this a separate function with a typed
   input and output: it will later be exposed to outside assistants (MCP), so no CLI or model
   details inside it.
2. Model call, plug and play (owner 2026-11-18: "Claude now, offline later, no hardcoding").
   Kyubi's side knows only one contract, `Drafter`: input = instructions, the rule format
   (JSON Schema with the slice's names as enums), the slice, the sentence; output = the
   draft as JSON text, or a typed refusal / cut-off / unavailable. Kyubi validates every
   answer itself and never trusts a provider. No provider name, URL, header, model id or
   provider feature appears outside its provider. The provider is chosen in site settings
   (`[ask] provider = "<id>"` plus that provider's own settings block) and is installed and
   reviewed like an adapter package (digest, declared network use, credentials as references),
   so a site swaps providers without a Kyubi release. A site with no provider configured gets
   a plain "Ask is not set up here" and everything else works.
   Ship two providers: (a) a local, offline one speaking the OpenAI-compatible chat
   endpoint that llama.cpp, Ollama and vLLM serve on the site's own machine (URL and model
   from settings; JSON-schema constrained output where the server supports it, otherwise
   plain JSON that Kyubi validates), tested against a stub server; (b) Claude, below. Adding
   a third provider must need no change in Kyubi's code: prove it with a test provider.
   First provider in detail, Claude Messages API over HTTPS with the workspace's reqwest (no
   SDK exists for Rust; raw HTTP):
   - POST https://api.anthropic.com/v1/messages; headers `x-api-key` (from the credential
     provider as a reference, never a file or log), `anthropic-version: 2026-10-21`,
     `content-type: application/json`.
   - Model from the provider's settings (shipped example: `claude-opus-5-5`); `output_config: {effort: "high",
     format: {type: "json_schema", schema: <the rule schema with every name field an enum of
     the slice's real names>}}`. The API needs `additionalProperties: false` on every object
     and does not enforce numeric or length limits: Kyubi's own checker enforces those.
   - The static part (instructions, the rule format, the example rules) first in `system`
     with `cache_control: {type: "ephemeral"}`; the slice and the sentence after it.
   - `max_tokens` 16000; check `stop_reason` before reading content: `refusal` and
     `max_tokens` are reported plainly, never parsed as a rule. Refusal fallback: header
     `anthropic-beta: server-side-fallback-2026-07-01` and `"fallbacks": "default"`.
   - What leaves the site: the sentence and the slice only. Never readings, never secrets.
     The request is logged without the key; its size is bounded.
3. Check with Kyubi's own checker (1A0): schema, every reading and action exists in the
   slice, units convert, the rule's tests parse. On failure send the errors back to the model
   at most a set number of times (setting), then report that it could not be drafted.
4. Show: the plain-English summary (rendered from the checked rule by Kyubi, not text from
   the model), the assumptions list, the check result. The replay ("would have fired N times
   in the last 7 days") plugs in after the 1A1 fix lands: leave a clear hook and say so.

What breaks (each a test):
- Tests run without a key against recorded model answers (a fake `Drafter`); one real-call
  test runs only when a key is present, and skips with a reason otherwise.
- Bad drafts refused: an invented reading or action, a wrong unit, an unknown function, a
  malformed answer, a refusal, a cut-off answer.
- Hostile: a sentence that tries to make the model ignore its instructions or name other
  sites; a 100 kB sentence; a slice over its budget. Refused or bounded, never a crash.
- The key never appears in output, logs, errors or test snapshots.
Don't: run or activate a rule; send readings; add a second rule format; hard-code model ids
or limits in code (settings); call the API in normal tests.
Check: fmt; clippy -D warnings; the affected crates' tests; `cargo test --workspace`
(name refused tests); a short tutorial in Result with three sentences on the demo plant and
what the command printed for each (recorded answers if no key).

## Result

- `kyubi rules draft` uses confirmed site mappings and declared relations, verifies the provider digest, checks the answer locally, and prints a proposal. Replay awaits evaluator support.
- `projection_uses_the_packs_declared_relationships_and_readings` checks the mapping projection. `a_large_match_is_refused_instead_of_silently_truncated` uses 10,000 things. `slice_refuses_oversize_and_missing_matches` covers 100 kB input, the slice budget, and no site match.
- `hostile_answers_are_refused_even_when_the_sentence_matches` refuses invented readings, targets, another site, wrong sorts and units, unknown functions and paths. `recorded_provider_retry_checks_rule_and_bounds_work` checks bounded repair after malformed output.
- `provider_refusal_cutoff_and_unavailability_do_not_retry` and `hanging_provider_is_bounded_and_called_once` cover the provider failure paths. `echoed_credential_is_refused_even_inside_escaped_json` checks credential echoes.
- The loopback chat and reviewed process tests pass. Live Claude skipped because `KYUBI_ASK_LIVE_TEST_KEY` was unset.
- The pinned Rust toolchain passed formatting, all-target Clippy for both touched crates, the Ask suite and the 13 rules-language contract tests. [Three recorded demo commands and outputs](../../docs/tutorials/030-draft-a-rule.md).
- The wider CLI suite refused the container's overlay filesystem for WAL-backed fixtures in the binary and `adapter_packages`, `command_audit`, `context_schema`, `parquet_export` and `workspace_cli`.
- The workspace run passed Ask and reached the same WAL refusal in existing fixtures, including
  `timed_release_survives_real_wal_restart_without_redispatch`, `fins_package_passes_unchanged_shared_suite`,
  `installed_kafka_delivery_contract` and `old_sealed_records_reopen_from_a_real_disposable_wal`.
  Checks ran on Linux. Windows verification remains for review.

## Review 1 (laptop, 2026-11-19): fixed by the reviewer, merged
Workspace and no-Docker smoke pass with the CLR core. The live Claude call failed (400): the
copy of the rule schema sent to the API carried keywords constrained decoding does not take
(maxProperties, length and number limits, oneOf, structural keys beside anyOf) and, once
those were handled, more optional fields (40) than the strict format allows (24). Fixed: the
Claude address, API version and beta flags are in the provider file; unsupported limits are
stripped from the copy sent (Kyubi's checker still enforces them on the answer); oneOf is sent
as anyOf with shared fields moved into each branch; strict format is a provider setting, off
for Claude, and a fenced JSON answer is read. The live test drafts and checks a rule from a
sentence in about 9 s; the key never appears in output. Replay still waits for the engine.
