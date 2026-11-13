# How work happens

Roles: **Claude** = architect and reviewer. **Codex** = builder. **You** = decide.
Chat context is cleared every run. These files are the only memory:

- `WANT.md` — what we are building (you own it)
- `rules.md` — how any agent works
- `tasks/NNN-name.md` — one file per task, highest number = current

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

## The prompt (same for both agents)

```text
Read tasks/README.md and do the next step.
```

## Task file template

```markdown
# NNN — short name
Status: BRIEF

## Brief            (Claude writes — ≤ 30 lines)
Goal: one sentence, tied to a WANT.md item.
Change: the files/crates to touch and what to do, as numbered steps.
Don't: anything out of scope.
Check: exact commands that must pass, and what "works" looks like.

## Result           (Codex writes — ≤ 10 lines)
Commit: <hash>
Changed: ...
Check output: pass/fail per command, one line each.
Tutorial: docs/tutorials/NNN-name.md (rules.md 12), or "nothing to try" and why.
Problems: ...

## Review           (Claude writes — ≤ 10 lines)
Verdict: DONE | REDO
Fixes (if REDO): numbered list.
```

Only one agent works in the folder at a time.
