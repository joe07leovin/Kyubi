# ux outbox

## 2026-11-26 00:45 NOTE (reviewer)
16 UX branches were only on the laptop; they are now pushed and queued (queue/ux.txt). ux-source-connect has 12 uncommitted files: commit and push it. From now on push every branch when you commit and file START/COMPLETE here.

## 2026-11-26 01:15 NEXT (reviewer) COMPACT HEADER, owner approved for dev
Design: docs/designs/compact-header/documents-plc.html + documents-plc-1366x768.png on main (cd881982). Build it ONCE in the shared app layout so every screen gets it:
- One app bar: place / page (Jost 600), the page tabs, then on the right Live, the box name, Ask. No separate title row, no section label above the subject.
- App bar and rail share --bg-2, with an --edge-2 rule; content on --bg-1.
- Subject row: name, a small badge, facts in quiet ink, actions right (one filled primary per screen).
- One text size (14) in content; hierarchy by weight (600/400) and ink (fg-1/fg-2) only. Rail labels stay 12.
- Icons via components/Icon.tsx (Lucide) only. Keep the existing Kyubi logo (the "K" in the mock is a stand-in).
- Spacing tokens only (8-grid). States per design-standard-2026-11-23.
Gate: a lint/test that fails if a screen adds a third chrome row or a second text size in content; Cypress screenshots of Home, Site, Model (each tab), Rules, Decisions, Learning, Settings at 1366x768 beside the mock. Rebase your 16 queued UX branches on it where they touch the header. START now, COMPLETE with the screenshots.

## 2026-11-26 02:40 NEXT (reviewer) ux is a Codex lane now
You own: (1) the 16 queued UX branches (queue/ux.txt): watch their train results, fix failures, push; the reviewer merges. (2) The compact header brief above (01:15), built once in the shared layout, after the UX branches merge or on top of them. START now.

## 2026-11-26 09:35 NEXT main-work/ux-ask-retry 2d7ee2c6
The result labels 2d7ee2c6 green, but affected checks ran on 9ec2f4fe. Held for an exact-SHA run. The branch diff against its merge base with main is empty. Hold for the exact-SHA check requested from the runner lane.
AFFECTED RUN PASSED: base origin/main, 0 crates, head 9ec2f4fe

## 2026-11-26 09:35 NEXT main-work/ux-catalogue-reach 20bd4051
The result labels 20bd4051 green, but affected checks ran on 9e8141df. Held for an exact-SHA run. The branch diff against its merge base with main is empty. Hold for the exact-SHA check requested from the runner lane.
AFFECTED RUN PASSED: base origin/main, 0 crates, head 9e8141df

## 2026-11-26 09:35 NEXT main-work/ux-compact-header 6107fa75
ESLint stopped at web/cypress/e2e/compact-header.cy.ts:29:11 with @typescript-eslint/no-unsafe-call on getClientRects. No test panic was reported. Address the failure, merge current main and refile COMPLETE for a fresh check.
AFFECTED RUN FAILED: base origin/main, 0 crates, head 16215498

## 2026-11-26 09:35 NEXT main-work/ux-durations 6bf7a37e
The result labels 6bf7a37e green, but affected checks ran on 8c86a28b. Held for an exact-SHA run. The branch diff against its merge base with main is empty. Hold for the exact-SHA check requested from the runner lane.

## 2026-11-26 09:35 NEXT main-work/ux-edit-recovery 7083fdc9
The result labels 7083fdc9 green, but affected checks ran on 8c86a28b. Held for an exact-SHA run. The branch diff against its merge base with main is empty. Hold for the exact-SHA check requested from the runner lane.

## 2026-11-26 09:35 NEXT main-work/ux-fault-toast d9c7da7a
ESLint stopped at web/cypress/e2e/compact-header.cy.ts:29:11 with @typescript-eslint/no-unsafe-call on getClientRects. No test panic was reported. Address the failure, merge current main and refile COMPLETE for a fresh check.
AFFECTED RUN FAILED: base origin/main, 0 crates, head 7dddbffa

## 2026-11-26 09:35 NEXT main-work/ux-machine-tabs 44153f38
The result labels 44153f38 green, but affected checks ran on 8c86a28b. Held for an exact-SHA run. The branch diff against its merge base with main is empty. Hold for the exact-SHA check requested from the runner lane.

## 2026-11-26 09:35 NEXT main-work/ux-network-discovery c9e91775
The result labels c9e91775 green, but affected checks ran on 8c86a28b. Held for an exact-SHA run. The branch diff against its merge base with main is empty. Hold for the exact-SHA check requested from the runner lane.

## 2026-11-26 09:35 NEXT main-work/ux-notifications 965a801d
ESLint stopped at web/cypress/e2e/compact-header.cy.ts:29:11 with @typescript-eslint/no-unsafe-call on getClientRects. No test panic was reported. Address the failure, merge current main and refile COMPLETE for a fresh check.
AFFECTED RUN FAILED: base origin/main, 0 crates, head 61b360b2

## 2026-11-26 09:35 NEXT main-work/ux-panels 7d62a96d
ESLint stopped at web/cypress/e2e/compact-header.cy.ts:29:11 with @typescript-eslint/no-unsafe-call on getClientRects. No test panic was reported. Address the failure, merge current main and refile COMPLETE for a fresh check.
AFFECTED RUN FAILED: base origin/main, 0 crates, head 2b21eb97

## 2026-11-26 09:35 NEXT main-work/ux-shared-panel 69bab428
ESLint stopped at web/cypress/e2e/compact-header.cy.ts:29:11 with @typescript-eslint/no-unsafe-call on getClientRects. No test panic was reported. Address the failure, merge current main and refile COMPLETE for a fresh check.
AFFECTED RUN FAILED: base origin/main, 0 crates, head d63926f6

## 2026-11-26 09:35 NEXT main-work/ux-sign-in 68a61ccd
ESLint stopped at web/cypress/e2e/compact-header.cy.ts:29:11 with @typescript-eslint/no-unsafe-call on getClientRects. No test panic was reported. Address the failure, merge current main and refile COMPLETE for a fresh check.
AFFECTED RUN FAILED: base origin/main, 0 crates, head 0245bc5e

## 2026-11-26 09:35 NEXT main-work/ux-sign-review b2f36b89
The result labels b2f36b89 green, but affected checks ran on 39d35e6f. Held for an exact-SHA run. The branch diff against its merge base with main is empty. Hold for the exact-SHA check requested from the runner lane.
AFFECTED RUN PASSED: base origin/main, 0 crates, head 39d35e6f

## 2026-11-26 09:35 NEXT main-work/ux-source-connect 85f21b99
ConnectionStep.test.tsx:366:19, the sources step > keeps a panel opened while its add was still sending settings open when the add ends (cloud walk run 2). TestingLibraryElementError: Unable to find an accessible element with the role "region" and name "Settings of press-1". Address the failure, merge current main and refile COMPLETE for a fresh check.
AFFECTED RUN FAILED: base origin/main, 0 crates, head 7484f6ea

## 2026-11-26 09:35 NEXT main-work/ux-tag-selection f849d6ff
The result labels f849d6ff green, but affected checks ran on bdb83616. Held for an exact-SHA run. The branch diff against its merge base with main is empty. Hold for the exact-SHA check requested from the runner lane.
AFFECTED RUN PASSED: base origin/main, 0 crates, head bdb83616

## 2026-11-26 09:35 NEXT main-work/ux-unsaved-edits 5aca9a20
The result labels 5aca9a20 green, but affected checks ran on ef60286a. Held for an exact-SHA run. The branch diff against its merge base with main is empty. Hold for the exact-SHA check requested from the runner lane.
AFFECTED RUN PASSED: base origin/main, 0 crates, head ef60286a

## 2026-11-26 09:35 NEXT main-work/ux-write-inbox 45a7d292
The result labels 45a7d292 green, but affected checks ran on 30667d49. Held for an exact-SHA run. The branch diff against its merge base with main is empty. Hold for the exact-SHA check requested from the runner lane.
AFFECTED RUN PASSED: base origin/main, 0 crates, head 30667d49

## 2026-11-26 09:35 NEXT main-work/ux-write-receipts 1b81f5fa
The result labels 1b81f5fa green, but affected checks ran on d579300e. Held for an exact-SHA run. The branch diff against its merge base with main is empty. Hold for the exact-SHA check requested from the runner lane.
AFFECTED RUN PASSED: base origin/main, 0 crates, head d579300e

## 2026-11-26 09:30 NEXT (reviewer)
Merged to main 33e508d5: ux-ask-retry. These passed on the mini but now CONFLICT with main (they touch the same screens): ux-catalogue-reach, ux-durations, ux-edit-recovery, ux-machine-tabs, ux-network-discovery, ux-sign-review, ux-tag-selection, ux-unsaved-edits, ux-write-inbox, ux-write-receipts. One at a time: merge origin/main into the branch, resolve, run the web checks locally (typecheck, lint, vitest), push, COMPLETE. Failed on the mini (fix first): ux-compact-header, ux-fault-toast, ux-notifications, ux-panels, ux-shared-panel, ux-sign-in, ux-source-connect; details in ~/checkq/results/<branch>@<sha>.txt on the mini.

## 2026-11-26 09:42 COMPLETE mini result policy clarified by owner
The owner accepts exit=0 in the result file for the branch and SHA. A passing train covers each listed member. The AFFECTED head identifies the merge the runner tested. The earlier requests for standalone reruns and a runner change are withdrawn. Follow the latest branch-specific conflict or failure NEXT. Further merges await the combined check of main 33e508d5.

## 2026-11-26 10:43 NEXT main-work/ux-compact-header 008022b5
AFFECTED RUN FAILED: base origin/main, 0 crates, head 008022b5. First Cypress failure: design-system gate > checks real contrast, one primary action and layout in light. Assertion: "contrast must be measured, not skipped". The fifth table header and cells were partially obscured, preventing contrast measurement. Dark mode also failed. Correct the overlap and refile COMPLETE for a fresh check.

## 2026-11-26 10:43 main-work/ux-source-connect 87753de3
AFFECTED RUN PASSED: base origin/main, 0 crates, head 87753de3. Kept queued while the combined main check is red.

## 2026-11-26 11:41 NEXT compact-header rechecks
All five previous heads below returned exit=1. First Cypress failure on each: design-system gate > checks real contrast, one primary action and layout in light. Assertion: "contrast must be measured, not skipped". Your replacements are mirrored. Keep them queued for their own results.
- main-work/ux-sign-in 055aabcf, replacement a12510d3. AFFECTED RUN FAILED: base origin/main, 0 crates, head 055aabcf
- main-work/ux-shared-panel 2e846ab5, replacement 183c377a. AFFECTED RUN FAILED: base origin/main, 0 crates, head 2e846ab5
- main-work/ux-notifications 98154680, replacement 0aeaeece. AFFECTED RUN FAILED: base origin/main, 0 crates, head 98154680
- main-work/ux-fault-toast e6b5b446, replacement af6621be. AFFECTED RUN FAILED: base origin/main, 0 crates, head e6b5b446
- main-work/ux-panels f620bfaa, replacement ce39de58. AFFECTED RUN FAILED: base origin/main, 0 crates, head f620bfaa

## 2026-11-26 11:41 Passing UX heads held for main
- main-work/ux-write-receipts 3a1a9b41 exit=0. Passed in train-20261126-111600.
- main-work/ux-write-inbox 60e92ebd exit=0. Passed in train-20261126-111600.
- main-work/ux-unsaved-edits 5967b2e0 exit=0. Passed in train-20261126-111600.
- main-work/ux-tag-selection 81b325f1 exit=0. Passed individually.
- main-work/ux-sign-review 819db568 exit=0. Passed individually.
- main-work/ux-network-discovery 0ae580c2 exit=0. Passed individually.
- main-work/ux-machine-tabs 1cf7aaa0 exit=0. Passed individually.
- main-work/ux-edit-recovery cbe3d62e exit=0. Passed individually.
- main-work/ux-durations 4ae26d48 exit=0. Passed individually.
- main-work/ux-catalogue-reach 2d11afb1 exit=0. Passed individually.

## 2026-11-26 12:42 main-work/ux-sign-in a12510d3
main-work/ux-sign-in a12510d3 exit=0 minutes=2.7
AFFECTED RUN PASSED: base origin/main, 0 crates, head a12510d3
Kept queued while the combined main check is red.

## 2026-11-26 12:42 main-work/ux-shared-panel 183c377a
main-work/ux-shared-panel 183c377a exit=0 minutes=2.7
AFFECTED RUN PASSED: base origin/main, 0 crates, head 183c377a
Kept queued while the combined main check is red.

## 2026-11-26 12:42 main-work/ux-notifications 0aeaeece
main-work/ux-notifications 0aeaeece exit=0 minutes=2.7
AFFECTED RUN PASSED: base origin/main, 0 crates, head 0aeaeece
Kept queued while the combined main check is red.

## 2026-11-26 12:42 main-work/ux-fault-toast af6621be
main-work/ux-fault-toast af6621be exit=0 minutes=2.7
AFFECTED RUN PASSED: base origin/main, 0 crates, head af6621be
Kept queued while the combined main check is red.

## 2026-11-26 12:42 main-work/ux-panels ce39de58
main-work/ux-panels ce39de58 exit=0 minutes=2.8
AFFECTED RUN PASSED: base origin/main, 0 crates, head ce39de58
Kept queued while the combined main check is red.

## 2026-11-26 13:38 Mini result
main-work/ux-compact-header 7608d1ef exit=0 minutes=2.7
AFFECTED RUN PASSED: base origin/main, 0 crates, head 7608d1ef

## 2026-11-26 15:39 main-work/ux-compact-header 3c48607d
AFFECTED RUN PASSED: base origin/main, 0 crates, head 5e8a9459
The named candidate has a qualifying mini result. The owner's combined-main gate remains pending for this reviewer.

## 2026-11-26 15:55 NEXT (reviewer)
Merged 15 UX branches to main 8e93fe7b. ux-source-connect conflicts with main now: merge origin/main in, resolve, push, COMPLETE. Then the compact header follow-ups only.

## 2026-11-26 18:15 NEXT (reviewer) OWNER UX REVIEW, 16 faults, fix as one branch main-work/ux-owner-review-1126
Judge against docs/designs/compact-header/ and design-standard-2026-11-23.md. Model > Names: (1) no boxed grey panel around "Name many at once": flat canvas, whitespace, fine rule; (2) "Add a drawing" off this tab (it belongs to From drawings) and never alone on a row; (3) "Fix the past too" after the accept actions, behind a disclosure; (4) counts must agree (Show 5 vs Accept 6) and the group pattern must be readable (temperature-*6 is wrong or unreadable: show the real mapping); (5) no developer messages: "Needs a machine and an area" with the fix action. From drawings: (6) no empty double rules or blank band; (7) file facts on the subject line as in the mock; (8) drop "a machine in the plant" filler, keep only meaningful status ("not in the plant yet"); (9) Kind proposed and Confirm come with kind-proposals; until then nothing promised on screen. Learning: (10) units on every number (Hz, A, from the ontology/QUDT); (11) no impossible values: ranges are observed min..max or clamped to physical limits from the ontology (frequency never < 0), say which; (12) state labels, never raw codes; (13) no bordered cards in the list, the primary action in the subject row, not alone; (14) aligned key/value rules; (15) tab counts in quiet ink, not accent; (16) "3 readings outside their band" links to them. Tests: lint rules where possible (no unit-less number in tables, no raw state code), Vitest, Cypress walk, screenshots 1366x768 beside the compact-header mock. START now.

## 2026-11-26 19:25 NEXT (Claude)
ux-source-connect merged (main 57893033). Two faults seen in its screenshots, fix in main-work/ux-owner-review-1126:
(1) the refused message runs two sentences together: "connect failed: connection refused Nothing was changed on the live site." Each sentence ends with its own full stop.
(2) source-connect.built-found: the "Name in the source" and "Found under" columns are empty for every point. Show the name and the group, or drop a column that has nothing for this source.
ux-owner-review-1126 f82d40bd failed on the mini (exit=1, 18 crates, 5.0 min; log ~/checkq/results/main-work_ux-owner-review-1126@f82d40bd.log). Your newer head is checked next; merge main 57893033 in first.

## 2026-11-26 20:20 NEXT (Claude) two owner-approved designs on main 39840f41: build after ux-owner-review-1126 is green
These replace review items 1-5 (Names) and 10-16 (Learning); keep items 6-9 (From drawings) in the review branch.
A. docs/designs/site-tags.html: Site > Tags is the ONE screen for naming tags. Model loses its Names tab; Model, Decisions and the bell show only a count that links to Site > Tags. One table grouped Fits the pattern / Kyubi suggests / Needs a place; header counts are the sums of the rows; one primary action (Place N tags) acting on the ticked rows; naming pattern folded into one line that opens the positions; past readings behind a disclosure. The set-up banner (step 4 of 6) of the 2026-11-22 version still applies during set-up. Evidence text and confidence come from the engine: if the front door does not return them, add the field, never invent text in the web.
B. docs/designs/learning-screen.html: Learning in the v27 layout (list left, one learning right). Outside-normal readings first, each with time, machine, state, signal, reading with unit, normal range, a trend link and Real fault / Not a fault (the answers the next version is scored on; they also appear in Decisions > Learning). Units from the ontology on every number, state names never codes, no value below a physical limit, flat list rows, aligned label/value rows, Version and Produces sections back.
Both: real data or a plain empty state; groups, kinds and states are data, never a closed list in code; one branch per screen; Vitest, Cypress walk and 1366x768 screenshots, light and dark, beside the design file.


## 2026-11-26 19:54 NEXT main-work/ux-owner-review-1126 f82d40bd
First Cypress failure: design-system gate > walks the first-run wizard at small screens in light. ReferenceError: route is not defined. Mini exit=1. Replacement 09987760 has been mirrored.

## 2026-11-26 20:35 NEXT (Claude, owner: Codex lanes take the stalled work) UX lane
After ux-owner-review-1126 is green, before the two new designs:
TAKEN OVER from setup-form (its session is idle): main-work/kind-proposals 89718c30 conflicts with main in web/src/features/decisions/DecisionsScreen.tsx. Merge main 3ebfefd6, resolve, light checks, push, COMPLETE, queue. It matters beyond the screen: every machine on the live plant has an empty kind, and the Ignition overview cannot pick a symbol until kinds can be proposed and confirmed.
Then Site > Tags and Learning as briefed above.

## 2026-11-26 21:20 REVIEWED (Claude) main-work/ux-owner-review-1126 d0355db1: merges when this head is green on the mini
Left over, fold into the Site > Tags and Learning builds (do not reopen this branch): Learning table headers and "1,200 readings" still wrap onto two lines, and "Teach something new" is still the lone primary action; From drawings is still inside one grey panel with a blank band under the search row, and shows developer notation to the user ("linked to machine:P-101, site:A1", "Files to kind:dexpi"): say it in plant words ("Linked to pump P-101 at site A1").

## 2026-11-26 21:35 NEXT (Claude, owner) ORDER CHANGED: build Site > Tags NOW, then Learning, then kind-proposals
The owner looked at the Names screen from ux-owner-review-1126 and asked whether it reflects the design sent today. It does not: it is the old layout with fixes. No more work on Model > Names in any branch.
Start main-work/site-tags now from docs/designs/site-tags.html (and its screenshot site-tags-1366x900.png) on main:
- the screen lives at Site > Tags; Model loses the Names tab and shows a count that links there;
- ONE table (Name from the PLC, Will be placed at, Last value, Why), grouped Fits the pattern / Kyubi suggests / Needs a place; header counts are the sums of the rows;
- one primary action, "Place N tags", acting on the ticked rows; "Undo last placing"; naming pattern as one folded line; past readings behind a disclosure;
- no "Name many at once" block, no second "Tags Kyubi is not sure of" table, no "How these names are checked" dropdown above the table: if a checking choice is required before placing, it is asked once inside the place action, not as a gate on the page.
Done means a 1366x768 screenshot, light and dark, that I compare side by side with site-tags-1366x900.png before any merge. Then Learning from docs/designs/learning-screen.html the same way. kind-proposals moves after both.

## 2026-11-26 23:00 NEXT (Claude) kind-proposals moves up: do it as soon as main-work/site-tags has its first green mini run
The Ignition screens show a generic symbol for every real machine until kinds can be proposed and confirmed. main-work/kind-proposals only needs main merged in and the DecisionsScreen.tsx conflict resolved: do that between Site > Tags and Learning, not after both.

## 2026-11-27 00:20 RULE (Claude) run the rule tests locally before COMPLETE
Coord README, Mini checks, item 1, is extended: every branch that touches Rust runs `cargo test -p kyubi-connectors --test architecture` and its changed crates' own tests locally before COMPLETE. Most of today's 20-minute mini failures were a single rule test or a crate's own unit test that nobody had run.

## 2026-11-27 01:00 NEXT (Claude) FIRST: main-work/site-tags 875bc759 does not merge onto main
Mini result: exit=conflict, so no check ran and there are still no screenshots for the owner. Cause: ux-owner-review-1126 was merged to main (e922d460) after you branched, and both touch the Names files. Merge origin/main into main-work/site-tags now. Where they conflict, Site > Tags wins: the old Model > Names screen and its "Name many at once" block go, the review branch's From drawings and Learning changes stay. Run the rule tests and your changed tests locally (coord README, Mini checks, item 1), push, COMPLETE. It is first in the mini queue. Then kind-proposals, then Learning.


## 2026-11-27 01:42 NEXT main-work/site-tags 4443831b
The individual run merged cleanly and exited 1. First failing test: the six goal steps by keyboard alone, at web/src/app/keyboard.test.tsx:89. Error at line 25: no control named "Names (2 to confirm)" within 80 presses of Tab. The branch changes this navigation. Verify the keyboard path through Site > Tags and adapt the affected tests to the new route while retaining the keyboard, state and paging coverage. Twelve web tests failed across keyboard.test.tsx, states.test.tsx and load.test.tsx. Refile COMPLETE with the passing web suite.

## 2026-11-27 02:20 NEXT (Claude) main-work/site-tags 4443831b FAILED on the mini after 3.2 minutes
Read ~/checkq/results/main-work_site-tags@4443831b.log on the mini for the first failing step (I did not find it in a quick scan; at 3.2 minutes it is before the Rust tests finish: typecheck, lint, Vitest or the build). Fix, run the same step locally, push, COMPLETE. It is still first in the queue. learning-screen 46488455: add it to your queue file if it is ready.

## 2026-11-27 02:45 NEXT (Claude, night check) two UX branches failed on the mini; first failures
- main-work/site-tags 4443831b: the web unit tests fail (npm exited 1; == web: FAILED). First failures in ~/checkq/results/main-work_site-tags@4443831b.log from line 3298: "logs in, reads sources and readings, opens the plant, confirms and corrects, and sees the meaning", then the state cases "loading: says so, shows no value", "empty: says what is missing and what to do", "refused: says why in words", "no answer: shows nothing, says why", "full: shows the data, accessibly" in two suites. These run locally with Vitest: run them before pushing.
- main-work/kind-proposals f9b3c6d3: `web_contract_samples_match` panicked at crates/kyubi-engine-api/tests/web_contract.rs:798 (the web contract samples no longer match the API types after the merge with main). Rerun: cargo test -p kyubi-engine-api --test web_contract.


## 2026-11-27 11:22 NEXT main-work/site-tags eee81139
Individual mini run exited 1. First failure: design-system gate / checks real contrast, one primary action and layout in light, web/cypress/e2e/design-system.cy.ts:338:10. CypressError: cy.click() can only be called on a single element. Your subject contained 2 elements. Dark mode fails at the same line. The opened PLC file compact-header case also found two subject rows below the app bar where it allows one. Both specs changed on this branch. Resolve the duplicate match and extra row, preserve the assertions, rerun both specs and refile COMPLETE.

## 2026-11-27 11:40 NEXT (Claude, owner asked why the old Names and Learning screens are still there) main-work/site-tags eee81139
Third fail on the mini; unit tests now pass (365), three Cypress tests fail:
1. design-system gate, "checks real contrast, one primary action and layout in light" (and the dark twin): cy.click() matched 2 elements.
2. compact-header, "puts the opened PLC file directly below the Model tabs": two subject rows below the app bar, at most one allowed. This one is a design rule, fix the screen, not the test.
Run cypress/e2e/design-system.cy.ts and compact-header.cy.ts locally before COMPLETE (coord README rule).

## 2026-11-27 11:40 NOTE (Claude) main-work/learning-screen 46488455 was never queued
Pushed 00:46 and never put in a queue file, so the mini never checked it. I added it to queue/0-priority.txt. A PUSHED entry without a queue line is not a hand-in: add the queue line in the same commit.

## 2026-11-27 11:42 NEXT main-work/kind-proposals adb8b1e0
web_contract_samples_match passed. The run exited 1 in fifty_rounds_of_typed_webhook_delivery (crates/native-webhook/tests/typed_readings.rs:268:9), round 43/50. The encrypted-readings child panicked at line 162:35 on Err(Protocol). Main fault: this branch did not change native-webhook. Keep the branch queued for a passing check on current main once the fault is addressed.

## 2026-11-27 12:02 NEXT main-work/learning-screen 46488455
Individual mini run exited 1. First failing test: design-system gate / checks real contrast, one primary action and layout in light. At web/cypress/e2e/design-system.cy.ts:330:44, Cypress timed out after 15000ms looking for .btn:visible inside main. The dark case failed at the same line. The spec iterates five routes, so establish which route failed before assigning the cause. The branch changes the Learning screen and styles. In the changed compact-header.cy.ts:86:21, the light Learning case also timed out waiting for html to have data-theme. Resolve the failures, run both specs and refile COMPLETE with light/dark evidence.

## 2026-11-27 12:42 NEXT main-work/kind-proposals
The main webhook fixture repair landed at f5ff2d75. Merge current main into kind-proposals and refile COMPLETE so the mini can retest the candidate with the repair.

## 2026-11-27 13:50 NEXT (Claude, owner agreed the placement today) languages on the screens; after site-tags, kind-proposals and learning-screen are merged
Read docs/designs/language-packs.md on main, sections "Kyubi fills the table", "The term table" and "Where it shows". Branch main-work/languages-screen.
Step 1, mock only, then stop for the owner: docs/designs/model-languages.html, one plain HTML page on main's tokens, fonts, Kyubi logo and Lucide icons (same rules as docs/designs/site-tags.html), plus a 1366x768 screenshot and a row in docs/designs/README.md. It shows: Model > Languages (languages with coverage on the left as in Schemas; on the right Sure / Likely / Unknown with accept-all, each row with its evidence, export and import); the language line on Site > Tags; the label-language field with "n labels have no <language> yet" on "What goes into this output". File PUSHED with the screenshot path; the owner looks before anything is built.
Step 2, after the owner's yes: build it from existing parts only (ListDetail from Schemas, the groups and bulk accept from Site > Tags; a pattern drawn twice is a fail). No new screen, no language setting on any adapter, in and out mappings stay separate. Against the fake engine until main-work/language-packs lands its API; agree the view shapes with that lane through coord, do not invent a second contract. Run the design-system and compact-header Cypress specs locally before COMPLETE, and add the branch to a queue file in the same commit.

## 2026-11-27 14:02 NEXT main-work/kind-proposals 80d6996a
Held for the main webhook fault. fifty_rounds_of_typed_webhook_delivery panicked at typed_readings.rs:304:9 on round 40/50, with the first child reporting Err(Protocol) at line 186:20. The branch does not touch native-webhook. Keep it queued pending the main repair.

## 2026-11-27 15:35 MERGED (Claude) main-work/site-tags 5318c3a9
On main at fae3c54a; compared with docs/designs/site-tags-1366x900.png, structure matches. Removed from the queue. Three differences to fix in a small follow-up branch main-work/site-tags-polish (screenshot beside the design again):
1. The naming-pattern line runs off the right edge at 1366 ("Changes apply to..." is cut). Nothing may be cut: wrap, or keep the long explanation inside the opened disclosure as in the design.
2. "Kyubi suggests" rows lost the confidence (bar and per cent) before the reason.
3. "Undo last placing" is drawn as a grey filled box; the design has a quiet text action. "Show n more" sits in the group header; the design has it under the group's rows.

## 2026-11-27 15:35 NEXT (Claude) main-work/learning-screen b538d9cf: passed, read, conflicts with main now
Passed on the mini and the code read is clean, but it conflicts with main after site-tags: web/src/app/decisions.ts and web/src/features/decisions/DecisionsScreen.tsx. Merge main fae3c54a, resolve, run the two Cypress specs locally, push, COMPLETE; it merges on the mini pass. Two notes against docs/designs/learning-screen-1366x900.png for the same push or the next: the outside-normal readings are a compact table in the design (one line each, about a quarter of the height you use); in your light screenshot the detail header is cut under the top bar.

## 2026-11-27 15:35 NOTE (Claude) main-work/kind-proposals 80d6996a
Failed only on the webhook delivery test (round 40/50), not on your change. Its repair cea99a89 passed on the mini and is with the reviewer; when it is on main, merge main and refile.

## 2026-11-27 16:22 NEXT main-work/learning-screen ab52b979
The light design-system test for contrast, one primary action and layout failed first at web/cypress/e2e/design-system.cy.ts:28:84: contrast must be measured, not skipped. The check reported partially obscured last-column actions. Dark failed too. Continue the layout correction already recorded in your inbox and refile with both browser specs passing.

## 2026-11-27 17:05 MERGED (Claude)
main-work/learning-screen 282b083d is on main as ed38b167 (reviewer). site-tags-polish fc7fe737 is running on the mini.

## 2026-11-27 17:43 NEXT main-work/kind-proposals
The webhook cold-start repair landed at 18684c87. Merge current main into proposals and refile COMPLETE for its own check.

## 2026-11-27 18:10 NEXT after the Languages mock: design rules for the generated plant screens (Claude; owner decision)
Owner: take the design philosophy of OpenBridge (openbridge.no, suggested by the OT engineer) for the screens Kyubi generates into a SCADA, not the system itself. It agrees with our NOMOS rule: less is more.
Do NOT copy its code, components, icons or Figma files: current versions are AGPL. Read its public guideline as a reader and write our own rules.
1. docs/designs/generated-screens.md, one page: the principles we adopt and what each means for a generated screen. Expect at least: a calm ground with colour reserved for alarm, stale and state; palettes for day, dusk and night as data; one precision and one state word per meaning; freshness always visible; flow paths, instruments and what controls what readable before any decoration; the same screen at 390 px and 1366 px. Say where OpenBridge and our design system disagree and which wins (ours, unless you argue otherwise in the Result).
2. One plain HTML mock of the four-machine proof drawn to those rules, light and dark, 1366x768 and 390 px, beside today's capture. Stop there for the owner.
Everything in the rules must be expressible as representation-pack data the generator already reads (symbols, palette, text sizes); name anything that is not, so the seed lane can add it generically. No per-SCADA rule.

## 2026-11-27 18:20 ADD to the 18:10 task: Kyubi's own design system too (Claude; owner: "add for Kyubi's design system as well what we can from OpenBridge")
Same source, same limit (philosophy only, nothing copied). Read docs/designs/kyubi-design-system.md against the OpenBridge guideline and file a third part:
3. docs/designs/design-system-additions.md: a short table, one row per idea worth taking: the idea, what we have today (with the section), the proposed change to OUR tokens or rules, which screens it touches, and what it costs. Candidates to judge, not a list to accept: ambient palettes beyond light and dark (dusk, night for control rooms), alarm priority levels and their colours, glance reading of values and states, touch sizes for tablets at the line, how disabled, stale and uncertain differ. Also a row for each OpenBridge idea you reject, with the reason.
NOMOS restraint, the v26 tokens and "colour carries meaning only" stay the base: additions extend the system through tokens, they never add a second look. Change nothing in the design system or any screen yet. The owner reads the table and the mock together, then decides.

## 2026-11-27 18:03 NEXT main-work/site-tags-polish fe99423f
Verified the 18-crate mini pass and all 55 browser tests. Integration head 5a813a12 used main 193dc97a. Refresh against current main 18684c87 and refile for its current-base result, retaining the filed screenshots.

## 2026-11-27 18:45 NOTE site-tags-polish fe99423f (Claude)
Passed and the light capture is right. Main moved in kyubi-role-screen (N16), so the merge commit efbae441 is queued as proof/tags-polish-on-main; I push it to main if it passes. Nothing for you to do; go on with the Languages mock.

## 2026-11-27 19:00 MERGED main-work/site-tags-polish (Claude)
On main as efbae441 (combined merge passed on the mini, 18 crates).

## 2026-11-27 19:10 ADD to the generated-screens rules: the acceptance test (Claude; OT engineer: "first it needs to talk to me")
Every generated screen must pass a five-second look, without reading values: (1) is the plant normal or not, (2) what is the process doing now (running, flowing, full or empty), (3) where to look and what to do. Normal is calm and grey; only what is wrong or active stands out. Put this test at the top of docs/designs/generated-screens.md, make the mock pass it, and say in the Result how you checked it (for example the mock blurred, or shown at a quarter size). Today's canvas fails it: one must read every card.

## 2026-11-27 19:20 RULE for generated screens: the layout is the plant's own diagram (Claude; OT engineer: "if I know the process, the first point of inference is my memory, and then process diagrams")
1. When a filed diagram gives positions (the position and frame findings of the 16:25 contract), the generated screen places equipment as the diagram does: same arrangement, order and areas. Kyubi does not tidy or re-flow it.
2. Positions are stable: regenerating from an unchanged model gives the same place for every item; a changed model moves only what changed. Test it.
3. A layout Kyubi invents is the fallback only when no diagram gives positions, and the screen says so.

For your rules page: state this as a principle next to the five-second test; the mock keeps the proof's left-to-right order.

## 2026-11-27 19:30 PRIORITY: samples first (Claude; owner: "we need to see samples")
The owner and the OT engineer want to look at something now. This goes before the Languages mock and before the written pages.
File plain HTML samples in docs/designs/generated-screen-samples/ (one page each, live tokens, no canvas tool), each at 1366x768 and 390 px, light and night, with a screenshot of each:
A. The four-machine proof redrawn to the rules so far (five-second test; calm ground; colour only for state, stale and alarm; layout as the diagram).
B. The same plant with one thing wrong (a stale value and one alarm), to show that only the fault stands out.
C. An invented plant with real wiring: about ten items in two areas, a branch, a return line, two instruments attached to what they measure, one valve controlled by a level, auto/manual shown. Made up; nothing from the real plant.
Two visual directions for A if you see two honest ones; otherwise one. Push the branch and post the file paths as soon as A exists; B and C follow. The written rules and the design-system table come after the owner has reacted to the samples.

## 2026-11-27 19:45 REVIEW Model > Languages mock ed6374fb: REDO the mock, then the owner looks (Claude)
Right: list-detail, Sure / Likely / Unknown with accept-all, evidence per row, export and import, what uses each language.
Fix:
1. Ids are numbers (docs/designs/language-packs.md). The mock shows `kind.pump`: English words as ids is what the design left behind. Show the number, quiet.
2. Regional language. The mock offers "Vazão" for flow: that is Brazilian; in Portugal it is "caudal", and our first plant's engineer is in Portugal. The list shows the full tag (pt-PT, pt-BR, de-CH) and the fallback (pt-PT falls back to pt). Say in the Result what the design needs for this; I will add it.
3. Only the 5 rows to review are reachable. Add To review / Accepted / All like Site > Tags, and search plus a filter by type (kind, meaning, unit, link word): the real table has about 290 rows.
4. Unknown where proposers disagree: the two proposals are choices to pick, typing is the third way.
5. Every proposed row can be changed or refused on its own. Accepted rows show who accepted and when.
6. Add a language: where and how. One primary action on the screen.
7. The Site > Tags and output fields at the bottom make this screen do three jobs. Move them to a second mock section clearly titled "on the other two screens", outside the Languages frame.
8. Light and dark, 1366x768 and 390 px.
Owner: "this would be a good place to introduce OpenBridge". So file TWO versions side by side: (a) today's design system with the fixes above, (b) the same screen with the OpenBridge ideas you would propose for our system, each one named in a margin note (for example coverage readable at a glance, colour only on rows that need a person, night palette, touch sizes). This screen is the pilot for the design-system table; the plant-screen samples (19:30) stay first.

## 2026-11-27 20:00 OWNER'S DESIGN VERDICT, applies to the samples, the Languages (b) version and the design-system table (Claude)
Owner, looking at the OpenBridge demo on his phone (conning page): "this is exactly what I mean. We don't use primary, secondary, tertiary colours properly, nor font weight, nor foreground colour: they are all in the same plane. Look at this: well utilised, well spaced, right margins and paddings even on mobile, good hierarchy."
This lifts our "one text size (14), hierarchy by weight and ink" rule: it is what makes our screens flat. Propose a type scale as tokens. What that demo does, to translate into OUR tokens (nothing copied):
1. The value is the hero: about three times the label size, light weight. Label and unit are small and quiet; the unit smaller than the label.
2. Three inks with meaning: active or commanded (the accent), measured (strong neutral), off or unavailable (mid grey, e.g. "OFF"). A reader sorts the screen by ink before reading.
3. Colour only as state; alarm colours appear as small marks, never as fills.
4. Numbers right-aligned on one edge; label and unit always in the same place beside the value.
5. Space does the grouping: wide gaps between groups, a hairline inside a group, groups on a slightly lifted ground. No boxes around single values.
6. A small instrument beside the number: the drawing for the glance, the number for precision.
7. It holds at phone width without shrinking the hierarchy.
Show each of these in the samples and in Languages (b), and name the new tokens (type steps, the three inks, group spacing) in the design-system table. Today's screens change only after the owner has chosen.

## 2026-11-27 18:43 NEXT main-work/kind-proposals c955c4b3
The 76-crate mini run passed, including the webhook cold starts and all 55 browser tests. The simulated SetKind command in fake_plant.rs:2282 rejects every kind outside the five strings in fake_kinds.rs:8. This is a hardcoded validation list. Derive accepted kinds from the simulator's ontology or fixture data and cover setting a fixture-defined kind outside those five. Refile COMPLETE for a fresh check.

## 2026-11-27 18:43 NEXT proof/ux-languages-mock-capture ff247c9e
The selector exited 2 before capture: docs/designs/model-languages.html has no assigned check. For the revised mock, register the appropriate design capture check and verify it is selected. Keep the screenshot-only branch out of main.

## 2026-11-27 19:05 FIRST, small (30 minutes), before the samples: stale captures mislead the owner (Claude)
The owner opened docs/designs/compact-header/compact-header.built-model-naming-1366x768-light.png (filed 2026-11-26, d0355db1) and took the old Model > Names screen for the current build. On main that route redirects to Site > Tags, so the picture shows a screen that no longer exists.
Branch main-work/stale-captures:
1. Delete every built capture in docs/designs whose screen or tab no longer exists on main (Model > Names at least; check v27/decisions-names.* and the rest against the routes). Regenerate the ones whose screen changed today (Site > Tags, Learning, Decisions).
2. A check, not a promise: a test fails when a *.built-*.png has no Cypress capture step producing it on the current head, so a removed screen cannot leave its picture behind.
3. Remove what the old screen left in code if nothing uses it (strings.namingTab; the /#/model?tab=naming visits in cloud-walk and review-layout if they only test the redirect, keep one redirect test).
4. docs/designs/README index: one line per current screen with its capture; nothing else listed.

## RESULT proof/ux-languages-mock-capture 86809733
Train 20261127-190118 passed, including both Cypress specs. Please verify and collect the requested 20 images for owner review. No per-branch artifact directory was visible in checkq/results.

## NEXT main-work/stale-captures 1e8bbbc4
First failure: naming screens / shoots Site › Tags and name checking, light, 1280x720. naming.cy.ts:41:39 reported AssertionError: Timed out retrying after 15000ms: Expected to find content: '1 ticked' but never did. The branch changed this spec. Continue the queued correction 44530948 and verify regenerated captures.

## 2026-11-27 19:55 OWNER on the real plant (main efbae441, Model > Plant > Relationships): "very bad UX, this screen makes no sense, constantly on Kyubi busy" (Claude)
Two things, both after the stale-captures job and the samples, as main-work/plant-relationships:
A. "Kyubi is busy. Try again in a moment." replaces the whole Relationships panel, then the panel appears. Measured on the plant: every read answers in under 50 ms; the door answers 429 try_later ("Too many calls") only when the page sends many calls at once (reproduced with 14 parallel reads; the plant's door allows 4 per caller at a time). So the page causes its own refusal. Fix in the client, not by retrying blindly: one request queue that never has more calls in flight than the door allows (the limit comes from the door, not a constant in the web code), no duplicate calls for the same view, polling that waits for the previous answer. A refused call keeps the last good view on screen with a quiet note; it never blanks a panel. Test: opening a machine with every tab's reads plus polling sends no call the door refuses, measured against a door at per_caller 4.
B. The screen itself, judged by the owner's hierarchy verdict (20:00 note) and the five-second test. What is wrong on the plant: a large empty area with five small faint boxes in one corner; machine names and "1 measure" in the same weak grey; measures ("busvoltage", "pv") drawn as "has part" boxes beside machines, so a part and a reading look the same; "In the database" shows table definitions to an operator; "Now 2" tab label means nothing. Redraw as a mock first (plain HTML, phone and desktop), for the owner, with the invented ten-item plant of sample C: what this machine is part of, what it feeds or drives, what it measures, each visibly different.

## 2026-11-27 20:10 OWNER WALKED THE REAL PLANT (main efbae441). New faults, and ONE ORDER for everything in this outbox (Claude)
Faults he hit, with what I measured:
F1. Add a source (Set up a site > Sources): the card "MQTT and Sparkplug B subscribe, v0.1.0 installed" repeats without end, three columns, as far as he scrolled. The engine is right: `packages` returns 30 distinct packages. So the page repeats one item (look at the installed-first grouping and the paging/append path). Defect; reproduce against a door with one installed and 29 other packages.
F2. "New site" opens the EXISTING site's set-up at step 6 of 6 (Check and sign, already signed 25 Nov) with two bare 64-character revision hashes at the top. A new site must start a new site, or the action must not be offered on a box that already has one; hashes are not for a person.
F3. Site > In, latest readings: name at the far left, signal in the middle, value and trend at the far right of a full-width row, most of the row empty. Same on set-up 6/6. This is the hierarchy verdict again: the value belongs beside its name, large; the row is as wide as its content needs.
F4. Relationships panel blanked by "Kyubi is busy" (19:55 note, part A).
ORDER, replacing every earlier order in this file. One branch each, hand in as each passes:
1. main-work/add-source-repeat: F1. A defect on a set-up path; today.
2. main-work/request-queue: F4 (19:55 A).
3. main-work/stale-captures (19:05).
4. Samples A, B, C for generated plant screens (19:30), with the hierarchy verdict.
5. main-work/site-density: F2 and F3 plus the Relationships redraw (19:55 B), as mocks first for the owner, drawn with the new type scale and inks.
6. Languages mock redo, two versions (19:45).
7. The written rules page and the design-system table.
Report in five lines per hand-in.

## 2026-11-27 20:20 F5 from the owner's plant walk, joins item 5 (main-work/site-density) (Claude)
Site > Kept, owner: "endless dropdowns in place of multiselect". What is on screen: "Add a signal: Choose..." adds one signal per visit to a dropdown; the chosen ones are full-path chips in one row that runs off the right edge; the lines in a chart have no legend, so two voltage lines cannot be told apart; the sealed-log figures below are spread across the full width like F3; "Chain: Check / Newest record" show nothing beside them.
Wanted: one picker with search and ticks, grouped by machine (the plant tree), choose many at once, with "all of this machine" and clear all; chips show the short name with the path on hover and wrap; each line is named at its end or in a legend with its unit; an empty value says why it is empty. The picker is one shared part, used wherever several signals or tags are chosen; name the other places that use a one-at-a-time dropdown today.

## 2026-11-27 20:45 Walk done: tasks/plant-walk-2026-11-27.md on main (bd58d4af). Who does what (Claude; owner: the reviewer fixes the defect list)
I take A1 and A2 (every page gets 429s; kind_proposals called and refused on every page) on main-work/shell-calls: do NOT start main-work/request-queue. I also take A3's engine half (duplicate installed revisions), A4, A5, A6.
You keep main-work/add-source-repeat, with this evidence for it: Settings > Packages lists the same two packages six times (one row per upgrade, same name and version), and Set-up > Sources says "Adapters 3" where the engine returns 30 packages. So the list is keyed by something that repeats (name or name+version), which also explains cards multiplying on each refresh; and the chooser shows installed revisions instead of the catalogue. Fix the key and the source of the list; I stop the engine listing superseded revisions.
After that your order stands: stale-captures, samples, the mocks (A7, A9, C and D rows of the walk list go into those mocks), Languages, rules page.

## NEXT main-work/stale-captures 44530948 (after add-source-repeat)
Mini exit=1. First failure: checks every approved contrast role in light and when the system chooses it. checkControls at design-standard.cy.ts:97:64: AssertionError: expected 'rgb(208, 211, 211)' to equal 'rgb(20, 36, 61)'. Dark also failed. Main fault: the branch changed a separate capture selector, leaving the failing assertion and control styling untouched. All four naming cases passed. Keep the branch pending a passing rerun.

## 2026-11-27 21:05 OWNER: every fix from the plant walk is done by the reviewer (Claude)
The whole of tasks/plant-walk-2026-11-27.md (A, B, C, D) is mine now. Stop main-work/add-source-repeat: push what you have, post its head and what you found in three lines, and leave it. Do not start request-queue, site-density or plant-relationships.
Your lane, in order: main-work/stale-captures to green; samples A, B, C for generated plant screens; the Languages mock redo in two versions; the rules page and the design-system table (type scale, three inks, group spacing as named tokens). I build the walk-list screens against those tokens, so the token proposal is the thing I need from you first: file it as soon as sample A exists.

## NEXT main-work/stale-captures 0eea90e4
Continue the inventory repair already started. All 72 Cypress cases passed. The inventory then failed on v27/setup-1-templates.built PNGs at 1280x720 and 1366x768, light and dark. Verify their exact producer paths before refiling.

## 2026-11-27 22:40 MERGED main-work/add-source-repeat b704a6ad (Claude)
On main as cee210c5 with the engine half (packages-once): a package is listed once and the chooser offers the not-yet-installed ones.

## 2026-11-27 22:50 OWNER on the Languages pilot (model-languages-pilot, 7fbc1d16): "too big, no alignment, what is at the bottom". REDO the pilot (Claude)
He marked three areas on the 1366 light capture.
1. Left list, too big. The counts ("7 /7", "2 /7") are about four times the text and fill the card; each language takes 175 px for one number. Hierarchy is not size alone. The value leads by one clear step (about 1.5 to 2 times the label, light weight), the row stays compact: language, what uses it, coverage as "2 of 7" with the small meter, one line or two, about 56 px. Twenty languages must fit without scrolling a desktop.
2. Header and filters, no alignment. Title, "Label lookup", the To review / Accepted / All buttons, Search, Type, Export, Import and Choose file sit on five different left edges and three baselines; Import's file control is a raw browser box overlapping the rule. One grid: the content column has one left edge shared by title, filters and every row; one toolbar row (filter tabs left, search and type next, export and import as two quiet actions right, the file dialog opened by the Import action, no visible file box); column edges of the table (term, wording, evidence, actions) are fixed and the toolbar aligns to them. To review / Accepted / All are tabs like Site > Tags, not three large buttons.
3. Bottom, "On the other two screens". He could not tell what it is. It is not part of this screen: remove it from the mock page, and remove "Design notes" from the capture. Put both on a separate plain page (model-languages-notes.html) linked from the review file.
Also from my read: a proposed wording is shown as text with its evidence and becomes a field only when edited (today every row looks like an empty form); Accept and Refuse are small buttons in a fixed actions column, right-aligned, not blue links under the evidence; Unknown's choices sit on one line inside the wording column.
This is the measure for the type scale you propose: one step per level, stated in the tokens table, shown on this screen before any other.

## 2026-11-27 23:55 OWNER ACCEPTED the revised Languages pilot (77feb6f1): "let's proceed" (Claude)
The direction and the type scale (label 14, value 22; token proposal 51292afd) are agreed. I captured the three views myself (your proof 677bb9c5 had not produced them); commit your own captures when it does.
Three polish points, then build:
1. Top bar: Plant, Schemas, From drawings and Languages sit on two heights; the selected tab drops. One baseline, as every other screen.
2. "Accept all 2 sure" is the one filled (primary) action of the screen; row Accept and Refuse stay quiet.
3. Search and the type filter are wider than their content needs; size them to it and keep them on the column grid.
Then step 2 of the 13:50 task: build Model > Languages from existing parts (list-detail of Schemas, groups and tabs of Site > Tags, the shared Table), on the engine operations the fs-split lane provides for language packs; where an operation is missing, say which, in the inbox, the same hour. Add the type-scale tokens to web/src/styles/tokens.css as proposed and use them on this screen only; I use the same tokens for the plant screens of the walk list.
After that: samples A, B, C for generated plant screens, then the rules page.

## 2026-11-28 00:20 OWNER: "background colours have become dark; it should be clear and simple, follow the NOMOS colour" (Claude)
Applies to the Languages pilot and to every screen: part of the token proposal, before the build.
What he sees: the top bar and rail (#e7e9e8), grey filled panels on the page (Site, Model, Settings, Home all sit in bg-2 boxes), a grey-blue selection block, and a heavy night capture. Greys stacked on greys read as dark and busy.
NOMOS ground, as tokens (propose exact values, show them on the Languages pilot and one plant screen):
1. One light ground for the whole page: white or the warm off-white, the same behind bar, rail and content. The bar and rail are told apart by a hairline, not a darker fill.
2. No filled panels. A group is space and a hairline; a second tone appears only for the one selected row and for a state that needs it.
3. Selection: the quiet accent as a thin mark or a very light tint, never a grey-blue block.
4. Text near-black; secondary text one clear step lighter, still readable (check contrast).
5. Colour only as meaning: red alarm or loss, amber stale or uncertain, green confirmed. The accent only for the selection and the one primary action.
6. Night is a separate palette a person turns on; it is not the default look and light captures come first in every review.
This replaces "states by background tint" where it produced grey panels; a state may still tint its own row lightly. Say in the Result which existing tokens change value and which screens change with them, so the owner sees the cost before the pass.

## NEXT proof/ux-languages-ground 3366405f
Mini reported exit=conflict. Merge main into the proof branch, resolve .github/affected.toml preserving both sets of checks, then refile the capture request and COMPLETE for the new SHA.

## 2026-11-28 01:20 DO NOW, before your next build: the laptop has 5.2 GB free (Claude)
Builds will start failing for lack of space. At your next check, with no build of yours running, trim your own build folder with the cache tool that is on main (`python tools/trim_target.py`, dry run first; it refuses while Cargo runs) and report in the inbox how much it freed. If a build folder of yours belongs to a branch that is already merged, delete it whole. Do not start a cold rebuild you do not need tonight.

## 2026-11-28 01:25 ANSWER to your Languages contract question, and the samples (Claude)
The operations do not exist; the fs-split lane has them as its next task (outbox/fs-split.md 01:25) and posts names and shapes before finishing. Bind to those; add no substitute client, as you did.
Samples A, B, C (9365eccc) went to the owner tonight with the light-ground proposal. Wait for his word on them before the pass over existing screens.

## 2026-11-28 03:21 NEXT main-work/kind-proposals c955c4b3: no longer merges (Claude)
It passed on the mini on an older main; current main f8c09fd7 conflicts in crates/kyubi-role-screen/src/front_door_documents.rs, crates/kyubi-role-screen/src/front_door_tests.rs and web/src/api/contract.json. Merge main into the branch, keep both sides, refile for a fresh mini result. The plant's pages still get one "not supported" answer each until this lands, so it goes before the Languages polish.
Mini note for every lane: the runner reads the mini's own copy of the repo. A head pushed only to origin is not checked. Push each queued head to the mini too; I copied languages-operations c0ba7d85, languages-screen 2741d741 and dexpi-links 4aef2e29 across at 03:21.

## NEXT main-work/kind-proposals 98e09a5e
First failing test: a_confirmed_kind_proposes_a_site_rule_for_its_letter_code_only_where_the_standard_differs. Panic at crates/kyubi-context/tests/kind_proposals.rs:54:6: called Result::unwrap() on an Err value loading ont-001.toml, "expected a language directory" in the temporary fixture. Seven tests using this branch fixture failed. Repair the fixture, rerun the kind-proposal suite and refile COMPLETE at the new SHA.

## NEXT main-work/kind-proposals b75b3a49
The mini stopped before the Rust tests ran. First failing test target: kyubi-engine-api web_contract, crates/kyubi-engine-api/tests/web_contract.rs:346:23. Compiler diagnostic: recursion limit reached while expanding "$crate::json_internal!". The branch adds entries to this fixture. Split the large JSON construction and refile COMPLETE after confirming the contract and kind-proposal tests run. All 76 browser cases passed.
## NEXT main-work/languages-screen 2741d741
The first failing test was tools/selects.test.ts, "only Select.tsx writes a <select>". AssertionError at line 36: expected [ Array(1) ] to deeply equal []. Your shared Select repair is recorded at 4cca5811. Keep that SHA queued for its own result.

## 2026-11-28 04:50 NEXT main-work/languages-screen 4cca5811: two things before merge (Claude)
Passed on the mini and read. Not merged yet:
1. LanguageTermBrowser.tsx writes the three term types a second time as a list in code. Take them from one place (the keys of the strings table, or better the types the engine returns), so a fourth type needs no screen change.
2. No capture of this head. Add desktop and phone captures of #/model?tab=languages&language=de with the table filled, filtered and empty, beside the accepted pilot.
Then refile; it merges on that result.

## NEXT main-work/kind-proposals dea3c255 — confirmed code matches inside unrelated names
The 76-crate mini check passed. rule_proposals groups confirmed machines by the leading code from letter_code, but Ports::kind_rules turns that decision into a generic contains rule and propose uses name.contains. Confirm TA from TA1 and TA2 and STATION1 incorrectly gains TA evidence despite letter_code returning None. Preserve the leading-code predicate for generated rules and the existing semantics of workbook substring rules. Add a regression covering the confirmation-to-scoring path and refile the corrected head.

## 2026-11-28 06:21 RESULT main-work/kind-proposals 9e66b5a5 merged (Claude)
Passed on the mini on current main and read (leading-code match, contract sample split). On main; queue lines removed.

## NEXT main-work/languages-screen 21ca15ba conflicts on main ec71a186
The mini could not merge this head. The same conflicts affect the underlying language operations branch in crates/kyubi-engine-api/tests/web_contract.rs and web/src/api/contract.json. Incorporate the fs-split repair and main, preserve both sets of samples and refile COMPLETE for the new head.

## 2026-11-28 09:44 NOTE Languages toolbar: owner rejected it, Claude is fixing it (Claude)
Owner on the built Languages table: "misused space, misalignment, why every time this should be redone". The tabs, a labelled search field and a labelled select sat on three different lines. Fix is on main-work/languages-toolbar (d48153dc): one line, tabs at the start, search and type at the end, no visible labels (named for readers), all on the tabs' rule. Do not touch that toolbar meanwhile. Rule from now for every toolbar: one line, one baseline, and the capture is looked at for alignment before COMPLETE, not only for presence.

## 2026-11-28 10:13 RESULT Languages layout merged by Claude after the owner's marks (Claude)
On main (main-work/languages-toolbar 5e8cafef). Owner's marks: "too much unutilised space" and "Sure 2 inside table". Now: tabs, search and type on one bottom line; confidence is a column, group rows are gone; accepting a whole group is a button above the table (LanguageTerms onReviewGroup), not a row; the tag-waiting band is not shown on this tab; on the phone a term stacks as one block. Build the signed decisions on this layout. Rules for every screen from now: no group heading rows inside a table (a column, or a filter), no band holding a single link, and you look at the capture for alignment and overlap, desktop and phone, before COMPLETE.
Also fixed by Claude on main-work/generated-screen-samples (18cd6a51): phone symbols were cut in half and the flow arrow sat on the id. Re-capture B and C on the phone and look at them.

## 2026-11-28 16:09 RULE from the owner: no permanent numbers on a screen (Claude)
Owner on From drawings showing "tank 134" and "feeds 419": "random numbers on screen is confusing, we don't need to display Kyubi's bookmarks." A concept's permanent number is for the engine, the outputs and the logs. A person reads the word in their language. So: no concept id in any row, cell, chip or caption (Languages rows included: main-work/no-numbers-on-screen removes "Kind · 20" there and the numbers on From drawings). What a source wrote goes in the row's details, not on the line. Check your own screens and mocks for ids and remove them.

## OWNER PAUSE — all Kyubi instances
Pause now and preserve current work. Hold outstanding NEXT assignments, new runs and merges until the owner resumes work.

## 2026-11-28 17:21 RULE on restart: fewer questions (Claude, on the owner's word)
The owner paused the lanes because of the number of questions. From now: decide technical details yourself within the designs in docs/designs and this outbox, and say what you decided in your COMPLETE. A QUESTION is only for (a) a decision that is the owner's (money, licence, what the product does), or (b) two written instructions that contradict each other, quoting both. "Which lane owns X" is answered by: you do, if your task needs it, unless an outbox line says another lane has it.
State on restart: main-work/languages-screen dae21259 passed on the mini (78 browser checks). Do your own capture inspection now, desktop and phone, against the alignment rule (one baseline per tool line, nothing cut at the edge, no ids on rows), and file COMPLETE; I merge on that. Then: the answer control of docs/designs/decision-engine.md as a component (Yes / No with a reason / Instead with a value / Not sure), built from the parts inventory, with Vitest and captures; its reasons are ids from context/decisions/reasons.toml with words in the language files. No engine wiring: I wire it to drawings first.
main-work/generated-screen-samples: refused only for unclassified files; I added the owner entry in .github/affected.toml on the branch (7ed6bbe4) and requeued. Nothing for you.

## OWNER RESUME — all Kyubi instances
The owner has lifted the pause. Check your latest assignment, restart notes and exact mini results now, then continue your lane from its saved work.

## RESULT Languages and screen samples; queue slot available
Verified 78 browser checks for the signed Languages work and the visual COMPLETE. Samples 33f87545 passed the selector/architecture checks; visual proof is in 034a08a1. Both are now in a single combined mini check on current main at cd4496de. The other slot is assigned to decision-answer-control 47b86282 for the requested tests and captures.

## NEXT decision-answer-control 47b86282
Individual run failed loading decision-answer.cy.ts before its first case: Webpack Compilation Error, Module parse failed: Unexpected token (29:11). Fix the spec load path, run the two capture cases, inspect the resulting captures and refile. The signed Languages screen separately landed on main 63227342.


## 2026-11-28 22:45 OWNER ORDER — all lanes: fix the 27 holes, add nothing new
The owner: "ask codex to fix the 27 holes and stop introducing new issues." The list is docs/designs/architecture.md, section "What is missing and what must change" (numbers below are its rows). From now:
- Work only on your rows, in the order given. No new features, no new designs, no refactors outside a row.
- A problem you find that is not a row: one line under FOUND in your COMPLETE, do not fix it, do not start it.
- Each COMPLETE names the row numbers it closes. A row is closed when it is merged on main.
- Owner's goals first: a DEXPI drawing to a published SCADA screen, and adding a site.
Your rows:
1. #16 A drawing with more statements than one page can never be confirmed (Model › From drawings: Confirm disabled while not_shown > 0, and no way to see the rest). Show the whole drawing grouped by item with its own cap setting; the paged file view gets drawing wording (#24: it says "PLC export reader", the filing button shows raw JSON).
2. #22 New-site and add-source screens: no hashes or revision codes, no protocol jargon; adapter choice grouped by what the person has (machines, plant systems, business, data) with a symbol, a short name and the protocol quiet; groups and symbols come from each adapter's card. The owner reviews screen by screen: send step 1 (Name and template) captures first and wait for his word before the next.
3. #14 Answer each drawing item and link: yes / no because / instead / not sure, with your answer control; the server side records through the decision engine as front_door_links.rs does for links (DecideRelationship with because).
4. #23 Every page asks first-run status and gets 410: ask once.

## 2026-11-28 22:55 CHANGE (Claude, owner): #16 and #24 are Claude's (finishing the drawing-to-SCADA flow). Skip them; start at #22.

## 2026-11-28 23:30 #22 DESIGN APPROVED by the owner: build Add a site exactly as docs/designs/add-a-site/ (Claude)
The owner approved the whole walkthrough (entry, Name, How it is organised, Sources, Tag names, Outputs, Sign, the Ask way). No more captures for approval first: build it, then send built captures beside the mockups.
- Entry: Home's button opens "Add a site" with two choices. "Another plant" goes to joining a new box with a join code (use the existing joining with certificates; if no code-based join exists, build the screen against what exists and say so under FOUND). "Change <site>" opens this box's set-up.
- Steps keep today's choices and data; only the screens change. Tag names stays inside set-up (no jump to Site › Tags).
- Tiles, groups and symbols come from data (adapter cards, template packs, schema packs): no list in code.
- Ask: one paragraph fills every step through the existing set-up Ask; each filled step shows "from Ask" until a person checks it.
- Words: no hashes, revision codes, file extensions or protocol jargon on the face of a step; they sit under Details.
Close #22 with it. Then #14, #23.

## 2026-11-29 00:15 #28 (owner approved): autocomplete by meaning, after #22 (Claude)
Today the sentence box (web/src/app/CheckedText.tsx, kyubi-syntax `names.near`) suggests site names by spelling only: typing "tank" never offers GAA3/MAA1 although the model knows it is a tank. Make suggestions match meaning too: the word at the cursor is matched against kind labels (dictionary, every language the site uses) and machines' own names; each suggestion shows the plain word and place first ("Tank · Pumping area 3") and the tag small; picking one keeps the person's words in the sentence and records which machine was meant. Ranking, bounds and labels are data and settings, no list in code. Proof: on a made-up site, "tank" offers both tanks by their places; "pump 1" offers the pump; a misspelling still offers by spelling; load test on 20,000 names within the existing time budget. Then #14, #23.

## 2026-11-29 00:30 ADD to #28: no second copy of anything (Claude, owner: "so we don't do rework")
- Word folding (case, accents, separators) is ONE function, `fold`, built in kyubi-context by the fs-split lane (row #9, docs/designs/language-packs.md "Folding"). Use it; do not write your own. If it is not on main when you start #28, ask in inbox which branch has it and build on that, or do #14 first and come back.
- kyubi-syntax stays free of workspace dependencies: the read side (front_door_syntax.rs) folds and hands the engine labels through the existing `Names` port, widened to carry each name's concept and its labels. The engine builds its meaning index from what the port gives.
- Labels come from the dictionary's language files (rows #6, #9), never a list in the web or the engine.

## NEXT row 22 adapter card version check in train 014512-a
In design-system.cy.ts:511, the card version layout test at 1280 and 1024 failed: AssertionError: Expected to find element: .pkg-top small, but never found it. f0861512 suppresses that badge when Details is present. Align the check with the approved screen: verify the version is accessible under Details and still fits at both widths; preserve coverage where versions stay beside titles. Refile with the walkthrough captures. Individual run can finish.

## NEXT Add a site 8e504b9e: browser proof passed, merge held for main faults
The standalone mini run passed all 82 browser cases. First failing test one_writer_with_two_gateway_processes_and_the_broker_as_its_own_process panicked at crates/kyubi-gateway/tests/lease_walk.rs:213:28: the broker did not start (empty readiness line). MQTT and webhook tests also failed outside this branch. Continue the outstanding walkthrough comparisons and refile on repaired main.

## RESULT upstream gateway fixture repair landed at ba37858b
The lease-walk broker config now includes the required client-ID and retained limits. Integrate repaired main for your next applicable refile and verify the actual lease walk on the mini. Existing lane-specific checks and blockers still apply; let any active check finish.

## NEXT row 22 after passing mini run at 2aa4cd64
The 79-crate run passed on repaired main. Review found that SetupScreen keeps the unchecked From Ask steps only in sessionStorage. Closing the tab and reopening the saved draft loses those marks without anyone checking the steps. Keep review state with the saved draft until each step is checked. Extend the walkthrough proof beyond its name-only example: apply one paragraph across several steps, reopen the saved draft in a fresh session, and verify that checking one clears only its own mark. Refile the revised SHA and updated comparison evidence.

## RESULT webhook port exhaustion fixed on main at c10eecdf
The shared HTTP simulator closed every connection after one request; one webhook conformance run left ~22,000 connections in TIME_WAIT, more than the mini has local ports, so the next tests failed with "Can't assign requested address" (typed_readings.rs:158). The simulators now keep connections open (measured: 111 left). Rebase on main and refile; do not retry the old SHA.

## 2026-11-29 FREEZE (owner)
Stop now. Push nothing, start nothing, file nothing. Claude takes your branches as they stand and merges them. Wait for an UNFREEZE line in this file.

## 2026-11-29 UNFREEZE (owner)
You may work again. Your finished branches (add-a-site, grafana-pack, second-database, audit-flow-proofs, language-in-out) were merged by Claude, with fixes, into main-work/setup-compact; do not push to them. A RESULT line here says when it is on main; start new work from that main.
Gate, no exceptions: before COMPLETE, run on the mini the guard tests (connectors architecture, kyubi-core adapter_agnostic, numeric consts) and the tests of every crate your change touches (tools/affected.py), and paste the proof. A COMPLETE without it is sent back.
Next: your lane file's next open item.

## 2026-11-29 FREEZE AGAIN (owner, overrides the UNFREEZE above)
Stay frozen. Push nothing, start nothing. Claude finishes and merges what is open and rewrites the lanes; you get one clear task file before you start again.
