# Watch an approved rule run

Once a rule version is approved, Kyubi runs it against the site's sealed readings. What it
finds is sealed too, in the site's rules log, so you can check later why a rule fired. A rule
only flags and notifies. Writing to the plant always goes through write approval.

## What runs it

`kyubi run` starts the rules runtime beside collection when the rules role is installed (the
`everything` profile has it). Every tick (one second by default) it reads what is new in the
raw log and in the definitions log. It hands both to the rules engine and seals the results in
`rules/`, a folder beside the state store.

- Approving a version seals the engine's definition of it. The first time, it also seals the
  rule's binding to this site. The rule runs from the next tick.
- Pausing a rule stops it from being evaluated; resuming lets it run again. A restored version
  replaces the running one in the same way.
- A version that cannot run on this site (a reading it names does not exist here, an unknown
  name) is refused when you choose Send for approval. A definition the engine refuses later
  shows on the Sites tab as "can't run yet", with the reason.
- After a restart the runtime finishes any part of the rules log that was half written, and
  never seals a result twice. If it was stopped for a while, it catches up in bounded steps.

## See it on the Rules screen

- A rule whose condition holds now is marked firing in the list, with when it started.
- The When card says "met" or "not met" (for a rule over several things, "met for 2 of 3"),
  and the Do card shows it as done while the rule fires.
- If a rule has no result yet, the screen says so.
- A draft shows what it would have done over the last days of readings (7 by default). This
  replay never writes to the live rules log.

## Settings

The engine's bounds and the replay's days are data. To change them for a site, copy
`crates/kyubi-role-rules/rules-runtime.toml` beside the site's configuration, then edit the
copy. A value the engine refuses stops `kyubi run` with the file and the reason.

## Check it

From the repository root:

```powershell
cargo test --locked -p kyubi-role-rules an_approved_rule_runs -- --nocapture
```

This test runs the whole path:
- a tank and its temperature point in the raw log, with a hot reading;
- a rule asked for, then approved by another person;
- the runtime ticking, and the rule firing ("met");
- a draft's "would have fired";
- a pause, then a restart that seals nothing new.

Expect:

```text
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 25 filtered out
```

For the engine's side of pausing:

```powershell
cargo test --locked -p kyubi-rules-engine --test main -- pause::
```
