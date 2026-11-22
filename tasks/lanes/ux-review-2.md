# UX review 2: the owner's review of the built screens
Status: BUILDING

Branch: main-work/ux-review-2, from main. Never push to main. Web only.

## Why
The owner reviewed the built screens (2026-11-22, via the reviewer): a count still sits on the
Decisions rail item, some screenshots are stale (they show the word "Kyubi" where the logo is
now), regions say "Not available in this version", the fault banner shows on every screen, the
three grounds and the selected state are hard to tell apart, and Learning's right column and
Site's lower half are mostly empty.

## Build (one commit each, pushed)
1. Rail: no number on or beside the Decisions item; the count of waiting decisions stays for
   screen readers and on the Decisions screen itself.
2. No "Not available in this version" anywhere (owner 2026-11-22: "no 'Not available in this
   version': hide what isn't there"): a region, column, sentence or button for a feature Kyubi
   does not have is not drawn. This replaces the older rule (kyubi-ui-design skill, design
   system) that kept such regions in place; both are updated to say so.
3. The fault banner only on Home and Site; elsewhere a small red dot on the Site rail item says
   a fault is open (with the same sentence for screen readers).
4. Depth: the three grounds (page, panel, inset) and the selected state clearly apart, by token
   values only (tokens.css), both themes, contrast checked.
5. Empty areas: Learning's right column and Site's lower half tightened (no invented content).
6. Every built screenshot made again from this branch against the simulated front door, same
   names and sizes; the "before" pictures of ux-polish stay as they were (they are history).

## Don't
Invent data or content to fill space. Change the engine. Change a layout's regions beyond
hiding what is not there and tightening.

## Check
Web type check, lint (stylelint, the style check), Vitest, contrast in both themes; the
screenshots looked at.

## Result
