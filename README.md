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
