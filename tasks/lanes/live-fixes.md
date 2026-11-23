# Lane: live-fixes

Branch `main-work/live-fixes` from `main-work/list-settings` (same form). The owner's live test on
main-work/test (2026-11-23), first batch.

| Ask | Done | Proof |
|---|---|---|
| (0) Recovery key never word-wraps | one line in mono, never broken; a key without its own dashes is shown in groups of four; a narrow screen scrolls inside the inset; copy and the saved sheet keep the key exactly | FirstRun tests |
| (1) Next that saves saves and goes on in one click | checked on the disposable engine: Name's Next saves and opens Schema in one click (busy while saving) | Cypress setup-next |
| (2) Certificate upload | once a file is chosen or kept, its summary (file name; subject and expiry from the engine) replaces the upload, with Replace (and "Keep this file" to go back); not PEM: the plain refusal | ConnectionStep test |
| (3) Buttons vs text boxes | secondary = blued outline, blued text on the ground (tokens `--action-secondary-*`); fields bg-1, edge-3, one padding `--field-pad-block`/`--field-pad-inline` (8px 12px), body type, top-left text, one height; focus one 2px blued outline 2px off, border unchanged; set over any screen's own field rule | Cypress setup-next: no button shares a field's computed background and border; every field's padding is 8px 12px (fails on the old styles) |
| Field style | technical fields (connection name, every adapter setting, list boxes, durations) have spellcheck, autocapitalize and autocorrect off | |
| Pictures | docs/designs/v27/ux-polish/source-form.before/after-1280x720-light.png | |

Design system doc updated (secondary role, field style).

## Not in this batch (next)

1. A refusal naming its field: the engine's refusal has no field; it needs the front door to say
   which setting (an engine API change), then the message goes under that field with focus.
2. Site › In/Overview/Kept live faults and page padding, the generic Connect/Discover form
   (mockups first), rule-tests (its mockup is not on any branch).

## Result

| | |
|---|---|
| Web | vitest 311 ok; lint, types, build ok; Cypress setup-next 2 ok, sources-add 3 ok |
