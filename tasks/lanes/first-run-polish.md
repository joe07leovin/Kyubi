# First-run polish: the browser wizard as its approved design draws it

Status: BUILT (web only), for the reviewer's Windows run.

## Why

The reviewer compared the built wizard with docs/designs/v27/install-wizard.html (?v=web):
step 3 offered only "Set up a site" and "Later", no step carried Kyubi's mark and name, and the
steps 1–2 Next looked washed out and gave no reason when it was closed.

## Covers / does not cover

Covers: web/src/features/auth/FirstRun.tsx (all three steps and the sign-in that resumes them),
the hand-over in web/src/app/App.tsx, one new part (Brand), the Vitest and Cypress checks, the
built screenshots and the tutorial. Does not cover: the engine, the front door or kyubi-core;
no Rust is touched.

## Build

1. Step 3 offers the design's three starts through the existing ChoiceCards (a radio group):
   "Found on your network" (picked first), "Ask Kyubi to help", and "Start from a template"
   as the dashed "not in this version" tile. "Later" is kept; "Set up a site" is the one
   primary action. Found lists the set-up form's own draft (`setup_draft`, the same call and
   list the form uses: each source and the points its browse found, "press-1 · 12 points"), or
   "Nothing found yet" with why. Ask opens the set-up form with the Ask panel open (the
   viewer's saved `askOpen`, the same switch as the top bar's Ask).
2. Brand (web/src/components/Brand.tsx, in kyubi-ui-components.md): the owner's logo with the
   name, at the top of every step including "Sign in to finish set-up"; the logo alone in the
   top bar.
3. Next on steps 1–2 (and the sign-in form): open, it is the plain primary button (the primary
   token, as on step 3); closed, a line beside it says what is missing ("Still needs the
   one-time code, your name, a password of at least 12 characters."), tied to the button by
   `aria-describedby`.
4. Screenshots refreshed; Vitest and the Cypress design-system gate extended; tutorial
   docs/tutorials/install-wizard.md updated.

## Decisions taken as the safer option (reviewer: "pick the safer option, note it")

- **"Washed out" Next, the cause.** Measured in Chromium: an open Next already has the primary
  background (#1f3c88 light, #a9bff0 dark) and opacity 1. The old pictures were shot inside the
  120 ms fade from closed (opacity 0.5) to open, which every control has (shared states,
  kyubi-design-system.md, Motion); the old step 1 picture caught it at 0.76. Safer: keep the
  shared motion rule (changing it moves every screen) and shoot after the fade; the Cypress gate
  now asserts an open Next has opacity 1 and the primary token's colour. Closed Next still fades
  (the shared disabled state) and now also says why.
- **"Found on your network" has no network search to reuse.** Kyubi does not search the network
  for devices yet (ROADMAP row 4, "broker listing + identity requests: 2026-11-26"); the set-up
  form has no discovery list either (it mentions nothing not in this version). The only "found"
  list Kyubi has is the set-up draft's sources with the points their browse found, so step 3
  shows that, reusing the form's call, and says "Nothing found yet. Searching the network for
  devices: not in this version." Not invented: no fake broker or PLC rows. When discovery lands,
  its results fill this card.
- **"Start from a template" is not in Kyubi.** Shown as the not-in-this-version tile (the
  owner's layout rule: keep the region, say it is not there), not choosable. ChoiceCards puts
  that tile last, so the order is Found, Ask, Template, not the design's Template, Found, Ask:
  the two working starts come first and no new pattern is drawn.
- **The mark** (review round 1: the owner's logo, docs/designs/logo, replaces the first "K"
  box). Brand shows the whole fox, small (control height), from kyubi-light.svg or
  kyubi-dark.svg by the theme, never recoloured; the files are bundled from docs/designs/logo
  by the stylesheet (`url()`), so no copy of the drawing is in code. It heads every wizard step
  with the name beside it, and replaces the word "Kyubi" in the top bar (the home link keeps
  its accessible name, "Kyubi, all sites"). Vite's dev server may read that one folder
  (`server.fs.allow`).
- **No arrow in "Set up a site →".** The label stays without the arrow (words file, existing
  string); the design system keeps decoration out of action labels.

## Check

- Vitest (web/src/features/auth/FirstRun.test.tsx): brand on every step; the closed Next says
  why and points to it; open Next is the primary with no reason; step 3's three starts, Found
  with nothing and with a source's points, Ask opening the panel on the form, Later; axe on
  each step.
- Cypress design-system gate (web/cypress/e2e/design-system.cy.ts, "walks the first-run wizard
  at small screens", light and dark): brand, reasons, open Next at opacity 1 in the primary
  colour, the three starts, one primary action, contrast, no sideways scroll; it shoots
  `install-wizard.built-step{1,2,3}-{1280x720,1366x768}-{theme}` and the two "why" pictures,
  and cypress.config.ts copies them into docs/designs/v27 (same copier as the visualisers
  lane's, its name pattern widened to allow a part such as "step1").

## Result

Built in the cloud (Linux) on main-work/first-run-polish from origin/main 7f216e1e. Web only.

Side by side (design left, built right; light 1280x720; dark and 1366x768 beside them in
docs/designs/v27):

| Step | Design (install-wizard.design-web.png, ?v=web) | Built |
|---|---|---|
| 1 | Make the first admin, code, name, password, Next | install-wizard.built-step1-1280x720-light.png: same fields; mark and name on top; Next primary. Closed: install-wizard.built-step1-why-1280x720-light.png |
| 2 | Recovery key, print, save, stored tick, Next | install-wizard.built-step2-1280x720-light.png: same; closed: install-wizard.built-step2-why-1280x720-light.png ("Still needs the tick that the key is stored.") |
| 3 | Template / Found (MQTT broker, S7 PLC) / Ask, "Set up a site →" | install-wizard.built-step3-1280x720-light.png: Found (EXAMPLE press-1 · 12 points) / Ask / Template "not in this version"; Later and "Set up a site" |

Differences kept on purpose (see Decisions): the order of the starts, no invented network
results, no arrow. The design shows the wizard inside a mock browser frame at a
smaller scale; the built page is the real column (login width) with the brand above.

Check output:
- `npm --prefix web run lint` (eslint, stylelint): clean. `tsc --noEmit` for the app and for
  cypress: clean. `npm --prefix web run build`: clean.
- Vitest: 22 files, 155 tests pass, 4 skipped (unchanged skips), FirstRun 8 of 8.
- Real browser here: Chromium (Playwright, scratch script not committed) over the built
  web/dist with the same fake answers as the Cypress spec: the 16 pictures above; open Next
  measured opacity 1, background rgb(31, 60, 136) light and rgb(169, 191, 240) dark.
- Cypress: the spec is written for the laptop run (the Cypress binary cannot be downloaded
  here); it regenerates the pictures.
- Affected run: no Rust changed; `python3 tools/affected.py` output below.
  (90 s):
  ```text
  changed files: 28; touched crates: 0; affected: 0
  == fmt: ok
  == architecture: ok            (22 passed)
  == web: tools/checks.py web    tsc, eslint + stylelint, vite build: clean
                                 Vitest: 22 files, 155 passed | 4 skipped
                                 Cypress design-system.cy.ts: not run here
  Cypress executable not found at: /root/.cache/Cypress/15.21.2/Cypress/Cypress
  == web: FAILED
  AFFECTED RUN FAILED: base origin/main, 0 crates
  ```
  The only failure is the Cypress binary, which this container cannot download (the same as
  the visualisers and install-wizard lanes); the gate runs on the reviewer's laptop.

Not covered (for the reviewer): the Cypress gate itself (laptop run); network discovery and
templates (not in Kyubi; see Decisions).

Review round 1 (reviewer: the "K" box is not our mark):
- Merged origin/main (visualisers merged). Brand now draws the owner's logo from
  docs/designs/logo (see Decisions, "The mark"), in the wizard header and the top bar.
- Cypress gate: the logo shown is the theme's file and is drawn, on each wizard step and in
  the top bar of the Kept shots.
- Pictures refreshed: install-wizard.built-* (16) and site-kept.built-* (4, the top bar);
  the other screens' built pictures show the old word in the top bar until their gate run.
- Vitest: 26 files, 170 passed, 4 skipped; lint, tsc (app and cypress), build clean.
- Affected run after the merge (80 s): changed files 34, touched crates 0; fmt ok,
  architecture ok, web: tsc, lint, build clean, Vitest 26 files 170 passed | 4 skipped; the
  only failure again the missing Cypress binary (gate runs on the laptop).
