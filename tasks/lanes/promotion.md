# Promotion: definitions move dev -> test -> prod through Git; drift; central -> sites
Status: BUILT, rules only (packs, formulas, grammars wait: see Result). Was BRIEF (reviewer for the owner 2026-11-23, pilot; backend only)

Branch: main-work/promotion, from origin/main. Never push to main.
Prompt: `Read rules.md and tasks/lanes/promotion.md on branch main-work/promotion, then build it.`

## Why
A rule, pack, formula or grammar that works on the engineer's test box has no reviewed way to
reach production, and nobody can see whether what runs on a site is what was approved.

## Decided (owner via reviewer)
- The sealed log stays the only write side. Git is the exchange and the audit trail, never the
  source of truth: a file in a repo changes nothing until a person on the site approves it into
  the log.
- One repo per environment (dev, test, prod), or one repo with one branch per environment.
- Promotion is a reviewed commit to the next environment's branch, with the plain-words diff and
  passing tests.

## Target
1. **Export.** For each definition kind (rule, pack, formula, grammar) Kyubi writes the sealed
   version as a strict-YAML file: the canonical text, its definition hash, where it was sealed
   (log, record, chain hash) and a signature by the site's export key (kyubi-security's
   signing, key in the site's secret store). One file per definition, a stable path
   (`<kind>/<id>.yaml`), written atomically. Kyubi writes into a working tree; it never pushes.
2. **Promotion check.** `kyubi promote check <repo> <from> <to>`: for every file that differs
   between the two environments, the plain-words diff (the rule cards, the formula, the grammar
   lines), the signature checked, the definition re-parsed and its tests run. A commit or pull
   request carries that output; CI runs the same command.
3. **Drift.** What a site runs (its sealed log) against what its environment's repo says: each
   definition is in step, ahead (sealed but not in the repo), behind (in the repo, not sealed),
   or changed outside review (hash differs). Behind and changed are Decisions items, each with
   its plain words; nothing is applied by drift detection.
4. **Central -> sites.** Central proposes a definition version to its sites (the existing
   central channel). Each site shows it as a Decision; a local approval seals it into that
   site's log through the existing rule book review; bindings (the site's own values: points,
   thresholds the rule names as bindings) stay the site's, and the diff shows them unchanged.

## Steps (one commit each, `python3 tools/affected.py` once at BUILT)
1. This brief (owner sees it first).
2. The file format and its signature: write and read one definition file, refuse a bad one.
3. Export from the definitions log (all four kinds), atomic, stable paths.
4. `promote check`: diff in plain words, signature, re-parse, the definition's tests.
5. Drift: the four states from the log and a repo folder, as Decisions items.
6. Central proposal to sites, local approval through the rule book, bindings kept.
7. Lock: architecture rule that nothing reads a repo file as a definition without a local
   approval sealed in the log.

## What breaks (rule 14; each a named test in Result)
- Hostile file: oversized, malformed YAML, YAML tags or anchors (strict YAML refuses them), a
  path in an id (`../`), a name aimed at a shell or query, a definition that fails to parse:
  refused with its reason, never applied, never a crash.
- Forged or edited file: a signature that does not verify, or a hash that does not match the
  text: refused; drift reports it as changed outside review.
- Repo unavailable or half-written (a missing file, a branch that does not exist, a working
  tree mid-merge): the check stops with a plain cause; nothing on the site changes.
- Load: a repo with thousands of definitions: export and check are bounded (files, bytes, time
  from settings) and stream; a site with many proposals from central keeps them bounded and
  refuses beyond its budget, saying so once.
- Central or a site goes away mid-proposal: the proposal stays pending; nothing is applied
  without the local approval; a second proposal of the same version is the same Decision.

## Not in this lane
The screens (Decisions UI); pushing to a remote; Git hosting; a merge tool. Git itself is used
by people and CI; Kyubi reads and writes files in a working tree.

## Result
| Step | Commit | What |
|---|---|---|
| 2 file | ec35bbb9 | kyubi-promotion `file`: strict YAML, hash, sealed-at, Ed25519 signature; `a_written_file_reads_back_exactly_and_shows_its_text_as_lines`, `an_edited_text_or_hash_or_a_foreign_key_is_refused`, `hostile_files_are_refused_never_a_crash` |
| 3 export | 89b8f6be, 513264be | `kyubi rules export <tree>`: running rules, `rule/<id>.yaml`, atomic, bounded; `definitions_land_at_stable_paths_and_a_second_export_changes_nothing`, `a_refused_entry_or_an_export_over_budget_writes_nothing`, `an_unwritable_tree_stops_with_its_path`, `the_running_version_is_what_promotion_exports` |
| 4 check | fbf9bd03, 56d3c458 | `kyubi rules promote-check <from> <to>`: rule cards before/after, signature against `to`'s trust list, re-parse; `new_changed_and_removed_definitions_are_said_in_plain_words`, `a_forged_misplaced_or_unparsable_definition_fails_the_check`, `a_missing_tree_or_one_over_budget_stops_with_its_cause` |
| 5 drift | 546c40a0 | `kyubi rules drift <tree>`: in step / ahead / behind / changed outside review, the last two fail as Decisions; `each_definition_is_in_step_ahead_behind_or_changed_outside_review`, `no_tree_means_everything_is_ahead_and_a_tree_over_budget_stops` |
| 6 central | b5fa4097 | `kyubi rules receive <file>`: central's signed rule, site trust list `state/promotion/central-trust.yaml`, sealed as a waiting version; runs only when sent here; binding stays the site's; same offer = same Decision; budget refused once; `a_rule_offered_by_central_waits_for_the_site_and_keeps_its_binding` |
| 7 lock | ff3e0c99 | `nothing_runs_from_a_repo_file_without_a_local_approval`; bounds in rules-runtime.toml `[promotion]` (`promotion_bounds_are_settings`) |
| blocked | | packs, formulas and grammars are files on disk, not sealed in the definitions log: nothing to export or drift against. Owner to decide: seal them first, or promote them as files |
| not done | | Decisions queue (no backend one exists: drift and receive fail with the item's words); delivery of central's file to a site (Git or the central channel, which carries no rules today) |
| affected (base origin/main, 112 crates, head 1bab8350) | | fmt, clippy, architecture ok; 2 failed: the storage refusal, and `a_package_that_stops_before_answering_says_how_and_why` (timing under load: its stderr words missing; passes 3 of 3 alone; untouched by this lane) |
