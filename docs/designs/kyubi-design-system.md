# Kyubi design system (owner 2026-11-18)

> **Superseded where they differ by [design-standard-2026-11-23.md](design-standard-2026-11-23.md)** (owner-approved): flat composition instead of plates for every region; states as labelled marks with tint only for field errors, a selected exception or one notice; new token values, functional outline, chart palette, contrast checks.


Binds every screen, with docs/designs/kyubi-ui-components.md (which parts) and
.claude/skills/kyubi-ui-design/SKILL.md (how to judge). Values live in web/src/styles/tokens.css;
v26 supplies the base colours, this file the rules. Kyubi is an operations tool: priorities are
speed, clarity, density, predictable navigation and low cognitive load. Landing-page rules (hero,
CTA conversion, SEO, bento grids) apply only to a future marketing site, never to these screens.

## Tokens
- Colour by role only, from the NOMOS dial (owner 2026-11-20; supersedes v26's values; swatches
  and screens in docs/designs/v27/tokens.html):
  - Grounds, back to front: --bg-1 dial (page) #f7f7f5, --bg-2 sub-dial (boxes, rail) #e7e9e8,
    --bg-3 inset (selected, focus) #d8dbdd. Cool silver-white, never warm cream. The steps are wide
    enough to read as three layers at a glance (owner 2026-11-22: "everything looks the same, no
    order or depth").
  - Inks, strong to quiet: --fg-1 hands (titles, values) #111213, --fg-2 indexes (labels, body)
    #46494c, --fg-3 minute track (units, raw tags, captions) #8a8e92.
  - Box borders are a darker tone of the box's own ground (--edge-1 #e3e5e4 rules on the bg-1
    page, --edge-2 #d0d3d3 on bg-2, --edge-3 #bcc1c4 on bg-3), never black or a solid colour. Selected items are one step darker than the box,
    galvanised blue-grey --sel-bg #c8d2dd with ink --sel-fg #14243d (dark: #2b4a76 / #eef2f8); no
    inner line.
  - States are a tinted ground, never a border (owner 2026-11-22: "errors don't need borders,
    rather background changes"): --tint-error #f5d9d5, --tint-warning #f2e3c4, --tint-ok #d6e8de
    (dark #44232b / #3d3420 / #183d3a), selected --sel-bg. A part gets its tint only through
    data-tone from components/State.tsx; borders take edge tokens only (stylelint
    kyubi/edge-borders, tools/states.test.ts).
  - Markers, meaning only: --blued #1f3c88 (links, selection, the one primary action), --signal
    #d0342c (alarm, loss, down; never decoration), --gilt #a8700f (stale, uncertain), --sage
    #2f6a55 (confirmed, verified).
  - Dark is a midnight dial: bg #0b1625 / #15253b / #1f3554, fg #eeeae0 / #b9bcc2 / #7d8796,
    edges #172638 / #23374f / #2f4a6e, markers #a9bff0 / #ff8a70 / #e2bf68 / #86c7b0.
  Categorical --cat-1..7 stay for charts only. No raw colour in a component.
- Type, two families: Jost for headings, Atkinson Hyperlegible Next for body and UI, with its mono
  sibling for tags, addresses, codes and figures. Shipped as local files (OFL), never fetched.
  Never Inter, Roboto, Arial, Open Sans or Montserrat.
- Scale: 12 caption and label, 14 small body, 16 body, 20 h4, 24 h3, 32 h2. Line height 1.5 body,
  1.2 headings. Paragraphs at most 70 characters (--measure). Labels in sentence case
  (owner 2026-11-19), marked by weight, never capitals. Every number (metrics, dates, times, counts, table columns) uses tabular
  figures; numeric table columns are right-aligned.
- Spacing on the 8-point grid only: 4, 8, 16, 24, 32, 48, 64. No other pixel value in a component.
- Shape: flat surfaces and 1px borders; no shadows. Three radii: 4 (inputs, tags), 8 (buttons,
  panels), pill (status chips).

## Layout and components
- Depth in three layers (owner 2026-11-22, supersedes "fewer cards"): the page on bg-1
  (--layer-page), panels and cards on bg-2 (--layer-panel) with an edge-2 border, insets and the
  selected thing on bg-3 / --sel-bg (--layer-inset) with edge-3; rules on the page in edge-1.
  Every titled panel is a plate on the page, so regions read as layers without shadows.
- Aperture (owner 2026-11-25), a window cut into the dial like the NOMOS date window: one depth
  level DOWN from what holds it, never a layer above. Ground --aperture-ground (light bg-2
  #e7e9e8 under the bg-1 page; dark #08111d, one step below the midnight dial), a thin inner edge
  at the top --aperture-edge (light edge-3 #bcc1c4, dark #050b14) and a soft inner shade
  --aperture-shade (light edge-2, dark #050b14), as an inset shadow only; no border, no drop shadow,
  never floating over other content. One class, `.aperture` (components/Aperture.tsx). Used by
  the map's inline picker and the payload panel ("Will send / What arrived").
- Actions in three roles: primary filled blued (--action-primary, one per screen), secondary a
  blued outline with blued text on the ground (.btn-2, owner 2026-11-23), tertiary a quiet blued
  text link (links, .linkish). A field is never styled as a button: bg-1 with an edge-3 border,
  padding --field-pad-block / --field-pad-inline (8px 12px), the body type, text top left, one
  height on one line; focus is one 2px blued outline 2px off it, the border unchanged.
  A select is that field with one chevron (components/Select.tsx, the only <select>).
  --signal, --gilt and --sage mark state only, never an action.
- Type in five steps by size and weight, not colour alone: page title 24 regular Jost
  (--type-title), section 16 medium Jost (--type-section), label 12 medium (--type-label, fg-2),
  body 14 regular (--type-body), caption 12 regular (--type-caption, fg-2).
- One primary action per screen in --accent-primary; every other action is a ghost or outline
  button. No two buttons with the same intent on one screen.
- Every clickable element defines default, hover, focus-visible, active and disabled.
- Forms: labels above inputs, never floating labels; errors under the field.
- Header (top bar) one row, under 80px. Text never wraps inside a button.
- Only what Kyubi has (owner 2026-11-22: "no 'Not available in this version': hide what isn't
  there"): a region, tab, column, sentence or control for a feature Kyubi does not have is not
  drawn. This replaces keeping such regions with a "not available" state.
- The fault banner shows on Home and Site only; elsewhere a small red dot on the Site rail item
  (owner 2026-11-22). Kyubi not answering, or every value old, still bands every screen.
- No number in the rail; how many decisions wait is said to screen readers and shown on Decisions.
- Icons (owner 2026-11-22, "the icons still look the same"): Lucide (lucide-react 1.70.0, ISC,
  bundled), every one through components/Icon.tsx at 16 px (--icon) or 20 px in the rail
  (--icon-rail) with a 1.5 px stroke (--icon-stroke) at any size; no hand-drawn icon
  (tools/icons.test.ts). Adapter pictures stay package data (card.toml), drawn by AdapterIcon in
  the same stroke, caps and sizes.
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

## Before / After / Why (verified 2026-11-18)

Review evidence and the complete v26/role token comparison are in
[tasks/lanes/first-slice-web.md](../../tasks/lanes/first-slice-web.md#result-review-3).
The owner-provided design-system scale and shapes take precedence over the older prototype.

| Area | Before (Review 2) | After, measured or declared | Why |
| --- | --- | --- | --- |
| Dark theme | warm grey component roles | canvas #0C1828, surface #12233A, field #182C47; all 30 palette roles match v26 in both themes | navy theme provided by the owner, now used directly |
| Fonts | named but not shipped; fallback faces | local variable Jost 300/400/500, Atkinson Next 400/500, Mono 300/400/500; 303,508 bytes, OFL notices embedded | reliable offline typography; all faces load in the browser |
| Scale | 13 / 15 / 19 / 28 | 12 / 14 / 16 / 20 / 24 / 32; body 1.5, heading 1.2; h1 computed Jost 300, 32px | declared modular scale, not browser defaults |
| Role names | aliases for old palette/type/spacing names | components use role names; old aliases removed | one owner for each theme value |
| Spacing | scattered earlier scale aliases | 4 / 8 / 16 / 24 / 32 / 48 / 64; rows 48, controls 40, header 64 | shared grid and density |
| Radius | 4 / 8, prototype also 12 | 4 inputs/tags, 8 buttons/panels, pill status | newer design-system decision wins over prototype radius-3 |
| Cards | most regions a white panel | canvas headings/tables; bordered interactive nodes and compared detail groups | the border has a grouping job |
| Actions | several actions compete | one primary on each working screen; fault action owns it while a banner is visible, screen action takes over after dismissal | one next action; modal confirmation retains its own focused action |
| States | selective hover/focus, no shared active feedback | shared default/hover/focus-visible/active/disabled for native controls; 0.98 press scale, no animation for rapid paging/tabbing/typing | feedback without distracting motion |
| Motion | no policy | transform/opacity only, 120 / 180 / 250ms; reduced motion sets 0ms and scale 1 | no partial dock layout during Ask changes |
| Numbers | raw byte counts and inconsistent alignment | `1 MB of 1 GB`, tabular figures inherited globally, data face for values, numeric columns right-aligned, singular/plural tests | readable quantities with their units |
| Banner | stacked title/details/actions | 82px at 1440px in both themes; v26 Home 131px light / 130.35px dark | two text lines and actions on the same row; expandable details and dismissal |
| Ask | open by default, URL state | closed initially, local viewer preference; header/intro/questions/input kept; unavailable service stated | no automatic loss of workspace width, honest capability |

Whole-window light/dark comparisons at 1440 x 1000 (no crop):

| Theme | Built | v26, Ask closed for the same comparison |
| --- | --- | --- |
| Light Home | ![Home](../../tasks/lanes/first-slice-web/review3/home-light.png) | ![v26 Home](../../tasks/lanes/first-slice-web/review3/v26-home-light.png) |
| Dark Home | ![Home dark](../../tasks/lanes/first-slice-web/review3/home-dark.png) | ![v26 Home dark](../../tasks/lanes/first-slice-web/review3/v26-home-dark.png) |

Sources and Model in both themes, plus the opened Ask panel, are linked from the task Result.
