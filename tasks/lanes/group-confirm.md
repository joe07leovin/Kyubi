# Tag names: group confirm, corrections reaching outputs
Status: BRIEF, building (owner-approved, via the reviewer, 2026-11-21)

Branch: main-work/group-confirm, from origin/main. Never push to main.

## Goal
Confirming thousands of tag names is a few clicks, each one sealed with exactly the tags it
covered; a correction can fix what outputs already received, from a time the person picks.

## The screen (one screen, NOMOS: one job, the next decision is the largest thing)
| Group | What | Action |
| --- | --- | --- |
| Sure | proposals at or above the site's threshold (`sure_at`, a setting) | **Accept all**, previewed (count and the first names) |
| Likely | the rest that have a proposal, grouped by name pattern ("VSD*_SPEED → drive speed") or, when alone, by machine; each previewed with its count | one click per group |
| Unknown | no proposal | one at a time, biggest machine first |

Every acceptance is one sealed mapping change and one sealed `NamesConfirmed` record listing
the tags it covered (device and address), the group's label and, when ticked, "fix the past
too" with its time T.

## Corrections
"Fix the past too" (a tick and a time T): each output gets a correction from T. Outputs that
can rewrite rows (SQL context tables kept by update) rewrite them; the others receive a
correction record (what changed, from when) in their stream.

## Build (one push each)
| Step | What |
| --- | --- |
| 1 | `sure_at` per site (naming-evidence.toml `[confirm]`, default the pack's high mark); Look `name_groups`: sure, likely groups (pattern, else machine), unknown by machine size; previews bounded by settings |
| 2 | `ConfirmGroup { group, tags, fix_past_from }`: confirms exactly those tags if the view still groups them so (else Conflict); seals `NamesConfirmed` (kind owned by kyubi-context) then the mapping change |
| 3 | Web: the Tag names screen as above; Vitest and Cypress |
| 4 | Corrections: a sealed correction from T reaches every output; SQL context tables rewrite, others receive the record |
| 5 | Tutorial (rule 12), proof (rule 16) |

## What breaks (rule 14)
- A group that changed since it was shown (a tag moved, a proposal changed): refused, nothing kept.
- A group naming a tag it does not hold, or a hostile label: refused.
- T in the future, or before the tag was first seen: refused with the reason.
- A crash between the two seals: `NamesConfirmed` is sealed first, naming the new mapping's
  digest; without a following mapping change with that digest it reads as not applied.
- Thousands of tags: groups and previews are bounded; one acceptance seals once.
