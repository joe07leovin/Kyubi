# Set up a site, the Form: add an adapter and a source end to end from the screen
Status: BUILT (v27 screens, review round 3 approved with two fixes, 2026-11-20); waits for the reviewer's laptop run
Brief: (owner 2026-11-18: "we go first with the form"; shown to the owner before build;
secrets typed in the Form, owner 2026-11-19: "like MQTT Explorer does")

Branch: main-work/setup-form, from main after part B (Review 2) merges: it reuses the shell,
the shared parts (docs/designs/kyubi-ui-components.md) and the state approach.
Prompt: `Read rules.md, .claude/skills/kyubi-ui-design/SKILL.md and tasks/lanes/setup-form.md on branch main-work/setup-form, then build it.`

## Goal
v26's "Set up <site>" in Form mode (docs/designs/kyubi-ui-v26.html#setup, "Open Form"): six
steps, Name, Schema, Sources, Tag names, Outputs, Check and sign. Proof: the plant engineer
sets up his plant through the Form alone (Sparkplug adapter, his broker, his tags named, one
output, signed, live) without a command line or a config file. Ask mode stays a region with
"not available in this version" and its "Open Form" switch.

## Design (engine side)
- One set-up draft per site, held by the engine (sealed like any draft), never in the browser.
  Each step edits the draft; nothing touches the running configuration until "Sign and
  start". The draft survives a reload and a Kyubi restart; two people editing it get the
  stale-view refusal already used for mapping (digest check).
- Every step calls what the command line already does, through the front door's empty
  `setup` port: package review and install, connection template, setup draft validation
  (the adapter's declared setup fields), credential references, certificate creation and
  trust, connection test, browse, mapping guesses, destination template, connections review
  and apply with its confirm digest. No second copy of any of that logic.
- Forms are drawn from data: each adapter package declares its setup fields (connection_setup);
  the screen renders them generically. No adapter, vendor or field name in the web code.
- Secrets are typed in the Form, like MQTT Explorer (owner 2026-11-19), into a password field
  declared as secret by the adapter's setup fields. The value goes once, over the front door,
  straight into a secret store behind the existing credential port; the draft, the settings,
  logs and every later screen hold only the reference it returns. The value is never sent back
  to the browser (the field shows "stored, changed <time> by <who>"), never in a draft or a log.
  Change and remove are one action each; the sealed log records "secret <name> changed by <who>",
  never the value. Secret store providers, chosen by settings, behind one port: Windows protected
  storage (DPAPI) on Windows, an encrypted file with an OS-protected key on Linux and macOS; vault
  and Kubernetes secrets later as further providers, no change to the Form. The existing env:
  references keep working beside it. Typing a secret into a field not declared secret is
  refused and nothing is stored.
- "Sign and start" applies the reviewed draft exactly as reviewed (digest), records who and
  when, starts collection, and lands on Sources with the new source Reading.
- Data key per line: [API] front door returns it now; [ADD] Kyubi has it, add it to the setup
  port with tests; [LATER] feature missing, region kept, "not available in this version".

## Layout (owner 2026-11-19, after checkpoint 1)
A full page (its own address; Close at top right returns home and keeps the draft), laid out
like Visual Studio's setup dialogs and the NOMOS layout rules in the skill: one narrow step list
on the left that is both progress and summary (done steps: tick and the chosen value in one
line, clickable to edit; current step marked; later steps plain), the current step only on the
right with Back / Continue at its bottom right. No separate "so far" panel, nothing shown twice,
no cards; one thin rule between list and form. "Start from a template" and "Ask instead" at the
foot of the step list. Check and sign shows the full summary on the right. Dialogs only for
small one-shot changes later (add one output, change a password).

## UI fixes across every screen, before step 2 (owner 2026-11-19, live preview)
1. Ask does not toggle: the Ask button opens and closes the panel every time (test: click twice,
   keyboard twice).
2. Small screens first: design and check at 1280x720 and 1366x768 (plant laptops and panel PCs
   at 125 % scaling), then 1440. A compact density from tokens (type one step smaller, 4 px
   spacing steps, tighter table rows), no fixed widths, the side navigation narrower with labels
   under icons, nothing scrolls sideways. Screenshots of every screen at 1280x720 beside 1440;
   bloated at 1280x720 is REDO.
3. Small pictures, minimal: each adapter package carries its own single-colour line icon (SVG,
   ~24 px) declared in its manifest beside its setup fields; the screen draws what the package
   brings, a plain generic icon when it brings none. Machine types the same, from the ontology
   pack. No vendor logos or icon lists in web code. Engine side: the manifest field, its size
   limit and SVG safety check (no script, no external reference) with tests.
4. Operator words only: no system wording ("stored locally", "kept by Kyubi", file or folder
   names); every label and line says what matters to the person at the screen. Review all
   screens' text.
5. One way to show a name, everywhere (owner: "naming is not uniform, way confusing"). Today
   the Model screen mixes raw tag paths (CSGroup/Burnaby/PLC1/GAA3/TAC1/PV), machine-made
   slugs (water-pressure-pv), labels and column headers in different styles. Rule for every
   screen (Sources, Model, Form, Approvals): the primary text is the readable name built from
   the model ("MAA1 · Water pressure", machine then measure, sentence case); the raw source tag
   is secondary, small, mono, one line, under or beside it; slugs and internal keys never shown.
   One column order on every table (name, value with unit and age, quality, source tag). A tag
   with no confirmed name shows its guess marked "suggested" with its confidence, never a slug.
   The naming lane (main-work/naming-evidence) owns what the names are; this item owns how they
   look; both use the same name component.
Then post the screenshots for the owner (1280x720 and 1440, live plant data where possible on the
reviewer's laptop) and continue with step 2.

## Screens v27 (owner 2026-11-20; supersedes "Layout" and "UI fixes" above where they differ)
Agreed screen by screen: docs/designs/v27/ (README lists each screen and its one job) and the
NOMOS dial tokens in docs/designs/kyubi-design-system.md. This pass is web only: no change to
crates (the core split owns them today); where a screen needs data the engine API does not
return yet, use the fake engine and list the missing field in Result.
1. Tokens: replace web/src/styles/tokens.css values with the dial tokens (grounds, inks, edges,
   markers; light and midnight dark). Tonal box borders; selection and alarm as a 2px inner left
   line. No raw colour in a component.
2. Shell: 64px rail with icon + short label (Home, Site, Model, Rules, Decisions, Settings at the
   bottom); top bar one row (crumb, box name, Ask). "Viewing as" and Log out move to Settings.
3. Site screen (site.html): each source its own box and its own arrow into the Kyubi box (model,
   rules, sealed log, sealed vault), each output its own box and arrow out; each arrow carries its
   own state (flowing, stale, down) and rate. Machines below; selected box detail on the right.
4. Source detail (source.html), opened from an In box.
5. The Form (setup.html?step=1..6, and step=33 for an adapter being set up): the six steps as
   drawn: Name; Schema (how Kyubi exposes the site: starter, editable levels, machine types);
   Sources (this site's list, Add a source always there: network suggestions with one Add each,
   NuGet-style adapter cards from package manifests; settings open in place, Test, Add to site);
   Tag names; Outputs (same shape, 'used by your other sites'); Check and sign (one group per
   step with Edit). Live / reconnects marked per field, TLS with system certificates (file
   optional). Labels above inputs (design system).
6. Adapter icons: each package ships one single-colour line icon as data; the web shows it and
   falls back to a neutral icon. None baked into web code.
Home (Nexo), Model (Plant explorer tree, Ontology graph) and Decisions are the next pass; leave
their current screens as they are.
Proof: screenshots at 1280x720 and 1366x768, light and dark, of each screen above, beside the
v27 file; affected run (web checks) passes.

## Site templates (owner 2026-11-19: "keep a form as a saved template for rapid onboarding")
- "Save as template" from a signed draft; "Start from template" for a new site. A template is the
  draft with per-site values left as blanks: the adapter's field declaration marks per-site
  fields (address, host, certificate, every secret); everything else is kept, with the schema,
  outputs and the site's naming corrections as a naming pack. Secrets and certificates are never
  in a template.
- Templates are versioned and signed like settings; a site records the template and version it
  started from. Sharing through Nexo and "update sites from v2" wait for the multi-site screens.
- Tests: a template never contains a secret or per-site value; a site from a template differs
  from its source only in the filled blanks; a template from an older adapter version is
  refused with the reason.

## Owner checkpoint
After step 1 is on screen, stop and post a screenshot beside v26 for the owner to tweak; build
steps 2-6 after his answer, screen by screen.

## Checklist (v26 Form, each line done with a screenshot crop, or why not)
Shell: stepper with the six steps and each step's "what is missing" hint (v26: "type the
site's name", "pick a schema", "upload the file", "accept the comparison with the standard").
1. Name: "Site name" field (e.g. Cork packaging). [ADD: site name into the draft]. "Or let me
   fill every step: my plan for ..." and "Review proposed setup" [LATER: Ask].
2. Schema: cards for the standard schemas Kyubi ships and the company schema in use, each with
   levels and "How a value is named" example [ADD: list schema packs and their levels];
   "Upload a schema": file upload, then "Levels, in order", "Machine types and their
   measures", and the comparison with a chosen standard (ISA-95 / ISA-88 / ISA-5.1): "Same
   thing, different word", "Extra in yours", "Missing in yours", "Accept the comparison";
   "Nothing applies until you accept" [ADD: parse the uploaded schema with the existing
   context-schema reader; the level comparison is new, small, generic, data-driven].
3. Sources:
   a. Where Kyubi runs: this computer, online [API]; "Another plant computer" with a pairing
      command [LATER].
   b. Discovery: "Range", "Approve and listen", "Never ask" list, devices heard or found
      [ADD if discovery results are stored; else LATER, region kept]. "+ New source" by name
      always works.
   c. Per source: adapter choice rows (name, what for, Installed / Available, "Best fit" when
      Kyubi has a reason, "Why this adapter?"), "Show all N adapters", "Add an ingress
      adapter" opens the library [ADD: installed and available adapters with versions].
   d. Library dialog: "From the library" cards with Install; "Upload your own package":
      adapter name, package file, "A signed adapter package. It shows as installed once the
      runtime accepts it.", "Add adapter" [ADD: package upload goes through the existing
      review (digest, manifest, declared network use) and install; refused packages say why].
   e. The adapter's form from its declared setup fields: "Address and port", or "Where Kyubi
      listens, and the token", or "Endpoint and login"; "More settings" [ADD].
   f. Security, when the adapter declares it: "Kyubi's identity for this source" (Create, Save
      the file), "The device's identity" with its fingerprint, "Yes, trust it" / not trusted
      [ADD where the adapter supports certificates].
   g. "Test": "Reads a sample. Never writes."; Reading N points; "Waiting for the device
      owner" with the owner's steps and "test again" [ADD: connection test].
   h. "Choose points": Browse, groups with counts and checkboxes [ADD: browse].
   i. "Read the rest the same way" after the first device reads [LATER].
4. Tag names: the naming table with Kyubi's guesses, "Patterns Kyubi sees", "Apply the
   pattern", Undo, "Confirm selected", "Confirm all the sure ones" [API: the Needs naming
   parts from part B, reused, not rebuilt]; "What the files said", "Ask someone", "Record the
   answer" [LATER].
5. Outputs: destinations table (Destination, Address, Used by, State), "Add output", "Send
   with" adapter rows like 3c, the destination's form from its declared fields, "It sends once
   you sign.", Remove [ADD: destination template and draft].
6. Check and sign: table Part / Your setup / Chosen by, every step summarised; "Sign and
   start" ("Creates Bundle 1, signed by you." becomes "Applies this setup, signed by you." until
   bundles exist [LATER bundles]); "Change something" returns to the step [ADD: review digest
   and apply].
What breaks (tests): every step with its empty, error, stale and full state; a refused
package; a wrong address; a test that times out; a device that never accepts Kyubi's
identity; two people editing one draft; reload mid-way; Kyubi restart mid-way; sign with a
stale review; a secret typed into a field not declared secret (refused, never stored); a secret field
stored, changed and removed, the value never returned and never in a draft, settings or log;
the secret store unavailable (step refuses with the reason); keyboard only
through all six steps; the engineer's path end to end on the simulator (Sparkplug once the
reader exists, else MQTT JSON).
Check: as part B (web checks, cargo checks, uncropped screenshots beside v26), plus the end to
end path recorded step by step in Result.

## Result

### Checkpoint 1: shell and step 1 (Name), 2026-11-19
Built: the Form shell (six steps, each step's "what is missing" hint, "<site> so far" beside it)
and step 1 over an engine-held set-up draft; Ask kept as a region ("not available", Open Form).
Steps 2-6 show their place, "Not available in this version." and a disabled Continue.

Engine: the front door's empty set-up port is now built. `LookQuery::SetupDraft` returns the
draft and its digest; `SetupChange` carries a `SetupEdit` (site name) reviewed on that digest
and applied by an engine-owned job after its access record is sealed. One draft file per site
in the state folder (`setup-draft.json`, written atomically, one writer at a time), so it
survives a reload and a restart; it never touches the running configuration. The edit rule
(trim, non-empty, one line, length from `cell_bytes` in screens.toml) lives once in
kyubi-engine-api and is used by the engine and the simulator. The mapping review's pending /
expiry / seal-then-job code is shared, not copied: a review now records its group and is
applied only through it. Web: TextField (Login uses it too), StepList, StepProgress, added to
kyubi-ui-components.md first; the review-apply-wait helper moved to app/change.ts for Naming
and the Form.

Screens, 1440 x 1000, uncropped, beside v26 (Ask closed): `setup-form/checkpoint1/`
form-step1-light.png (real kyubi, first-slice folder), form-step2-after-name.png,
form-step1-dark-simulator.png (fake engine: its fixture fault banner is expected),
v26-setup-form.png.

Questioned in v26, for the owner:
1. Ask / Form switch: v26 puts "Switch to Ask chat" at the foot of the side panel; I put Ask |
   Form as view tabs at the title's right so the mode is visible before scrolling. Keep or move?
2. "Technical rationale" became "Why this step" (an operator's words); same content.
3. Unnamed title: v26 invents "Site E"; I show "Set up a new site" / "The new site so far".
4. The plan ("Or let me fill every step") and the side's "Suggested: ..." lines are Ask's
   proposals [LATER]; the plan region says so, the side lines are left out, not invented.
5. Site name field capped at the reading measure (70ch) instead of the full panel width.
6. Added under the field: who kept the draft and when ("Kept by Kyubi. Changed by <who>,
   <time>.") so a second person sees the draft is shared and not theirs alone.

Load and security (rules 14) for this path, each with its test:
- Stale draft / two people: the second review on an old digest is refused `conflict` before
  any review; a reviewed edit applied after another one fails `conflict`, nothing stored
  (two_people_on_one_draft_..., SetupScreen "refuses an edit on a draft someone else changed").
- Hostile name (empty, two lines, control/escape characters, longer than cell_bytes, no
  person): refused `invalid_request` / `unauthorized`, file not written; SQL- or path-looking
  text is only text, kept as typed, never run (hostile_names_are_refused..., views.rs
  setup_tests). Wrong resource `not_found`, no edit `unsupported`.
- A review applied through another group, or by another person: `unknown_review`
  (a_review_is_applied_only_through_the_group_it_was_made_in, two_people_...).
- Audit: the apply's access record is sealed before the draft is written; refused audit means
  no change (a_site_name_is_kept_..., existing seal path shared with mapping).
- Restart / reload mid-way: same draft after a new engine on the same folder (a_site_name_is_
  kept_by_the_engine_across_a_restart...; SetupScreen "after a reload or a restart").
- Damaged draft file: `unavailable` and one log line, never shown as empty (a_draft_file_...).
- Bounded: one draft per site; pending reviews bounded by `reviews` and expire by `review_ms`.
- Keyboard only through step 1 (SetupScreen "can be done by keyboard alone").
Not yet (steps 2-6 and secrets): schema packs, sources, secret store, outputs, sign, templates.

Checks run here (Linux cloud builder): cargo test kyubi-engine-api, kyubi-front-door, kyubi-bin
front_door (19 passed, 5 new); web: tsc, eslint, stylelint, vitest (112 passed, 8 new),
build. tools/affected.py (5 crates: kyubi-bin, kyubi-engine-api, kyubi-front-door, kyubi-nexo,
sealed-link): fmt ok, clippy -D warnings ok, architecture ok; kyubi-engine-api, kyubi-front-door,
kyubi-nexo, sealed-link tests all pass. kyubi-bin: the same 16 tests fail in this cloud
container on unchanged origin/main and on this branch (diffed, identical): DuckDB for Python
missing, adapter package tests that need built packages, the log refusing the temp storage.
The laptop run is still owed for those. web: tools/checks.py web not run here (no Cypress
desktop libraries); its parts (tsc, lint, stylelint, vitest, build) were run one by one.
Real kyubi on the first-slice simulator: tutorial steps followed, output as written.
Tutorial: docs/tutorials/setup-form.md.

### Checkpoint 2: step 1 rebuilt as a full page (owner REDO of checkpoint 1), 2026-11-19
Built to the Layout section, the skill's "Layout, the NOMOS way" and the design system, which
win over v26:
- Full page at #/setup; the frame (rail, top bar) stays. Title row: "Set up <site>" with Close
  at the top right (back to Home, the draft kept), in the same place as Home's New site. Under
  the title, the draft's one status line: kept by Kyubi, Close keeps it, who changed it last.
- Left: one narrow step list, progress and summary in one (done: tick, title, chosen value,
  opens to change; current: marked, with what it still needs; later: plain). At its foot,
  Start from a template and Ask instead (each opens on the right as "not available in this
  version" with Back to the steps). One thin rule between list and step; no cards, no boxes.
- Right: the current step only. Its title, the question, Why this step on demand, the field,
  then Back / Continue at the bottom right (one primary). A newly opened step takes the focus.
- Removed as shown twice or decorative: the "so far" side panel, the Ask / Form tabs, the
  plan region ("Or let me fill every step", now Ask instead), the hint beside Continue (the
  list carries it), the sub-line that repeated what the steps are.
- Labels in sentence case everywhere (the one label rule in app.css; design system updated);
  `--label-tracking` removed.
- Viewing as: a real role picker. The door answers `LookQuery::Viewer` itself (person, role,
  every role in its settings) from the caller it identified; no engine is asked. Other roles
  are listed but cannot be chosen: a role comes with its own login. Log out sits beside it.
  Test: the_door_says_who_is_asking_and_the_set_up_draft_round_trips_over_the_listener (also
  set-up review/apply/stale/hostile over the real listener).
- StepProgress removed; StepList rewritten; inventory updated (StepList, TopBar).

Screens (real kyubi on the first-slice simulator, 1440 x 1000, uncropped), in
`setup-form/checkpoint2/`: home-light.png beside step1-light.png, home-dark.png beside
step1-dark.png, step2-after-name.png, ask-instead.png.

For the owner:
1. Step title size: the page title (32) stays the largest; the step title is 24. Should the
   current step's title be the focal point instead (page title smaller)?
2. The done tick is green (confirmed). Keep, or neutral ink with only the accent on the current?
3. Start from a template / Ask instead are link-style buttons at the list's foot; they open a
   "not available" page on the right rather than being greyed out, so the reason is readable.
Proof (rule 16), cloud builder, `python tools/affected.py --base origin/main-work/setup-form`
(kyubi-bin, kyubi-engine-api, kyubi-front-door, kyubi-nexo, sealed-link): fmt ok, clippy
-D warnings ok, architecture ok; tests: all pass except two kyubi-bin tests that fail the same
way on unchanged main in this container (collector_delivery_follows_synced_appends...: the log
refuses this container's temp storage; parquet export: DuckDB for Python not installed). Web
gate: install, type check, lint, build, 117 component tests, built-file, licence and advisory
checks pass; its Cypress step cannot run here (the Cypress browser download does not complete).
In its place, Playwright with axe on the set-up page, step 1 empty and typed and step 2, light
and dark: 0 contrast violations, exactly 1 primary action each. The laptop run owes the
Cypress step and the two container-only tests.

### Checkpoint 3: steps 2 to 6, 2026-11-19
Owner's changes to checkpoint 2: short steps (Name, Schema, Outputs, Check and sign) are one
block of the list and the step, 1,100 px at most, centred in the content (`--setup-block`); wide
steps (Sources, Tag names) use the full width. Schema text: where the site's context is stored.
Times in a sentence are 24-hour without seconds (`en.at24`; the fault banner's short clock too);
evidence times keep their seconds.

Built, each step on the engine-held draft through the set-up port (review on the draft's digest,
apply after the sealed access record):
2. Schema: every selectable pack of the configured schema folder (abstract packs never) with its
   levels by the pack's own headers, how a value is named (its template over its column
   examples) and "In use here"; a chosen pack must be one offered. [ADD] list done; upload and
   the comparison with a standard: "not available in this version" (not built).
3. Sources: where Kyubi runs (this computer, from the engine) [API]; another computer and
   discovery kept as "not available" [LATER]; a source by name on an installed package (choice
   cards); its form drawn from the package's declared field kinds (text, endpoint, number with
   unit and bounds, decimal, yes/no, choice; optional ones under More settings); a secret field
   (declared `reference`) typed once into a new local secret store; Test ("Reads a sample. Never
   writes.") and Choose points (browse, a table to tick), both through the same template, review,
   probe and discover code as `kyubi connections` (extracted, not copied; the CLI prints through
   a callback). Not built: the library dialog and package upload, certificates (3f), "read the
   rest the same way".
4. Tag names: the Needs naming parts from Model, moved to app/Naming.tsx and used by both, on
   the same engine view. Not built: guesses for the points chosen in the set-up before they are
   first read (they appear once the signed sources read), "what the files said", "ask someone".
5. Outputs: the same ConnectionStep for sending packages (every installed sink; a delivery
   package declares no read-side setup capability), Check settings (validates, never connects).
6. Check and sign: Part / Your setup / Chosen by (who last chose each part) / Change; Sign and
   start applies the draft's sources and outputs through `connections apply`'s path
   (`apply_candidate`, shared with the CLI): tests again, reviews again, stores the desired
   revision; outcome and cause kept on the draft; once applied, "See the sources reading" is the
   primary action. Refused until named, schema chosen, a source, and every connection's test
   passed with its current settings.
Secret store: crates/kyubi-security/src/secret_store.rs. ChaCha20-Poly1305 (ring 0.17, already
in the build through rustls; now also a direct dependency of kyubi-security: decision for the
owner per rules 15), one file per secret, the name bound into the seal, an owner-only key file
and folder (kyubi-fs), registered in the one credential resolver as `kyubi:` at the composition
root (crates/kyubi-bin/src/secrets.rs). Windows DPAPI is not used: on Windows the key file is
protected by the existing owner-only ACL; a DPAPI provider is still owed. Change and remove are
one action each; the log line is "secret <field> of <source> changed by <who>", never the value.

End to end on the real `kyubi` (first-slice folder, a second MELSEC simulator, the MQTT loopback
broker, the MQTT JSON package installed): named Cork packaging, isa95, source press-2 browsed (4
points) and read a sample, output corporate-uns checked, signed and applied. press-2 Reading;
corporate-uns link up, 2,872 records acknowledged by the broker's own consumer, press-2 among
them. A first run with a broker login stored in the secret store: the running package sent it
and the test broker (which takes no logins) answered NotAuthorized; the typed password was in
no file of the site folder in plain text. Screens: `setup-form/checkpoint3/` 1-name to
7-sources-after-sign, 2-schema-dark.

Not done, for the owner:
- The signed site name and schema are kept in the draft but not applied to this Kyubi
  ([edge] site needs an id, `[context]` has no settings owner yet): Sources still says the
  configured site. The next piece of this lane.
- After signing, the source started reading without a restart; the output's delivery was seen
  after a restart (whether a running collector starts a new destination live is not confirmed).
- The Sources screen shows an output delivering as "Not set up": it reads a status field this
  package leaves empty while its link is up (a part B mapping, not this lane).
- Site templates (save, start from) are not built; "Start from a template" says so.
- Discovery, another computer, library and upload, certificates, the schema comparison, guesses
  before first read, Ask: regions kept with "not available in this version".

Tests (rules 14): engine (kyubi-bin front_door::tests::setup, 9): restart; two people; hostile
names; review only through its group; damaged draft; schema offered and kept; a source from the
package fields with its secret only in the store (and nowhere else in the state folder), changed
and removed with the source; a test or browse that cannot reach the device keeps its cause and
changes no configuration; signing refused until complete, a failed apply kept with its cause.
API (kyubi-engine-api, 8): field kinds and bounds, secret only into a reference field and never
in the draft, its debug or its serialized edit; points only from what browse found. Secret
store (kyubi-security, 3): encrypted on disk, restart, change, remove, hostile names, a moved
file does not open, owner-only. Door (kyubi-front-door, 22 incl. viewer and set-up over the
listener). Web (vitest, 122; setup 18): every step's states, a stale draft, keyboard on step 1,
the secret sent once and never shown, browse and choose, a failing then passing test, sign.
Proof (rule 16), `python tools/affected.py --base 3ba7116` (the lock file changed, so all 64
crates): fmt ok, clippy -D warnings ok, architecture ok. Tests: the run found a real fault, now
fixed: the resolver created state/secrets and its key on every command, so read-only commands
changed the state folder (read_only, dictionary_packs). The store is now opened only when a
`kyubi:` reference is resolved and created only by a Store from the form (StoreProvider; test
the_provider_never_creates_the_store_and_reads_one_that_exists); both tests pass again. Left:
two kyubi-bin tests that fail the same way on unchanged main in this container (the log refusing
its temp storage; parquet export needs DuckDB for Python). The cloud builder needed the curl
headers (libcurl4-openssl-dev) for librdkafka. Web: 122 vitest, tsc, eslint, stylelint, build;
Cypress not runnable here. The laptop run owes Cypress and those two tests.


### Screens v27 pass, 2026-11-20 (web only)
Merge first: origin/main (it holds docs/designs/v27) merged into this branch (982278c). Main's
core split had moved kyubi-bin's code into kyubi-base and the screen role; the branch's set-up
port and secret store were carried into that layout with no change in behaviour: the set-up
port (front_door_setup and its 9 tests) now lives in kyubi-role-screen, the secret store's
resolver (secrets.rs) in kyubi-base where the credential resolver is built, and the connection
steps it shares with the command line (exported, review_candidate, add_connection,
apply_candidate, probe, ProbeServices, adapter_settings::all_installed, context_choice,
package_factory) are public in kyubi-base. Web: main's NamingTable and useUnsure kept in
app/Naming.tsx; the Tag names page and the Form's Tag names share them. Nothing else in a crate
changed in the v27 pass itself (commit 2a19dd0).

Built, each beside its v27 file as `<file>.built-<w>x<h>-<theme>.png` (1280x720 and 1366x768,
light and dark, fake engine; Site keeps the fake engine's stopped-source banner, the other
shots hide it so the screen shows):
1. Tokens: tokens.css is the NOMOS dial (grounds bg-1..3, inks fg-1..3, edges, blued, signal,
   gilt, sage, the selection tone; light and midnight dark); the parts' roles map onto it, no
   raw colour in a component. Compact density from tokens: the design scale one step smaller
   (12 caption and small, 14 body, 16 section, 20 page title), 28px controls, 32px rows.
2. Shell: 64px rail, icon and short label (Home, Site, Model, Rules, Decisions; Settings at the
   foot), the current one in the selection tone; one top row (Kyubi above the rail, crumb, box
   name, Ask). Viewing as, the theme and Log out moved to a Settings screen; the rest of Settings
   "not available in this version".
3. Site (site.html, `#/site`): SiteFlow, each source its own box and arrow into the Kyubi box
   (Model with machines, named signals and uncertain count; Rules; Kept: sealed log size, sealed
   vault), each output its own box and arrow out; solid flowing, gilt dashed stale, red dashed
   with a cross down; each side's title, state in words, an empty line and its Add. Machines
   below, the selected box at the right (state, speaks, address, tags, last reading, readings so
   far, cause; Open <source>). A source whose last reading is older than the stale time is
   drawn stale even when the engine says up.
4. Source detail (source.html, `#/site/source?source=`): In and what it speaks, Back to the
   site; tabs Health (Now, Plant side, Feeds, Package), Signals (the readings table that was on
   Sources), Settings and History "not available in this version". The fault banner's Open
   source lands here; the old Sources screen is gone.
5. The Form (setup.html): full width for every step; the step list with dial marks (tick and
   value when done); the right side under its place ("3 / 6 · Sources · in"); Back at the left
   of the foot and "Next: <step>" at the right. Name: Site name, This box (from the engine),
   Part of and Time zone, Start from (Empty site; templates). Schema: the packs as tiles, In use
   here, a dashed Upload a schema, the chosen pack's levels in order and how a value is named,
   machine types. Sources and Outputs: This site's list as one box per connection (state,
   Edit); Add with search, network suggestions and the adapters as package cards (icon, name,
   version and installed, what it does); picking a card opens a new row asking for its name,
   then its settings open in place under the row (fields three across, labels above, secrets
   inline, Test with its result, Save settings, Choose points). Tag names: the shared naming
   table. Check and sign: one group per step with who chose it and its Edit (Site, Schema,
   Sources, Tag names, Outputs, Starts), then Sign and start; after signing, See the site.
6. Adapter icons: AdapterIcon draws the path data a package brings (plain paths, never markup)
   and one neutral package outline otherwise. No adapter icon in web code.

Missing from the engine API (regions kept, said plainly; the fake engine used for every shot):
- Adapter icon (path data) in AdapterChoice and in a source's or output's ConnectionView, from
  the package manifest (lane item UI fix 3 holds the manifest field and its safety check).
- Package tags or category (Plant, Business, Poll, MQTT) for the cards and the filter chips.
- Readings per second per source and per output: the arrows carry the last reading's age.
- Live or reconnects per setup field, and TLS with system certificates (certificates not built).
- Network suggestions; outputs used by other sites; site group (Part of) and time zone;
  machine types and their measures for a schema; Comes from and Last reading per machine;
  Feeds per source; a sealed log verified state; sealed vault.

Questioned and changed, for the owner (skill checklist 7):
- Tokens: the dial's quiet ink, gilt and red fail WCAG AA as text on the sub-dial (3.05:1,
  3.55:1, 4.21:1). Text uses the nearest darker tones (--fg-3-text #62666b, --gilt-text
  #7d5209, --signal-text #b42a22, light only; dark passes as drawn); the dial values stay for
  rules, wires and marks. Proposed as a token change.
- Type: v27 sets everything in Jost at 13px; the design system's two families stay (Jost
  headings, Atkinson Hyperlegible body and mono figures) at the scale one step smaller.
- Site: no "live" dot in the title (the one banner already says when the view is not live);
  Add a source is the screen's one primary action unless a fault banner shows.
- Form: no guide sentence or "Why this step" (little text); "Start from a template" and "Ask
  instead" left the step list (templates are step 1's Start from, Ask is in the top bar).
  Adding asks for a name before the settings, because a connection is named in the log.
- Tag names keeps the shared naming table rather than v27's four-column one; its compact form
  belongs to the naming lane.
- Decisions in the rail counts the tags to name (the only decisions Kyubi holds today); the
  Decisions screen is the next pass. Home, Model and Decisions are unchanged as briefed; Home
  still draws FlowMap (one shared bus) until its pass.

Tests: web 132 vitest (Site 3, Source 2, Settings 1 new; set-up 17 and the every-state table
rewritten for Site and Source Signals; a race fixed where the step pin could undo Next before
the reloaded draft arrived), tsc, eslint, stylelint, build. Cypress specs follow the new routes.
Tutorials: setup-form.md and first-slice.md follow the new Site, Source, Settings and Form.
Rule 14: no path for data or commands added or changed (web screens only).
Proof (rule 16): `python3 tools/affected.py` (base origin/main; the lock file differs from main,
so all 72 crates), on head cd6f798, last lines:
```
== fmt: ok
== clippy: ok
== architecture: ok   (21 passed)
== tests: FAILED      (2284 passed, 5 failed: listed below)
== web: FAILED        (design-system.cy.ts, contrast in light and dark)
AFFECTED RUN FAILED: base origin/main, 72 crates, head cd6f798
```
The web failure was this pass's own: the Site arrow layer lay over the boxes, so axe could not
measure their text, and gilt text on the selection tone was 4.26:1. Fixed in 7b60579 (arrows
under the boxes, flow sides on their own ground, --gilt-text #7d5209, 4.79:1 on the selection
tone; the check now prints its findings in full). Since cd6f798 only web files changed, so the
web step was run again on 7b60579: `python3 tools/checks.py web` passed (npm ci, typecheck,
lint, build, 132 vitest, built-file check, licences, advisories, Cypress design-system 4 of 4):
"CHECKED: web type check, lint, build, tests, licences, advisories and browser design checks".
review-layout.cy.ts also passed, 14 of 14 (Site in both themes).
The 5 Rust failures are this container, not this change: with USER set (the container has no
login name; "cannot tell who is importing"), kyubi-base settings::tests::loading_refuses_a_
readiness_deadline_below_a_connection_exchange and kyubi-bin workspace_cli (6 of 6) pass; with
KYUBI_PARQUET_DUCKDB_PYTHON set to a Python with DuckDB, kyubi-bin parquet_export passes;
kyubi-base run_kokonoe::tests::collector_delivery_follows_synced_appends_without_reopening_or_
waiting_for_acked feeds the log an "ntfs" store, which the log trusts only on Windows
(kyubi-wal fs_kind), so it passes only on the laptop, as recorded at checkpoint 3. The laptop
run owes that test. Environment: this session now runs on a personal "Kyubi" cloud environment
(Cypress download hosts allowed; curl headers for librdkafka in its setup script, not yet proven
on a fresh session).

### Reviewer's v27 round 2 and Site as one screen with tabs, 2026-11-20 (web only)
origin/main merged again (071a990; it brought the site-in/out/kept/writes designs; no crate or
web change). Each review item, with its proof:
1. Boxes grow, nothing is cut: every flow box, the Kyubi box, the picked-box head, the side
   heads, set-up rows and package cards wrap their words (no ellipsis, no nowrap; mono text
   breaks where it must). A design-system Cypress test feeds the fake engine's answers with long
   site, box, adapter and signal names at 1280x720 and 1366x768 on Overview, In and Out and fails
   if the page scrolls sideways, a box is wider than itself or a part leaves its box.
2. Palette exactly as the design system: tokens.css defines the listed grounds, inks, edges,
   selection and markers (light and midnight dark) and the chart-only --cat-*; every role the
   parts use is a name for one of them. No tinted fills: the fault banner is a --signal border on
   the page's ground, a row in alarm or stale is a 2px line at its left, problems under a field a
   2px --signal line. tools/palette.test.ts fails when tokens.css holds a colour the design system
   does not list (or misses one it lists) and when any source file outside tokens.css writes a
   colour; stylelint still refuses raw colours in the other stylesheets. The extra AA text tones
   of round 1 are gone: --fg-3 and gilt fall under WCAG AA as text, so words stay in the inks
   (--fg-1/--fg-2) and state colour is on marks, lines and borders only (the design system's own
   AA check). For the owner: --fg-3 as "units, raw tags, captions" text cannot pass AA on the
   sub-dial (3.05:1, 2.79:1); it now draws wires, rules and idle marks.
3. No scattered "not in this version": hidden (Part of, time zone, templates, upload a schema,
   network suggestions, the package library, the Rules and Vault lines in the Kyubi box, Feeds,
   the vault row in Check and sign, Settings' other sections). Shown once and marked "soon":
   Writes as a Site tab; Rules and Decisions in the rail (greyed, open nothing).
4. Schema step (setup.html?step=2): levels as chips, renamed in place (the old name beside it),
   removed, "+ Add a level"; how a value is named follows them; machine types with their
   measures as an editable table ("+ Add a machine type", Change, Remove); Reset. Next sends
   them as one draft edit `schema_shape { levels, machine_types }`. The engine has no such edit
   yet and refuses it; the step says "This Kyubi cannot keep changed levels or machine types yet.
   Reset them to go on with the pack as it is." Missing in the engine API: SetupEdit
   SchemaShape and its place in the draft, and each pack's machine types with their measures in
   SchemaChoice (the table starts empty).
5. Site: "Add a source" and "Add an output" are plain links under their boxes.

Next pass, Site as one screen with tabs (site.html, site-in/out/kept/writes.html): Overview (the
flow, machines, the picked box), In (the sources at the left; the picked one in full at the
right: now, plant side, package, its latest readings), Out (the outputs; now, other side,
package), Kept (the sealed log's size, the disk and when measured), Writes marked soon. The
separate Source page is gone; the fault banner's Open source opens In with that source picked.
Missing in the engine API for these tabs: rate per box, reconnects and gaps over 24 h, "what it
sends", the log's record count, chain check and head, the vault, writable points and requests.

Screenshots beside the v27 files: site, site-in, site-out, site-kept, setup-1 to setup-6,
setup-33 and setup-2-edit, each at 1280x720 and 1366x768, light and dark (48 files).
Tests: 136 vitest (new: palette 3, Site tabs 2, Schema editing 1); tutorials follow the tabs and
the Schema step.
Proof (web only; no crate changed since the round-1 affected run on cd6f798): `python3
tools/checks.py web` on 74dda1e passed: npm ci, typecheck, lint (eslint, stylelint), build, 136
vitest in 19 files (4 skipped, as before), built-file check, licences, advisories, Cypress
design-system 5 of 5 (contrast light and dark, one primary action, layout, long names):
"CHECKED: web type check, lint, build, tests, licences, advisories and browser design checks".
The long-names test was seen to fail with the old one-line box names put back, then pass.

Owner's answers, 2026-11-20: the page title stays the focal point (it is the largest text on each
screen; no change); a done step's tick is in neutral ink, colour only on the current step (done);
--fg-3 only for lines, text in --fg-1/--fg-2 (as built); the missing engine fields are listed in
tasks/known-holes.md under "Engine API for the v27 screens". Decisions is un-greyed and opens the
naming list (the names Kyubi is not sure of, the same table as Model), its count in the rail.
Rules stays marked soon: no Rules screen exists in the web app on any branch, and the front door
has no rules view (the rules engine answers on the command line), so there is nothing to open
yet; the question is with the owner.
Proof (web only): `python3 tools/checks.py web` on de02c32 passed: typecheck, lint, build, 136
vitest in 19 files (4 skipped), built-file check, licences, advisories, Cypress design-system
5 of 5: "CHECKED: web type check, lint, build, tests, licences, advisories and browser design
checks". Screenshots (52) beside the v27 files, now with decisions.built-*.

### Review round 3, 2026-11-20 (web only, no crate changes)
1. Decisions as decisions.html: filters All, Names, Rules with counts (Rules only when Kyubi
   answers for rules), Ontology, Writes and Learning shown once, marked soon; names grouped by
   machine with the reason once per group; one action per row (Change, or Answer where Kyubi has
   no proposal) opening the correction in place; no picker on the page: "Confirm N" at the bottom
   right asks once, in its question, how the names were checked (kinds that need a start on
   request stay on Model, machine by machine), then confirms each proposed name; rule versions
   waiting for approval listed with Open to the rule's Change tab.
2. Rules as rules.html, rule-edit, rule-history, rule-promote and ask-rules: the list with state
   and filters, the picked rule as asked, When / Only if / Do with how each stands now, the
   on/off switch, Change by asking (opens Ask); tabs Change (running and proposed version side
   by side, Discard, Send for approval), History (versions, Git sync, the rule as a file,
   Restore), Sites (offer to the sites it fits); a draft by Ask with what it would have done.
   Every change goes through a reviewed, sealed change like mapping and set-up edits. Rules is a
   normal rail entry. The front door serves no rules yet (no crate change in this pass): the API
   the screen asks for is in tasks/known-holes.md under "Engine API for the v27 screens"; on
   this Kyubi the screen says "This is not available in this version." The Rust fake engine
   cannot answer rules without a crate change, so the unit tests use the web test engine and the
   Rules screenshots answer the two rules questions with sample rules at the browser
   (everything else from the fake engine).
3. A row with no value is hidden (DetailList drops it): no "Not measured yet", "Not set" or
   "never read" rows on Site, Settings, Check and sign; This box only when known; the Kept tab
   only when the log is measured; empty cells, not "Not set", in the points table.
Not changed: the set-up Form's Tag names step still uses the naming table with its evidence
picker (Model's next pass moves both to DecisionTable).
Tests: 147 vitest (new: Decisions 5, Rules 6). Screenshots: 72 beside the v27 files (rules,
rule-edit, rule-history, rule-promote, ask-rules, decisions added). Tutorial updated.
Proof: `python3 tools/checks.py web` on 8888a47 passed: typecheck, lint, build, 147 vitest in 21
files (4 skipped), built-file check, licences, advisories, Cypress design-system 5 of 5:
"CHECKED: web type check, lint, build, tests, licences, advisories and browser design checks".

### Round 3 fixes, 2026-11-20 (approved with two fixes)
1. Change tab: a removed line has a neutral dashed edge (--edge-3) and crossed-out text in
   --fg-2; never --signal (red is alarm only).
2. Decisions: one source for the count. app/decisions.ts counts the names Kyubi is not sure of
   plus the rule versions waiting for approval; the rail and the screen's All both read it (test:
   the rail's Decisions count equals All).
Screenshots re-taken (72; the rail count shows on every screen).
Proof: `python3 tools/checks.py web` on b63a1f3 passed: typecheck, lint, build, 147 vitest in 21
files (4 skipped), built-file check, licences, advisories, Cypress design-system 5 of 5:
"CHECKED: web type check, lint, build, tests, licences, advisories and browser design checks".
The lane now waits for the reviewer's laptop run (python tools/affected.py, Cypress there, and
the Windows-only sealed-log test owed since round 1).

### Windows fix: the secret check reads the sealed log through its reader, 2026-11-20
On Windows `a_source_is_added_from_the_package_fields_and_its_secret_goes_only_to_the_store`
failed at std::fs::read of the running engine's open log segment (os error 33, locked by the
writer). The check is kept and is wider: every other file in the state folder is scanned as
before (files_holding); each sealed log (a folder with a MANIFEST) is read through the log's own
reader (kyubi_base::log_view) once the engine that writes it has closed, and every sealed record's
bytes are searched for both secrets typed in the test ("Hunter2-secret", "Second-secret"), so it
also covers the records of the later change and removal. It fails if the state folder holds no
sealed log or no record is read from it. The wait for the closing engine's last records (up to
10 s) is the existing pattern of closed_access; there is no skip and no retry of the test. A
temporary probe (the operator's name, "alice", must be found in the records) passed and was
removed: the search sees the records' real bytes.
Proof: `python3 tools/affected.py` (base origin/main) on 5d2fe5b, last lines:
```
== fmt: ok
== clippy: ok
== architecture: ok
== tests: ok      (75 passed, 0 failed; kyubi-bin, kyubi-role-screen)
AFFECTED RUN PASSED: base origin/main, 2 crates, head 5d2fe5b
```
Run with rules.md 4's variables (KYUBI_TEST_PLUGIN_PYTHON) plus USER (this container has no
login name) and KYUBI_PARQUET_DUCKDB_PYTHON (a Python with DuckDB). The reviewer reruns the test
on Windows.
