# Output map (mock: v27/site-out-map.html, screenshots v27/site-out-map.mock-*.png)

```
Group · Site A · Out · Maintenance                                       [MOCK openMAINT|SQL|REST|MQTT]
What goes into Maintenance  openMAINT                       Contract maintenance@2 · not signed  [Sign]
⚠ Loses reading history and relations   Signing records the loss   1 guess to confirm   Proposed by Kyubi, 10:40
-------------------------------------------------------+ +-[Will send|What arrived]-- from TAC1 · 10:42:07
Building card  Building                    one per area| | CMDBuild-Authorization: ••••••••
 Code           ←  area name           e.g. GAA3  (amber)| | PUT .../classes/Building/cards/314 {[Code: GAA3]}
 Guess: Building is the nearest class, matched by meaning| | PUT .../classes/Equipment/cards/2207 {Code: TAC1, ...}
Equipment card  Equipment               one per machine| | POST .../domains/BuildingEquipment/relations
 Code           ←  machine name        e.g. TAC1         | |
 Last value time  LastValueTime ← latest time  needed    | | Built by the code that delivers. Secrets masked.
⚠ Not sent: reading history and relations              | | 4 of 4 requests for this record.
```

What changed against the current Contract block (site-out-contract.built-*.png):
- Read from the target side: one sentence per target field, "what goes INTO Code", not 14 open dropdowns.
- Groups are the target's own objects (Equipment card, machine table, endpoint, topic), each saying what
  feeds it ("one per machine", "one per reading"). Field names stay, small and mono, after plain words.
- Every line shows a live example (e.g. TAC1, GAA3). Verdict, contract, Sign and "proposed by Kyubi" once, on top.
- Only guesses are tinted amber, with their reason; red only for loss. "Not sent" once, at the bottom,
  computed from the same lines as the verdict; parts that another field carries are said quietly, not as loss.
- Click a line: it is selected, its part of the payload is highlighted, and a picker lists only the Kyubi
  parts of the field's type (needed fields have no "Nothing"). A pick redraws verdict, lines and payload.
- Picker (owner, 2026-11-25): opens INLINE under the clicked line, rows below move down; never a floating
  overlay. Hovering or arrowing onto a choice redraws the payload panel with that choice and highlights it
  (screenshot mock-openmaint-try-*). Keyboard: Enter/Space opens and focuses the current choice, Up/Down/
  Home/End move, Enter picks, Esc or a click outside closes and focus returns to the line, Tab leaves it
  closed. Roles: line is a button with aria-haspopup=listbox and aria-expanded; picker listbox, choices option.
- Aperture (owner, 2026-11-25): the picker is a recessed well, like the date window on a NOMOS dial: one
  depth level down from what holds it, a thin inner edge at the top, no drop shadow. The payload panel is
  the same aperture (a window onto what is sent). Tokens --aperture-ground/-edge/-shade and one .aperture
  class (kyubi.css here; tokens.css and the design system in the build).
- Payload panel (owner, 2026-11-25): Will send = the current unsigned lines on the latest record; What arrived
  = last deliveries with time and age after Sign. Built by the delivering code (no second formatter), one
  secret shown masked, bounded: "first 3 of 50 (limit in settings)", [arrived] in config/output-mapping.toml.
- The map is a page of its own (crumb Out › output), not buried under the output's Other side block.

What I questioned in the brief:
- openMAINT Work order is not in this contract: rule actions write it through the write policy (Writes).
  Shown as a group that says so, with no invented fields.
- Webhook path segments and MQTT topic levels are lines too: they carry site/machine, so they count for fit.
- "Loses" is red here (brief); output-mapping.md drew it gilt. Amber stays for uncertain only.
- Fit at 1280x720: map and payload side by side fit for openMAINT, REST and MQTT. SQL (7 tables, 14 lines)
  scrolls the map column by about four lines; the payload panel and verdict stay in view. Not split into two
  map columns: lines would truncate at 1280.
- The MOCK example switch and theme button are mock-only; the product gets here from Out.
