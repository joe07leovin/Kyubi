# Slice 1, part C: end-to-end tests and the owner's start-up
Status: BRIEF, laptop (owner 2026-11-18: moved from Codex cloud to the reviewer on the laptop)

Branch: main-work/first-slice-e2e, from origin/main-work/first-slice (merge Part A and Part B
branches whenever they move). Never push to main.
Prompt: `Read rules.md, tasks/lanes/first-slice.md and tasks/lanes/first-slice-e2e.md on branch main-work/first-slice-e2e, then build part C.`

## Brief
Rescoped 2026-11-18. Part A left web/cypress/e2e/first-slice.cy.ts (six goal steps, wrong
token refused, no outside requests), tools/first-slice/prepare.py and
docs/tutorials/first-slice.md. Cypress cannot fetch its browser in the cloud sandbox, so this
part is done on the laptop by the reviewer. Codex cloud #2 takes the relay instead.
Do:
1. Run the Cypress suite on the laptop against a prepared folder and `kyubi run`; fix what fails
   (in the app or the test, with the cause named).
2. One start command for the owner (tools/first-slice/start.ps1 and start.sh, over prepare.py):
   fresh folder under the temp folder (never config/ or data/), source chosen by one setting
   (simulator now; the live plant through the Sparkplug reader once that lane merges), starts
   `kyubi run` with the front door, prints the address and the token, Ctrl+C stops all.
   Every value from one settings file beside it. Run twice or after a crash: starts clean; a
   busy port is said plainly.
3. A smoke case that runs the Cypress suite, so every later change is clicked through.
4. Bad-day step: kill Kyubi, the page says it is not answering; restart, the gap is declared.
5. The tutorial updated from what the tests do, with simulator screenshots.
Check: Cypress green three runs in a row on the real start-up; the smoke case passes; tests wait
on what the page shows, never fixed sleeps.

## Result
