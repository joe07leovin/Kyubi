# Kyubi UX/UI peer review — 2026-11-23

## Verdict

The app has a usable visual foundation, but the operator workflows are not ready for acceptance. The most important remaining problems are inaccurate state, changes that can wait forever, and editing/approval flows that do not preserve enough context. Another palette or layout rewrite would not solve them.

This is an audit, not a fix or a release approval. No product code, configuration, credentials, plant data or installed program was changed. No command, signature, login or configuration save was submitted to the live site.

## Evidence and version boundary

| Evidence | What was checked | Limit |
|---|---|---|
| Checkout | `main-work/first-slice-web`, HEAD `f304e81badb83adb3d8424268da036ae99969255`; origin `ssh://git@ssh.github.com:443/joe07leovin/Kyubi.git` | Existing untracked stress files and `tools/local-demo.ps1` preserved. No branch switch or merge. |
| Running site | Anonymous GET of `http://127.0.0.1:9482/` returned HTTP 200 and `kyubi-build=c77b7c4597b4fb9bc7e4f2d48abc4384d58bf319` | Establishes the served build label, not successful sign-in or screen operation. |
| User-supplied live captures | All seven PNGs in `C:\Users\User\Documents\ChatGPT\walk-admin\live-shots\zz-live-shots.cy.ts\`: setup sources, Site overview, In, Out, Tags, Kept and Rules | Saved images; capture time/build was not independently attested. Left in place, never copied into Git. Descriptions below omit plant addresses and readings. |
| Current test integration | `origin/main-work/test` at `dfb4f1edd2a44c41c5d8da4daf87679e2b6afda3`, exported to an isolated source snapshot | Source findings below use this exact revision, not the older checked-out web implementation. |
| Main baseline | Fetched `origin/main` at `56fa81616e31247ec64b342018ddf3ac52f6f930`; compared frontend path differences | Main and test differ. This report does not claim every finding exists identically on main. |
| Design examples | v27 README and saved built images for setup sources, writes and decisions; shared design system and component inventory | Simulator/example captures, not proof of the live plant flow. |
| Browser inspection | Computer-use service timed out before attaching a browser | No interactive browser walkthrough, keyboard journey, zoom, computed-style, assistive-technology or dark-theme acceptance is claimed. |

Read: AGENTS.md, tasks/README.md, WANT.md, rules.md, the Kyubi UI skill and its React/composition/accessibility companion guidance. The latest applicable owner decisions take precedence over older prototypes. Central token values are allowed; this audit does not treat every structural or format constant as a magic-number defect.

All source locations below are 1-based line numbers at the pinned test revision unless another revision is named. Use `git show dfb4f1e:<path>` to inspect that exact source; the checked-out branch can differ.

Evidence labels: **source** = traced implementation; **diagnostic** = isolated executable reproduction; **capture** = visible in a supplied/saved image. A source diagnosis is not a passed live workflow.

## Deployment differences already found

Do not schedule these as fresh implementations before checking the newer executable.

| Seen in supplied capture | Newer test-branch evidence | Status |
|---|---|---|
| In: tag names wrap into a few characters per line and make the readings table impractical | `c0171e90`, `Readings.tsx:21,66–83`, `app.css:1323–1328`: constrained tag labels, typed value presentation and raw detail disclosure | Addressed in newer source; fresh rendered comparison still needed. |
| Tags: whole content is only “That tag is not in the mapping any more” | `dacaa02a`, `Tags.tsx:62–69`: special empty-state handling; backend change offers configured points for naming | Addressed in newer source; source-to-tag naming on the live build unverified. |
| Site remains unnamed while setup holds a site name | `c0171e90` adds signed-site lookup | Addressed in newer source; an unsigned draft name must still be distinguished from the active name. |
| Kept: long picker/record identifiers and raw source data create awkward wrapping | `c0171e90` constrains picker width, shortens the displayed hash and improves reading rendering | Partial presentation changes; the empty-chart problem and first-page signal picker below remain. |

The live build label is older than these commits. That explains some repeated reports; it does not excuse the remaining defects in the latest source. Do not mark any item “visually verified” from a source diff alone.

## Prioritized findings

P1: blocks trustworthy operation or safe review. P2: materially obstructs a normal operator task. P3: localized consistency/accessibility improvement. No P0 finding was established by this review.

| ID | Priority | Finding | Evidence |
|---|---|---|---|
| UX-01 | P1 | Healthy/sending states can be asserted without healthy delivery evidence | source + diagnostic |
| UX-02 | P1 | The advertised change deadline does not bound hung network requests | source + diagnostic |
| UX-03 | P1 | A refreshed connection form can silently turn another person's changes into local edits to undo | source |
| UX-04 | P1 | A document's hidden findings can be confirmed without a way to inspect them | source |
| UX-05 | P2 | Bootstrap and post-login handoff can leave a blank or permanently busy page | source + diagnostic |
| UX-06 | P2 | Write submission discards the input before success and provides no usable request receipt | source + diagnostic |
| UX-07 | P2 | “Close keeps the work” does not cover the edits currently being typed | source |
| UX-08 | P2 | Sequential setup/naming edits can strand the UI busy on an intermediate failure | source |
| UX-09 | P2 | Decimal duration input rewrites incomplete typing and can change the intended number | source |
| UX-10 | P2 | Check and sign is a summary of counts/status, not a review of the actual configuration change | source |
| UX-11 | P2 | Discovery and trend selection do not scale to the available point catalogue | source |
| UX-12 | P2 | Tag selection, filtering and pagination do not communicate or preserve action scope consistently | source |
| UX-13 | P2 | Ask draft/result transport failures have no explicit visible error state | source |
| UX-14 | P2 | “Decisions · All” omits writes that are waiting for approval | source |
| UX-15 | P2 | A feature that never scanned the network claims that nothing was found | source + capture |
| UX-16 | P2 | Empty chart frames dominate Kept and introduce redundant scrolling; the picker bypasses shared field styling | source + capture |

### UX-01 — one honest state model

**Locations:** `web/src/features/setup/ConnectionStep.tsx:153–174`; `web/src/features/site/flow.ts:27–32`; compare `web/src/features/site/flow.ts:12–24` and `web/src/api/types.ts:505–510`.

Setup's `LiveState` renders an output as green **sending** whenever an output flow entry exists. That shape has a rate/acknowledgement but no delivery-health field. Sources are declared connected from `connected_since_ms` without considering the flow sample's freshness. Separately, `sideSummary` counts only down/stale and returns **all working** for a nonempty group of unknown/off ends. A diagnostic reproduced the latter with one unknown and one disabled end.

An operator can therefore see reassuring text while delivery is unknown or a connection is disabled. The Site view already has more explicit state translation; copying another status interpretation into Setup causes disagreement.

**Acceptance:** test connected-idle, sending, disabled, never observed, stale, stopped and recovering for source and destination views. The same evidence produces the same wording/tone in Setup, Site and Home. Unknown/off must not imply healthy delivery. Add a neutral state field to the read port where necessary; no protocol-name switches and no invented connectivity from a rate counter.

### UX-02 — busy must end honestly

**Locations:** `web/src/app/change.ts:29–46,54–66`; `web/src/api/client.ts:93–119`; write/setup callers in `Writes.tsx:45–54` and `useDraftEdit.ts:90–118`.

`change` checks its deadline only after `await submit()` and `await client.progress(job)`. Neither await is bounded by that deadline; neither receives the lifecycle signal. A hung review, apply or progress call can keep buttons busy indefinitely. Navigation abort is also checked only after an awaited call returns. Two fake-clock diagnostics left the promise unresolved well past its configured deadline.

The existing timeout test covers repeated *answered* “running” responses, so it misses this failure. Increasing the timeout is not a fix.

**Acceptance:** hang review, apply and progress independently. Each reaches a visible bounded outcome, and navigation cancels observation promptly. If apply might have succeeded, retain the operation identity and reconcile it; do not tell the operator to send again or imply that cancellation undid execution. A UI deadline never cancels or authorizes a plant operation by itself.

### UX-03 — current revision, stale typed values

**Locations:** `web/src/features/setup/ConnectionStep.tsx:452–459,595–597`; `web/src/features/setup/useDraftEdit.ts:81–94`; also `web/src/features/model/Schemas.tsx:88`.

Connection inputs initialize local `values` once. Later polling replaces `connection.values`, but the inputs remain the original values. `changed` compares those old inputs against the new server values. If another user changes an endpoint, the first user's unchanged old endpoint now becomes an apparent local edit; Save reviews that reversal against the *new* view. This undermines the intended stale-edit protection at the UX boundary. Point selections have the same initialize-once pattern. Conversely the schema editor is keyed by the changing view and can remount, discarding text.

**Acceptance:** two users open one revision. B changes a field while A edits another. A sees a conflict with old/current/proposed values; unchanged old inputs are never silently submitted as A's changes. Preserve deliberate local text and selection. Only an explicit resolution establishes a new editing base. Cover refresh and reconnect as well as simultaneous saves.

### UX-04 — confirming unseen document content

**Locations:** `web/src/features/model/Drawings.tsx:58–59,95–116`; document decision call `Drawings.tsx:78–84`.

A document renders only `d.findings` and reports `d.not_shown` as text. The confirmation label includes **findings + not shown**, and the decision is for the whole document version. There is no next page or full-review link in this flow. The operator can be asked to confirm more extracted context than the screen lets them inspect.

**Acceptance:** a document exceeding the findings limit exposes every candidate through a bounded review/search path, or explicitly limits the decision to what was reviewed. Show origin page, proposed model changes and affected count before confirmation. Preserve the document/version digest and concurrent-change checks. Do not weaken backend approval policy to make the UI easier.

### UX-05 — first paint and sign-in recovery

**Locations:** `web/src/app/App.tsx:73–90,117–119,137–151`; `web/src/api/firstRun.ts:43–65,92–116`; `web/src/features/auth/Login.tsx:53–55`; `FirstRun.tsx:157–165`.

Initial `checking` renders `null` while first-run discovery has no request deadline. A hung discovery therefore leaves a blank screen, before the useful starting message can appear. A diagnostic confirmed the discovery promise stays pending after a fake minute. Password sign-in and wizard completion start `client.screens()` in an unreturned `void ...then(...)` without a rejection handler. A failed handoff can strand a successful authentication in a busy form rather than give a recoverable transition.

**Acceptance:** paint an immediate labelled loading state; separately test slow, hung, refused and malformed bootstrap replies. After successful authentication, fail the screens request and offer an explicit safe retry with the session handled correctly. No credential re-entry loop or unhandled rejection. Do not expose tokens in errors.

### UX-06 — write intent and a receipt

**Locations:** `web/src/features/site/Writes.tsx:45–54,95–107,117–128,160–173`; `web/src/api/types.ts:514–519`.

Request submit immediately clears value/reason/replacement before its outcome exists. The isolated refused-write diagnostic observes empty fields after conflict. Success reports a general handoff message, while Last writes omits the available command ID and has no evidence-detail link. The available view does not expose the before/readback values, unit, readback time or evidence references needed to inspect a confirmation independently. An **uncertain** chip alone is not a reconciliation workflow.

This is a presentation/read-port gap, not proof that the gateway failed to seal evidence or enforce approval.

**Acceptance:** retain the intent on definite refusal. For ambiguous submission show the retained request identity and a read-only reconciliation action before any retry. Provide a receipt from requested → approved → attempted → outcome, including target, unit, actor, expiry, independent readback and evidence references where available. Keep requester/approver separation and backend enforcement. Verify using a disposable gateway, never the plant shown in these images.

### UX-07 — draft saved versus currently typed

**Locations:** `web/src/features/setup/SetupScreen.tsx:26,33–38,99`; `ConnectionStep.tsx:193–220,452–456,493,595`; `web/src/features/rules/RuleEditor.tsx:15,34`.

Setup says the draft is kept and Close is a plain navigation link. New-connection fields, changed settings and point selections live only in mounted React state until their explicit operation succeeds. Switching the open connection, changing steps or leaving the screen can discard them. Even the lifted site-name input survives steps only while SetupScreen remains mounted. The screen does not distinguish this unsaved work from the engine-held draft.

**Acceptance:** type without saving, then use Close, Back, another connection, rail navigation and reload. Either keep nonsensitive local intent or ask about discarding it, with a clear unsaved indicator. Do not persist secrets to browser storage. “Draft kept” must name the last acknowledged revision, not imply every current keystroke is durable.

### UX-08 — gaps between sequential operations

**Locations:** `web/src/features/setup/useDraftEdit.ts:86–99,101–128`; `web/src/features/decisions/DecisionsScreen.tsx:185–202`; `web/src/features/site/Tags.tsx:105–113,121–130`.

Setup chains await `client.setupDraft()` between reviewed edits outside the outcome-catching helper; their outer promise has `.then` but no catch/finally. Decisions' bulk loop has the same problem fetching a new view between items. Tag placement first enumerates fitting pages outside `engineChange`, also without a catch. If those reads fail, busy is not cleared and the UI does not explain which prior edits already succeeded.

**Acceptance:** fail the read between the first and second edit and midway through enumeration. Show partial completion, preserve inputs, clear local busy appropriately and reconcile current revision before continuing. Never restart an entire partially applied batch blindly. Reuse one neutral operation/outcome mechanism rather than screen-specific retry implementations.

### UX-09 — typing is not a committed number

**Location:** `web/src/features/setup/ConnectionStep.tsx:353–369`.

DurationField converts every keystroke through `Number`, rounds to milliseconds and renders the converted value. Intermediate input such as `1.` becomes `1` immediately; the next `5` can turn an intended `1.5 s` into `15 s`. Invalid intermediate text becomes an empty-looking field. The units/range help is present but cannot repair the lost typing intent.

**Acceptance:** preserve raw text while editing; parse/validate at an explicit boundary. Test typing and pasting fractions, clearing, changing units, boundaries and malformed input. Show the effective duration before saving. Keep the persisted unit/format unchanged and range enforcement in the adapter contract.

### UX-10 — the final signature needs a reviewable change

**Locations:** `web/src/features/setup/SignStep.tsx:48–74,88`; `web/src/features/setup/steps.ts:39–52`.

Check and sign lists names, test states, schema ID and the number of selected points. It does not show endpoints, effective changed settings/security, which points changed, destination targets, or old/new values. Edit links let someone go back, but the final approval surface cannot establish exactly what signing will activate. The backend's revision/digest binding is necessary but does not make a count-only summary understandable.

**Acceptance:** present a compact old→new change review with expandable exact settings, selected-point differences and source/output effects. Mask secret material while identifying changed references. Distinguish test result time, saved draft and active revision. The signed revision is exactly the one reviewed; stale revision leads back to review.

### UX-11 — catalogue reachability at plant scale

**Locations:** `web/src/features/setup/ConnectionStep.tsx:594–637`; `web/src/features/site/Trends.tsx:33–42,58–70`; `web/src/features/model/Plant.tsx:37–49`.

The discovered-point picker renders the entire `connection.found` array as a table with per-row membership tests, without a search field or a bounded rendering window. Group All/None is helpful but cannot find one point in a large folder. In contrast, the trend picker knows only the first site-wide readings page (`after:null`); points beyond it cannot be selected there. The model explorer has cursor navigation but no direct machine search.

No universal numeric tag ceiling is assumed here. These are reachability/rendering-shape defects, not a measured claim that a particular tag count crashes the browser.

**Acceptance:** a bounded server query can find any source/point/machine, including one outside the first page, without downloading/rendering the whole catalogue. Render only a bounded window, preserving keyboard position and stable selection. Exercise small and large manifests and slow responses. Reuse the existing catalogue/query ports; keep source/protocol rules in package metadata.

### UX-12 — bulk selection scope must be visible

**Locations:** `web/src/features/site/Tags.tsx:50–52,155–160,215–236`; `web/src/components/Table.tsx:65–71,90`.

Tags requests only the first result page, and reports omitted rows as a number without a next-page control. Selection counts use the whole local Set, but actions derive their chosen tags only from current visible rows. Filtering can therefore leave a displayed count larger than the action's real scope. Table's header checkbox replaces/clears the entire Set, while individual row toggles preserve hidden keys. It never exposes an indeterminate state. Search refresh also passes through Show's loading branch, remounting the body and losing its local selection.

**Acceptance:** choose visible rows, filter some out, select/clear the visible set and restore the filter. Counts explicitly distinguish visible/hidden selection and the action reviews exactly that set. Header state is checked/mixed/unchecked. Make all matching results reachable by cursor or an explicit server-side bulk scope; never silently equate “all” with the first page.

### UX-13 — Ask failures are not an empty conversation

**Location:** `web/src/features/ask-data/AskData.tsx:31–45,66–88`.

Only the views query's transport error is rendered. A failed draft query can leave the introductory text, or cached “drafting” text, rather than an error. Failed answer polling has no corresponding error branch and may leave an old running/result view. These queries bypass usePoll's common reachability/deadline presentation. An engine-returned `state:'failed'` is handled; a rejected request is the missing case.

**Acceptance:** independently reject/hang the draft and result requests after both initial and cached responses. Show which job stopped updating, its last update, and a safe read-only retry. A stale answer must not appear current, and a failed query must not silently become the introductory state. Retain the user's question and the draft/result job IDs.

### UX-14 — one approval inbox with accurate scope

**Locations:** `web/src/features/decisions/DecisionsScreen.tsx:50–58`; `web/src/app/decisions.ts:8–19`; `web/src/features/site/Writes.tsx:95–109`.

Writes are implemented under Site, but the Decisions writes filter is permanently marked `soon` and hidden. `useDecisionCount` excludes waiting writes entirely. Thus Decisions “All” can look empty while a timed write request waits elsewhere. Hiding an unbuilt feature follows the visual policy; hiding the route to an existing approval task is a product workflow gap.

**Acceptance:** eligible users can find all waiting approvals from the inbox, or its scope is explicitly and consistently narrowed. List write target, requester, expiry and state; deep-link to the same approval detail without duplicating the gateway logic. Test zero naming decisions plus one waiting write, and separate requester/approver permissions.

### UX-15 — not scanned is not none found

**Locations:** `web/src/features/setup/ConnectionStep.tsx:82–90`; `web/src/strings/en.ts:592`. Capture: `live-setup-step-sources.png`.

“On your network / Nothing found on the network yet” occupies the first large region even though the adjacent source comment says network finding is not implemented. There is no scan or discovery result behind that statement. It both misleads an installer about reachability and pushes the useful adapter choices and Next below the working area.

**Acceptance:** hide this region until discovery exists, as the current owner rule requires. A future scanner distinguishes not started, scanning, partial results, complete-empty and failed. Its absence must not imply that no device is reachable. Keep installed adapters immediately discoverable.

### UX-16 — empty trends should not look like two failed applications

**Locations:** `web/src/features/site/Trends.tsx:58–81`; `web/src/visualisers/Slot.tsx:154–165`; `web/src/styles/app.css:980–990,1295–1306`. Capture: `live-site-tab-kept.png`.

With no selected signal, Kept still mounts full-height chart and latest-value iframes with separate empty instructions and scrollbars. The actual sealed-log account is below them. The add-signal select is an unclassed native select, excluded from the later shared `.input/.select` field rule; the capture shows a visibly different compact browser control. Newer width constraints do not remove the duplicated empty frames.

**Acceptance:** one compact empty state with a usable signal picker before mounting the full visualisers; keep log health easy to reach. An installed visualiser still runs in its existing sandbox. Check empty, one-series, many-series, error and narrow layouts for redundant internal scrolling. Apply the shared field component/style to the picker, with equivalent keyboard/focus behavior.

## Visual, interaction and feature coverage

| Area | What is supported by evidence | Remaining review / product gap |
|---|---|---|
| Shell and typography | Captures show a compact labelled rail, stable app bar and restrained palette. Source has central type, weight, line-height and spacing tokens; ScreenHeader moves focus to the new heading. | Verify actual font loading, computed hierarchy, dark contrast, zoom and tablet targets. The current evidence does **not** justify claiming typography is absent or asking for another font system. |
| Setup and adapters | Package-driven fields/categories, inline connection editing, test/browse feedback and six visible setup stages exist. The live capture contains several adapter families. | UX-01/03/07–12/15; test a second source and destination family through the same flow. Do not regress to a protocol-specific wizard. |
| Site In/Out | Per-connection selection, source/destination facts, age, status words and reading pages exist. | Verify newer reading layout with long names, bad quality, static points, outages and more than one connection. A low rate alone is not a fault. |
| Kept | Source exposes chain-check scope, storage time, record account and per-user trend choices. | UX-11/16; verify no data, gap rendering, different units and independent visualiser failure. Saved captures cannot establish live chart correctness. |
| Rules | Empty state and two clearly labelled creation paths exist; structured When/Only if/Do cards and review/history code exist. | Reconcile wording with whether both creation paths require the configured Ask provider. Validate actual review and rejection flows, not just empty page rendering. |
| Decisions and writes | Naming/rules/learning decisions, request/approve/refuse paths, limits and expiry text exist. | UX-02/04/06/08/14; command receipts/readback and permission-driven availability need acceptance. |
| Model and schemas | Plant list/detail, measures, schema upload/editor and document extraction review exist. | Search at scale; protect edits and reveal exact proposed changes. The schema editor is TOML-oriented: this is an expert surface, not a complete operator-friendly company-schema authoring flow. |
| Ontology | A design example exists, but registry.tsx has no ontology screen entry and Model's BUILT set excludes it. | An interactive ontology graph and definition editing are unbuilt in this reviewed frontend. Do not report an existing graph as broken, or confuse the asset/model view with ontology definitions. |
| Business | Waiting business writes can show fields in Site › Writes. The ordinary numeric request form intentionally filters business points out. | No general business resource browser, connection-filtered business inbox or generic business action composer is present in the reviewed registry. This is a missing journey, not something a spacing fix completes. |
| Accessibility | Semantic labels, TextField error associations, focus-visible rules, reduced-motion handling and dialog focus restoration are present. | No screen-reader/keyboard certification from images. ConfirmDialog's control selector excludes textareas and explicit tabindex controls; current production callers do not establish that omission as an active textarea bug. Test inert/background behavior, scroll containment and focus during busy/failed transitions. |
| Responsive/performance | Source has narrow-layout breakpoints and bounded paging/cache machinery in several paths. | No measured first paint, interaction latency, memory ceiling or tablet reflow acceptance. Large discovery rendering, first-page selection and fixed iframe heights are concrete gaps; do not infer a universal point-count limit. |

The supplied empty Rules capture is not inherently defective because it has whitespace: it has a title, empty explanation and available actions. The problematic space is space consumed by nonfunctional discovery, empty frames or inaccessible content—not every unused pixel.

## Scoped verification and limitations

- Read and compared source at pinned Git revisions; inspected all seven supplied captures plus three committed simulator captures. No production state accessed through APIs beyond the anonymous root HTML/build label.
- Temporary diagnostic harness used existing React, TanStack Query, Vitest and jsdom dependencies with fake-engine replies. No dependency install, Rust build, full-workspace gate, ignored test or live integration mutation.
- Existing `change.test.ts`: **3 passed**. Existing `useDraftEdit.test.tsx`: **2 passed**. Those are narrow existing-contract checks, not evidence that the findings are fixed.
- Four disposable diagnostics passed on the first executable run: hung submit, hung progress, hung bootstrap and unknown/off summarized as healthy. Passing means the undesired behavior was reproduced.
- The refused-write diagnostic initially reached its assertion but failed because this repo has no `toHaveValue` matcher. The harness was corrected to use the supported property matcher; the isolated rerun passed **1/1 selected test** (the other four diagnostics were intentionally filtered out). This was a diagnostic assertion error, not a product test failure.
- The sandbox denied esbuild parent-directory reads during config loading. The isolated run required an allowed sandbox escalation; the startup failures executed no tests. Logs/harness remain local under `target/ux-review-dfb4f1e/web/`, outside the committed review.
- Browser attachment failed with `computer-use request timed out: service_info`. Live sign-in, current-build screen navigation, role behavior, focus, responsive/zoom, dark theme and real command confirmation remain **unverified**. A successful GET is not browser acceptance.

## Recommended fix order and completion bar

1. Restore trustworthy state and bounded/reconcilable operations: UX-01–04, then UX-05/06/08. These are shared contract/state fixes with small presentation changes, not a redesign.
2. Finish one new/edit connection journey: UX-03/07/09/10/11/15. Prove it with at least two adapter families, a stale edit and a failed test; keep drafts, credentials and installed state intact.
3. Complete catalogue/decision reachability: UX-11/12/14 and the document review path. Name the scope of every “all,” selection and signature.
4. Resolve Ask/Kept error and empty states, then validate the existing tokens/components at the required desktop sizes, narrow layout, zoom, both themes and keyboard-only operation. Avoid a new styling framework or screen rewrite for these corrections.
5. Treat ontology and the full business journey as explicit missing deliverables with their own acceptance paths. Do not label them finished because backend APIs or design images exist.

For each fix: a focused regression for the failing transition, then the same normal operator journey on the rebuilt served version with its build label recorded. No completion claim from unit tests or screenshots alone. Report separately: implemented, served, visually checked and workflow accepted.
