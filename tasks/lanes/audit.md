# Side task — read the whole codebase and say what must be cleaned up
Status: BRIEF

Owner, 2026-11-14: "instead of features tomorrow we do a thorough check of codebase and
refactoring and merging everything, proper strict refactoring." This task is the check. It is
reading only: change no code, no tests, no data files. The refactoring itself is done
afterwards on the laptop, one finding at a time, where it can be proven.

Two halves, one per window, each on its own branch from origin/main, each writing one file:
- Half A, shared code: branch `main-work/audit-shared`, findings in
  `tasks/lanes/audit-findings-shared.md`. Every crate that is not one adapter's own:
  kyubi-core, kyubi-config, kyubi-context, kyubi-wal, kyubi-fs, kyubi-security,
  kyubi-process, kyubi-source-process, kyubi-sink-process, kyubi-names, kyubi-sql-sink,
  kyubi-http-sink, kyubi-http-authorization, kyubi-plant-source, kyubi-push-source,
  kyubi-ingest-json, kyubi-command, kyubi-command-mqtt, kyubi-gateway, kyubi-mqtt,
  kyubi-parquet, kyubi-bin, kyubi-tui, and the open branch `main-work/write-packages`.
- Half B, packages and proof: branch `main-work/audit-packages`, findings in
  `tasks/lanes/audit-findings-packages.md`. Every `native-*`, `template-*`, `kyubi-*-names`
  crate, `connectors/`, `tools/` (the smoke runner above all), the tests and suites, and
  `docs/tutorials`. Also the open branches `adapters/messaging-and-files`,
  `adapters/sql-rest-csv-in`, `adapters/open-databases-out`, `adapters/plant-protocols-in`
  and `adapters/business-systems-in`: what each still holds that main does not.

## Brief
Read first: rules.md (all thirteen rules), WANT.md "Never break", tasks/lanes/README.md, and
the "Laptop re-check" sections in tasks/lanes/data-and-plant.md and
messaging-and-business.md (they show what kind of fault reached main's doorstep on
2026-11-13).

Look for, and report each one you find:
1. The same thing existing twice: a reader, loader, lifecycle, harness, parser, lock, cleanup,
   error type, settings struct (rules 9, 11). Known suspects to confirm or clear: the three
   shared source crates (plant, poll, push) repeat one lifecycle; a second qualification
   harness beside the installed one; the Python openMAINT connector beside the openMAINT
   profile; `java-plc4x` and `python` runners beside the native path.
2. Something a customer may want to change, or a vendor, product, protocol or level name,
   written in Rust in a shared crate (rules 8, 10, 13). Exceptions written into the
   adapter-agnostic guard, and whether each is still needed.
3. Code no path reaches, a feature switch nobody sets, a file nobody includes, a test that
   cannot fail, a compatibility shim (the dev phase allows none).
4. A shared crate that knows something it should be told (a hard-coded list, limit, id or
   path; a dependency pointing the wrong way; a package crate used as a library by another).
5. Proof that is weaker than it reads: a smoke case that SKIPs, a test that only runs where
   it cannot fail, a tutorial step nobody can follow, "passes" claimed from a stand-in only.
6. Files too large or doing several jobs, where a split would make a later change safer
   (name the jobs; do not propose a split for size alone).
7. Anything that breaks or weakens a "Never break" line.

For every finding write exactly: where (file and line or lines); what, in one plain
sentence; which rule; how big (S: under an hour, M: a day, L: more); the one change that
fixes it; what could break and which existing test would catch it. No finding without a
place. Do not report style. Do not propose new features.
Rank them: first what could lose data or write wrongly, then what makes the next change
unsafe, then duplication, then tidiness. At most forty findings per half; if there are more,
say how many of which kind were left out.
End with two short lists: "delete outright" (safe removals with nothing depending on them)
and "decide first" (where the right fix is a choice the owner or reviewer must make).

Don't: edit anything but your findings file; run or weaken a guard; guess at code you did
not open; repeat a finding the other half owns (note it in one line and move on).

## Review
