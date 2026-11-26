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
