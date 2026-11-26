# Lane: rule tests (engine core)

Branch `main-work/rule-tests-engine` from `main-work/relationships-sql-names`. Owner: "Yes" to
building rule tests (2026-11-24). The screens are Codex's (`main-work/ux-rule-tests`); this lane is
the engine and the web contract only.

## What it does

- A rule version keeps its tests: a sealed `RuleTests` record (kind 38, definitions log) holding
  the tests as canonical JSON and their digest. Known answer from tools/rules-kat.py
  (fixtures/rules/RuleTests.hex).
- A test: a name, why it is there, readings (device, adapter, address, encoding, time, value as
  decimal text) and what the rule must do over them: `fires` or `quiet`.
- `RuleChange::Tests { version, tests }` keeps tests with a waiting version, in place of its
  earlier ones. No separate approval: the person who approves the version approves its tests.
  An approved version's tests cannot be changed; a new version gets its own.
- Each test runs through the rules engine's derived-time replay (the same path as "would have
  fired"): the site's newest context snapshot, then the test's readings, sealed in memory as a
  raw log of their own. Nothing is written to the live rules log.
- `RuleView.tests`: every test of the version shown, with passed / failed / not run (and why),
  and when the rule became true. Remembered per rule, document, tests and raw log head.
- Approval (`Send`) is refused while any test of that version has not passed (failed or not run).
  Reading of the owner's "a failing test blocks saving": saving the rule = approving the version.
  Saving a failing test is allowed, so a person can keep a test that shows a fault until the rule
  is fixed; the screen shows it failed and the version cannot be approved.
- The approved `RuleDefinition.tests_digest` is the digest of that version's tests (was the digest
  of nothing).
- Copy a real moment: `LookQuery::RuleMoment { from_ms, to_ms }` returns the readings the raw log
  keeps in that range (numeric and yes/no only), oldest first, ready to paste into a test.
- Bounds are settings (rules-runtime.toml `[tests]`): 50 tests per version, 2000 readings per
  test, 2000 readings per moment, a moment of at most one hour.

## Not in this lane

- Copying a test is a screen action (copy the case, change it, save the list): no engine change.
- "Say it" (writing a test from a sentence) comes later.
- The fake front door keeps no rules, so it answers `rule_moment` as unsupported, as it does
  `rule`.

## Proof

- kyubi-role-rules: a version whose tests do not all pass is not approved and its tests go into its
  definition (real logs: propose, keep tests, a failing one blocks Send, fixed, approved, digest
  checked, approved tests cannot change); a real moment is the readings kept between two times and a
  longer one is refused; values round-trip to the source's bytes; bad tests and over-limit tests
  are refused; the sealed form is the contract's canonical JSON.
- Web contract: sample of every new type and request, decoded in decode.test.ts.
