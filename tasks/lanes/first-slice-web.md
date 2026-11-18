# Slice 1, part B: the web app
Status: REDO (Review 3, 2026-11-18)

Branch: main-work/first-slice-web, from origin/main-work/first-slice (merge it whenever it
moves: Part A pushes the slice's contract and the fake engine first). Never push to main.
Prompt: `Read rules.md, tasks/lanes/first-slice.md and tasks/lanes/first-slice-web.md on branch main-work/first-slice-web, then build part B.`

## Brief
Rescoped by the owner and reviewer 2026-11-18. Part A (merged to main 2026-11-18) already built
web/: React 19 + TypeScript strict, Vite, the typed client checked against the contract, the
composite parts, Home, Sources and Model, 36 Vitest tests, an accessibility check, a
no-outside-requests check, a first Cypress spec. Part B is now the design pass and the finish,
not a rebuild. Branch: main-work/first-slice-web (already at main).

Read first: .claude/skills/kyubi-ui-design/SKILL.md (binds; it names the four other web skills
in .claude/skills/ and which one wins), tasks/lanes/first-slice.md, web/README.md.

Decided (do not reopen without a reason in Result):
- Stack stays: React 19, Vite, TypeScript strict, no UI kit (no shadcn, Tailwind, MUI), own
  composite parts, CSS variables in web/src/styles/tokens.css, own small icon set, no chart
  library in this slice. Any new package: licence and advisory checks, reason in Result.
- Static files served by the front door; no Next.js, no Node at run time, no outside requests.
- Data: the existing polling with intervals and page sizes from the engine's screen settings;
  no client cache library unless a measured problem needs one.

Do, in order:
1. Design audit of the three screens and the parts against the Kyubi skill's checklist, the
   AI-slop list and the four skills (Vercel React best practices and composition patterns,
   ui-ux-pro-max UX and accessibility rules, bencium's reasoning). Write the findings in
   Result as a table: screen or part, finding, rule, what you changed or why you kept it.
   Question v26 where it is weak; the design is the idea, not the spec.
2. Tokens to NOMOS restraint: keep the warm neutral ground, ink and one action colour; colour
   only for meaning (fault, stale/uncertain, confirmed, selection); tabular figures for every
   number; one type scale. Show every token you changed, old and new, in Result.
3. Fill the gaps the slice still owes, each with a test: every part in empty, loading, error,
   stale and full states; 2,000 unsure tags paged and responsive (measured, not assumed);
   values never shown as live when stale (age visible); units on every number; keyboard
   only through all six goal steps.
4. Performance and structure pass with the Vercel rules that apply to a Vite single-page app
   (no waterfalls, no inline components, derived state in render, stable callbacks) and the
   composition rules (no boolean-prop piles; explicit variants).
5. Screenshots of the three screens on the simulator (fake engine or MELSEC) in Result. The
   owner and the reviewer judge the screens on the live plant on the laptop; plant
   screenshots never go in the repo.
What breaks (tests): as above, plus a stale confirm shows the reason and reloads; the engine
unreachable drops every value.
Check: npm ci; lint; type check; Vitest; npm audit; licence check; build; `python3
tools/checks.py web`; the audit table, token table and screenshots in Result.

## Result before Review 1 (historical)
One commit on claude/zealous-pasteur-o5ne9g (from main-work/first-slice-web). Web code only, plus
the tutorial, the Cypress spec's changed words and the screenshots; no engine change.

### 1. Design audit
Checklist answers first. One job per screen, in five words: Home "is the site reading, what
needs me"; Sources "is every connection reading now"; Model "name the tags Kyubi doubts".
Remove-test, colour-test, number-test, slop-test and words-test: see the rows below; after the
pass none fails on the fake engine. Debate: the rows marked *v26* question the owner's design.

| Screen or part | Finding | Rule | Changed, or kept and why |
| --- | --- | --- | --- |
| Shell | **Log out** sat as a button at the end of every screen's content | Kyubi remove-test; one job per screen | Moved to the foot of the rail, under a rule, with its word only |
| Rail *v26* | Approvals, Rules, Outputs, Settings look as live as the three working screens | Kyubi colour/read at a glance | Kept (the brief decides they are shown) but drawn in `--ink-3`; they still open "Not in this version" |
| Rail | Every rail entry is icon plus word | AI slop: icons without a label | Kept: every icon has its word; no other icons are used anywhere |
| All screens | After choosing a screen the focus stayed in the rail; screen readers were not told the screen changed | ui-ux-pro-max accessibility (keyboard nav); bencium focus states | New `ScreenHeader` part: the title takes the focus on open (tabIndex -1, no ring) |
| All screens | Every panel repeated the full "Kyubi may have stopped..." text under the top banner when Kyubi was gone (three copies) | Kyubi remove-test | Banner keeps the full text and the last answer time; panels say "No answer from Kyubi, so nothing is shown here." |
| All screens | Polling by `setInterval`: a slow Kyubi got a new call every refresh while the old ones were still open; a call that never returned left the last values on screen as live forever | Kyubi data rules (old values never live); Vercel `client-*`; rule 14 (slow the source down) | One call per view at a time, the next one refresh after the answer; a call unanswered after the engine's stale time is cancelled and counts as no answer (values dropped, banner up) |
| All screens | The "is Kyubi answering" state lived in App state, so every answer re-rendered the whole page | Vercel `rerender-defer-reads`, `rerender-split-combined-hooks` | Small store (`app/reach.ts`) read by the banner alone through `useSyncExternalStore` |
| Home *v26* | "1 of 2 reading" in red, but not which source or why: the operator had to open Sources | Kyubi read at a glance | Lists each source that is not reading with its state and cause, under the count |
| Home | "Needs you" used the action blue ring (`pending`) for tags Kyubi is unsure of | Kyubi colour: amber only for stale or uncertain | Amber triangle (warn) |
| Home *v26* | Big screen titles (37 px) | AI slop: big headings | Title step is now 28 px, in one scale with the rest |
| Sources | Page title "Sources" and first panel "Sources" said the same thing twice | Kyubi remove-test | Panel is "Connections" |
| Sources | Every time was a full date and time, the same on every row, with no age | Kyubi number-test (time and age); data rules | `Age` part: clock only when it is today, date otherwise, then "4 s ago"; `Freshness` adds an amber **Old** once past the engine's stale time and the row is washed amber |
| Sources | A gap was an amber badge inside a red row | Kyubi colour: red is loss | A gap is a loss: red badge "No data (cause)", with "Last value" and its age in the Time column |
| Sources | Values had no unit when none is mapped, so `20` looked complete | Kyubi number-test: units always shown | `Quantity` part: value, then its unit or "no unit" |
| Sources | Source names and tags broke across two lines; counts were left-aligned | Kyubi tabular figures; one grid | Names and tags do not wrap; counts align right; tabular figures on the whole page |
| Sources | **Show more** replaced the page and lost the first one, so the label lied | ui-ux-pro-max forms & feedback | Shared `Pager`: "1–100 of 20,000", **Previous page**, **Next page**; one page in the screen at a time |
| Sources | Ages from two clocks (engine's `at_ms` for sources, the page's for readings) disagreed on the fake engine (0 s against 369 d) | Rust code rule: one clock | All ages measured from the moment the page got the answer, by the page's one injected clock |
| Model *v26* | Three jobs stacked in one column: unsure tags, plant tree, unknown words; the tree is far below the list it changes | Kyubi one job per screen | The job (unsure tags) on the left; where the result lands (plant) and the words on the right; stacks to one column on narrow screens with no breakpoint number (`auto-fit` grid) |
| Model | Only the first 100 of the unsure tags were reachable; "100 of 2,000" with no way on | Brief: 2,000 tags paged | `Pager` by the engine cursor; the list starts again at page one after any change |
| Model | A tag the check refuses showed a pale disabled **Confirm** as its strongest element | bencium forgiveness; Vercel composition `patterns-explicit-variants` | Two explicit action parts: `ConfirmActions` (Confirm, look-alikes, Correct) and `CorrectActions` (Correct only, as the main button) |
| Model | **Correct** opened the form but left the focus on the vanished button | Accessibility: keyboard | The first field takes the focus |
| Model | After a confirm the focus fell to the page body | Accessibility | Focus goes to the outcome ("Recorded in the mapping history." or the refusal) |
| Model | The plant top level was asked twice (once for the summary, once for the tree) and the tree waited for the first answer | Vercel `async-*` waterfalls | One call; the top-level nodes come from the same answer; children are asked only when opened |
| Model | "Confirm the tags below" when the tags are not below; "Before it can be confirmed" in a long label column | Kyubi words-test | "Confirm tags in the list"; label "Missing" in amber |
| Model | The problems text names columns as `` `equipment` `` (engine words) | Kyubi words-test | Kept: it is the engine's check text, the same the workbook import prints; changing it is an engine task, noted for the reviewer |
| Confirm dialog | Rendered inline in the panel; the keyboard could Tab out into the page behind; Escape listened on the whole document | Accessibility (modal); Vercel `client-event-listeners` | Fixed scrim, `aria-modal`, Tab and Shift+Tab wrap inside it, Escape on the dialog, focus back to the opener when it closes |
| Table | `isFault` boolean | Vercel composition `architecture-avoid-boolean-props` | `rowTone(row)` returns the meaning (fault, warn, none) |
| Tree node | Children come from a render prop (`open`) | Vercel `patterns-children-over-render-props` | Kept: the children are fetched only when opened, so the parent hands over a function, not elements |
| Status badge | Five tones incl. `pending` | Kyubi colour: meanings only | Four: ok (circle), warn (triangle), fault (square), none (outline); each shape differs so it reads without colour |
| Skip link | Considered | ui-ux-pro-max keyboard | Not added: hash routing makes `#view` a route; focus on the screen title on every screen change does the job |
| Fonts *v26* | Jost and Atkinson Hyperlegible Mono are named but not shipped | No outside requests | Kept as names with local fallbacks (as part A); shipping the font files is an owner decision (licences: both OFL-1.1) |

### 2. Tokens (web/src/styles/tokens.css)
The light palette keeps v26's values; changes are removals, the type scale, density and a
neutral dark mode. v26's `--tertiary` and seven `--cat-*` colours were never imported and stay out.

| Token | Old | New | Why |
| --- | --- | --- | --- |
| `--pending`, `--pending-wash` | `var(--action)`, `#edeff5` | removed | Uncertain is amber (`--warn`), not the action colour |
| `--secondary`, `--secondary-wash` | `#2a6b5f`, `#e3efea` (dark `#7fcab8`, `#123029`) | `--ok`, `--ok-wash`: same light values; dark wash `#17302a` | Named by its one meaning, confirmed healthy |
| `--lane` | `#f8f8f6` / `#152940` | removed | Unused |
| `--radius-3`, `--dur-1` | `12px`, `120ms` | removed | Unused; no animation |
| `--text-body`, `--text-small`, `--text-caption`, `--text-h3`, `--text-h1`, `--line-h1` | 15/24, 13, 12, 23/24, 37/48 | `--text-1` 13/20, `--text-2` 15/24, `--text-3` 19/28, `--text-4` 28/36 | One scale; captions 12 and 13 were two steps for one job |
| `--weight-strong`, `--figures` | — | `500`, `tabular-nums` | Two weights; tabular figures for every number |
| `--row` | `48px` | `40px` | Control-room density; rows still meet the 40 px control height |
| `--rail-item` | `72px` | `64px` | Seven entries plus Log out fit a 600 px tall window |
| `--scrim`, `--icon-stroke`, `--rule`, `--focus`, `--disabled`, `--column-min` | literals in CSS (`1.5`, `1px`, `2px`, `0.5`) or none | tokens | No literal values in parts |
| `--dialog-width`, `--login-width`, gaps, radii 1-2, `--control`, `--icon`, `--mark`, `--nav-rail`, `--app-*` | | unchanged | |
| Dark `--ground`, `--panel`, `--field` | `#0c1828`, `#12233a`, `#182c47` (navy) | `#161614`, `#1f1f1c`, `#262623` | Navy is a mood colour; the dark mode is the same warm neutral as the light one |
| Dark `--edge`, `--ink`, `--ink-2`, `--ink-3` | `#6e7f98`, `#f3f1ea`, `#c3c6cc`, `#9aa3b0` | `#7a7a74`, `#f1f0ea`, `#c4c3bc`, `#9d9c95` | Blue-grey to neutral grey |
| Dark `--on-action`, `--selected`, `--fault-wash` | `#0c1828`, `#1f3556`, `#3a1e1e` | `#161614`, `#2a2f3a`, `#3a1f1b` | Follow the neutral ground |

### 3. Gaps closed, each with a test
| Gap | What happens | Test |
| --- | --- | --- |
| Every data panel (Home sources, Home needs you, Connections, Latest readings, unsure tags, plant, unknown words) in loading, empty, refused, no answer, full | Words for each, no value without an answer, accessible when full | `src/app/states.test.tsx` (37 cases) |
| Old (stale) state | Connections and readings: age shown, **Old** and an amber row past the stale time. The plant, unsure tags and words carry no time; their stale case is a stale view, refused below | `states.test.tsx` "old", `SourcesScreen.test.tsx` "never shows an old reading as live" |
| Each part in its states | Age, Freshness, Quantity (unit, no unit, no value), Pager (first, last, single page), Table tones, StatusBadge shapes, Nav, ConfirmDialog (busy, trap, focus back), TreeNode by keyboard, ScreenHeader focus | `src/components/components.test.tsx` |
| 2,000 unsure tags, paged and responsive, measured | Page of 100 (the engine setting), all 20 pages walked by cursor, 100 tags in the page at a time. jsdom: first page 186 ms, mean 128 ms, slowest 270 ms. Chromium (built app, Playwright): 19 turns, mean 32 ms, slowest 47 ms | `src/features/model/load.test.tsx` (fails over 1 s); the Chromium figures are from a session script, not in the repo |
| Units on every number | Value plus unit or "no unit"; counts named by their column or words | `components.test.tsx` Quantity, `SourcesScreen.test.tsx` |
| Keyboard only through the six goal steps | Log in, Sources, Model, open the plant, Confirm with its question, Correct (cursor in the field, Enter, Enter), Sources shows the meaning: Tab, Shift+Tab, Enter, Space and typing only | `src/app/keyboard.test.tsx` |
| A stale confirm shows the reason and reloads | "Someone changed the mapping since you opened this. The list has been loaded again..."; the list is asked again; the next confirm goes on the new view | `ModelScreen.test.tsx` "on a stale view shows the reason and loads the list again" |
| Engine unreachable drops every value | Stopped: banner and values gone. Hanging past the stale time: the same; it comes back when Kyubi answers | `App.test.tsx` "says Kyubi is not answering...", "treats a Kyubi that stops answering mid-call..." |

### 4. Performance and structure (Vercel rules that apply to a Vite single-page app)
- No waterfalls: the plant is asked once; Home's two views go out together.
- No inline components: the test's tree `Node` is a named component; screens have none.
- Derived state in render: ages and tones are computed in render from the answer time, never
  with a clock read in render (the Rules-of-React purity lint enforces it).
- Stable callbacks: paging callbacks are `useCallback`; the poll reads its loader through a ref.
- One call per view at a time: before, a slow Kyubi got overlapping calls (test "never has two calls ... open at once").
- Composition: `rowTone` replaces `isFault`; tag actions are two explicit variants; Nav takes the
  logout as children; no boolean-prop piles remain (ConfirmDialog's `busy` is its one state).
- Not applied: `server-*`, `next/dynamic`, Suspense streaming (no server); a client cache library
  (no measured need, per the brief); `content-visibility` (one page of 100 is under 50 ms).

### 5. Screenshots (Rust fake engine, `cargo run -p kyubi-front-door --example front_door`)
`first-slice-web/fake-engine-home.png`, `first-slice-web/fake-engine-sources.png`,
`first-slice-web/fake-engine-model.png` (light, 1280 wide, full page) and
`first-slice-web/fake-engine-sources-dark.png` (dark). The fake engine's timestamps are fixed in
November 2025, so its readings show as 369 days old and **Old**: that is the page being honest
about the fake, not a fault. Not taken on the MELSEC simulator (the binary build did not fit this
session's disk allowance); the plant-data look is for the owner and reviewer on the laptop.

### Load and security (rule 14)
No new path into Kyubi: the page reads the same views and sends the same mapping changes. What
changed on the existing path: under a slow Kyubi the page slows down (one call per view, next
one a refresh after the answer) instead of piling calls up; a call that hangs is cancelled at the
stale time and stated once in the banner; names, causes and values that look like markup, SQL or
a command are shown as text and never run (`SourcesScreen.test.tsx` hostile names). Correction
values still go as JSON parameters.

### Dependencies (rule 15)
None added or changed.

### Checks run
`python3 tools/checks.py web`: npm ci, type check, lint, build, Vitest (10 files, 92 pass, 5
skipped: the "old" case for panels with no time), built-file check, licences, npm audit:
`CHECKED`. Not run: Cypress (its browser download is blocked here; the spec's changed words are
updated), Windows, Rust (no Rust change).

## Review 1 (laptop, 2026-11-18, owner and reviewer): REDO
Prompt: `Read rules.md, .claude/skills/kyubi-ui-design/SKILL.md and tasks/lanes/first-slice-web.md on branch main-work/first-slice-web, merge main first, then fix Review 1.`
Compared side by side with docs/designs/kyubi-ui-v26.html (open it in a browser: #home,
#sources, #model). Kept: the menu, tokens, colours and status meanings, the client, the door,
the parts and the tests. The screens drifted from v26's layout. New rule for every screen
(owner): build v26's layout for the screen; put real data where Kyubi has it; where a region
needs a feature Kyubi does not have yet (other sites, approvals, Ask, impact across sites),
keep the region in place with a plain "not available in this version" state, never a
different layout. Later features fill regions; they never force a redesign.
1. Model: v26's layout. Left: the plant tree (site -> area -> machine, with measure counts),
   from confirmed mapping. Right: the selected machine: its measures (measure, kind, unit,
   bound tag, from which source, now with age), then Relations and Context panels (empty
   state where the engine has no data). Tabs as v26 (Plant, Ontology, From drawings): Plant
   built; the other two in place, "not available in this version". The unsure-tags queue
   moves to its own tab "Needs naming" (count in the tab) and groups look-alikes into one
   card ("11 tags look like temperature on press-1: confirm all / review one by one"), not
   one card per tag. Unknown words stay, in that tab.
2. Sources: v26's layout. The data-flow picture (sources -> Kyubi edge with its counts ->
   outputs, a stopped source drawn red), from the engine's sources and destinations; the
   sources table as v26 (source, profile, last value with age, state); the per-tag readings
   go behind each source's row (expand), not as one long list on the page. Tabs as v26
   (Systems built; Schema, Documents, Missing in place). When every value is old, one banner
   says so; rows are not all painted amber.
3. Home: v26's layout for one site: the fault banner at the top (what stopped, since when,
   what it reaches as far as this site knows, one action button where an action exists),
   "This site" with sources and outputs counts, "Needs you" (names to confirm; signatures
   region in place, "not available in this version"). The all-sites map region in place with
   that state until Nexo is in.
4. Ask panel and the "Viewing as" switch: regions in place, closed, "not available in this
   version"; no fake answers.
5. The failing check: load.test.tsx "2,000 unsure tags ... every page turn under one second"
   fails on the laptop (about 5 s, Node 22.20, `python tools/checks.py web`). Grouping
   look-alikes (1) and paging must bring it under the bound; measure it, do not raise it.
Screenshots of all three screens beside v26's in Result. Every other rule of this brief and
the Kyubi design skill stands.


## Result: Review 1
Merged origin/main first on main-work/first-slice-web (merge a77ee6e); main was not changed. A documentation-only CLR lane brief advanced origin/main during
testing and was also merged before the fix commit; no tested code changed in that merge.
This pass restores the requested screen regions. It is not a claim that every v26 feature
or every desired model binding exists. No dependencies, palette, WAL format, mapping write
semantics, gateways or adapter settings changed. The one read-only contract addition is
`UnsureTag.cohort`: the existing engine group representative, so the browser does not copy
its matcher. The real engine and fake engine emit it; the Rust-written contract verifies it.

### Design audit and decisions
| Screen / part | Review finding | Rule | Built / retained |
| --- | --- | --- | --- |
| Model | Naming displaced the plant | Review 1.1; Kyubi layout rule | Plant first: confirmed tree left, selection and measures region right, Relations / Context underneath. Ontology and From drawings remain in place with an unavailable state. |
| Needs naming | One large card per tag | Review 1.1 / 5; reuse before writing | Its own counted tab, one card per engine cohort on the current bounded page; example guess, engine-counted confirmation, individual review and correction. Unknown words remain here. No browser pattern rules. |
| Plant counts and measures | Current tree nodes expose labels, levels, class and child counts, but no structured measure bindings | Real data only; no schema-name checks | Counts explicitly say children, never fabricated measure counts. Confirmed detail labels stay opaque. Kind/unit/bound-tag/source/now columns remain, with unavailable values and an explanation. Binding those columns and exposing measure counts still requires the engine view to supply them; this pass does not claim them implemented. |
| Sources | Long detached readings list; no flow | Review 1.2 | Sources → Kyubi edge → observed outputs from sources/status; real sealed-reading/gap counts and output backlog/ack ages. Expand a source row for its readings. Systems / Schema / Documents / Missing regions remain. |
| Sources metadata | Screen views do not include profiles or a source-filtered reading cursor | Honest states; no vendor heuristics | Profile explicitly unavailable. Source membership uses the existing engine point display format, only for an unambiguous known source prefix. Paging stays bounded across all readings, with that scope and empty-page continuation explained. No full-catalogue download. |
| Stale values | Every old row painted amber | Review 1.2; semantic colour | When all readings on the displayed source page are old, one notice; neutral rows retain each age and Old label. Gaps remain red. Old status gets its own notice. |
| Home | No map / impact / signature regions | Review 1.3 | Fault first, source/cause/down-since/local scope, then map/site left and Needs you/signatures/impact right. Source/output counts come from the engine; no invented cross-site effects. |
| Shared controls | Ask and Viewing as absent | Review 1.4 | Closed native disclosures in their regions; unavailable explanation when opened, no fake role switching or answers. |
| Layout fidelity | v26 sample facts could be mistaken for engine data | Kyubi debate / number test | Keep region positions, not prototype data or commands. Layout screenshots below compare the same local Windows font fallbacks. No layout redesign proposed. |

### Tokens
Palette, type scale, weights, existing spacing and status meanings are unchanged.
| Token | Old | New | Purpose |
| --- | --- | --- | --- |
| `--plant-width` | absent | `300px` | Tree column basis, wraps with the detail region |
| `--detail-grow` | absent | `2` | Detail / home-map region growth |
| `--map-height` | absent | `260px` | Preserve the map region while Nexo is unavailable |
| `--flow-min` | absent | `220px` | Flow and subordinate panel wrap basis |
| `--flow-arrow` | absent | CSS `\2192` | Neutral direction cue |
All layout values live in tokens.css; no inline component styling or new colour literals.

### Evidence and checks
- `python tools/build_setup.py -- python tools/checks.py web`: **CHECKED** (npm ci,
  type check, lint, build, Vitest **96 passed**, built-file outside-request checks,
  licences, npm audit). Five pre-existing stale cases skip only because their metadata
  panels have no timestamp; stale-view refusal and timestamped stale cases run.
- Native pinned-toolchain `cargo fmt --check`, Clippy `-D warnings` on the three affected
  crates/all targets, engine API tests (3 conformance + contract + compile-fail doctest),
  front-door tests **21 passed**, and real-engine `front_door::tests` **9 passed**.
  Docker tests disabled; no ignored or full-workspace gate. A filename-based filter initially
  selected zero tests; the corrected module filter above actually ran all nine.
- Regression proofs: engine cohort identity/counts match the existing review group;
  stale review reloads; confirm/correct retain the audited import path (real-engine byte
  comparison); hostile calls are refused and audited; hostile names render only as text;
  a stopped/hanging engine drops readings; bounded pages and the one-call-at-a-time poll
  tests run. No new ingress, egress or device-command path; collector capacity is unchanged.
- 2,000-tag test: all 20 pages walked; one cohort card per page; first **198 ms**, mean
  **36 ms**, slowest **198 ms** in the focused jsdom run. The one-second bound is unchanged.
  Built-app Cypress: **19 turns**, mean **101 ms**, slowest **127 ms** in the final capture run.
- Cypress `review-layout.cy.ts` against the disposable Rust fake engine: **7 passed**,
  including Home/Sources/Model, grouped naming, source expansion, no document-width overflow,
  and the locally served v26 references. Main-region element captures avoid Cypress's
  viewport clipping / repeated sticky-rail stitching. No plant data used or captured.
- Test fixes: initial layout assertions assumed the removed always-visible lists; corrected
  to exercise tabs/expansion. The read-once assertion used an unrelated 20 ms periodic poll;
  now it observes the explicit load. The full six-goal keyboard journey took 6.3 s, so its
  fixture timeout is 10 s; the separate one-second page performance bound was not raised.
  Lint caught a deprecated Cypress.env call, replaced with the existing Node-task mechanism.
- Warnings retained from the current toolchain: Node 22.20 emits jsdom/serializer patch-version
  engine warnings, and Cypress emits its existing allowCypressEnv notice. No packages changed;
  dependency checks passed. This is not a newer-Node, real-PLC or live-plant visual qualification.
- Tutorial updated: docs/tutorials/first-slice.md. Global installed executables were not replaced.

### Screenshots beside v26 (simulator / reference only)
| Screen | Built main region | v26 reference main region |
| --- | --- | --- |
| Home | ![Home](first-slice-web/review1/home.png) | ![v26 Home](first-slice-web/review1/v26-home.png) |
| Sources | ![Sources](first-slice-web/review1/sources.png) | ![v26 Sources](first-slice-web/review1/v26-sources.png) |
| Model | ![Model](first-slice-web/review1/model.png) | ![v26 Model](first-slice-web/review1/v26-model.png) |
Additional evidence: [Needs naming](first-slice-web/review1/naming.png),
[expanded source readings](first-slice-web/review1/readings.png).

## Review 2 (laptop, 2026-11-18, owner and reviewer): REDO, checklist per screen
Prompt: `Read rules.md, .claude/skills/kyubi-ui-design/SKILL.md and tasks/lanes/first-slice-web.md on branch main-work/first-slice-web, merge main first, then fix Review 2.`
Web checks pass (96 tests; the 2,000-tag page is fixed). The screens still miss v26. This
review is a checklist: every element of v26's screen, where it sits, and what fills it. Mark
each line in Result as done (with a screenshot crop) or name why not. Pass or fail is per
line, against v26 rendered beside it (open docs/designs/kyubi-ui-v26.html#sources etc.).
Data key: [API] the front door already returns it. [ADD] Kyubi holds it but the front door
does not return it yet: add the field to the engine API view and the real engine (Rust,
crates/kyubi-engine-api and crates/kyubi-bin front_door), with tests, never secrets
(addresses yes, credentials never). [LATER] the feature does not exist: keep the region with
"not available in this version". "Not available" on an [API] or [ADD] line is a fail.

Banner rule (owner): at most one banner, the most severe; only for a fault (source stopped,
output failing, data at risk: what, since when, what it reaches as far as this site knows,
one action) or the whole view not live (Kyubi not answering, every value stale). No banner
when nothing is wrong. One old value shows its age in its row, never a banner.

Sources (v26 #sources), top to bottom:
1. Title "<site> sources"; breadcrumb "All sites > <site>, <area or purpose>" [API site from
   settings; "All sites" link LATER]; site tabs in place, one tab for this site [LATER others].
2. Summary line: "N sources, M stopped." + the writes sentence [API].
3. Buttons "Install an adapter", "Add a source" in place; they open the existing command's
   help text until the screen flow exists [LATER flow].
4. Tabs Systems / Schema / Documents / Missing with count; Missing = points with no value or
   no name [API readings total, not_tracked, unsure total].
5. Data flow: left a box per source: name, "<N> tags, read with <adapter/protocol>", a
   warning line where one exists; a stopped source red with a dashed line and an x [ADD
   adapter id and version, tag count per source]. Centre "Kyubi edge" box: runtimes
   connected, tags named, assets, stored locally (used of capacity), uplink [ADD: runtime
   count, confirmed-name count, plant node count, log bytes and its budget; uplink LATER].
   Right a box per output: name, "Sends with <format>, <where>", "In testing" when not active
   [ADD destinations configured with format and state]. Drawn connecting lines.
6. "New device found" strip under the flow when discovery has a candidate [ADD if the
   discovery result is stored; else LATER, region kept].
7. Sources table: icon, name, protocol + address under it [ADD address, no credentials];
   Profile = adapter and version, "Reviewed." [ADD]; "Replace" in place [LATER]; Last value
   with age [API]; State [API]. Expanding a row shows its points' readings [API].
8. Found-not-read rows and "Add a source with Ask" row [LATER, rows kept as one region].
9. Footer: the network range Kyubi listens on [ADD if configured, else omit the line].
10. Remove "Business fields" and "Reading adapters" sections: not in v26's Sources.
11. Ask: the right-hand side panel as v26, open by default on wide screens, with "Ask is not
    set up here" [LATER answers]; not a small link at the bottom. "Viewing as" in the top
    bar as v26 [LATER roles]. Top bar: "Home" link and the theme switch as v26.

Home (v26 #home): fault banner per the rule; "All sites" title becomes "<site>" with the
summary line (sources, faults, warnings, signatures waiting [LATER]); "How the sites connect"
region with this site and its shared systems = its outputs [ADD from 5], other sites LATER;
the selected-site panel on the right: Affected now / Needs / Also reaches from this site's
sources and outputs [ADD], cross-site LATER; Sites table with one row for this site [API+ADD
counts]; "Waiting for your signature" region [LATER] with names to confirm counted [API].

Model (v26 #model): keep the current layout (it now follows v26). Machine detail: fill
Measure, Kind, Unit, Bound tag, From (source), Now with age from the confirmed mapping and
latest readings [ADD join of mapping row and reading]; dashes are a fail where the mapping
has the value. Relations: "Part of" from the tree [API]; others LATER. Context LATER.
"Add a drawing" button in place [LATER].

Shared part, Flow map (owner 2026-11-18): Sources' data flow (5) and Home's "How the sites
connect" are the same reusable composite, later used by Nexo's all sites, Outputs and impact
views. One part, fed by data: columns of nodes (name, subtitle, state ok / warning / stopped /
not set up / in testing, optional stats rows), links between nodes with a state (ok, broken
drawn red with an x, late, testing dashed), a selected node raised to the page (Home's
right-hand panel reads the selection). Layout computed from the data (no positions in code;
2 or 50 nodes without change), colours only from state tokens, keyboard selectable, links
described for screen readers. Tests: empty, one node, 50 nodes, a broken link, a stopped
node, selection. Sources and Home both use it; no screen draws its own lines.

Parts and state (owner 2026-11-18): build the three screens only from the parts in
docs/designs/kyubi-ui-components.md (merge main first: it is there), one component each,
reused across screens; list in Result which parts each screen uses and any part added to the
inventory. Move engine data to one TanStack Query cache (refresh and staleness from the
engine's screen settings; confirm and correct update every view; "not answering" still
clears values) and page state (site, tab, selection, Ask open) to the URL, as the inventory's
State section says; licence and advisory checks for the new package.

All screens: the left menu as v26 (Ask and Settings at the bottom); screenshots in Result
uncropped (whole window) beside v26's at the same width; fake engine extended with the [ADD]
fields so the screenshots show them.

## Result after Review 2

Merged main (`6f7997e`) first, then the remote Review 2 brief (`61d4fdc`). Work stays on
`main-work/first-slice-web`; no main push, global installation or PATH change.

The previous screens lacked the engine projections needed to fill v26. This pass adds
read-only package/site/output metadata and structured mapping-to-reading bindings, then uses
the component inventory and one shared query cache to render them. No source protocol,
device write, WAL format or mapping-import behavior changed.

### Per-line review checklist

| Line | Result | Evidence |
| --- | --- | --- |
| Sources 1 | DONE. Explicit site id/name/purpose in workspace `screens.toml`, independent of schema vocabulary. Breadcrumb and one site tab; unnamed configurations say **Site not named**. Other sites remain unavailable. | [Header crop](first-slice-web/review2/sources-header.png), [whole screen](first-slice-web/review2/sources.png); native site-assignment test |
| Sources 2 | DONE. Source/stopped counts and writes sentence. A configured connection is never represented as observed healthy merely because it exists. | [Header](first-slice-web/review2/sources-header.png) |
| Sources 3 | DONE. Both actions show the actual existing command's Clap help; neither executes it. Browser install/setup flows remain LATER. | Header above; native command-help assertions; Cypress opens/closes help |
| Sources 4 | DONE. Systems / Schema / Documents / Missing; missing counts the union of unnamed and unobserved/gapped identities, plus untracked points. Those future tabs retain their regions. | [Whole screen](first-slice-web/review2/sources.png); overview fixture/count tests |
| Sources 5 | DONE. Shared FlowMap has source boxes, package/tag metadata, stopped state and broken red/x links; edge connected-worker/naming/asset/storage figures; configured outputs and inactive testing state. Workers require an epoch and up link. Assets count distinct source-qualified named equipment. Uplink is LATER. | [Flow crop](first-slice-web/review2/sources-flow.png); native overview tests; 50-node/links tests |
| Sources 5 storage | Measured logical WAL segment bytes and filesystem capacity are shown with **B** and explicitly labelled **volume capacity**. Kyubi has no total WAL quota to report; segment size is not misrepresented as one. Storage keeps its own observation timestamp in the API. | Same flow crop; native storage observation test |
| Sources 6 | DONE reserved region. There is no stored network-device discovery candidate service to project; channel browsing is not network discovery. The strip says this plainly. | [Discovery crop](first-slice-web/review2/discovery.png) |
| Sources 7 | DONE. SourceCell icon/name, declared safe address, adapter/version, Reviewed, Replace disclosure, last age and observed state. Expand asks for an identity-filtered page on the server, before applying its cursor. No display-name parsing. | [Table crop](first-slice-web/review2/sources-table.png), [readings](first-slice-web/review2/readings.png); native identity/paging and credential-exclusion tests |
| Sources 8 | DONE reserved region for Found, not read / Add a source with Ask; no fabricated candidate or working Ask action. | Table crop above |
| Sources 9 | DONE conditional omission. No device-discovery listening range is configured. The front-door loopback address is not passed off as such a range. | Table/whole-screen captures |
| Sources 10 | DONE. Removed Business fields and Reading adapters regions. | Whole-screen and table captures |
| Sources 11 | DONE. Docked Ask opens on wide screens and states **Ask is not set up here**. Home, disabled Viewing-as and working theme switch are in TopBar. | [Whole screen](first-slice-web/review2/sources.png); browser close/reload test |
| Home title/summary | DONE. Site name, source/fault/warning counts, signature availability; failures include configured outputs. | [Whole screen](first-slice-web/review2/home.png); site/output-impact regression |
| Home map/selection | DONE. Local site → configured outputs uses the same FlowMap. Site/output selection drives Affected now / Needs / Also reaches. Scope beyond this collector is explicitly unknown. | [Regions crop](first-slice-web/review2/home-regions.png); Cypress selection test |
| Home sites/signatures | DONE. One site row with real counts; signature feature unavailable, actual naming queue count and Model link retained. No invented zero signatures. | Regions crop above |
| Model layout | DONE. Plant and selected machine remain side by side, Relations/Context below; naming, ontology, drawings and Add a drawing remain in their places. | [Whole screen](first-slice-web/review2/model.png), [detail crop](first-slice-web/review2/model-detail.png); browser checks Relations/Context alignment |
| Model measures | DONE. Measure/kind/unit/bound tag/source/latest value and age come from structured confirmed-row/channel joins. Tree rows include measure counts; leaf selection works too. No guessed binding or parsing of detail prose. | Detail crop above; native confirmed-measure/leaf/parent test; browser selection/reload |
| Model relations/context | DONE. Actual immediate **Part of** parent; other relations and document context remain LATER. | Detail crop above |
| Shared FlowMap | DONE. Columns, nodes, links, states and selection are data. One renderer measures boxes and draws their links. Keyboard buttons and screen-reader link descriptions; no screen-owned coordinates. | Both map crops; empty/one/50/broken/stopped/keyboard tests |
| Shared parts/state | DONE. One TanStack Query cache, engine-owned refresh/stale/cancellation numbers, shared requests, all-view mutation invalidation. URL holds site/tab/row/node/Ask/cursors. Theme uses the preferences context; EngineContext only injects ports/settings/clock. Removed the separate reachability store. | Cache/deduplication/outage-generation/URL tests; confirm/correct tests |
| One banner/rail | DONE. One most-severe band for fault, offline or entirely old visible observations. One old reading only has row age. Ask/Settings at rail bottom; shared token-sized outline icons. | Whole-window captures; App banner precedence and outage tests; Cypress icon check |

Address qualification: the projection uses the pinned package's declared Endpoint fields,
device identity or explicit canonical address policy. It never guesses that an arbitrary Text
field is an endpoint and never exports the settings map or credential references. A package
version without such a declaration says **No physical address declared**; declaring those
fields is package data, not a vendor-name branch in this renderer.

### Inventory and design audit

| Area | Finding / rule | Change |
| --- | --- | --- |
| Home | Map and local impact need the same identity and current facts | ListDetail with FlowMap, DetailList and NumberedList; counts include output failures |
| Sources | Metadata was held behind packages/configuration, not the screen API | Extend real/fake views and contract; use SourceCell and the shared FlowMap, not placeholders |
| Model | Binding data must not be inferred from human-readable paths | Reuse model projection and its row identities, join the latest sealed channel reading, page measures |
| Flow layout | A minimum-width node clipped the Home map in a narrower panel | Let the shared grid fit its container; keep links measured from actual boxes |
| Dense data | Regular table padding hid measures behind excessive wrapping | One explicit DataTable compact variant, reused for readings and measures; tokens only |
| Typography/spacing | Browser defaults introduced an extra bold weight and numbered-list spacing | Strong and NumberedList inherit central weight/spacing tokens |
| Banners | Several component notices could compete and colour every old row | One FaultBanner; inline validation remains local, per-reading age remains visible |
| v26 content | Cross-site reach, signatures, uplink and Ask answers do not exist | Keep regions with honest availability, never copy the prototype's facts or authority |

Inventory names → implementations: NavRail → Nav; PageHeader → ScreenHeader;
SegmentedTabs → ViewTabs; DataTable → Table; StatusText → StatusBadge. Newly implemented
inventory parts are TopBar, AskPanel, FaultBanner, ListDetail, SourceCell, DetailList,
NumberedList, FlowMap/NodeBox, StatsCard and DiscoveryStrip. Home uses ListDetail, FlowMap,
Table, DetailList, NumberedList, StatusBadge and Panel. Sources reuses FlowMap, SourceCell,
Table, DiscoveryStrip, ViewTabs, Age/Quantity/Pager and Panel. Model reuses ListDetail,
TreeNode, Table, DetailList, ViewTabs, Age/Quantity, ConfirmDialog and Panel. No new pattern
outside the inventory, no UI kit or animation.

| Token | Before | After / purpose |
| --- | --- | --- |
| `--ask-width` | absent | `300px`, local dock width; the three v26 regions remain |
| `--ask-auto-width` | absent | `var(--ask-width)`; central responsive rule uses zero on narrow windows |
| `--ask-auto-display` | absent | `flex`, `none` at the central narrow-window breakpoint |
| `--flow-gap` | absent | `48px`, link space between columns |
| `--link-dash` | absent | `5 4`, testing/broken link meaning |
| `--sr-size` | absent | `1px`, hidden screen-reader descriptions |

Palette, type scale, weights and existing density tokens are retained. Compact tables and
numbered lists use existing spacing; no inline style or screen-specific colour/position.

### Verification

- `python tools/build_setup.py -- python tools/checks.py web`: **CHECKED**. Lockfile install,
  type check, lint, build, **98 tests passed**, built-file outside-request checks, licences
  and advisory policy. TanStack React Query/core **5.108.0**, MIT; required by the owner for
  shared server state. No new exception. Four parameterized stale cases do not run for
  metadata/region cases; shared App tests cover whole-view staleness and individual old values.
- After the final impact and visual refinements: build/type check and lint pass; the four
  affected component suites pass **23 tests**, including the additional output-impact case.
- Pinned Rust 1.99.1, one target directory, incremental off/jobs 2/Docker tests disabled:
  fmt check and affected-three-crate/all-target Clippy `-D warnings` pass. Explicit rustfmt
  also covers CLI modules reached through `include!`. No full workspace or ignored tests.
- Real front-door module **13 passed**; HTTP/front-door suite **21 passed**; model projection
  **2 passed**, log view **12 passed**; API conformance **3**, Rust/TS contract **1** and
  compile-fail doctest **1** passed. Existing audited confirm/workbook byte-equivalence,
  stale/hostile refusal, size/admission and concurrency protections still pass.
- Load: **20,000-point overview 555 ms**; all **200 reading pages** below the unchanged one
  second bound, **7.69 s** total. Browser walks all **20 pages of 2,000 naming suggestions**;
  the DOM contains one bounded page. These are read-view measurements, not collector capacity
  or a promise of an unlimited catalogue.
- Final built-app Cypress **7 passed**: whole-window comparisons at matching width,
  connected/broken/testing wires, source metadata/expansion, model joins/leaf selection,
  URL reload, Relations/Context alignment and token-sized outline icons. Naming: 19 turns, mean 106 ms, slowest 123 ms.
- Failure/recovery: a hanging or unreachable engine hides values globally; another question's
  recovery cannot revive old cached readings. Generation checks and the shared cache test
  prove this. A single old value never creates a banner; all-old view and faults produce one.
- Hostile input: source filter is an exact identity parameter; unknown/hostile source returns
  no matches. Existing oversized/malformed/auth and audited refusal suites pass. Names render
  as text. Package credentials/references never enter the metadata projection; unsafe inline
  login is omitted and URL options are reduced to the canonical safe host.
- The first full web run timed out with too many concurrent jsdom workers. Bounded workers
  to two; kept the ten-second keyboard gate and one-second page bound unchanged. Initial
  Clippy enum-size/collapsible-if findings were fixed; no blanket lint suppression. A
  reference-only browser check initially closed v26's already-open Ask; fixed its toggle.
- Known tool warnings: pinned Node 22.20 versus jsdom's newer patch recommendation; existing
  Cypress allowCypressEnv notice and existing dated tool-advisory policy. No live-plant,
  Linux, Raspberry Pi or power-loss qualification is claimed in this web review.
- Normal native `cargo build --locked -p kyubi-bin --bin kyubi` passes with production
  features; the built CLI starts and prints `--help`. No global installation or runtime start.
- Tutorial updated, including simulator site assignment and the actual Model/connection
  behavior. User data, WALs, credentials, stress files and local demo script untouched.

### Whole-window comparison and region crops

Disposable Rust fake engine and locally served v26 only. Same **1600 × 1000** application
viewport, rail/top bar/Ask included, no content crop. Simulator clock pinned; timers still
run. Crops above show regions below the initial fold. No plant screenshots or token fields.

| Screen | Built whole window | v26 whole window, Ask open |
| --- | --- | --- |
| Home | ![Home](first-slice-web/review2/home.png) | ![v26 Home](first-slice-web/review2/v26-home.png) |
| Sources | ![Sources](first-slice-web/review2/sources.png) | ![v26 Sources](first-slice-web/review2/v26-sources.png) |
| Model | ![Model](first-slice-web/review2/model.png) | ![v26 Model](first-slice-web/review2/v26-model.png) |

Additional [naming view](first-slice-web/review2/naming.png). Live-plant appearance remains
the owner's/reviewer's laptop check; BUILT is ready for that review, not its acceptance.

## Review 3 (laptop, 2026-11-18, owner and reviewer): REDO, theme, banner, Ask
Prompt: `Read rules.md, .claude/skills/kyubi-ui-design/SKILL.md and tasks/lanes/first-slice-web.md on branch main-work/first-slice-web, merge main first, then fix Review 3.`
Review 2 moved the screens much closer to v26 (web checks pass, 99 tests). The design system
does not yet match v26's (docs/designs/kyubi-ui-v26.html, its :root and dark variables):
1. Tokens exactly as v26, light and dark: the dark theme is v26's navy (ground #0C1828, panel
   #12233A, field #182C47 ...), not the warm grey now in tokens.css; add v26's tertiary and
   tertiary-wash, pending and pending-wash, cat-1 to cat-7 (categorical, for the flow map and
   charts), radius-3 12px, row 48px (now 40px); keep any extra token only with a reason in
   Result. One token table in Result: v26 value, ours, same or why not.
2. Fonts shipped with Kyubi, never fetched: Jost 300/400/500 and Atkinson Hyperlegible Mono
   300/400/500 as local font files under web/ with @font-face (both OFL; licence and notice
   recorded); today the page falls back to Century Gothic. Weights as v26 (300 for large
   titles where v26 uses it).
3. Banner too tall: v26's fault banner is compact: one headline line (what and since when),
   one detail line (what it reaches), links and the one action on the right on the same row,
   "Show N more" collapsed, a close x that hides it until the fault changes (remembered per
   viewer). No stacked heading + three lines + a button row. Measure: the built banner's
   height beside v26's at 1440 wide.
4. Ask panel closed by default (owner): opens from the Ask item in the left menu, closes with
   its x; the choice remembered per viewer (local preference, not the URL). The content never
   reflows under a half-open panel.
5. Numbers and words: human units with tabular figures (1 MB of 1 GB, not 1,048,576 B of
   1,073,741,824 B); v26 wording ("Runtimes connected", not "Source workers connected");
   plurals ("1 fault"); the state word Fault for a stopped source, as v26.
Screenshots uncropped at 1440 wide beside v26's, light and dark.
6. Verbatim misses against v26 (reviewer, element by element; each a line in Result):
   Shell: Approvals menu item carries its count badge. Ask panel as v26: title "Ask" with
   "Beside you on <screen>" under it, "New" and x in the header, intro line, suggested
   questions for the screen as buttons, the input and Send at the bottom (not a textarea at the
   top). "Log out" is not in v26's top bar: move it to Settings > People or the role menu.
   Banner as v26: red mark, "Fault." in red then "<source> stopped at <time>"; second line what
   it reaches; "Show N more: n faults, n warnings"; on the right "See the impact" link and the
   one primary action button; x.
   Home: title and summary as v26 ("N sites. n fault, n warning. n signatures waiting." with
   the parts that exist); the helper "Pick any site or shared system to see what depends on
   it." top right; flow map legend "Broken / Late"; column heading "What they share" (not
   "Shared systems"). Site panel as v26: header name, "<purpose>. <fault> at <time>", state;
   "Affected now" numbered with a sentence each; "Needs" = the systems this site depends on
   (its sources and shared systems, broken ones marked), not the unsure-tag count; "Also
   reaches"; button "Open <site>". Sites table: Site (name + purpose), Sources ("2, 1
   stopped"), Outputs, Signatures; no extra State column. "Waiting for your signature": rows
   with site chip, item, origin, Review; "Open approvals" button in the header.
   Sources: "Install an adapter" and "Add a source" sit under the summary line, left, as v26.
   View tabs are v26's boxed segmented tabs ("Missing, 13"), not underlined tabs (SegmentedTabs
   part, both kinds). Data flow proportions as v26 (sources left, edge box centred and smaller,
   outputs right); edge stats as label/value pairs ("Runtimes 3 connected", "Tags named",
   "Assets", "Stored locally 135 of 700 GB", "Uplink"); a stopped source carries the "Stopped"
   badge top right and "Nothing read since <time>". Table heading "Sources" (not
   "Connections"); no second small caption repeating the heading on any table; a chevron to
   expand each row; "Replace" a link, not a disclosure; found-not-read devices as rows ("+
   Line 4 PLC ... Suggested: <adapter> / Heard: ... / Found, not read") when discovery has
   them, else the row region with its state; the network range footer line.
   Model: subtitle as v26 ("<site> as built: its machines, what they measure, how they connect,
   and what each type means. Change anything by asking; it waits in Approvals."); "Add a
   drawing" a button under it; boxed tabs. Plant list as v26: "<site>, N machines in M
   places", grouped by area headings, machines only with "N measures" right-aligned; measures
   are never tree nodes. Machine detail header with "A <type>, <area>. Type from <schema>." and
   "How it leaves Kyubi"; the type's must-have sentence; units shown as symbols (degC -> °C);
   plurals ("1 measure").
7. Design system (owner 2026-11-18, docs/designs/kyubi-design-system.md; merge main first).
   The reviewer replaced web/src/styles/tokens.css with the design-system tokens (v26 base
   values light and navy dark, role names, two type families, 12-32 scale, 8-point spacing,
   radii 4 / 8 / pill, motion tokens, reduced motion); older names are aliases, so it builds
   and all web tests pass unchanged. Now move the components onto it:
   a. Role names only in components (--bg-*, --text-*, --border-*, --accent-primary,
      --status-*); delete the aliases from tokens.css when nothing uses them.
   b. Ship the fonts: Jost 300/400/500, Atkinson Hyperlegible Next 400/500, Atkinson
      Hyperlegible Mono 400/500 as local files with @font-face and their OFL notices.
   c. Headings in --font-heading with the --type-h* tokens; body and UI --type-body /
      --type-body-sm; captions and labels --type-caption / --type-label (capitals with
      --label-tracking); every figure --figures; numeric table columns right-aligned;
      paragraphs max-width --measure.
   d. Fewer cards: only interactive, compared or separate groups keep a border; screen
      headings, summaries and tables sit on the canvas.
   e. One primary action per screen; the rest ghost or outline; five states on every
      clickable element; press feedback with --press-scale; motion only on transform and
      opacity with the duration and easing tokens.
   f. Checks added to `python tools/checks.py web` (stylelint and eslint rules): raw colour,
      raw pixel outside tokens.css, `transition: all`, animated layout properties, em dash in
      strings, index keys, focus-visible on every interactive selector, an axe contrast test in
      both themes, one primary action per screen.
   Result: the Before / After / Why table of the design system doc filled with the real values
   and screenshots light and dark beside v26.
