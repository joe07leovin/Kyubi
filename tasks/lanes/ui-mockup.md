# Side task — one coherent UI mockup
Status: BUILT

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
Changed: `docs/designs/kyubi-ui.html` rewritten (one file, no framework, no network, one palette
from home-export, one definition per function); first version kept as `kyubi-ui-first.html`;
`kyubi-ui-v2.html` untouched; `docs/designs/README.md` (spine, WANT item → screen table, not built).
Check: opened from file:// in Chromium (Playwright): 0 console errors, 0 page errors. Every visible
button, link and tab clicked one at a time across 43 screen states (881 clicks); each changes the page, except
clicking the item that is already selected (current tab, current nav item, open list item). The
six walk-throughs below were run by script exactly as written.
Spine: find · read (In) → understand (Model) → decide (Approvals) → send (Out) → act (Rulebook);
nav, Home cards and the six setup steps use it in that order. One verb: Promote (signed as rN).

Clicks from "New site" to "reading and sending": form 5, from a bundle 5, Ask 6 (5 without
the sentence). Typing is not counted.
1. Ask: New site → With Ask → type "Like Site A, but send to the plant database only." → Send →
   Yes to Ask’s proposal (the last one, in the Ask panel) → Yes, the code matches →
   Promote · signed as r31. Home: Site E "Reading and sending", Bundle 1, Out has the plant
   database only. (Form: New site → With the form → Yes, the code matches → Yes to all 5
   answered → Promote · signed as r31.)
2. Bundle: New site → From a bundle → Bundle 12 · Packaging → Yes, the code matches →
   Promote · signed as r31. Home: Site E runs Bundle 12; names, asking devices and writes wait
   on "things need you".
3. Remap (Site A): Model → Remap on the DB12.TT3 row (Outlet temperature) → It means: Product
   temperature → Correction → type a why → Propose · goes to Approvals with its rehearsal
   (rehearsal shown: 8,412 past readings …) → Promote · signed as r31 (Bundle 13) → Undo (Recently
   promoted) → Undo · promotes Bundle 12 again, signed as r31. Model shows Outlet temperature again.
4. Conflict: Approvals → Bowl temperature high limit on F-201 → Both → Promote · signed as r31.
   History "kept both"; Model › Limits shows 44 °C, 42 °C on F-201 as a local addition.
5. Uncertain write: Rulebook → Reconcile (B-1910 row of R-033) → It went through → Seal the
   decision · signed as r31. Run reads confirmed, decided by r31. (From Home: Reconcile → …, 3.)
6. Git: Settings → Versions and files → Connect a repository → Connect → line-2-plc.toml (read-only
   preview) → Open in Approvals (change from the repository: poll 1000 → 500 ms, with rehearsal)
   → Promote · signed as r31. In › Sources shows Line 2 PLC at 360 /s.

Questions for the owner (not on screen, or shown as an assumption):
1. Infor, NetSuite, Autodesk profiles: in the adapter library now, or after the first pilot?
   (Left out.)
2. "Yes to all answered" in setup: one click accepts every evidence-backed answer. Keep it, or
   one Yes per step (form becomes 9 clicks)?
3. Does promoting a site's first bundle need two people, like rules? Shown with one.
4. Do names, remaps, limits and layouts need one promoter or two? Shown: one; rules, write
   policies and spreadsheet writes two.
5. Undo of the head-office Bundle 12 is shown as one click for a site person. Should a site be
   able to step back a bundle head office promoted, or only refuse the next one?
6. Where does "still to send" belong for a source (the gap list puts health under In)? Shown only
   for destinations; sources show "sealed through".
7. Who may approve a range for asking devices, and is it a bundle change (promoted) or a site
   setting? Shown as promoted by r31.
8. Sharing words with us (2a3a5) is in Settings › Versions and files; is that the right place?
9. Bundle numbering: one counter per site (shown), or one shared line across sites?
10. The plant computer pairing code and the 10-second recipe health check are invented details.

## Review
