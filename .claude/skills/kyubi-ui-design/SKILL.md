---
name: kyubi-ui-design
description: Kyubi's screen design principles (NOMOS Glashuette restraint, instrument-like data, no AI slop). Read before designing, building or reviewing any web screen, component, colour, layout or UI text in web/ or docs/designs/.
---

# Kyubi screen design

Owner's decision, 2026-11-18. Binds every web screen, component and design document.

## The designs are the idea, not the spec

docs/designs/kyubi-ui-v26.html and docs/designs/home-export show what the owner wants a screen
to do and roughly how it feels. They are not pixel specs. Question them: if a screen in the
design has two jobs, a decorative element, a number without a decision behind it, or a word an
operator would not use, say so in the task's Result with the alternative you built and why.
Silently copying a weak idea is as wrong as silently ignoring a good one.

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

Tokens: implement through the design tokens (CSS variables) in docs/designs/home-export. If a
v26 token fights these principles (a gradient, a saturated decorative colour), propose the
changed token in the Result; do not hard-code a replacement.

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

## Review checklist (author before Result, reviewer before merge)

1. One job per screen; can you name it in five words?
2. Remove-test: anything removable without losing meaning? Remove it.
3. Colour-test: does every colour mean something (alarm, stale, confirmed, selection)?
4. Number-test: every number has a unit, time/age and tabular figures.
5. Slop-test: none of the list above.
6. Words-test: would a plant operator say these words?
7. Debate: what in the design did you question, and what did you change or keep, and why?
