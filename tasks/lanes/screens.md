# Lane: Screens (web, TypeScript)

Language: TypeScript (React, strict), web/ only, plus front-door fields when a screen needs data
Kyubi holds (rules: the engine API gains the field; "not available" is never shown for held data).
Read first: .claude/skills/kyubi-ui-design/SKILL.md, docs/designs/kyubi-design-system.md,
docs/designs/kyubi-ui-components.md. Laws of UX (https://lawsofux.com) are the rule check.
Every UI change is reviewed before merge by a fresh UX reviewer (repo only), with screenshots
beside the v27 design.

## Task on top: UX review fixes (review of main at 7f8d5bd5e, 2026-11-29)

Fix in this order, one branch (main-work/screens-ux-review). Each fix: a Vitest test and, where a
state is shown, a Cypress check against the fake engine. Done = the browser suite green on the
mini and the UX reviewer's re-check shows no blocker.

### Blockers (an operator misreads plant state)
1. Home flow map, site box (web/src/app/site.ts:36): any stopped source or output shows amber
   "Needs attention". A down end is "Stopped" (red); amber only for stale.
2. Home flow map, Kyubi box and link (site.ts:37, site.ts:50): state hard-coded 'ok' ("Working",
   green) even offline or stale. Take it from reachability and freshness.
3. One output, two states (site.ts:9 "In testing" on Home, "not started" on Site). One mapping:
   off is "Off" everywhere.
4. Held outputs not shown: the engine's `paused` reason and fit state (client.outputContracts,
   api/client.ts:467) are on no screen; Site › Out (features/site/SiteParts.tsx:135-175) shows only
   delivery facts. Show the held reason, the fit state and the fix (re-sign) on Out and in Faults.
   If the engine does not fill the reason, add it to the engine API.
5. A new fault lives 4 s (app/faultToast.ts:4, hard-coded) and Home/Site have no fault banner.
   Bring back the one dismissible fault banner (design skill: at most one, the most severe);
   the toast is extra. Durations come from settings, not constants.
6. Kyubi not answering (App.tsx:247-275): no band. Band every screen when offline or every value
   is stale.
7. Warnings dropped (app/Faults.tsx:173-177): built only when a fault exists. Compute warnings on
   their own; "No current faults or warnings" only when both are empty.

### Should fix
8. Home "Needs" row (features/home/HomeScreen.tsx:51): outputs only red or neutral; use the same
   tone as the header (late = amber).
9. Site Overview (features/site/SiteScreen.tsx:129, :132): select the worst end by default; the
   primary action is the fix (open the failing source), not "Add a source".
10. Naming in three places with three counts (Model "Names (12)", Site › Tags "1,240",
    Decisions › Names "1240"; strings/en.ts:269 points to the wrong one). One place, one count;
    the others link to it.
11. One word per concept: "Open approvals" / "Stored naming proposals" vs nav "Decisions";
    "signals" vs "Measures"; "Log in" vs "Sign in"; tab "Kept". Pick the operator's word once.
12. Settings › Confirmation evidence (en.ts:232) tells people to edit a TOML file. Replace with a
    form or an Ask sentence; never file instructions on a screen.
13. "Ask is off" in red (features/settings/AskSetup.tsx:68, components/AskPanel.tsx:22): a
    deliberate choice is neutral, with the set-up link.
14. Fault causes truncated (SiteScreen.tsx:208, :226): causes wrap; readings and ids may truncate.
15. Broken sealed-log chain alert below the chart (SiteParts.tsx:201): first on the tab.
16. Tags bulk place (Tags.tsx:185-191): 1,198 rows pre-ticked, green confidence bars. Neutral
    bars; a count check before placing more than one page; keep Undo.
17. Readings outside normal (app/OutsideReadings.tsx:31, :24): "Real fault" / "Not a fault"
    side by side, no undo, browser-locale date. Separate the buttons, add undo, shared time
    format, the reading as the biggest value in the row.
18. Fault reach (Faults.tsx:169) claims every output "gets nothing": take the reach from the
    engine's flow.

### Nits
19. en.ts:184 always "1 site". 20. Bell without a text label (TopBar.tsx:92). 21. Home repeats
the site four times. 22. Tab counts ungrouped ("1244"). 23. Token sign-in button disabled with
no reason (Login.tsx:80).

### Design-system conflicts the review raised (decided)
- Always-on green "Live": quiet when normal wins; show colour only on change.
- Truncate rule vs reading a fault: causes and alerts wrap.
- Quiet rail: keep it, and build the red rail dot it promises (Nav `fault` is never passed,
  App.tsx:236).
- Plate grids on Home, Model, Settings: follow the 2026-11-23 flat standard.
- Update SKILL.md and the design system doc where they still describe what the code replaced.

### Keep
app/liveState.ts (honest states), SiteFlow line patterns plus colour, mono figures with unit,
clock and age, Tags grouping with Why and Undo, the registry-built nav, Ask closed by default.
