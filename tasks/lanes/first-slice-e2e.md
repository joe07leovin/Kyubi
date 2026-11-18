# Slice 1, part C: end-to-end tests and the owner's start-up
Status: BRIEF (owner 2026-11-17)

Branch: main-work/first-slice-e2e, from origin/main-work/first-slice (merge Part A and Part B
branches whenever they move). Never push to main.
Prompt: `Read rules.md, tasks/lanes/first-slice.md and tasks/lanes/first-slice-e2e.md on branch main-work/first-slice-e2e, then build part C.`

## Brief
Goal: prove slice 1 end to end the way the owner will use it, and make starting it one step.
1. A start-up script for the owner (tools/first-slice/start.ps1 and start.sh): starts the
   MELSEC simulator and `kyubi run` with the front door on, in a fresh demo folder under the
   temp folder (never config/channels.toml, never data/), prints the address and the one-time
   login, and stops everything cleanly. All values (ports, folders, points) from one settings
   file beside it, none in the script. The first-look notes (adapter install, connection,
   mapping set-up) show what it must do; the rough edges listed under "First use" in
   tasks/known-holes.md must not appear in the owner's path.
2. Cypress tests for the six goal steps of tasks/lanes/first-slice.md, run against the fake
   engine first (Part A's updated example), then against the real start-up from step 1:
   see sources; see readings with meaning; see the plant tree; see unsure tags with reasons;
   confirm one and confirm all look-alikes; see the reading under its meaning. Plus: kill
   Kyubi and see "engine unreachable", restart and see the gap declared.
3. A smoke case (beside the package, as other cases) that runs the Cypress suite, so every
   later change is checked by the reviewer's smoke set.
4. docs/tutorials/first-slice.md: the owner's click-by-click steps, written from what the
   tests do, with real screenshots.
What breaks: the start-up script run twice, or after a crash, still starts clean; a busy port
is reported plainly; the tests do not depend on timing (wait on what the page shows, never
fixed sleeps; races are faults).
Check: the Cypress suite green three runs in a row on the real start-up; the smoke case passes.

## Result
