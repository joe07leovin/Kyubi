# Kyubi design system (owner 2026-11-18)

Binds every screen, with docs/designs/kyubi-ui-components.md (which parts) and
.claude/skills/kyubi-ui-design/SKILL.md (how to judge). Values live in web/src/styles/tokens.css;
v26 supplies the base colours, this file the rules. Kyubi is an operations tool: priorities are
speed, clarity, density, predictable navigation and low cognitive load. Landing-page rules (hero,
CTA conversion, SEO, bento grids) apply only to a future marketing site, never to these screens.

## Tokens
- Colour by role only: --bg-canvas, --bg-surface, --bg-field, --text-primary, --text-secondary,
  --text-muted, --border-subtle, --border-strong, --accent-primary, --status-error,
  --status-warning, --status-success, --status-pending, --note; categorical --cat-1..7 for the
  flow map and charts. Base values are v26's, light and the navy dark. No raw colour in a component.
- Type, two families: Jost for headings, Atkinson Hyperlegible Next for body and UI, with its mono
  sibling for tags, addresses, codes and figures. Shipped as local files (OFL), never fetched.
  Never Inter, Roboto, Arial, Open Sans or Montserrat.
- Scale: 12 caption and label, 14 small body, 16 body, 20 h4, 24 h3, 32 h2. Line height 1.5 body,
  1.2 headings. Paragraphs at most 70 characters (--measure). Labels in capitals use
  --label-tracking. Every number (metrics, dates, times, counts, table columns) uses tabular
  figures; numeric table columns are right-aligned.
- Spacing on the 8-point grid only: 4, 8, 16, 24, 32, 48, 64. No other pixel value in a component.
- Shape: flat surfaces and 1px borders; no shadows. Three radii: 4 (inputs, tags), 8 (buttons,
  panels), pill (status chips).

## Layout and components
- Fewer cards: a border groups content only when it is interactive, compared side by side, or
  separate from the page flow. Headings, summaries, lists and tables sit on the canvas, grouped by
  spacing, rules and type.
- One primary action per screen in --accent-primary; every other action is a ghost or outline
  button. No two buttons with the same intent on one screen.
- Every clickable element defines default, hover, focus-visible, active and disabled.
- Forms: labels above inputs, never floating labels; errors under the field.
- Header (top bar) one row, under 80px. Text never wraps inside a button.
- Colour only where it adds meaning. No gradients, no decorative shadows, no em dashes in text
  (commas, colons, parentheses or hyphens instead).

## Motion
- Animate transform and opacity only; never width, height, margin, top or left; never
  `transition: all`.
- 120 to 250 ms (--dur-fast, --dur-base, --dur-slow); --ease-ui for responsive UI, --ease-layout
  for larger layout changes; never ease-in for entrances.
- Press feedback: scale(var(--press-scale)) or translateY(1px).
- No animation on keyboard shortcuts, filters, search, paging or other rapid actions.
- prefers-reduced-motion sets every duration to 0.

## Checks (lint and tests, a failing check blocks merge)
Raw colour, raw pixel value outside tokens.css, `transition: all`, animation of layout
properties, em dash in strings, index used as React key, missing focus-visible style, contrast
below WCAG AA in either theme, a screen without exactly one primary action, empty, loading,
error and stale states for every part.

## Before / After / Why (2026-11-18)
| Area | Before | After | Why |
|---|---|---|---|
| Dark theme | warm grey | v26 navy | the owner's design |
| Fonts | Jost named, Century Gothic shown | Jost headings, Atkinson Next body, Atkinson Mono data, shipped | two clear families, no generic fallback, legible figures |
| Scale | 13 / 15 / 19 / 28 | 12 / 14 / 16 / 20 / 24 / 32, 1.5 and 1.2 | strict modular scale, clear hierarchy |
| Colour names | v26 names | role names over v26 values | code reads by meaning; v26 stays the source |
| Spacing | 8 / 16 / 24 / 48 and strays | 4 to 64 on the 8-point grid | no arbitrary values |
| Radius | 4 / 8 (v26 12) | 4 / 8 / pill | three fixed radii |
| Cards | every region a white panel | borders only for interactive or compared groups | density, less generic |
| Actions | several outlined buttons | one primary, the rest ghost or outline | one clear next step |
| States | hover 5, focus 1, active 0 | all five on every clickable | keyboard use, feedback |
| Motion | none, no reduced-motion rule | tokens for duration and easing, reduced motion honoured | ready for subtle feedback |
| Numbers | tabular in 3 places, 1 right-aligned | tabular and right-aligned everywhere | scanning |
| Banner | tall, stacked | one headline line, one detail line, action on the row | space |
