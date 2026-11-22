# Tag names: group confirm, corrections reaching outputs
Status: BUILT, waiting for review (owner-approved, via the reviewer, 2026-11-21)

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
- T in the future: refused with the reason. T before a tag's current meaning began: the
  names take effect from the acceptance instead, said in the log (decision 5).
- A crash between the two seals: `NamesConfirmed` is sealed first, naming the reviewed draft's
  digest; without the mapping change right after it, it reads as not applied, and recovery
  finds the last change past it.
- Thousands of tags: groups and previews are bounded; one acceptance seals once.

## Result
| Piece | Where | Commit |
| --- | --- | --- |
| `sure_at` per site; Look `name_groups` (Sure, Likely by pattern or machine, Unknown biggest machine first); `ConfirmGroup` bound to the group's tag digest | kyubi-base behaviour, engine-api, role-screen front_door, fake plant | 04a43a65 |
| `NamesConfirmed` (kind 37) sealed before the change, in parts; recovery finds the last change past them | kyubi-context names_confirmed, kyubi-wal tail, mapping_history | 6bb89b4d |
| Tag names screen: Name many at once, fix the past too; one review-confirm-apply hook | web features/model/NameGroups, app/mappingChange | 6a36f863 |
| Fix the past: the context of such a change takes effect from T; a correction that would reorder a meaning falls back to the change's time | kyubi-base run_reload | 8ad09092 |
| Tag names is the Model tab "Names (N to confirm)" (owner: everything about context under Model); the set-up step uses the same parts; the separate page is gone | web ModelScreen, TagsStep, app/NameGroups | this commit |
| Tutorial 038, this file | docs/tutorials/038-name-many-tags.md | this commit |

| What breaks | Test |
| --- | --- |
| A group that changed since shown (count, digest, key) | role-screen `sure_names_are_accepted…` (refused, history unchanged); web "says plainly when a group changed" |
| T in the future | role-screen (refused at review); web (Accept disabled, said) |
| A hostile or damaged `NamesConfirmed` (digest, part, empty tags, control text, T after confirmation) | context `a_damaged_or_hostile_confirmation_is_refused` |
| A crash between the parts and the change | base `a_confirmation_whose_change_never_followed…` |
| A correction that would reorder a meaning | base `a_correction_that_would_reorder…` |
| Thousands of tags | parts of `tags_per_part` (2048), at most `max_parts` (64), texts of at most `text_bytes` (1024): settings in naming-evidence.toml `[confirm]`, checked when a group is confirmed; the role refuses a larger group; groups and previews bounded by settings (`page_items`, `name_preview`) |
| A crash part-way, then the same group again (more trailing parts than one confirmation has) | base `a_confirmation_whose_change_never_followed…` (recovery widens its look-back over them) |

| # | Decision (taken without asking; the safer option) |
| --- | --- |
| 1 | Sure is behaviour's share at or above `sure_at` or a name guess rated High; Likely is the rest with a proposal; a proposal the import's check would still refuse waits with Unknown (it needs a person). |
| 2 | A group is bound by the digest of exactly its tags, not a tag list on the wire. |
| 3 | The covered tags are a new record (kind 37) rather than a change to the mapping change's fixed layout; it is linked by order and by the reviewed draft's digest (the change names the framed bundle). |
| 4 | Fix the past dates the whole snapshot of that change from T: the change holds only that group's names. |
| 6 | The part limits are the site's settings, checked when a confirmation is made; a sealed record has no limit of its own (its envelope bounds it), so a site that changes them still reads what it sealed. Readers look back as far as the parts say, not a fixed number. (Reviewer's hard-coded-limit scan, 2026-11-22.) |
| 5 | A correction that cannot be applied in order falls back to the change's time instead of refusing the mapping (activation never stops on it). |

Proof (rule 16): `python3 tools/affected.py --base origin/main` at 8ad09092: 404 `test result: ok`,
the known kyubi-base Windows-only failure. The web gate then found the Names tab rename in two
specs and two primary actions on the tab (fixed: the groups' Accept all yields to a fault
banner's action, and the table's to Accept all); after that the design-system gate shows the
same 4 failures as origin/main (17 passing), review-layout 15 passing. The first-slice spec fails
here on origin/main too (0 of 8: "a request left Kyubi"), not this lane. origin/main's Cargo.lock
is stale for `--locked` (the web check was run without it).

## Not covered (open)
- No end-to-end output test of a correction: outputs receive the snapshot as they do any
  context change (SQL context tables kept by update rewrite from T; the others receive the
  closed and current rows). A "correction" marker on the record for append-only outputs is a
  follow-up.
- Unknown tags are listed in the group screen and named in the existing table below it; there
  is no new one-at-a-time form.
- T is not checked at review against when each tag's current meaning began; such a correction
  falls back at activation (decision 5).
