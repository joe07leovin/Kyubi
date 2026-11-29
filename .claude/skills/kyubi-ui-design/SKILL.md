---
name: kyubi-ui-design
description: Kyubi's screen design principles (NOMOS Glashuette restraint, instrument-like data, no AI slop). Read before designing, building or reviewing any web screen, component, colour, layout or UI text in web/ or docs/designs/.
---

# Kyubi screen design

Owner's decision, 2026-11-18. Binds every web screen, component and design document.

## The designs are the idea, not the spec

docs/designs/v27 (index: docs/designs/v27/README.md) shows what the owner wants a screen
to do and roughly how it feels. They are not pixel specs. Question them: if a screen in the
design has two jobs, a decorative element, a number without a decision behind it, or a word an
operator would not use, say so in the task's Result with the alternative you built and why.
Silently copying a weak idea is as wrong as silently ignoring a good one.

## Layout rule: v26's layout, real data, regions kept (owner, 2026-11-18)

Build each screen in v27's layout (docs/designs/v27; open it in a browser with
#home, #sources, #model, #rules, #approvals, #outputs, #settings). Put real data where Kyubi
has it. Where a region needs a feature Kyubi does not have yet, do not draw it (owner
2026-11-22: "no 'Not available in this version': hide what isn't there"; this replaces the
older rule that kept such regions with a "not available" state). The layout's order stays v27's:
later features take their place in it, they never force a redesign.
Questioning v26 (above) is about content and wording inside this layout; a layout change is
proposed in the Result for the owner, not built.

## Components and state (owner, 2026-11-18)

Build every screen only from the parts in docs/designs/kyubi-ui-components.md. A visual
pattern drawn twice is a fail; a new pattern is added to that inventory first, then built
once. State: engine data through one server-state cache (TanStack Query), page state in the
URL, one small context for the rest; no other global store.

## Banners (owner, 2026-11-18)

At most one banner, the most severe. A fault banner (a source stopped, an output failing, data
at risk: what, since when, what it reaches, one action) shows on Home and Site only; on every
other screen a small red dot on the Site rail item says a fault is open (owner 2026-11-22). The
whole view not being live (Kyubi not answering, every value stale) still bands every screen. No
banner when nothing is wrong. A single old value shows its age in its own row, never a banner.

Built this way (review 2026-11-29, Laws of UX): the fault banner is dismissible and shows again
when the open faults change; the top-bar notice for a new fault is extra, folds into the bell
after the engine's `notice_ms` setting, and never replaces the banner. Warnings (a source stale
or not known) are listed on their own even when no fault is open. A held output (its map no
longer fits its target) is a fault with its reason and the fix. Quiet when normal: a live view
shows no green badge; colour appears only on a change. Fault causes and alerts wrap, never cut
to one line; readings and ids may still truncate. A switched-off feature (Ask off by choice) is
said plainly, not in the fault colour. A disabled action says why.

No words say a feature is missing ("not available in this version" and the like): a missing
feature is not drawn. If Kyubi holds the data but the front door does not return it, add the
field to the engine API.

## State, depth and icons (owner, 2026-11-22)

A state is a tinted ground, never a border ("errors don't need borders, rather background
changes"): error, warning, ok and selected tints, set only through components/State.tsx. Three
grounds used the same way everywhere: page, panels, insets and selected. Icons are Lucide through
components/Icon.tsx only; adapter pictures stay package data in the same style. The design
system (docs/designs/kyubi-design-system.md) holds the values and the checks.

## Design system (owner, 2026-11-18)

Tokens, type, spacing, shape, cards, actions, states, motion and their checks are in
docs/designs/kyubi-design-system.md. It binds every screen; where it and an older line here
differ, it wins. Theme section below kept for the v26 base and the Ask default.

## Theme (owner, 2026-11-18)

Tokens are v26's exactly, light and dark (dark is v26's navy). Fonts (Jost, Atkinson
Hyperlegible Mono) ship with Kyubi as local files, never fetched. The Ask panel is closed by
default. A theme change starts in v26's variables, not in a component.

## Base principle: NOMOS Glashuette

A NOMOS watch (Bauhaus / Deutscher Werkbund lineage) is the reference for how a Kyubi screen
looks and behaves:
- Every element has a job. Nothing is there to decorate. If removing it loses no meaning,
  remove it.
- Calm, light ground; generous space; content aligned to one grid; flat, thin, precise.
- Restrained palette: neutral ground (white / warm off-white / silver-grey), near-black text,
  one quiet accent for the current selection or action. Colour carries meaning, never mood:
  red only for alarm or loss, amber only for stale or uncertain, green only for confirmed
  healthy. A "signal" colour is used sparingly, like the one coloured hand on a NOMOS dial.
- Precise typography: one clean grotesk sans for text, tabular (monospaced) figures for every
  number so columns line up; clear size steps for hierarchy, few weights.
- Read at a glance, like a dial: the thing an operator must notice is the largest or the only
  coloured thing on the screen.
- Fine, honest details: units always shown, timestamps and age of a value always available,
  gaps shown as gaps, uncertainty shown with its reason.

### Layout, the NOMOS way (owner 2026-11-19: "in layouts as well, not only the design system")
A NOMOS dial is a layout lesson: a fixed case, one scale, hands that show the one thing that
matters, nothing else on the face.
- One focal point per screen: the current task or the one value that needs action is the
  largest thing, in the reading position (top left of the content); everything else is quieter.
- The frame stays still (side navigation, top bar), like the case; only the content changes.
- Each fact appears once. No summary that repeats a list beside it; no step shown twice; a
  side region exists only if it carries something the main region does not.
- Regions are separated by space and one thin rule, never by nested boxes. A border is used
  only for something interactive, compared side by side, or separate from the page (a dialog).
- Few columns on one grid; edges line up across regions; no centred blocks.
- Progressive disclosure: details on demand ("Why this step"), never all at once.
- One primary action, always in the same place (bottom right of the content for a sequence,
  title row for a page action), like the crown: you know where it is without looking.
- Small screens first (owner 2026-11-19): every screen is designed and checked at 1280x720 and
  1366x768 before 1440, with a compact density from tokens; bloated at 1280x720 is REDO.
- Pictures minimal: single-colour line icons that packages and packs bring as data; none baked
  into the web code.
- Long tasks (set-up, naming thousands of tags) are full pages with their own address and a
  Close that keeps the work; dialogs only for short one-shot changes.

Tokens: implement through the design tokens (CSS variables) in docs/designs/home-export. If a
v26 token fights these principles (a gradient, a saturated decorative colour), propose the
changed token in the Result; do not hard-code a replacement.

### One word per concept (owner 2026-11-20)
The same word in the command line, docs and screens. Model = the plant as Kyubi knows it (real
machines, signals, relations), built against the ontology. Ontology = the definitions (kinds,
properties, relations: is a, has part, must have, can have, must not have). "Knowledge graph"
is the docs term for both together, never a screen label. Never "Types" for the ontology.

## AI slop: never ship

Any of these in a screen or design is a REDO:
- Gradients, glassmorphism, glows, neon on dark, drop shadows on everything, blurred
  backgrounds, decorative illustrations or blobs.
- Emoji or sparkle icons; icon soup (an icon beside every label); icons without a text label.
- Rounded "card" grids of KPI tiles with no decision behind them; hero banners; big welcome
  headings; centred everything.
- Filler or marketing words: "Welcome back", "Unlock insights", "Seamless", "Powerful",
  "AI-powered", "Oops!", exclamation marks. Software words where plant words exist
  ("entity", "object", "payload" -> machine, signal, reading).
- Fake or placeholder data, lorem ipsum, invented charts, values shown without unit or time.
- Default framework palettes (Tailwind indigo/violet, Material blue) or default component
  library looks left untouched.
- Inconsistent spacing or alignment; more than one accent colour competing; animation that
  is not feedback for a user action.

## Data rules

- Real data or a plain empty state that says what is missing and what to do. Never invent.
- Builders in the cloud build and test against the simulators and the fake engine. Real
  plant data stays on the owner's laptop, never in the repo or a cloud builder (owner rule); the
  screens are judged there, on the live plant data, by the owner and the reviewer.
- Old values are never shown as live: age and staleness are always visible.

## The other design and React skills, and which one wins

The owner chose four more skills for web work (2026-11-18), in .claude/skills/:
- vercel-react-best-practices: performance rules (waterfalls, bundle size, re-renders).
- vercel-composition-patterns: compound components, no boolean-prop piles, lifted state.
- ui-ux-pro-max: searchable UX guidelines, accessibility, typography and chart guidance.
- bencium-controlled-ux-designer: design reasoning, accessibility, motion and responsive specs.

Use them for their rules; this file wins wherever they disagree. Known disagreements:
- Bauhaus: bencium warns against "excessive Bauhaus"; the owner chose NOMOS (Bauhaus lineage)
  on purpose. Restraint stays.
- Decoration: suggestions of photography, textures, background patterns or looping
  background animations, "emotional" display headlines, unusual colour pairs for their own
  sake: not for Kyubi. Colour carries meaning only.
- "Always ask before any design decision": a cloud builder cannot wait for the owner. Decide
  within this file, and record every design choice you questioned or changed in the Result
  for the owner to judge.
- Stack: shadcn, Tailwind, Phosphor, sonner and framer-motion are not defaults here. Kyubi uses
  its design tokens (CSS variables), its own composite parts and only libraries that pass the
  npm licence and advisory checks; adding one is a decision recorded in the Result.
- Next.js: the Vercel `server-*` rules, `next/dynamic`, RSC and `after()` do not apply; the app
  is a Vite single-page app served by the front door.
- Generated palettes, font pairings or "design systems" from ui-ux-pro-max are inputs to
  question, never a replacement for the tokens; never `--persist` its output into the repo.
- Mobile and touch rules apply to the screens that run on tablets at the line; desktop
  control-room screens follow density from this file.

## Review checklist (author before Result, reviewer before merge)

1. One job per screen; can you name it in five words?
2. Remove-test: anything removable without losing meaning? Remove it.
3. Colour-test: does every colour mean something (alarm, stale, confirmed, selection)?
4. Number-test: every number has a unit, time/age and tabular figures.
5. Slop-test: none of the list above.
6. Words-test: would a plant operator say these words?
7. Debate: what in the design did you question, and what did you change or keep, and why?
