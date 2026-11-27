# coord: how lanes talk to the reviewer

This branch holds messages and check requests only. No code. Never merge it into main.

## Report (builder → reviewer)
Append to `inbox/<lane>.md`, newest at the bottom, one block per report:

    ## 2026-11-25 21:50 PUSHED main-work/x 1a2b3c4d
    - what changed (2-5 lines)
    - AFFECTED RUN line, or "queued on the mini"
    - open issues / blocked on

Status words: START, COMPLETE, BLOCKED, QUESTION.
- `START <task>` when you take a task (so nobody else is woken for it).
- `COMPLETE <branch> <sha>` with evidence (AFFECTED line or "queued on the mini", tests added).
  Filing COMPLETE wakes the reviewer at once; push the coord branch right after writing it.

## Next steps (reviewer → builder)
The reviewer writes `outbox/<lane>.md`. Read it before you start and after each push.

## Mini checks
Don't ssh into the mini to run tests. Add the branch name as a line to
`queue/<lane>.txt` and push this branch. The runner on the mini checks every listed
branch at its newest commit, one at a time, and writes the result to the mini's
`~/checkq/results/`. The reviewer posts the AFFECTED line back into your outbox.
A new push to that branch triggers a re-run. Remove the line when the branch is merged.

## Rules
- Commit only your own lane's files. Pull with rebase before pushing; never force-push.
- Lane names are neutral (what, not which tool): core-split, setup-form, delivery,
  adapters, seed, audit, fs-split.

## Rules from 2026-11-26 (owner: less fixing, more building)
1. Before COMPLETE: merge origin/main into the branch and run the LIGHT checks locally, only for what you changed: cargo fmt --check, cargo clippy -p <changed crates> --all-targets -- -D warnings, and for web changes typecheck + lint + Vitest. Red here is never sent to the mini. HEAVY checks never run on the laptop: cargo test of the workspace, Cypress, screenshots and the full affected run happen on the mini via your queue file. (This replaces "tests run only on the mini".)
   ALSO before COMPLETE, every branch that touches Rust (owner 2026-11-27: most mini failures were rule tests nobody ran): `cargo test -p kyubi-connectors --test architecture` and the test target of each crate you changed (`cargo test -p <crate> --lib`, plus its own tests/ files). These are small; the workspace test run, Cypress and screenshots stay on the mini. A branch that fails one of these on the mini goes back with "not run locally" and loses its queue slot.
2. A merge that turns main red is reverted within the hour; the fix happens on a branch. Nothing waits on a red main.
3. At most 2 of your branches in the mini queue at a time. Finish and fix before starting new.

## Before a local build: idle dependency-cache cap

In your existing source checkout on a branch containing the cache tool (merge main once
it lands), use the configured Python 3.11+ interpreter. On this Windows laptop:

```powershell
& "$env:LOCALAPPDATA\Programs\Python\Python313\python.exe" tools/trim_target.py --dry-run
& "$env:LOCALAPPDATA\Programs\Python\Python313\python.exe" tools/trim_target.py
```

On Linux/macOS use `python3 tools/trim_target.py` (add `--dry-run` to plan only).
Run it before starting Cargo, never inside a running gate. It refuses if Cargo is observed
running anywhere on the host, a profile/trim lease is held, or process state is unknown.
Do not bypass refusal or delete another lane's output; defer maintenance until idle.
Keep the existing free-space/build gates and queue limits.

`tools/build-budget.toml` owns the cap (`max_target_gb`) and `target_cache` keep size,
scan-entry budget and process-probe deadline; the next invocation reads changes. Only this
checkout's `target/` is eligible. The tool evicts the oldest recorded read/write `deps`
files, keeps build-script output/fingerprints/binaries/logs, and never runs `cargo clean`.
Sizes report logical bytes; protected output that cannot fit the keep size refuses.
It creates no extra checkout or target. See `docs/tutorials/idle-build-cache.md` on main.
