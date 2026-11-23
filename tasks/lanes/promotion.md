# Promotion: definitions move dev -> test -> prod through Git; drift; central -> sites
Status: BRIEF (reviewer for the owner 2026-11-23, pilot; backend only)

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
