# How work happens

Roles: **Claude** = architect and reviewer. **Codex** = builder. **You** = decide.
Chat context is cleared every run. These files are the only memory:

- `WANT.md` — what we are building (you own it)
- `rules.md` — how any agent works
- `tasks/lanes/<lane>.md` — one file per lane, its current task on top (the only open work)
- `tasks/known-holes.md` — the one list of holes: everything still to fix
- `tasks/ROADMAP.md` — milestones and what is being checked now

## The loop

Every task file starts with `Status:` — one of `BRIEF`, `BUILT`, `DONE`, `REDO`, `STUCK`.

| Status | Who acts | What they do |
|---|---|---|
| none, or latest is `DONE` | Claude | Write the next task from WANT.md "Next" as a new file, status `BRIEF`. Ask you only if a real decision is needed. |
| `BRIEF` or `REDO` | Codex | Do the Brief (and the Review fixes, if REDO). Fill in Result. Set `BUILT`. Commit (task file included), push. |
| `BUILT` | Claude | Check the commit against the Brief, run the Check commands. Write Review. Set `DONE` or `REDO`. Commit the task file, push. |
| second `REDO` fails, or anyone is blocked | You | Status `STUCK` — you decide. |

When a task is `DONE`, Claude also updates "Working now" in WANT.md if it changed.
Before `DONE`, Claude follows the task's tutorial step by step (rules.md 12).
When a task is `DONE` or you make a decision, Claude adds one plain-words line to `CHANGELOG.md`.

## Done means (every task; one "no" is REDO)

1. The reviewer ran every Check command on the laptop and each passed. A test that skips
   itself, or passed only on a second try, does not count (a test that failed once is a fault).
2. Every kind of test was done for what the task touches, each named in Result and seen to
   run by the reviewer: unit; integration (end to end, source to log to destination, against
   a real server where one exists); stress (load, long run, outage, kill mid-run); security
   (hostile input, injection, secrets, refused without the right to act); integrity (nothing
   lost, doubled or reordered, and the sealed log still verifies). Every "What breaks" line
   in the Brief maps to one of them. "Assumed", "by design" or "not applicable" without a
   reason the reviewer accepts is a no.
3. The reviewer followed the tutorial step by step and every step gave the stated output.
4. No rule in rules.md is broken: shared code knows no protocol, vendors are data, limits and
   lists are settings, nothing copies a piece that already exists.
5. Nothing was added that only grows (disk, memory, a queue) without a stated limit.
6. The Review says in plain words what this task does not cover.
7. WANT.md "Working now", README.md and CHANGELOG.md say the same thing as the code, in the
   same commit.

## The prompt (same for both agents)

```text
Read tasks/README.md and do the next step.
```

## Task file template

```markdown
# NNN — short name
Status: BRIEF

## Brief            (Claude writes — ≤ 40 lines)
Goal: one sentence, tied to a WANT.md item.
Covers / does not cover: what "done" will mean here, and what it will not.
Build on: the existing piece this reuses or extends (rules.md 11, 13).
Change: the files/crates to touch and what to do, as numbered steps.
What breaks (rules.md 14): one line each, with the behaviour wanted —
  under load; when the far side fails, hangs or returns rubbish; hostile input;
  after a month of running (disk, memory, queues, anything that only grows).
Settings, not code: the limits, names and lists that must be data.
Don't: anything out of scope.
Check: exact commands that must pass, the test for each "What breaks" line,
  and what "works" looks like.

## Result           (Codex writes — ≤ 14 lines)
Commit: <hash>
Changed: ...
Check output: pass/fail per command, one line each.
Tutorial: docs/tutorials/NNN-name.md (rules.md 12), or "nothing to try" and why.
Load and security: per failure case, what happens and the test that proves it (rules.md 14).
Problems: ...

## Review           (Claude writes — ≤ 14 lines)
Verdict: DONE | REDO
Done means: 1 to 7, yes or no each.
Does not cover: ...
Fixes (if REDO): numbered list.
```

A finished task file is deleted once it is merged (git history keeps it); there is no
`tasks/done/` folder.

Several lanes work at once (tasks/ROADMAP.md); each lane writes only its own task files.

## Branches (owner 2026-11-29)
- One branch per lane at a time. A branch is deleted when it merges; a check copy is deleted
  when its check ends. Unfinished work that stops is kept as a tag `archive/<branch>`.
- Nothing reaches main without the full check passing on the mini: the guard tests plus the
  tests of every crate the change touches (tools/affected.py). No exceptions.
