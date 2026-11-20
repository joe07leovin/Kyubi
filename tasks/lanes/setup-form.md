# Set up a site, the Form: add an adapter and a source end to end from the screen
Status: BRIEF (owner 2026-11-18: "we go first with the form"; shown to the owner before build;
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
