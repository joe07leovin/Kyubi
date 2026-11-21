# Standard site templates: start a site from a pack
Status: BUILT (owner-approved, via reviewer 2026-11-21)

Branch: main-work/templates, from main. Never push to main.
Prompt: `Read rules.md and tasks/lanes/templates.md on branch main-work/templates, then build it.`
Windows, Linux and macOS equally.

## Why
docs/designs/install-devops.md §6: a template pre-fills the set-up Form (schema, ontology,
machine kinds, typical sources and outputs, starter rules off, optional starter stack). The
Form and the first-run wizard show "Start from a template" as not in this version.

## Covers / does not cover
Covers: template packs (data, open list) shipped for Water and wastewater, Packaging line
(PackML), Discrete machining (MTConnect), Utilities and energy, Buildings (BACnet), Empty, with
sample names only (EXAMPLE); a customer's own templates beside the configuration; the Form's
Name step "Start from" (v27 greenfield.html) and the first-run card; the template carried into
the draft and shown in the steps that use it.
Not here: switching starter rules on (Rules lane), editing levels or machine kinds in the draft
(`schema_shape`, refused today: known hole), the deploy bundle itself (role-deploy exists).

## Build on
Pack discovery and bounded reads of kyubi-context (schema and naming packs), the schema,
naming and dictionary packs in context/, the deploy starters in deploy/starters (historian,
dashboards), the rules language parser (kyubi-rules-lang) to check starter rules, the package
card format (picture and tags) from the screens API lane, the set-up draft and its edits
(engine API, role-screen), the Form's ChoiceCards.

## Build (each step pushed)
1. Template packs: `context/templates/<id>/template.toml` — id, label, description, card
   (icon, tags), schema, naming, ontology, machine kinds with measures, typical sources and
   outputs (adapter ids), starter rules (rules language text, off), optional stack (deploy
   starter ids), sample names (EXAMPLE). Loader and checks in kyubi-context: every reference
   exists (schema, naming, ontology, starters), rules parse, sizes bounded; a broken pack is
   left out with a logged reason. A site's own folder `templates/` beside the configuration
   adds or overrides by id. Six shipped packs; a test loads every one.
2. Engine API: `SetupChoices.templates` (id, label, description, card, schema, machine kinds,
   typical sources/outputs, starter rules count, stack, samples); edit `SetupEdit::Template { id }`
   sets the draft's template and its schema (Empty clears them); the draft carries `template`
   and the chosen `stack`. Role-screen, fake engine, contract samples.
3. Form: Name step "Start from · templates · N" as ChoiceCards (picture, label, what it holds),
   optional stack below; Schema step shows the template's machine kinds; Sources and Outputs
   offer the template's typical adapters first; Check lists starter rules (off). First-run
   step 3: "Start from a template" becomes a real start (opens the Form on Name).
4. Screenshots light/dark, both sizes; Vitest and the Cypress gate; tutorial.

## What breaks (rules 14)
- Hostile pack: unknown references, oversized, a rule that does not parse, unknown fields: left
  out with a reason, the others load.
- A site template with the id of a shipped one: the site's wins, said in the log.
- Load: 200 site templates load within the page budget (time in Result).

## Settings, not code
Packs are data; the template folder beside the configuration; limits (pack bytes, packs) in
config/screens.toml.

## Don't
Touch kyubi-core or the contract crates. A second pack loader. Real plant names (samples only).

## Check
`python3 tools/affected.py`; pack tests; port tests; Vitest; Cypress gate; tutorial followed.

## Decisions taken as the safer option
- Starter rules ship in the pack and are shown, never switched on here (Rules lane).
- Machine kinds of a template are shown, not written into the draft: the draft refuses shape
  edits today (`schema_shape`, known hole).
- Starter rules are sentences (`kyubi rules draft` input), not rule documents: a rule document
  needs the site's rules pack and dictionary, which a template cannot know.
- The configured context folder is the schema folder; templates/, naming/ and dictionary/ are
  read beside it, as in the shipped context/.
- The deploy folder lookup moved from role-deploy to kyubi-base (`deploy_folder`), shared by
  the deploy role and the screens (one copy).
- A template edit must name an offered template with its own schema; a stack only that
  template's starters (refused otherwise).
- Two adapter names in the merged screens-API code (a fake card tag, a test adapter id) broke
  `shared_layers_have_no_adapter_knowledge`; fixed here.

## Result

| Step | Commit | What |
|---|---|---|
| 1 | 0487f200 | six packs in context/templates; kyubi-context `site_template` (load, checks, override) |
| 2 | 012dd9f6 | `SetupChoices.templates`, draft `template`/`stack`, edits `template`/`stack`, fake, contract |
| 3 | d7c0fb73 | Name step cards + stack; Schema kinds and samples; typical adapters first; Check lists rules; first-run card; tutorial 035 |
| 4 | (this) | pictures setup-1-templates.built-* (light/dark, both sizes); Cypress gate step |

| Check | Result |
|---|---|
| kyubi-context, role-screen, role-deploy, engine-api, front-door, screen-reads tests | all pass (24 result lines ok) |
| `site_template`: shipped load, 6 hostile left out with reasons, own replaces shipped | pass |
| port test: shipped + own offered, broken left out, wrong schema/stack refused, draft holds template and stack | pass |
| adapter_agnostic | pass |
| clippy -D warnings, fmt | clean |
| Vitest | 27 files, 179 passed / 4 skipped; lint, tsc clean |
| Cypress gate | written for the laptop (binary not downloadable here) |
| Affected run (head 79bbb167, 763 s) | 42 files, 7 touched, 41 affected; fmt, clippy, architecture ok; tests: only `run_kokonoe::tests::collector_delivery_follows_synced_appends_without_reopening_or_waiting_for_acked` (expected storage refusal); web: only the Cypress binary missing |

| After the core split (main merged, head b60a9459, 589 s) | Result |
|---|---|
| merge | main's own fixes of the two adapter names taken; the fake engine's templates restored; deploy folder used from kyubi-base directly (no re-export) |
| fmt, clippy, architecture | ok |
| tests | only `collector_delivery_follows_synced_appends_without_reopening_or_waiting_for_acked` (expected storage refusal) |
| web | Vitest passes; Cypress binary not downloadable here |
