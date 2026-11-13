# Side task — one coherent UI mockup
Status: STOPPED (2026-11-13: replaced by tasks/lanes/ui-onboarding.md; the design now moves one screen at a time and the branch design/ui-mockup is not used)

Branch: `design/ui-mockup`, made from origin/main. Design work only: one HTML file and one
short map. No engine code, no WANT.md edits. The reviewer (architect window) reads every push.

## Why (owner, 2026-11-13)
The mockup is the target for the web app (WANT item 7). The owner's second version
(`docs/designs/kyubi-ui-v2.html`) added the missing roadmap pieces, but in the owner's words:
"still missing so many, half the flow makes no sense, the Git and YAML not clear, Settings has
more questions than answers, very difficult to onboard a new site, no coherence."
Kyubi in one sentence: archaic, siloed plant knowledge becomes reusable context. Every screen
should serve that sentence; context comes first, adapters and AI serve it.

## Brief
Goal: one mockup a plant engineer can follow from an empty site to data flowing and an approved
write, where every item in WANT.md "Working now" and "Next, in order" has exactly one obvious
place, and nothing on screen contradicts WANT.

Read first: WANT.md (whole), rules.md 8 to 13, `docs/designs/kyubi-ui-v2.html` (start from it;
`kyubi-ui.html` is the first version), `docs/designs/home-export/` (exact colours, type, spacing).

Change:
1. One spine, said once and used everywhere: find, read, understand, decide, send, act.
   Navigation, Home and setup follow it in that order. A person always knows where they are.
2. One idea of "version". Today the file shows schema v5, Edition E7 and Bundle 12 side by
   side with no relation. Show it as one nesting (bundle holds edition holds schema, naming,
   dictionary; plus adapter settings, rules, recipes) and one path for every change:
   proposal, rehearsal ("what would have changed"), promote with a signature, history, undo.
   Use one verb for it throughout (not "sign" in one place and "promote" in another).
3. Git and files, made clear on one screen (WANT 2a3a4c): every change is versioned inside
   Kyubi whether or not Git is connected. Connecting a repository mirrors bundles as readable
   files; show a small file tree and one read-only file preview so a DevOps person sees what
   they would get. A change pushed from Git arrives as a proposal with the same rehearsal and
   signature, never as a live edit. Nobody is asked to write YAML. Remove "committed to Git"
   wording everywhere else; a file path appears only when a repository is connected.
4. A new site, three ways in, one set of steps (Ask, form, from a bundle). Today there are
   three different step lists. Cut the questions: every question either arrives answered from
   evidence (what was found, what sister sites use) for a one-click yes, or moves to a short
   "N things need you" list on Home. Count the clicks from "New site" to "reading and sending"
   and state the number in Result; fewer is better.
5. From a bundle is "prepared ahead, finished on site", never "unattended" (owner
   2026-11-13). What arrives by itself: settings, edition, adapters and profiles,
   destinations, read-only rules, reading and sealing. What always needs a person at the
   plant: pairing the plant computer, asking devices on the network, confirming names and
   meaning, writes to devices, installing someone else's software.
6. Settings answers questions. Each tab states in one line what it is for; no term appears
   without plain words beside it the first time (Nexo, Kokonoe, WAL, edition, bundle). Move
   things people look at daily out of Settings; keep what is set once.
7. Bring it in line with WANT where it contradicts it:
   - Rules are sentences (when / take / do / result). No generated program text, no
     "engineer signs the code"; two signers sign the same rule.
   - Rule time comes from the readings, not the wall clock: keep "every 15 minutes" as words,
     show "late, waiting for readings up to 06:00" as a state.
   - A destination only sends; a rule calculates. No "logic" or "trigger" owned by a
     destination.
   - Every adapter is an installed package; a vendor or product is a profile (data) over a
     generic reader. No "Native (Kyubi)" or "PLC4X" as kinds of adapter. The adapter library
     shows families, and profiles inside them, each "reviewed, pinned by hash".
   - Ask only proposes. It never connects, signs or applies.
8. The 27 gaps below each get one place that fits the spine. In v2 several sit in a separate
   block of cards at the end of the file; fold them into the screens they belong to.
9. Clean file: one definition per function (v2 defines the ingress and egress pickers three
   times), one palette from home-export (v2 stacks five with `!important`), no dead code.
   Still one self-contained HTML file, no framework, no build step.

The 27 gaps (P = first pilot needs it, L = later):
- Home: bundle the site runs, with undo (P); "N things need you" list (P); vendor retiring a
  version, warned on the source row (L).
- In: finding devices safely: how found, approved range, stop, "never ask" (P); finding files
  in places a person points to (P); "what is missing, who has it" (P); profile per source:
  pick, replace, reviewed (P); health: last value, rate, still to send, far-side version, down
  since (P); business fields: mapped, unmapped, changed layout, one asset across systems (P);
  sealed-through and "may repeat" (L).
- Approvals: rehearsal on every change (P); conflicts side by side: mine, theirs, keep one,
  both or neither (P); remap as correction or change, with one sentence of why (P); write
  policy signed once: role, point, range, rate, expiry (P).
- Rulebook: reconcile an uncertain write: what was sent, what was read back, a person decides
  (P); late, waiting for data (P); doubtful readings (L).
- Model: batches on a machine with their time window (P); why, who, when on every name, limit
  and rule, old versions kept (P); signal sort and dictionary sentences (P).
- Out: context travels as tables; layout per destination (P); starter recipes, "not ours, you
  own it", with health (L).
- Settings: sites list: site, bundle, offered / accepted / refused with reason (P); edition =
  schema + naming + dictionary (P); version history and optional Git (P); setup from a bundle (P).

Don't: invent features. Anything you think is needed and is not in WANT goes in Result as a
question, not on a screen. No vendor adapters beyond those WANT lists (the owner has asked
about Infor, NetSuite and Autodesk; that is the owner's decision, list it under questions).
No real company names as customers. Do not touch tools/, crates/, connectors/ or WANT.md.

Deliver:
- `docs/designs/kyubi-ui.html` replaced by the new version; the first version kept beside it
  as `kyubi-ui-first.html`; `kyubi-ui-v2.html` left as it is.
- `docs/designs/README.md`, one page: the spine, then a table "WANT item, screen, what you
  see there", then what the mockup shows that is not built yet.
Check:
- Opens from the file system with no console errors; every button either does something or
  is not shown.
- A written walk-through in Result, exact clicks: (1) new site with Ask to "reading and
  sending"; (2) the same from a bundle; (3) a name remapped with its rehearsal and undone;
  (4) a conflict resolved; (5) an uncertain write reconciled; (6) a repository connected and
  a change arriving from it as a proposal. The reviewer follows each one.

## Result

## Review
