# Lane: layout-check (on main-work/site-live)

Owner 2026-11-23: "STOP the recurrence" of touching rows, cramped boxes and pages wider than the
window.

| Ask | Done | Proof |
|---|---|---|
| Site In/Out columns | header line, 8, rows 8 apart (Stack), "Add a source" 8 below; rows 8/12 padding; straight on the flow plate (correction: no box around a column; only rows and the Kyubi hub are boxed) | pictures site.built-* |
| One list component | `Stack` (tight 4 / rows 8 / cards 16) | kyubi-ui-components.md |
| One tab component | `TabPanel` owns the 24px between a tab bar and its body: Site, Model, Rules (list and a rule), Learning, Decisions | layout check rule 4 |
| One selectable item | `Selectable`: rest bg-1, hover bg-3, selected --sel-bg / --sel-fg / medium title, focus blued outline, failing and stale tints; selected wins; no coloured borders. Site In/Out rows use it; adapter cards, rule rows and version rows share its states | layout check rule 6 |
| One value display | `Truncate`: one line, ellipsis, whole text on hover (certificate summary, reading tags, trend chips) | |
| Layout check on every screen | tools/screens/layout.mjs, run by tools/screens/shoot.mjs on every shot (both themes, 1280x720 and 1366x768, the first-run wizard, the polish pictures); any finding exits 1: (1) sibling boxes ≥ 4px apart, (2) text ≥ 8px from its box's border, (3) nothing wider than the window, (4) TabPanel gap exactly 24 and no screen tab bar outside one, (5) no bordered box holding only a bordered box, no third bordered level, (6) selected differs from rest | tools/screens/layout.test.mjs (11 ok); full run: 0 findings |
| Fixed by it | Home "How the sites connect" and Model "From drawings" panels without padding; the recovery key wider than its box at 1280; the sign step's plates touching; the set-up walk (Edit and Check settings names; Tag names opens Site › Tags) | |
| Long-text fixture | `KYUBI_SHOTS_LONG=1`: every free-text value the engine answers made 500 characters; nothing may wrap mid-word, overflow or widen the page | 315 findings on 27 screens today (layout-check-long-text.txt): opt-in until a lane moves every displayed value to Truncate |

The disposable engine keeps 64 jobs per run (was 8) so the screenshot tool can walk set-up at
every size and theme.
