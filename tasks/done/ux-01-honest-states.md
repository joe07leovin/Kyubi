# UX-01: one honest state model

Branch `main-work/ux-honest-states` from `main-work/site-readings`. Peer review 2026-11-23
(pinned to main-work/test dfb4f1e): states said "sending", "connected" and "all working" without
evidence, and each screen derived them its own way.

## Implemented

`web/src/app/liveState.ts` is the one model; Site (flow, In, Out, Selected), Set-up (each running
connection's live line), Home (the map, the site's state) and the fault list read it.

| State | Evidence |
|---|---|
| reading / sending (flowing) | a source's runtime says up AND its last reading is within the stale time; an output's last delivery is within the stale time with nothing waiting; in set-up, a source connected with a fresh reading, an output with records going out now |
| late (stale) | the last reading or delivery is older than the stale time, or records wait |
| stopped (down) | the runtime says stopped or retrying; an output with a cause or stopped |
| not started (off) | disabled |
| not known / nothing delivered yet (unknown) | no delivery yet: never "working" |

"All working" only when every end is flowing; otherwise "1 failing, 1 stale, 1 not known…"; Home
says "Not known yet" (no tint) instead of "Working" while anything is not known.

Regressions: app/liveState.test.ts (an output never delivered, late, waiting, refused, off; a side
with one not known is not "all working"); ConnectionStep test (an hour-old reading is late, an
output with nothing out is not "sending").

## Served

The disposable engine's build of this commit (cargo example front_door with web/dist of this
commit), as tools/screens/shoot.mjs serves it.

## Visually checked

docs/designs/v27/site.built-*, site-out.built-*, ux-polish/home.after-*, setup-3/5.built-*:
"Out · 1 · 1 not started" where it said "all working". Layout check clean on those screens.
