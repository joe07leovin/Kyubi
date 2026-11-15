# Side task — the new-site screen only
Status: BUILT

This replaces tasks/lanes/ui-mockup.md, which is stopped: rewriting the whole mockup made it
harder to use each time (owner: "every pass it is making it even more confusing"). From now
on the design moves one screen at a time. The layout is good and stays.

Branch: `design/ui-onboarding`, made from origin/main. Do not build on `design/ui-mockup`.
Design work only: one HTML file. No engine code, no WANT.md edits.

## Brief
Goal: setting up a new site in the mockup is easy to follow, asks only real decisions, and
shows each one the way the owner agreed on 2026-11-13.

Start from `docs/designs/kyubi-ui-v2.html`. Copy it to `docs/designs/kyubi-ui-v3.html` and
change only the new-site setup (the Ask conversation and the form; both show the same steps).
Every other screen, the navigation, colours, type and spacing stay exactly as they are in v2.
If something outside setup must change for setup to work, say so in Result; do not improve it.

The steps, in this order: name, schema, In, tag names, Out, check and start.
Not in setup any more: "where Kyubi's central part runs" (asked only when the company has no
site yet), the plant model step with topic paths and JSON (it lives under Model), "who signs"
(it comes from the company's roles). Pairing the plant computer, Out and "check and start"
are not redesigned yet: keep v2's behaviour for those.

1. Name. One text field. Nothing else on the step.

2. Schema. Picking a schema shows its structure in place, before the person goes on:
   its levels in order (for ISA-95: enterprise, site, area, unit, equipment, signal), one
   example of how a value is named with it, and its machine types with their measures.
   Uploading a file shows the same view and, beside it, a comparison against a standard:
   each level matched to the standard's level ("same thing, different word"), extra in yours
   (kept), missing in yours (fine, or add it). The standard defaults to ISA-95 and can be
   switched to ISA-88 or ISA-5.1. Nothing applies until the person accepts the comparison.

3. In. Choosing an adapter is a grid of cards, never a dropdown: small icon, name, what it
   is for, one status line; the best fit for the selected device is marked and cards that
   cannot work for it are dimmed (v2's plugin grid is the pattern). After a card is picked,
   the form below it is that adapter's own and differs by kind:
   - a PLC adapter: address and port, then Browse to choose points;
   - pushed in (Telegraf, HTTP): the address Kyubi listens on, a token, which series to keep,
     how often to expect data;
   - a business system: endpoint address and a login; which records come from its profile.
   Logins are never typed: the person names where the secret is kept. Only required fields
   show; tuning fields sit behind "more". Then Test, which reads and never writes.
   Certificates appear inside this form only when the picked adapter needs a secured
   connection, as three small steps: (a) Kyubi's identity for this source: Create, with the
   line "give this file to whoever runs the device; they must accept it there"; (b) the
   device's identity: its fingerprint and "does this match what the device owner gave you?"
   Yes, trust it / No; (c) Test. While the other side has not accepted Kyubi's identity the
   state reads "waiting for the device owner", not an error.

4. Tag names. One table of every tag, opening on the doubtful ones:
   filter chips To check / Sure / No suggestion / All; columns Tag, Now reads, Kyubi
   thinks, Kind (reading, setpoint, state, alarm), Why; a tick box per row.
   "Why" is words with the doubt stated, never a percentage, for example
   `project file: "Capper_Speed_Act" · unsure: C-101 or C-102` or `same as Site A`.
   Per row: confirm, or change the name. Below the table: Confirm selected, and Confirm all
   the sure ones. Any column sorts. Clicking a row opens it in place with: everything a file
   said, each with its source; the tag's value large and live, so a person at the machine can
   change something and watch it move; and Ask someone, which records the answer with who
   said it and why. Tags with no suggestion never block setup; they are still read and kept.

5. Out. Keep v2's card grid. The form after a card is picked is that adapter's own, as in
   step 3 (a broker: host, port, client name, TLS, login; a database: host, database, table,
   login).

6. Check and start. As in v2.

Don't: touch any other screen; add tabs, cards or settings; add a feature that is not in
this brief (put ideas in Result as questions); use a dropdown for adapter choice; show a
hash, a file path, JSON or a percentage on any setup step.

Check:
- `kyubi-ui-v3.html` opens from the file system with no console errors; v2 is unchanged.
- Result lists the exact clicks for: a new site with Ask, start to "reading"; the same with
  the form; an uploaded schema accepted after its comparison; a PLC over a secured connection
  from "waiting for the device owner" to "reading"; twenty tags confirmed in one action and
  one tag renamed. The reviewer follows each one.
- Result states the number of clicks from "New site" to "reading" when every suggestion is
  accepted.

## Result
Changed: `docs/designs/kyubi-ui-v3.html` (copy of v2; only new-site setup changed). v2 and kyubi-ui.html unchanged.
Open `kyubi-ui-v3.html` from the file system; "New site" (top bar) starts the Ask conversation.

Walk-throughs (scripted with Playwright on file://; 0 console errors, 0 page errors):
1. Ask, start to "reading": New site · type a name · Continue · ✦ Use your suggestion · Continue ·
   ✦ Use your suggestion · Continue · ✦ Use your suggestion · Continue · ✦ Use your suggestion ·
   Continue · Sign and apply → "Kyubi is reading from Line 1 PLC, Line 2 PLC."
2. Form, start to "reading": New site · Use the form instead · type a name · Next: Schema · Use ·
   Next: In · Use · Next: Tag names · Use · Next: Out · Use · Next: Check and start · Sign and apply
   → same "reading" line.
3. Uploaded schema: at Schema, Upload a schema (card) · Upload a file · (optional: ISA-88, ISA-5.1,
   back to ISA-95; Add it on "Area") · Accept the comparison · Continue. Continue stays disabled
   until Accept; the step summary reads "Upload a schema · compared with ISA-95, accepted".
4. PLC over a secured connection (REDO fix 6). At In, with Line 1 PLC selected:
   col-e-01 · OPC UA · Create · (Save the file) · Yes, trust it · Test ·
   The owner has accepted it, test again · Browse (optional) · Continue.
   What a person sees at each moment they might stop and wonder:
   - Arriving at In: step 1 "Kyubi at the plant" is marked; beside Continue, "Next: pick the plant computer Kyubi runs on".
   - After col-e-01: step 1 ticks, step 2 "Sources" is marked; "Next: pick the adapter that reads Line 1 PLC".
   - After OPC UA: the form opens with a Address and port ticked (filled from the device) and b "Kyubi's identity" marked; "Next: create Kyubi's identity for this source".
   - After Create: b ticks and the page scrolls to c "The device's identity", marked, with the fingerprint and "Does this match …?"; "Next: say whether the fingerprint matches".
   - After Yes, trust it: c ticks, d "Test" is marked; "Next: test Line 1 PLC".
   - After Test: d shows "waiting for the device owner" (blue), the owner's three steps, and its own button "The owner has accepted it, test again"; "Next: Line 1 PLC's owner accepts Kyubi's identity, then test again".
   - After the owner's button: d ticks with "reading · 15 points"; e "Choose points" is marked with Browse; Continue is enabled and no "Next:" line shows.
5. Tags: at Tag names (after In's suggestion), Confirm all the sure ones (20) → "20 confirmed" in one
   action. Rename: ✎ on DB12.S102 · type "Capper C-102 · Speed" · Save (or click an offered name)
   → "✎ changed". Also scripted: sort by any column, open a row (sources, live value, Ask someone →
   "r33 said … because …"), tick-all + Confirm selected.
Clicks from "New site" to "reading", every suggestion accepted: 11 with Ask, 12 with the form
(typing the name is not a click).
Text scan of 49 states of every step (both flows, every adapter form, each schema and standard):
no percentage, no file path, no JSON content, no digest. Two exceptions, see questions 1–2.
v2 vs v3: diff is CSS for new class names, the setup functions, and one shared helper (below);
85 other screens and states (every page and tab for Sites A–E, Add a source, Add a destination)
render byte-identical in v2 and v3.
Outside setup, needed for setup: `AD()` also looks up two push adapters (Telegraf, HTTP push) kept in
a setup-only list `PUSH_IN`, so In, Settings and Home show nothing new.
Choices made: pairing the plant computer (v2's cards, unchanged) sits at the top of In, since only
six steps are listed; "kind of site" is gone from Name. Out cards show where a destination is, not its
address (the lake's address was a path); the "Receives topics …" line is gone from setup's Out.
Known gap: after Sign and apply, Home's tag counts come from v2's apply (96 filler tags etc.), not
the 28 tags shown in setup.
Questions:
1. Step 3b asks for the device's fingerprint, the Don't forbids a hash. Shown only there, in four
   groups ("4F2A 9C71 0BE3 58D6"). Keep, or show it another way?
2. Adapter names "HTTP JSON" and "MQTT JSON" appear on the In and Out cards (same names as Settings).
   Rename them everywhere, or leave?
3. Home for an empty site still lists v2's five steps ("Site, Schema, Ingress adapters, Names and
   model, Egress adapters"). Update it to the six when Home is redesigned?
4. Telegraf and HTTP push exist in setup only. Add them to Settings → Adapters and In?
5. Out has no database adapter yet, so the "host, database, table, login" form has nothing to attach
   to. Add one (e.g. PostgreSQL, WANT 2a3a7) in a later pass?
6. Pairing at the top of In: fine, or its own step?

REDO fixes (Review below), only the In and Tag names steps of `kyubi-ui-v3.html` changed:
1. In order: address and port, Kyubi's identity, the device's identity, Test, then Browse and choose points
   (Test no longer needs Browse; until Browse, everything is read). 2. A "Next: …" line beside Continue, Next,
   Test and Sign on every setup step whenever it is disabled. 3. Each source form is lettered small steps:
   done ✓, current marked, later quiet; after Create the page lands on c, the device's identity (the brief's
   b: the address became step a). 4. Waiting shows the owner's steps and a separate "The owner has accepted it,
   test again". 5. In opens with step 1 "Kyubi at the plant"; sources are step 2 and stay quiet until it is picked.
7. Tag names opens on All, doubtful rows on top; chips stay. 8. Why leads with what the source says: "tag name"
   for OPC UA, else "program" and its comment; an opened row shows the live value beside "Used in the program"
   (block, network and the program line). 9. When every tag of one machine is confirmed, "Patterns Kyubi sees"
   lists `DBnn.GCxxx → <machine> · Good count · reading · N more tags`, with Show me the tags (filters) and Apply
   the pattern (rows show "✓ by pattern", Why shows the pattern, undo stays); tags fitting none are counted.
   10. Ask someone offers The machine builder, Maintenance, Engineering, The operator, then the answer and one
   sentence of why. 11. Each S7 or Modbus source gets one line above the table: it carries no tag names; first
   thing to try: point Kyubi at the PLC project.
Checked with Playwright on file://, 0 console errors: both flows to "reading", the secured PLC above, a new
Modbus source by the form, tags (Maintenance answer, 20 sure confirmed, a pattern shown and applied), Sign.
Other pages and the Add a source / Add a destination forms render the same as v2. Clicks from New site to
"reading" with every suggestion accepted: still 11 with Ask, 12 with the form.
Choices: the mockup has two PLCs, so a pattern fits one more tag, not 62. Patterns key on the letters of the
address and the kind (S is both Speed and State). Question: should a pattern also be offered for the doubtful
rows it resolves (it is today), or only for rows Kyubi was sure of?

## Review
Verdict: REDO, first look by the owner and the reviewer, 2026-11-13 (v3 at c1b28ea)
Owner: on the In step, after picking an adapter and pressing Create, nothing moves on.
Cause, read from the file: Create works, but Test stays disabled until Browse has been
pressed further up, and Continue stays disabled until one source reads. Nothing on screen
says so. Fixes, on `design/ui-onboarding`, changing only the In step of `kyubi-ui-v3.html`:
1. Order follows what really happens. Address and port, then the secured connection (Kyubi's
   identity, the device's identity), then Test, and only after it reads: Browse and choose
   points. A person cannot list the points of a device that has not let them in yet.
2. Never a dead button without its reason. Whenever Test, Continue or Next is disabled, one
   plain line beside it says the single next thing needed, for example "Next: enter the
   address" or "Next: say whether the fingerprint matches". Same rule on every setup step.
3. One visible "you are here" inside the form: the current small step is marked, done ones
   show a tick, later ones are quiet. After Create the eye must land on step b.
4. Waiting is not a second press of the same button. After the first Test the form shows
   "waiting for the device owner" with what the owner has to do, and a separate "The owner
   has accepted it, test again".
5. Picking the plant computer is the first thing on the step and reads as a step; today it is
   easy to miss and silently blocks Continue.
6. Result: list the exact clicks again for the secured PLC, and say in one sentence what a
   person sees at each moment they might stop and wonder.
Added 2026-11-13 night, from our OT engineer's answers (tag-names step only):
7. The table opens on All, with the doubtful rows sorted to the top ("I would check all the
   table"). The filter chips stay.
8. "Why" leads with what the source itself says: the tag's own name where the protocol
   carries one, then the PLC program's name and comment. The opened row shows the live value
   beside the program block the tag is used in.
9. Confirm by pattern. After the tags of one machine are confirmed, a panel above the table
   says what pattern Kyubi sees and how many more tags it fits, for example
   `DBnn.TTxxx → <machine> · temperature · reading · 62 tags`, one line per pattern, with
   "Show me the tags" (filters the table to them) and "Apply the pattern". Tags that fit no
   pattern are counted and stay in the table. Applying a pattern marks those rows confirmed
   with the pattern as their reason, and each can still be changed.
10. "Ask someone" offers four people: the machine builder, maintenance, engineering, the
   operator; the answer is kept with who said it and one sentence of why.
11. A source whose protocol carries no names (the mockup's Siemens and Modbus sources) says so
   in one line above its table, with "point Kyubi at the PLC project" as the first thing to
   try.

