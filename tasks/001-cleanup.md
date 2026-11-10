# 001 — Replace the heavy process with WANT.md + tasks/
Status: DONE

## Brief
Goal: remove the process documents; leave only WANT.md, rules.md and tasks/ as the workflow.
Precondition: the r4 credential work is committed and `git status` shows only
`tools/local-demo.ps1` (user-owned, never touch) and the files of this task. If not, set STUCK.

Change:
1. `git rm -r` these: docs/stories/, docs/designs/, docs/reviews/, AI_PLAYBOOK.md,
   docs/development-checklist.md, docs/delivery-roadmap.md, docs/integration-roadmap.md,
   docs/verification-roadmap.md, docs/cmms-roadmap.md, docs/configuration-audit.md,
   docs/workspace-rehearsal.md. Also delete the untracked
   docs/{stories,designs}/2026-11-09-012-state-machine-audit.md.
2. Replace all of rules.md with the "New rules.md" block below, exactly.
3. Replace AGENTS.md, CLAUDE.md, GEMINI.md and .github/copilot-instructions.md, each with
   exactly: `Read tasks/README.md and do the next step. WANT.md says what; rules.md says how.`
4. Rewrite README.md to ≤ 60 lines: what Kyubi is (from WANT.md), link to docs/install.md
   and docs/getting-started.md, the main commands (`kyubi run`, `read`, `verify`, `status`,
   `open`, `adapters`, `connections`), and a list of links to the remaining docs/ guides.
5. Fix every link to a deleted file (in kept docs, ADRs, connector READMEs): replace it
   with plain text or remove the sentence. In docs/patent/caas-invention-notes.md (user-approved):
   change only the links, to plain text + "(git aa90bf2)", e.g. `delivery roadmap (git aa90bf2)`.
6. Add WANT.md and tasks/ to the commit. One commit: "Replace process docs with WANT.md and tasks loop".

Don't: touch code, ADR content beyond link fixes, docs/patent/ beyond step 5, tools/local-demo.ps1, data/.

Check:
- `git grep -nE "docs/(stories|designs|reviews)/|AI_PLAYBOOK|development-checklist|(delivery|integration|verification|cmms)-roadmap|configuration-audit|workspace-rehearsal" -- . ":!tasks/"` prints nothing.
- `git diff --check HEAD~1` prints nothing.
- `git show --stat HEAD` contains only .md files (plus deletions), no crates/ files.

New rules.md:
```markdown
# Rules for any agent

1. Read WANT.md and your task file in tasks/. Work only on that task.
2. Make the smallest change that works. No new docs, stories or diagrams unless the task says so.
3. Never break the "Never break" list in WANT.md.
4. Windows/PowerShell, pinned toolchain. Set CARGO_INCREMENTAL=0, CARGO_BUILD_JOBS=2,
   KYUBI_SKIP_DOCKER_TESTS=1. Run cargo fmt --check, clippy -D warnings on touched crates,
   and the tests for touched code. No full-workspace or ignored tests unless the task says so.
5. One commit per task. Stage only the task's files.
6. If the same check fails twice, stop: set the task to STUCK and write why.
7. Never touch tools/local-demo.ps1, data/ or WAL folders, or credentials.
```

## Result

Commit: containing cleanup commit (git log -1 -- tasks/001-cleanup.md).
Changed: removed specified process documents; installed exact workflow rules/entry points; README is 55 lines; fixed retained links, with patent edits limited to authorized links and historical commit references.
Check output: no-reference grep excluding tasks/ PASS; exact rules/entry text and deleted-link checks PASS.
Check output: whitespace and documentation-only staged scope PASS; post-commit checks follow against the same change.
Problems: none; code, data, WAL, credentials and tools/local-demo.ps1 untouched. No Cargo tests needed for documentation-only changes.

## Review
Unblocked by Claude: settings.rs was a stale index stat only (worktree hash == index hash
f6dc1fe). `git add` refreshed it; `git status` now shows only the expected files. Proceed.
Verdict: REDO (user decided 2026-11-09)
Fixes: 1. Patent notes: link-only fix allowed, see step 5. 2. Grep check now excludes tasks/.

Review of a26c0b6:
Verdict: DONE
All three Check commands pass (grep empty, diff --check empty, no crates/ files; only
non-.md entry is the deleted prototype .html). rules.md matches exactly; the 4 entry files
match; README 55 lines, links resolve; patent diff is link-only with "(git aa90bf2)".
git status shows only tools/local-demo.ps1. WANT.md "Working now" unchanged.
