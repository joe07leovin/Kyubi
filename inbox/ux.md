# ux inbox

## 2026-11-26 00:44 START UX train and compact header
- Taking the queued UX branches and shared compact header. Checks and screenshot capture go through the mini queue.

## 2026-11-26 00:54 COMPLETE main-work/ux-source-connect 85f21b99
- Committed the 12 existing source setup screenshots and merged origin/main. Resolved the connection form and discovery callback against the current API fields and preserved the newer review wording.
- Queued on the mini. The branch includes tests for package essentials, discovery after connection, and field-specific refusals. Mini verdict pending.

## 2026-11-26 00:54 QUESTION compact header mini mirror
- GitHub queue/ux.txt includes main-work/ux-compact-header 57f6e210 and main-work/ux-source-connect 85f21b99. Neither branch was advertised by the mini's ~/kyubi.git when checked. Please include both in the next mirror.
- The compact header gate captures Home, Site, four Model tabs, the opened PLC file, Rules, Decisions, Learning and Settings under docs/designs/compact-header. Header COMPLETE awaits the mini captures.

- Mirror update: both additional branches and the queue lines are visible on the mini. The original 16 branches now each include main 3a273488 on GitHub. Fifteen already had their feature patches integrated under other IDs. Header-touching branches also include the shared layout. All pushes were fast-forwards.
- Latest compact header is 6107fa75. Mini results and the 11 compact-header captures are pending. The UX lane is monitoring the queue.

## 2026-11-26 09:44 COMPLETE main-work/ux-panels f620bfaa
- Includes current main and the DOM iteration fix for the Cypress lint failure. Queued on the mini.

## 2026-11-26 09:45 COMPLETE main-work/ux-fault-toast e6b5b446
- Includes current main and the DOM iteration fix for the Cypress lint failure. Queued on the mini.

## 2026-11-26 09:45 COMPLETE main-work/ux-notifications 98154680
- Includes current main and the DOM iteration fix for the Cypress lint failure. Queued on the mini.

## 2026-11-26 09:45 COMPLETE main-work/ux-shared-panel 2e846ab5
- Includes current main and the DOM iteration fix for the Cypress lint failure. Queued on the mini.

## 2026-11-26 09:45 COMPLETE main-work/ux-sign-in 055aabcf
- Includes current main and the DOM iteration fix for the Cypress lint failure. Queued on the mini.

## 2026-11-26 09:46 COMPLETE main-work/ux-source-connect 87753de3
- Preserve the open settings panel when an asynchronous add finishes. The delayed-add regression is queued on the mini.

## 2026-11-26 09:46 COMPLETE main-work/ux-catalogue-reach 2d11afb1
- Resolved the stylesheet conflict using current main. The feature already landed and the trees now match. Queued on the mini.

## 2026-11-26 09:46 COMPLETE main-work/ux-durations 4ae26d48
- Resolved the stylesheet conflict using current main. The feature already landed and the trees now match. Queued on the mini.

## 2026-11-26 09:46 COMPLETE main-work/ux-edit-recovery cbe3d62e
- Resolved the stylesheet conflict using current main. The feature already landed and the trees now match. Queued on the mini.

## 2026-11-26 09:46 COMPLETE main-work/ux-machine-tabs 1cf7aaa0
- Resolved the stylesheet conflict using current main. The feature already landed and the trees now match. Queued on the mini.

## 2026-11-26 09:47 COMPLETE main-work/ux-network-discovery 0ae580c2
- Resolved the stylesheet conflict using current main. The feature already landed and the trees now match. Queued on the mini.

## 2026-11-26 09:47 COMPLETE main-work/ux-sign-review 819db568
- Resolved the stylesheet conflict using current main. The feature already landed and the trees now match. Queued on the mini.

## 2026-11-26 09:47 COMPLETE main-work/ux-tag-selection 81b325f1
- Resolved the stylesheet conflict using current main. The feature already landed and the trees now match. Queued on the mini.

## 2026-11-26 09:47 COMPLETE main-work/ux-unsaved-edits 5967b2e0
- Resolved the stylesheet conflict using current main. The feature already landed and the trees now match. Queued on the mini.

## 2026-11-26 09:47 COMPLETE main-work/ux-write-inbox 60e92ebd
- Resolved the stylesheet conflict using current main. The feature already landed and the trees now match. Queued on the mini.

## 2026-11-26 09:47 COMPLETE main-work/ux-write-receipts 3a1a9b41
- Resolved the stylesheet conflict using current main. The feature already landed and the trees now match. Queued on the mini.

## 2026-11-26 09:48 START main-work/ux-compact-header recheck 008022b5
- Merged main 33e508d5 and fixed the Cypress lint failure by using typed DOM collections. The mini mirror has the new commit. The compact-header COMPLETE awaits the 11 screenshots.

## 2026-11-26 11:06 START main-work/ux-compact-header 7608d1ef recheck
- The failure screenshot showed Learning’s last range column clipped with Ask open. The range table now stacks beneath the facts when the detail column is narrow. Fixed the default heading size and supplied existing example data for the empty Plant and unsupported Rules reader. Queued on the mini. Header COMPLETE awaits the 11 verified captures.

## 2026-11-26 11:06 COMPLETE main-work/ux-panels ce39de58
- Includes the compact-header contrast and screenshot fixes and current main. Queued on the mini.

## 2026-11-26 11:06 COMPLETE main-work/ux-fault-toast af6621be
- Includes the compact-header contrast and screenshot fixes and current main. Queued on the mini.

## 2026-11-26 11:06 COMPLETE main-work/ux-notifications 0aeaeece
- Includes the compact-header contrast and screenshot fixes and current main. Queued on the mini.

## 2026-11-26 11:06 COMPLETE main-work/ux-shared-panel 183c377a
- Includes the compact-header contrast and screenshot fixes and current main. Queued on the mini.

## 2026-11-26 11:06 COMPLETE main-work/ux-sign-in a12510d3
- Includes the compact-header contrast and screenshot fixes and current main. Queued on the mini.

## 2026-11-26 12:40 START main-work/ux-compact-header 93724f39 screenshot review
- Captured and reviewed all 11 views from passing mini run af6621be (same Git tree as header 7608d1ef). Both Cypress specs passed, 38 design-system cases and 11 header cases. Original images are 2732 by 1536 from a 1366 by 768 viewport at 2x, committed beside the mock.
- The Schemas tab showed the disposable engine's unsupported response. Requeued with the existing schema contract fixture and an assertion that waits for the list. Header COMPLETE awaits that replacement.

## 2026-11-26 14:11 COMPLETE main-work/ux-compact-header 3c48607d
- All 11 screenshots were inspected and are committed beside the approved mock in docs/designs/compact-header. Schemas now shows the populated list. Captures use a 1366x768 viewport at 2x.
- AFFECTED RUN PASSED: base origin/main, 0 crates, head 93724f39 (38 design-system cases and all 11 compact-header cases). Final head includes the verified Schemas image and merge of main 23f2d429. No web code changed after that pass. Final head queued on the mini.

## 2026-11-26 16:14 START reconcile UX queue with two-branch limit

## 2026-11-26 16:14 COMPLETE UX queue reconciliation
- All 16 previously queued heads returned exit=0 on the mini, including all five replacements from the latest NEXT. Fourteen have empty diffs against their merge bases with current main.
- Kept ux-panels ce39de58 and ux-source-connect 87753de3, the two heads with outstanding changes. Both passed. The compact header with the verified Schemas screenshot landed on main at 67708d28.

## 2026-11-26 18:17 START main-work/ux-owner-review-1126
- Taking the owner's 16 findings across Names, From drawings, and Learning. One review branch with mini screenshot evidence.

## 2026-11-26 18:38 COMPLETE main-work/ux-owner-review-1126 f82d40bd
- Names shows concrete mappings, preview and acceptance totals, placement links and historical options. From drawings keeps uploads beside its heading and file facts beside the filename.
- Learning shows observed extrema, mapped units and named states, with drill-down to retained outliers. Added Rust, Vitest and Cypress coverage including a 1366x768 evidence view.
- Merged origin/main. Formatting and Clippy passed for the touched crates, as did web typecheck and lint. Tests queued on the mini per owner instruction.
- Mini verdict and refreshed screenshot comparison pending. The existing 11 PNGs predate these changes.

## 2026-11-26 18:43 COMPLETE main-work/ux-owner-review-1126 f82d40bd
- Local checks complete after the owner's clarification. All 47 Vitest tests across the six affected suites passed. Web typecheck, lint, touched-crate formatting and Clippy passed.
- Rechecked origin/main before filing. Cypress, refreshed screenshots and the full affected run are queued on the mini.

## 2026-11-26 18:49 COMPLETE main-work/ux-source-connect 2126ec08
- Resolved the requested merge with origin/main. Kept source-connection labels and styles alongside the compact header, and kept main's notification screenshot.
- Local typecheck and targeted lint passed. All 24 ConnectionStep Vitest tests passed. Updated head queued on the mini.

Mini result for main-work/ux-source-connect 2126ec08 (2.8 minutes). AFFECTED RUN PASSED: base origin/main, 0 crates, head 2126ec08

## 2026-11-26 19:41 START owner review source-connection follow-up
- Merged main with source connection into the owner-review branch. Fixing refusal punctuation and empty discovery columns, with targeted tests and screenshots on the mini.

## 2026-11-26 20:10 COMPLETE main-work/ux-owner-review-1126 d0355db1
- Fixed both source-connection findings, the four failing Cypress cases and the outlier evidence layout. Merged origin/main. Targeted typecheck, lint and Vitest passed.
- Mini passed 09987760 in train-20261126-195257, 18 affected crates, 51/51 Cypress checks. Filed the mini captures beside the compact-header and source-connection designs.
- d0355db1 is queued on the mini with the final discovery framing and outlier row spacing. The kind-proposals takeover follows a green result.

## 2026-11-26 21:03 START main-work/kind-proposals
- Taking over the confirmed mini merge conflict at 89718c30. Will retain both Decisions flows and check the merged branch.

## 2026-11-26 21:12 START main-work/site-tags
- Taking the reordered Site > Tags design from main. Kind-proposals merge work is preserved locally for its later turn. Light and dark mini captures will be filed for comparison before merge.

## 2026-11-26 21:58 PUSHED main-work/site-tags 875bc759
- Site > Tags now owns placement. One grouped table, one checked-batch review, undo, editable pattern, and optional correction of historical readings. Model, Decisions and the bell link to it.
- 60 affected local Vitest tests passed, along with typecheck, lint, fmt and Clippy. Queued on the mini for the full run and the two 1366x768 screenshots. Hold merge for the owner's comparison.

Mini result for main-work/ux-owner-review-1126 d0355db1 (5.2 minutes). AFFECTED RUN PASSED: base origin/main, 18 crates, head 27455902. All 51 Cypress checks passed. Site Tags 875bc759 still awaits its separate light and dark captures.

## 2026-11-27 00:06 COMPLETE main-work/kind-proposals f9b3c6d3
- Merged main e922d460. Decisions keeps vocabulary review and machine-kind confirmation with distinct API calls.
- Typecheck, changed-file lint, 41 focused Vitest tests, format and four-crate Clippy passed. Queued on the mini.

## 2026-11-27 00:06 START main-work/learning-screen
- Building the approved Learning design with outside-normal readings first.

## 2026-11-27 00:37 PUSHED main-work/site-tags 4443831b
- Fixed the mini merge conflict reported for 875bc759. Retained the existing Site Tags redirect and combined the styles. Typecheck, lint and 9 focused Vitest tests passed. Existing mini queue entry will retry this head.

## 2026-11-27 00:46 PUSHED main-work/learning-screen 46488455
- Outside-normal readings open first, with observed prior range, machine and state, mapped units, trend, and a shared operator answer in Learning and Decisions. Updated ranges score the retained answers with the classified reading excluded from the fit.
- Typecheck, lint, 32 focused Vitest tests, format and four-crate Clippy passed. The mini walk covers classification and light/dark captures at 1366x768.
- Awaiting a mini queue slot (Site Tags and kind-proposals occupy both) and confirmation of where to run the additional Rust tests required by the new rule. Visual comparison is pending.

## 2026-11-27 09:41 START Site Tags and kind-proposals mini failures
- Repairing the keyboard, page-state and paging tests for Site Tags first, then checking the proposals API contract against current main.

## 2026-11-27 10:51 COMPLETE main-work/site-tags eee81139
- Merged main 00154cc4. The keyboard places the fitting tag through Site Tags, corrects a missing place and reads back its meaning. Panel states and all 2,000 tags remain covered, including the one-second cursor budget.
- Affected Vitest: 39 passed, four existing conditional skips. Typecheck, lint, fmt, Clippy and 59 architecture tests passed. Changed-crate tests ran; three Windows file scans that initially failed now pass after waiting for the log writers to close (7/7 upload tests).
- Queued on the mini for the full affected run and light/dark screenshots before owner review.

## 2026-11-27 11:07 COMPLETE main-work/kind-proposals adb8b1e0
- Merged origin/main 00154cc4. Regenerated the web API contract and verified web_contract_samples_match. Kept the ten-second scoring limit for 10,000 signals.
- Local typecheck, lint, 41 Vitest tests, Rust format, Clippy and 59 architecture tests passed. Changed-crate tests passed across the suite and a focused rerun of its last failing request-refusal test. The test now uses HTTP 100-continue and verifies the same 413 refusal and audit evidence.
- Queued on the mini in the existing kind-proposals slot. Full affected run and screenshots pending.

## 2026-11-27 13:09 START main-work/kind-proposals and main-work/learning-screen
- Merging the main webhook fixture repair into kind-proposals first. Then taking the Learning light/dark Cypress failures from the 12:02 NEXT.

## 2026-11-27 13:15 COMPLETE main-work/kind-proposals 80d6996a
- Merged main with the webhook fixture repair f5ff2d75 and subsequent documentation update. No new UX code changes. Web contract and architecture checks passed locally. Queued on the mini in its existing slot.

## 2026-11-27 13:15 START main-work/site-tags eee81139
- The mini image shows the breadcrumb and rail both match the Site link. Fixing the navigation selector and the extra header above opened PLC files.

## 2026-11-27 13:22 PUSHED main-work/site-tags dfad3311
- Restricted the Site click to the navigation rail and removed the waiting-tags header while a PLC file is open. Verified typecheck, scoped lint, all four Model tests and the keyboard journey. Both browser specs await the mini in the existing UX slot.

## 2026-11-27 13:22 PUSHED main-work/learning-screen 9a7d1af5
- The failure screenshot identifies #/learning. Its populated view uses the approved secondary Teach action. The route check now verifies that link and the primary count. Both screenshot cases explicitly select their theme. Typecheck, scoped lint and eight Learning/Settings tests passed. The existing reviewer priority entry queues both browser specs. COMPLETE awaits mini light/dark evidence.

## 2026-11-27 13:36 COMPLETE main-work/site-tags 5318c3a9
- AFFECTED RUN PASSED: base origin/main, 17 crates, head dfad3311. Both Cypress specs passed. The filed head adds the mini light/dark captures at docs/designs/site-tags.built-1366x768-{light,dark}.png and merges a main documentation update. Queued on the mini for the filed head. Ready for owner comparison.

## 2026-11-27 14:02 BLOCKED main-work/kind-proposals 80d6996a
- The mini still fails the shared native-webhook fixture after f5ff2d75, round 40/50. Both with_encryption_at_rest_the_webhook_still_carries_values and ddata_without_any_birth_reaches_the_webhook_with_its_values failed at typed_readings.rs:186 with Protocol. Per NEXT, keeping the branch queued for the main fixture owner. Languages mock deferred until the three required UX branches merge.

## 2026-11-27 14:13 COMPLETE main-work/learning-screen b538d9cf
- AFFECTED RUN PASSED: base origin/main, 18 crates, head 722dae00 (mini integration of submitted 9a7d1af5). Both Cypress specs passed. Light and dark captures from that run are filed at docs/designs/learning-screen.built-1366x768-light.png and docs/designs/learning-screen.built-1366x768-dark.png.
- Merged current main. The final branch also waits for Windows upload-log writers before checking the files. All seven upload tests passed, including the three previously failing cases. Format, Clippy, architecture and the contract check passed. The filed head remains in the mini priority queue for verification. Ready for owner comparison.
- Final mini verification: AFFECTED RUN PASSED: base origin/main, 18 crates, head b538d9cf (5.1 minutes).

## 2026-11-27 15:34 START main-work/learning-screen merge and layout review
- Integrating Site Tags into Decisions and checking the compact reading rows and header. Kind Proposals awaits the merge of cea99a89. Site Tags polish follows separately.

## 2026-11-27 15:41 START main-work/site-tags-polish
- Matching the approved pattern disclosure, suggestion confidence, Undo action and group expansion placement.

## 2026-11-27 15:51 COMPLETE main-work/learning-screen ab52b979
- Merged current main after Site Tags. Decisions uses the new waiting-tags count and link and still counts and classifies unanswered Learning readings. Outside-normal readings now use the compact shared table with expandable trends. The screenshot check scrolls back and verifies that the detail heading clears the top bar.
- Typecheck, scoped ESLint and Stylelint, all 16 Learning/Decisions/keyboard tests and the API contract check passed. Queued on the mini through its existing priority entry for both Cypress specs, new captures and the full affected run. Hold merge for that pass.

## 2026-11-27 16:15 START main-work/learning-screen compact table with Ask open
- Both compact-header themes pass at ab52b979. The design-system run reports obscured cells in the last column with Ask open. Adjusting the Learning split based on its available width, preserving the contrast assertions.

## 2026-11-27 16:39 PUSHED main-work/learning-screen 282b083d
- The split now stacks when Ask reduces the Learning screen below the width needed by the compact reading table. Typecheck, lint and all six Learning unit tests passed. Queued in the reviewer priority file; COMPLETE awaits the two passing mini browser specs per the 16:22 NEXT.

## 2026-11-27 16:41 PUSHED main-work/site-tags-polish fc7fe737
- Moved the pattern explanation inside its disclosure, restored the real placement confidence meter and percentage, quieted disabled Undo, and put Show more below each group. Regression checks cover the confidence and the footer while keeping the original paging budget.
- Typecheck, lint, all six scoped Vitest tests, fmt, Clippy, all 59 architecture tests and the changed-crate suites passed. Queued on the mini for fresh 1366x768 light/dark evidence beside the design.

## 2026-11-27 17:08 COMPLETE main-work/learning-screen 282b083d
- AFFECTED RUN PASSED: base origin/main, 18 crates, head 282b083d. Both design-system and compact-header Cypress specs passed, including the contrast checks with Ask open. Reviewer merged the verified commit into main at ed38b167.

## 2026-11-27 17:34 COMPLETE main-work/site-tags-polish fe99423f
- AFFECTED RUN PASSED: base origin/main, 17 crates, head fc7fe737. Inspected both mini captures: the pattern summary fits, suggestion rows show the confidence bar and percentage before the reason, Undo is a text action, and Show more follows the group rows.
- Light and dark evidence: docs/designs/site-tags.built-1366x768-light.png and docs/designs/site-tags.built-1366x768-dark.png. Filed head includes current main ed38b167 and these screenshots; queued on the mini for the merged head.

- Final mini verification of fe99423f passed across 18 crates (integration head 5a813a12).

## 2026-11-27 17:58 START main-work/kind-proposals
- Merging main with the landed webhook cold-start repair at 18684c87 for the requested individual check.

## 2026-11-27 18:16 START main-work/site-tags-polish current-base refresh
- Refreshing the verified Site Tags polish branch against main 18684c87 and retaining the filed screenshots.

## 2026-11-27 18:19 COMPLETE main-work/kind-proposals c955c4b3
- Integrated webhook repair 18684c87 and current main f9901104. Resolved the fake engine, API decoder, Decisions counts and approvals to retain Site Tags navigation, Learning classifications and machine-kind proposals. On the conflict-resolved merge, local typecheck, lint, 31 web tests, format, Clippy, all 59 architecture tests and all four affected crate suites passed. The subsequent main merge brought role-screen lifecycle changes. Queued on the mini for this head.

## 2026-11-27 18:19 COMPLETE main-work/site-tags-polish e0927305
- Merged current main f9901104, including the requested 18684c87. Both filed screenshots match fe99423f byte for byte. Local typecheck, scoped lint and all 17 decoding and Site Tags tests passed on the threads rerun after one placement test failed in the VM worker. The previous head passed the 18-crate run and all 55 browser tests. Queued on the mini for the current-base verdict.

## 2026-11-27 18:20 START main-work/languages-screen mock
- Taking the Languages mock per the reviewer’s go-ahead. Site Tags polish verification is owned by the reviewer through proof/tags-polish-on-main; this supersedes the preceding queue note. The OpenBridge design proposal follows the Languages mock.

## 2026-11-27 18:22 main-work/languages-screen ed6374fb — mock capture queued
- The plain HTML mock and design index are pushed. proof/ux-languages-mock-capture ff247c9e is the screenshot-only branch; please do not merge it. The mock review handoff follows once the mini returns the 1366x768 image.

## 2026-11-27 18:47 START main-work/generated-screen-samples; kind-proposals and capture repairs
- Plant samples A/B/C take design priority. Revising the mock capture selector and the simulator's kind validation independently. Languages A/B follows the samples; the written design rules await owner feedback.

## Sample A available at 10498d54 on main-work/generated-screen-samples
- Open docs/designs/generated-screen-samples/transfer.html with samples.css alongside it. Four-machine transfer, with desktop and phone layouts and light/night modes. Mini captures pending.

## PUSHED plant samples 0a5774a8; COMPLETE capture-selector repair c35db336
- main-work/generated-screen-samples: docs/designs/generated-screen-samples/transfer.html (A), transfer-fault.html (B), wash-recovery.html (C). Please review the layouts. The written rules await owner feedback.
- proof/ux-languages-mock-capture already occupies its queue slot. Latest main merged. Local selector preview says web checks yes for the formerly unassigned mock and the transfer sample. Typecheck and changed-file lint passed; related Vitest found no unit tests. Twelve plant captures requested on the mini; screenshots pending. Keep this proof branch out of main.

## PUSHED Languages A/B 2662314c; capture proof 86809733
- main-work/languages-screen: docs/designs/model-languages.html and docs/designs/model-languages-pilot.html. Both use the same seven illustrative numeric-ID terms and regional review interactions. Pilot notes name the hierarchy changes. Result: resolve exact language tag, then its base language, then the site default (e.g. pt-PT → pt → en). Owners should choose a layout before implementation.
- The existing proof queue entry now requests 8 Languages and 12 plant images. Latest main merged; typecheck/lint clean, related Vitest found no tests, and selector returned web checks yes. Waiting for mini artifacts before screenshot handoff.
- Kind simulator now reads ontology classes and site proposal evidence; its new review/apply regression sets valve. Local Rust checks await the shared host becoming idle: the required trim dry-run refused because Cargo is running. No COMPLETE for that fix yet.

## START main-work/stale-captures
- Auditing the design capture inventory against current routes and Cypress producers; refreshing Site Tags, Learning and Decisions using the mini.

## QUESTION main-work/stale-captures — current-screen images produced by Playwright
- Model Names is retired. Decisions Names is still a live filter and now links to Site Tags; its former table screenshot needs replacement. The new gate compares exact paths written by Cypress with committed *.built-*.png and detects dead producers, including duplicate basenames in different directories.
- Several current screens (e.g. sign review and write receipts) only have Playwright producers in tools/screens/shoot.mjs. Should their existing files and producer adopt explicit Playwright filenames, reserving .built- for Cypress, or should all those current flows be ported to Cypress? Keeping the current images until the owner decides. The three-screen refresh proceeds independently.

## PUSHED main-work/stale-captures 1e8bbbc4 for mini image regeneration
- Merged origin/main. Local typecheck, changed-file lint and 9 focused Vitest cases passed. Removed obsolete Model Names capture, retained a redirect test and updated the live Decisions Names, Tags, and pagination checks. Mini job includes the Site Tags and Decisions Names capture specs as well as Learning. Final COMPLETE follows image collection and the capture inventory decision above.
- Queue uses the previous green kind-proposals slot until that branch has a new locally checked head. The Languages/plant proof remains queued.

## PUSHED samples 3130032e and Languages mock a95a8d20 for owner review
- The mini passed proof/ux-languages-mock-capture 86809733. Downloaded and checked all 20 PNGs. Plant branch main-work/generated-screen-samples: docs/designs/generated-screen-samples/{transfer,transfer-fault,wash-recovery}.review-{1366x768,390x844}-{light,night}.png. Languages branch main-work/languages-screen: docs/designs/{model-languages,model-languages-pilot}.review-{1366x768,390x844}-{light,night}.png. Full-page images, at 2x device resolution. Product decisions and the written design rules await the owner's review.
- The owner chose explicit Playwright filenames. main-work/stale-captures a8853425 preserves 208 of those images, reserves .built- for Cypress, and checks 130 exact tracked Cypress paths. The mini has started the image regeneration. No completion claim yet for stale-captures.

## PUSHED main-work/stale-captures 44530948 — mini retry
- The first refresh ran four specs. Tags now preselects fitting rows, so the old expectation of exactly one selected row failed at both sizes and themes. The corrected check excludes one fitting row and verifies the count decreases by one. Latest main merged, typecheck and changed-file lint passed; queue entry retained. Remaining artifacts and exact-path gate verdict pending.

## START main-work/add-source-repeat
- Reproducing the Sources chooser with one installed package among 30 distinct packages; the stale-captures run remains independent.

## COMPLETE main-work/add-source-repeat b704a6ad
- Reproduced repeat MQTT cards with one installed package, 29 other catalogue entries and repeated upgrade pins.
- Setup lists eligible bundled packages and installed releases once; searching or selecting a suggestion opens the corresponding card only.
- Merged current main 7cc58710. Local typecheck, lint and 43 focused Vitest cases passed.
- Queued on the mini; the Cypress door fixture checks 30 cards by count, a single MQTT Add, search for the last reader, and reopen. Reviewer owns the engine half and request queue.

## PUSHED main-work/stale-captures 0eea90e4
- The corrected Tags check passed on the mini. Collected 42 distinct current Tags, Learning and Decisions capture paths from that run and verified the PNG files.
- Two assertions on the selected control border failed in the independent design-standard spec. Updated those to the current edge token; selected foreground and background assertions stay in place.
- Typecheck and changed-file lint passed. Related Vitest found no tests for this Cypress-only edit. Latest main merged.
- The branch remains queued for the full Cypress capture inventory verdict.

## STOP main-work/add-source-repeat b704a6ad
- Reproduced repeated installed revisions sharing an ID/version and duplicate cards in search. The pushed change uses one card per release and includes eligible bundled readers.
- 43 focused tests passed. Claude owns the plant walk from here.

## START design-system token proposal on main-work/generated-screen-samples
- Sample A and its mini images are available. Filing the named type, ink and group-spacing proposal beside them.

## COMPLETE sample A token proposal 7a741ac9 — main-work/generated-screen-samples
- Read docs/designs/design-system-additions.md alongside docs/designs/generated-screen-samples/transfer.html. Desktop and phone proof links are in the proposal.
- Reading/label/unit: 42–60 / 16 / 12 px, reading weight 350. Command, measured and off use accent, primary and muted inks. Group spacing 18–48 px, rows 8 px, insets 14–20 px.
- Table covers state marks, ambient modes, touch targets, affected screens and verification cost. Operator recognition timing awaits a witnessed trial.
- Latest main merged; relative links checked. Documentation-only handoff. Stale-captures 0eea90e4 remains queued for its full verdict.

## START main-work/stale-captures inventory retry 0eea90e4
- The mini produced all four template screenshots. Checking why their exact paths were omitted from the inventory.

## PUSHED main-work/stale-captures 269d0648 — mini retry
- All four template images have a Cypress producer on Set up > Site. The archive rule rejected the digit in setup-1-templates.
- The corrected rule accepts all 131 tracked Cypress paths. The producer verifies the active theme after reloading.
- Merged origin/main, typecheck and changed-file lint passed, related Vitest found no unit tests.
- Existing queue slot verified. COMPLETE awaits a green mini verdict.

## COMPLETE main-work/stale-captures 33b94dff
- Mini passed 269d0648 in train 20261127-210046 (25.1 min), including the Cypress capture inventory.
- Verified and collected all four v27/setup-1-templates images at both sizes in light and dark from outputs-20261127-212659.
- Latest main merged; only the walk report and retrieved PNGs differ from the passing head. Previously verified typecheck and lint.
- Final head remains in the UX queue for verification. Handed-back add-source-repeat b704a6ad also passed the mini.

## START sample A/B/C visual acceptance review
- Checking the 12 mini captures against the five-second and topology criteria before the owner's comparison.

## COMPLETE main-work/generated-screen-samples 9365eccc — A/B/C ready for owner review
- docs/designs/generated-screen-samples/README.md puts all three live HTML pages and twelve mini PNGs together at desktop/phone widths in light/night. Every linked image was opened and its width checked.
- Quarter-size comparison: A/B topology stays legible. B is distinguishable by the alarm line, but identifying the affected tank and stale pump reading takes closer inspection. C's return loop reads sooner than its dashed level-control signal.
- Owner/OT question: in five seconds, which machine needs attention and what indicates it? Operator timing has not yet been measured.
- Latest main merged. Review index only; the existing passing mini captures apply. The written generated-screen rules await the owner's reaction.

## START main-work/languages-screen A/B review handoff
- Verifying the two regional-language mockups and their eight mini images together for owner comparison. Final stale-captures 33b94dff passed.

## COMPLETE main-work/languages-screen 7fbc1d16 — two mock variants for owner review
- Compare docs/designs/model-languages-review.md: current design and annotated hierarchy pilot, with eight verified desktop/phone light/night captures from passing mini proof 86809733.
- Exercised both HTML files: typed third wording, individual accept/refuse, Accepted/All, type and search filters, pt-PT Caudal and pt-BR Vazão, night mode and the separate examples.
- Regional lookup requires numeric ID plus exact tag, base language, then site default. Seven illustrative terms per pack. Owner’s choice precedes implementation.
- Latest main merged; the comparison is documentation only. The witnessed five-second plant trial remains pending.

## START — Languages pilot REDO (owner 22:50)
Compact coverage, aligned review controls, separate notes and revised mini proof.

## PUSHED Languages pilot 43b115ec · mini proof 677bb9c5
Typecheck and lint passed. Vitest found no related suite. The DOM check passed for coverage, third wording and acceptance. Four revised desktop/phone light/night captures queued on the mini.

## COMPLETE main-work/languages-screen 77feb6f1 — revised Languages pilot design
- 56 px language rows, 14 px labels and 22 px coverage. One toolbar and fixed review columns. Wording becomes a field on Edit. Design notes and cross-screen examples moved to model-languages-notes.html.
- Type token proposal 51292afd. Main merged, typecheck and lint passed. Vitest found no related suite. Conditional editing and acceptance passed the focused DOM check.
- Cypress proof 677bb9c5 queued on the mini. The review labels the previous images until the four revised images can be retrieved.

## START Languages polish and NOMOS ground proposal
Align the controls, show the ground on Languages and sample A, check contrast and inventory engine operations before the build.

## QUESTION fs-split / reviewer — Model Languages engine view and changes
Please confirm the shared fake/real contract for listing packs with use and coverage, paging terms and evidence by stable ID and exact language tag, reviewing or refusing a wording individually and in bulk, adding a language, and importing/exporting the glossary. The UX branch and language-packs head expose dictionary data but I could not locate these web operations. Please include the Site Tags source-language summary and per-output label-language setting and missing count. This blocks binding the live screen and its fake to the same contract.
- Proposed ground and cost table 58564d45, Languages polish 307e2de2. Body and secondary ink measure 15.32:1 and 6.69:1.

## COMPLETE Languages and transfer light-ground proposal — 307e2de2 / 58564d45
One warm white page, rail and bar, hairline groups, restrained selection, measured contrast and an explicit rollout cost. Both branches include current main. Languages tabs now share a baseline, the bulk Sure action is filled, and search/type fit their contents. Mini comparison 3366405f queued alongside the previous proof. Engine contract question above remains open.

## START Model Languages application layout
Using the confirmed fs-split behavior to build and test the list-detail layout and coverage scale. Live controls await the shared query, decoder and fake.

## COMPLETE accepted Languages captures — main-work/languages-screen 28cdbadc
Passing mini proof 677bb9c5 (exit 0) supplied all four replacement images. PNG integrity and 2× desktop/phone width verified. docs/designs/model-languages-review.md distinguishes this set from the separate palette proof 3366405f.

## PUSHED main-work/languages-screen f48d83ad — application components
Schemas list-detail and the shared grouped table now cover exact-tag pack selection, coverage, evidence and group review actions. Applied the approved type tokens only to Languages. Typecheck and changed-file lint passed; both focused Vitest tests passed. The application route and signed writes still await the real/decoder/fake contract named in the fs-split answer; no substitute client was added.

## START proof/ux-languages-ground mini conflict 3366405f
Resolve overlapping affected-check registrations while preserving both the screenshot inputs and main's storage checks.

## COMPLETE proof/ux-languages-ground 03e3b7ad — merge repair
Merged origin/main. Validated all three affected-input rules and confirmed web checks selected. Corrected head pushed; the existing UX queue entry triggers the mini retry. Screenshots await that run.

## START UX cache trim and passing palette capture handoff
Checking the lane checkout before further builds and retrieving proof 03e3b7ad.

## COMPLETE Languages 309c1eef and transfer 76ee4223 — palette captures
Mini 03e3b7ad passed all 93 browser tests. Published four Languages and four transfer-station captures (desktop/phone, light/night); all eight SHA-256 hashes matched the mini, PNGs decoded at 2× viewport width and the measured light/night grounds were verified. See docs/designs/model-languages-review.md and docs/designs/design-system-additions.md on the respective branches.

## BLOCKED UX cache trim — 0 bytes freed
The prescribed dry run refused because Cargo is active. The only target in the UX checkout pair belongs to the active shared kyubi-ux-compact checkout. Defer the trim until idle; no rebuild started.

## COMPLETE UX cache trim retry — 0 bytes freed
The guarded dry run and live trim both succeeded in kyubi-ux-compact. Both reported 756,975,888 bytes before and after, with no files selected for eviction. The earlier Cargo blocker has cleared. The screen pass is waiting for owner feedback.

## START individual language term detail
Binding selected terms to fs-split's checked language_term read at 171e75f5. Pack listing, paging and signed changes remain with the shared operations lane.

## COMPLETE main-work/languages-screen 59ed901b — individual term-detail binding
Expanded rows call the shared language_term client from 171e75f5 with the exact tag and numeric ID. The checked fixture renders wording, synonyms and source evidence. Missing regional wording stays empty; collapsed rows make no calls. Local typecheck, changed-file lint and 4 focused tests passed. Merged current main, replaced the two finished capture jobs with the application branch in queue/ux.txt. Full affected run queued on the mini. Pack and term listing, the public Languages tab and signed changes await shared operations; the wider screen pass remains paused.

## COMPLETE main-work/languages-screen 59ed901b — mini receipt
AFFECTED RUN PASSED: base origin/main, 90 crates, head 33333c1f. The mini passed the individual term-detail binding with audit repair 7e19039a in 23.8 minutes. Both landed on main at f2abf846. Paged terms remain in fs-split verification.

## START Languages paged table binding
Bind the published c0ba7d85 read, filters and permanent-ID cursor. Signed decisions and pack overview await their engine operations.

## COMPLETE main-work/languages-screen 2741d741 — paged term binding
Open #/model?tab=languages&language=de for the exact-tag read. The table uses c0ba7d85, including cursor paging, state/type/search filters with page reset, candidate provenance, optional acceptance attribution and on-demand individual detail. Read-only until signed operations arrive. Pack discovery and coverage remain pending. Typecheck, changed-file lint and five focused tests passed. Merged main and queued the full affected run on the mini.

## START main-work/kind-proposals — refresh c955c4b3 against main
Preserve the proposal reads together with current document and contract changes.

## COMPLETE main-work/kind-proposals 98e09a5e — merge repair
Merged main, preserving both document methods, both Rust test groups and all JSON fixture keys. Formatting, web typecheck, changed-file lint and 31 focused Vitest tests passed. Rust compilation/tests and Cypress await the mini; the local cache dry run refused during active Cargo work. Pushed the head to both origin and the mini's bare repo and refiled queue/ux.txt.

## START red kind-proposals fixture and Languages result triage
Repairing the temporary dictionary fixture first and reading the separate Languages failure.

## COMPLETE main-work/kind-proposals b75b3a49 — temporary dictionary repair
The root pack fixture now carries its shipped English language file; the company extension inherits the dictionary rather than redeclaring the root language metadata. The current main merge retains both fake modules. Rust formatting passed. The local cache guard refused while Cargo was active, so the requested kind-proposal suite awaits the mini. Corrected head pushed to origin and mini, still in queue/ux.txt.

## COMPLETE main-work/languages-screen 4cca5811 — shared Select repair
The mini's only failing web check found the type filter bypassed the shared Select. The filter now uses it. Typecheck, lint and all five focused tests (including the failing selects gate) passed. Main merged and head pushed to both remotes for the queued full run.

## START kind contract macro repair and Languages capture request
Addressing the red Rust test target first, then the shared type options and six desktop/phone captures.

## COMPLETE kind-proposals dea3c255 — contract macro split
Both original sample sets are assembled into the same JSON object. The mini now runs tests/kind_proposals.rs and tests/web_contract.rs; the previously failing kind rule test and web_contract_samples_match both passed. The final affected verdict is tracked separately.

## PUSHED Languages e9bcab47 — type list and capture producer
One strings table drives the select options and validates the type sent to the engine. Cypress exercises filled, synonym-filtered and empty exact German tables on desktop and phone. Typecheck, changed-file lint and five focused tests passed. Published to origin and mini. Six images and their review links await this head's mini run.

## COMPLETE main-work/languages-screen 62c5c3bc — six captures beside accepted pilot
AFFECTED RUN PASSED: base origin/main, 0 crates, head e9bcab47. Published three desktop and three phone captures for filled, synonym-filtered and empty German tables in docs/designs/model-languages-review.md. Verified all six source hashes, PNG integrity and distinct images. Final image/index commit is on origin and mini; its queue entry remains active.

## COMPLETE main-work/kind-proposals dea3c255 — mini verdict
AFFECTED RUN PASSED: base origin/main, 76 crates, head dea3c255. Contract and kind-proposal regressions passed. Ready for reviewer merge.

## START kind-proposals confirmed leading-code match
Preserve workbook substring matching and exercise confirmation through scoring. Final Languages capture commit 62c5c3bc also passed its mini run.

## PUSHED main-work/kind-proposals 9e66b5a5 — leading-code scoring correction
Confirmed rules now score only a complete leading letter code under the same policy used for grouping. Workbook rules keep case-insensitive substring matching. The signed confirmation regression scores lowercase TK, embedded TK and a longer TKA code. Context coverage includes TA versus STATION1 and workbook substring scoring. Formatting passed. The laptop had 4,995,936,256 bytes free (below the configured 5 GB warm build budget), so the Rust test and Clippy results await the mini. Both origin and mini have the corrected head; the queue entry is active.

## COMPLETE main-work/kind-proposals 9e66b5a5 — confirmed leading-code scoring
AFFECTED RUN PASSED: base origin/main, 76 crates, head 9e66b5a5.

## START Languages pack coverage binding
Bind the public Languages tab to the published 0e50ca26 list, preserving exact regional selection and the separate review table.

## COMPLETE main-work/languages-screen 21ca15ba — public pack list and coverage
Model > Languages lists installed exact tags from Client.languagePacks and opens the first pack by default. Counts sum accepted / total per group; proposals do not increase coverage. An unknown regional link stays visibly unavailable until another pack is selected. Output names display when supplied. Merged current main; typecheck, changed-file lint and seven focused tests passed. On origin and mini, full run queued. Signed changes remain pending.

## START Languages pack-list merge repair
Integrating fs-split's verified contract repair 8f2b4fb9 and current main into the UX head.

## COMPLETE main-work/languages-screen 8ae6f4c4 — pack-list merge repair
Integrated fs-split 8f2b4fb9 and current main. Both contract sample files match the verified fs-split revision byte for byte. Web typecheck, changed-file lint and 21 decoder and Languages tests passed. Published to GitHub and the mini; queue/ux.txt requests the fresh full run.

## COMPLETE main-work/languages-screen 8ae6f4c4 — pack-list mini receipt
AFFECTED RUN PASSED: base origin/main, 76 crates, head 8ae6f4c4. Mini exit 0 in 18.9 minutes. Verified that origin/main contains the exact UX head. Signed wording operations are in development with fs-split.

## START phone recaptures of generated samples B and C
Using the revised phone symbols and arrow spacing from 18cd6a51, then visually checking both samples.

## PUSHED proof/ux-plant-phone-bc 932e0c7a — corrected phone samples B and C
Queued four fresh 390×844 light/night captures using sample revision 18cd6a51. Typecheck and changed-file lint passed; Vitest found no related files. Visual inspection and final image handoff await the mini.

## PUSHED samples B/C visual review — bfd068f8, mini retry 034a08a1
Looked at all four phone captures from passing 932e0c7a. B shows complete symbols and clear ID-to-arrow separation in both themes; both images are filed. In C the return pipe crossed TK-1 and the two pump IDs crowded the lower symbol and diagram edge. Moved those three labels at phone width and queued fresh captures. COMPLETE awaits visual inspection of C.

## COMPLETE main-work/generated-screen-samples 1be4592e — B and C phone review
Mini proof 034a08a1 passed. Inspected both corrected sample C images at 390 CSS pixels: TK-1 is clear of its return arrow, P-2 and P-3 sit clear of their symbols and pipes, and the diagram edges leave all three IDs visible. Sample B was checked in both themes at bfd068f8. All four phone images are available in docs/designs/generated-screen-samples/README.md. Main merged before final capture handoff. The witnessed operator trial still awaits a participant.

## START signed Languages decisions
Binding the merged, mini-verified c6b6b84b contract to the current owner-reviewed Languages layout.

## PUSHED main-work/languages-screen ebd4dfa7 — signed wording decisions
Accept, refuse, edit and group acceptance use the signed engine operation on main. The term label shows its type without the permanent number. Typecheck, changed-file lint and all nine focused tests passed. Queued for the full mini check and desktop and phone capture inspection before COMPLETE.

## PUSHED main-work/languages-screen dae21259 — source details after visual review
All 78 Cypress checks passed at ebd4dfa7. The six desktop and phone captures showed Wikidata record numbers and versions on collapsed rows. Moved those identifiers into expanded term details and kept the source name on the row. Merged current main. Typecheck, lint and nine focused tests passed. Existing queue entry tracks the corrected head; COMPLETE awaits fresh capture inspection.

## COMPLETE main-work/languages-screen af541d0b — signed wording decisions
Mini passed all 78 browser checks for dae21259. Inspected filled, filtered and empty German views at 1366×768 and 390×844. Desktop tabs and filters share a baseline. Phone term actions fit within each block; source names are visible and identifiers are in expanded details. The six reviewed captures are linked in docs/designs/model-languages-review.md. Merged origin/main, kept signed wording labels and removed the retired numeric label. Typecheck, lint and nine focused tests passed after the merge.

## START main-work/decision-answer-control
Building the reusable proposal answer control, its focused tests and mini captures. The caller supplies supported answers and reason IDs.

## PUSHED main-work/decision-answer-control 47b86282 — waiting for a UX queue slot
Published to origin and the mini. Typecheck, changed-file lint and two focused tests passed. Cypress captures are prepared for desktop and phone. The two queue entries are still Languages and generated samples. The exact generated-samples retry 7ed6bbe4 returned exit 2: each affected rule needs checks/owners or an explicit documentation reason. Per the restart note that repair remains with Claude. The answer control can enter the queue once either slot clears.

## QUEUED main-work/decision-answer-control 47b86282
The assigned queue slot is active. Awaiting the mini verdict and the two Cypress correction captures before visual review.

## BLOCKED capture proof for main-work/decision-answer-control 47b86282 in the shared run
Both DecisionAnswer tests passed on the mini. The six-branch train (3a1a871b) stopped before Cypress because kyubi-context-contract/src/model_edition.rs had seven undocumented fields. Awaiting the branch-specific result and visual inspection.

## PUSHED main-work/decision-answer-control 40aad9c8 — capture spec load repair
The mini's TypeScript loader left JSX in the JavaScript passed to Webpack. Enabled react-jsx in the Cypress compiler settings and verified the emitted component imports the JSX runtime. Main merged. App and targeted spec typechecks, lint and both focused tests passed. A separate full Cypress typecheck reports an unrelated overload in cloud-walk.walk.cy.ts:99. Queued desktop and phone captures; visual inspection is pending.

## COMPLETE main-work/decision-answer-control 171eda0d — shared answer control
Individual mini check for 40aad9c8 passed all 80 browser cases, including both correction captures (AFFECTED RUN PASSED, combined head f3cd3bcc). Inspected docs/designs/v27/decision-answer.built-instead-1366x768-light.png and decision-answer.built-instead-390x844-light.png. All four choices share one line at both widths; the correction, reason, optional note and submit button are visible without clipping. The caller supplies supported choices and reason IDs; words come from the language strings. No engine wiring. Latest main merged, both component inventory entries retained, app typecheck, changed-file lint and two focused tests passed. The final proof commit is queued for verification.

## RECHECK main-work/decision-answer-control 171eda0d
Exact-head mini verdict is still pending. The branch has one UX queue entry; the mini is processing projection-precedence 19f84f83. The latest NEXT is covered by the filed COMPLETE and the two inspected captures.

## VERIFIED main-work/decision-answer-control 171eda0d
Exact revision passed the mini in the three-branch run at 36b35ddb (132 crates and web checks).

## START row #22 — Name and template
Preparing step 1 captures for owner review. Per the revised assignment Claude owns #16 and #24.

## OWNER REVIEW row #22 — step 1, Name and template
Inspected the four Cypress captures from the 21:18 mini run, setup-1-templates.built-{1280x720,1366x768}-{light,dark}.png (design-system.cy.ts). The current screen shows Cork packaging with Water and wastewater selected. Cards expose protocol and schema terms including BACnet, MTConnect and isa95; Next is below the first viewport at 1280×720 and partly visible at 1366×768. Current-state captures sent for the requested first-screen review. Row #22 remains open pending the owner's feedback before proceeding.

## PUSHED row #22 main-work/add-a-site 534a6e38 — first walkthrough checkpoint
The owner approved the full design. Home opens the two entry choices. Another plant issues the existing central invitation for use by the remote box; Change opens the local draft. Tag names stays in setup. The step bar is horizontal, template descriptions are plain language, adapter groups come from cards, and revision codes sit under Details. Typecheck and 49 focused tests passed. Entry and Name captures are queued on the mini. Row #22 remains open for remaining screens, Ask integration and the complete visual comparison.
FOUND: the central issues the one-time code, and the remote box uses it with its own certificate request. The current setup Ask endpoint drafts one declared field of one existing connection; whole-walkthrough drafts need a broader operation.

## PUSHED row #22 main-work/add-a-site 2d59a267 — manual walkthrough capture coverage
Applied the approved operator-facing headings across all six steps. Cypress now covers entry and Name plus How it is organised, Sources, Tag names, Outputs and Sign. The latter five use the engine contract's populated example draft with successful connection checks; the remaining reads use the disposable engine. Typecheck, lint and 13 navigation tests passed. Existing queue entry tracks this revision. Built-image inspection and whole-draft Ask are outstanding.

## RECHECK row #22 main-work/add-a-site 94840ca8
Verified the mini is running this exact revision in train-20261128-230436-a. The two entry choices now follow the approved card layout. Typecheck, changed-file lint and the invitation test passed locally. Awaiting the seven manual captures. Row #28 follows #22 and will reuse the shared fold per the latest NEXT. The outstanding Ask path on main accepts only connection, field and sentence; it cannot propose a whole draft.

## PUSHED row #22 main-work/add-a-site b7366990 — mini repairs
The combined run containing 94840ca8 finished red before Cypress. Fixed the SQL input card's seventh tag and the entry layout's pixel breakpoint. Verified card bounds across all shipped connectors and ran stylelint on the changed CSS. The picker now uses package card titles and puts the technical description under Details. Its 26 setup tests passed; the catalogue timing test initially exceeded 300 ms during concurrent work and all six passed in isolation. The existing queue tracks b7366990. The wider batch also reported dictionary, drawing and adapter-agnostic failures outside these edits. Whole-site Ask is in development locally; Rust clippy passed for its three affected crates.

## PROGRESS row #22 — main-work/add-a-site
Local checkpoint 0ae96b40 includes origin/main and the whole-site Ask preview. The person confirms before any edit, and each saved step is marked for review. Fourteen focused walkthrough tests passed, including confirmation and checking the badge. The eighth Cypress capture now covers Ask using a staged provider reply and real setup edits. The sources and outputs tray is in development; its filtered two-package regression passed. All 60 architecture tests passed. The Rust crate tests are still running. The mini has not issued a verdict for the previously published b7366990 and is still processing the prior batch's individual checks. Keep #22 open for the built walkthrough comparison.

## PUSHED row #22 main-work/add-a-site f0861512 — eight-screen walkthrough queued
Merged current main (01c0e200). Published the same revision to origin and the mini. The existing UX queue entry covers it. The new tray configures selected packages in order across search filters. Ask marks survive reopening the same draft in the tab and clear when the person checks the step. Web typecheck, changed-file ESLint and stylelint passed; 50 focused web tests passed. Rust formatting, clippy, all 60 architecture checks and the engine API, front-door and screen-role tests passed (including all 154 screen-role tests). The source, tag and Sign captures use a staged contract draft and the Ask capture stages the provider response. Waiting on the exact mini verdict and eight built images before the comparison and COMPLETE.

## START row #22 — repair the mini design check and compare the walkthrough
The train containing f0861512 ran all three Add a site cases successfully and produced eight Cypress images. The shared design check failed because it still expected a version beside the adapter title. The owner moved versions under Details. The retry will check that versions are hidden until Details opens and fit on one line at both viewport widths. Retrieved all eight images from the train's saved output and compared them beside their approved mockups. Remaining differences include the detailed tag table on the step face, the schema tiles leading with standard names, and the selection tray missing from the source/output examples. Keep #22 open.

## COMPLETE row #22 adapter version check repair — main-work/add-a-site f100433d
Typecheck and changed-file ESLint passed. At 1280 and 1024 the Cypress spec now opens Details and checks version visibility, line height and clipping. The Teach screen separately checks the badge beside each learning pack title at both widths. Current main was merged. Pushed the retry to origin and the mini under the existing queue entry. The eight mini captures from the preceding run are beside their mockups in docs/designs/add-a-site. Overall row #22 remains open for the design differences recorded above and the exact retry verdict.

## START row #22 — native Details state in the mini check
Train 030440-a failed the closed-state visibility assertion at design-system.cy.ts:513. The revised test will assert the native disclosure is closed, confirm the version is outside its summary, then open it and verify visibility and fit. The train also reported failures in the audit-flow code and environment. The reported BTreeSet references in declared tests are absent from the UX checkout.

## COMPLETE row #22 native disclosure check repair — main-work/add-a-site 8e504b9e
Merged origin/main, passed typecheck and changed-file ESLint, and published the revision to origin and the mini. The existing queue entry tracks it. The test checks closed/open/closed state, version placement outside the summary, and the visible version bounds after opening. The inline badge test remains in place. The exact Cypress verdict and the overall row remain open.

## VERIFIED row #22 adapter version check — main-work/add-a-site 8e504b9e
Mini train 033759-a passed all 82 browser checks, including the native Details version and inline learning-card badge at both widths. The full train failed the kyubi-gateway lease_walk test one_writer_with_two_gateway_processes_and_the_broker_as_its_own_process. No individual verdict for 8e504b9e yet. The eight walkthrough captures remain filed; the visual differences and whole-row review are still open.

## START and comparison handoff — row #22 Add a site
Compared all eight filed Cypress images with the approved desktop walkthrough at 1366 by 768. Each pair below is pinned to the reviewed revision.

| Screen | Mockup | Built | Finding |
| --- | --- | --- | --- |
| Entry | [Mockup](https://github.com/joe07leovin/Kyubi/blob/8e504b9ec511fe8d2725dc73cd2a3fe16f153760/docs/designs/add-a-site/add-a-site.mockup-0-entry-1366x768-light.png) | [Cypress](https://github.com/joe07leovin/Kyubi/blob/8e504b9ec511fe8d2725dc73cd2a3fe16f153760/docs/designs/add-a-site/add-a-site.built-entry-1366x768-light.png) | Both choices are visible. Invite a plant follows the existing certificate flow. The page omits the prominent Add a site heading. |
| Name | [Mockup](https://github.com/joe07leovin/Kyubi/blob/8e504b9ec511fe8d2725dc73cd2a3fe16f153760/docs/designs/add-a-site/add-a-site.mockup-1-name-1366x768-light.png) | [Cypress](https://github.com/joe07leovin/Kyubi/blob/8e504b9ec511fe8d2725dc73cd2a3fe16f153760/docs/designs/add-a-site/add-a-site.built-name-1366x768-light.png) | The site field, all six template cards and the chosen water template are visible. Optional services and Close occupy more space than in the mockup. |
| How it is organised | [Mockup](https://github.com/joe07leovin/Kyubi/blob/8e504b9ec511fe8d2725dc73cd2a3fe16f153760/docs/designs/add-a-site/add-a-site.mockup-2-organised-1366x768-light.png) | [Cypress](https://github.com/joe07leovin/Kyubi/blob/8e504b9ec511fe8d2725dc73cd2a3fe16f153760/docs/designs/add-a-site/add-a-site.built-organised-1366x768-light.png) | Standard codes lead the three cards. The plain-language choices and level sequence from the mockup are missing from the first viewport. |
| Sources | [Mockup](https://github.com/joe07leovin/Kyubi/blob/8e504b9ec511fe8d2725dc73cd2a3fe16f153760/docs/designs/add-a-site/add-a-site.mockup-3-sources-1366x768-light.png) | [Cypress](https://github.com/joe07leovin/Kyubi/blob/8e504b9ec511fe8d2725dc73cd2a3fe16f153760/docs/designs/add-a-site/add-a-site.built-sources-1366x768-light.png) | The fixture shows three offers and a tested source. No package is selected in the capture, so it does not demonstrate the selection tray. |
| Tag names | [Mockup](https://github.com/joe07leovin/Kyubi/blob/8e504b9ec511fe8d2725dc73cd2a3fe16f153760/docs/designs/add-a-site/add-a-site.mockup-4-tags-1366x768-light.png) | [Cypress](https://github.com/joe07leovin/Kyubi/blob/8e504b9ec511fe8d2725dc73cd2a3fe16f153760/docs/designs/add-a-site/add-a-site.built-tags-1366x768-light.png) | The step opens on the detailed placement table. The mockup starts with a segmented example, fit counts and a confirmation. |
| Outputs | [Mockup](https://github.com/joe07leovin/Kyubi/blob/8e504b9ec511fe8d2725dc73cd2a3fe16f153760/docs/designs/add-a-site/add-a-site.mockup-5-outputs-1366x768-light.png) | [Cypress](https://github.com/joe07leovin/Kyubi/blob/8e504b9ec511fe8d2725dc73cd2a3fe16f153760/docs/designs/add-a-site/add-a-site.built-outputs-1366x768-light.png) | The tested output and catalogue are visible. The second group extends below the viewport, and the capture does not demonstrate a selected pair. |
| Sign | [Mockup](https://github.com/joe07leovin/Kyubi/blob/8e504b9ec511fe8d2725dc73cd2a3fe16f153760/docs/designs/add-a-site/add-a-site.mockup-6-sign-1366x768-light.png) | [Cypress](https://github.com/joe07leovin/Kyubi/blob/8e504b9ec511fe8d2725dc73cd2a3fe16f153760/docs/designs/add-a-site/add-a-site.built-sign-1366x768-light.png) | The review groups and Edit actions are visible. The template and start details push the signing action below the captured viewport. |
| Ask | [Mockup](https://github.com/joe07leovin/Kyubi/blob/8e504b9ec511fe8d2725dc73cd2a3fe16f153760/docs/designs/add-a-site/add-a-site.mockup-7-ask-1366x768-light.png) | [Cypress](https://github.com/joe07leovin/Kyubi/blob/8e504b9ec511fe8d2725dc73cd2a3fe16f153760/docs/designs/add-a-site/add-a-site.built-ask-1366x768-light.png) | The panel opens on the right and previews a name before confirmation. The example does not demonstrate filling several steps from one paragraph. |

## HOLD row #22 — refile on repaired main
Standalone 8e504b9e passed all 82 browser cases. The 79-crate run exited 1 in the gateway lease walk, MQTT negative-command check and typed webhook delivery. The current main is already in this branch. The merge and refile await the upstream repair; overall row #22 stays open.

## START row #22 refile on repaired main ba37858b
Integrating the upstream gateway fixture repair into the reviewed UX head. The mini retry must exercise the lease walk and recheck MQTT and webhook delivery.

## REFILE row #22 main-work/add-a-site 2aa4cd64 — queued on repaired main
Merged ba37858b without conflicts, confirmed the previously checked web and UX Rust files are identical, and verified the merge diff. Pushed the exact revision to origin and the mini under the existing UX queue entry. Await the lease_walk result and the MQTT and webhook checks before clearing the merge hold.

## START row #22 — persist Ask review steps with the saved draft
2aa4cd64 passed the standalone mini run across 79 crates. Moving the review marks into the engine draft and extending the walkthrough to cover a fresh session and independent step confirmation.

## PROGRESS row #22 durable Ask review — local 1dc5d231
The engine now saves each review mark in the same draft change as the accepted Ask value. Checking a step removes only its mark. Added an engine restart check and a multi-step Cypress scenario that signs in with cleared browser storage and checks one step. Typecheck, changed-file lint, formatting and 38 focused web tests passed. Rust gates are running. The mini still has the previous green revision until local checks pass; the updated comparison needs its new Cypress captures.

## REFILE row #22 durable Ask review — 0d67530c queued on the mini
Merged main a0108a98 and pushed the same revision to origin and the mini. All 38 focused web tests, typecheck, lint, Rust formatting, clippy, 60 architecture tests and the affected Rust crate tests passed, including 156 screen-role tests and the engine restart check. Await the fresh-session Cypress verdict and the two updated Ask images for the comparison.
