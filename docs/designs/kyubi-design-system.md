# Kyubi design system (owner 2026-11-18)

> **Superseded where they differ by kyubi-design-system.md** (owner-approved): flat composition instead of plates for every region; states as labelled marks with tint only for field errors, a selected exception or one notice; new token values, functional outline, chart palette, contrast checks.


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
    #46494c, --fg-3 minute track (column headings, helper lines) #5c5f62, dark #9b9ea4 (owner
    2026-11-30: AA on the page, panel and inset grounds only; never on a tint or the selection).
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
- Built (review 2026-11-29): the banner is dismissible until the open faults change; a new
  fault's top-bar notice lasts `notice_ms` (engine setting) and folds into the bell; warnings show
  on their own; a held output is a fault with its reason and fix; a live view shows no green
  badge (quiet when normal); causes and alerts wrap; a choice someone made (Ask off) is neutral,
  never red; a disabled action says why. See the skill's Banners section.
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
first-slice-web (removed, in git history).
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
| Light Home | (Home: screenshot no longer kept) | (v26 Home: screenshot no longer kept) |
| Dark Home | (Home dark: screenshot no longer kept) | (v26 Home dark: screenshot no longer kept) |

Sources and Model in both themes, plus the opened Ask panel, are linked from the task Result.

---

## Kyubi and Nexo design standard (owner-approved 2026-11-23)

Supersedes `kyubi-design-system.md` wherever they differ. Baseline: `web/src/styles/tokens.css` on
main-work/test at 6bfc29de. References: NOMOS Tangente 101 (silver dial, blued-steel hands) for
light; Tangente midnight blue / neomatik 177 (dark dial, silver hands, small orange seconds) for
dark; Orion 301 for sparse markers and open space. The watches give colour roles and proportions;
the exact CSS values are below.

### Layout rules

- **Working screens:** one compact page header (screen or asset name, essential scope, at most one
  primary action), then directly the useful graph, table, form or incident. The first viewport shows
  actual working content.
- **Hero sections:** only on a public landing/launch page (one concrete claim, one primary action,
  one product visual). Never welcome banners, slogans or hero blocks above routine tables.
- **Flat composition:** one continuous canvas. A separate region may have ONE bounded panel where
  the boundary helps the task (inspector, dialog). No nested cards, card grids for routine metrics,
  double frames, or boxed rows inside boxed lists. Layout wrappers are visually transparent. Group
  with whitespace and a fine rule.
- **Solid surfaces:** no gradients, gloss, glass, blur, glow, neon, decorative shadows, ornamental
  illustrations, filler badges, decorative numbers or repeated status labels. A data graphic earns
  its place by helping read a relationship, trend or state.
- **Functional density:** spacing tokens 4, 8, 16, 24, 32, 48, 64 only. Titles, controls, columns
  and tabular figures align to one grid. The most important value/condition/change stays visible;
  implementation detail goes behind a labelled disclosure.
- **Motion:** short, reduced-motion-aware feedback for interaction and meaningful state changes. No
  autoplay, looping decoration, staggered entrances or animated backgrounds.
- **Screen checks:** Relationships leads with the diagram and one actionable exception, text
  equivalent on the canvas. Replay leads with the event/impact and the shared timeline, evidence in
  an adjacent inspector. Outputs leads with delivery position and the affected interval. One visual
  focal point per screen; the layout still reads in greyscale.

### Surfaces and foreground

| Role | Light | Dark | Use |
|---|---|---|---|
| Primary background | #F7F7F5 | #0B1625 | App canvas, top bar, default fields, routine tables and lists |
| Secondary background | #E7E9E8 | #15253B | Rail, inspector, dialog, a region with a distinct job |
| Tertiary background | #D8DBDD | #1F3554 | One inset in a secondary surface, pressed neutral control, bounded comparison |
| Selected background | #C8D2DD | #2B4A76 | Selected row, node or rail item, with selected ink and an explicit selection cue |
| Primary foreground | #111213 | #EEEAE0 | Titles, values, body, control labels, alert messages |
| Secondary foreground | #46494C | #B9BCC2 | Labels, units, timestamps, helper text, readable diagram wires |
| Tertiary foreground | #5C5F62 | #9B9EA4 | Column headings and helper lines (owner 2026-11-30, three inks); AA on the primary, secondary and tertiary backgrounds only, never on a state tint or the selection (role --text-tertiary; --text-muted stays the secondary ink) |
| Selected foreground | #14243D | #EEF2F8 | Labels and values on the selected background |
| Decorative marks | #8A8E92 | #7D8796 | Idle ticks and ornamental rules |
| Page edge | #E3E5E4 | #172638 | Quiet page separators |
| Panel edge | #D0D3D3 | #23374F | Panel boundaries and row separators |
| Inset edge | #BCC1C4 | #2F4A6E | Boundaries within inset surfaces |
| Functional outline | #747A7F | #8295AE | Input/control boundary when needed to identify the control |

Surface rule: start with the primary canvas; add a secondary surface only for a region with a
separate job; the tertiary fill only for a small interaction state or a functional inset. Quiet
edges for structure, secondary foreground for lines that carry information, neutral foreground for
readable text (placeholders included). Hierarchy by title/section/label/caption typography.

### Buttons and links

| Role | Light | Dark | Use |
|---|---|---|---|
| Primary button fill and edge | #1F3C88 | #A9BFF0 | One filled action per screen or active dialog |
| Primary button text | #F7F7F5 | #0B1625 | Text and icon on the filled action |
| Secondary button | transparent, #111213 text, #747A7F outline | transparent, #EEEAE0 text, #8295AE outline | Cancel, back, optional actions |
| Tertiary button | transparent, #46494C text | transparent, #B9BCC2 text | In-place disclosure, low-priority utility (visible label) |
| Link | #1F3C88 | #A9BFF0 | Navigation and evidence links; inline links underlined |
| Focus ring | #1F3C88 | #A9BFF0 | 2px outline, 2px offset |
| Disabled control | #D8DBDD fill, #46494C text | #1F3554 fill, #B9BCC2 text | With a visible explanation when the reason matters |

Interaction: hover underlines the filled action's label or uses the inset background on neutral
controls; press uses the existing press feedback; keyboard focus visible independently of hover and
selection; active tab = neutral underline; one selected fill per selectable item, paired with a
programmatic selected state. Destructive actions use explicit wording ("Revoke certificate"); red
only in the warning/destructive confirmation context.

### Indicators and alerts

| State | Light mark / tint | Dark mark / tint | Meaning |
|---|---|---|---|
| Fault | #D0342C / #F5D9D5 | #FF8A70 / #44232B | Failed, stopped, refused, measured loss, active alarm |
| Warning | #A8700F / #F2E3C4 | #E2BF68 / #3D3420 | Stale, at risk, missing expected evidence, unable to verify |
| Confirmed | #2F6A55 / #D6E8DE | #86C7B0 / #183D3A | Healthy or successful with positive evidence |
| In progress | #1F3C88 / selected bg when needed | #A9BFF0 / selected bg when needed | Running or waiting on a known step |
| Unknown or disabled | #46494C / primary bg | #B9BCC2 / primary bg | Unobserved or intentionally off; distinct wording for each |

Indicator rule: a dot, icon, line or short badge WITH a neutral text label, on an untinted surface
by default. Alert tint only for a field error, a selected exception or one prominent notice; green
tint only for a specific confirmed outcome when it helps the decision (e.g. a selected write
receipt). Never a coloured border as the state signal.

Alert rule: a local problem sits by its source; broader issues go to the notification region. Each
alert: short title, scope, since-time where known, one next action if actionable; most severe first;
an amber age/gap says what became stale or what is missing. Alert text in primary foreground; fixed
text and shape cues alongside colour.

### Text, charts and special surfaces

- **Text:** local Jost for titles and section headings; Atkinson Hyperlegible Next for UI and body;
  the mono face or tabular figures for readings, times and identifiers. Primary ink for meaningful
  values, secondary ink for units and metadata, accent ink for links.
- **Fields, tables, menus:** canvas for routine fields and rows, quiet rules for grouping, selected
  fill for selected items, functional outline for visible control boundaries. Menus and dialogs on
  the secondary surface with a labelled title and keyboard focus; neutral scrim at the existing 40%
  opacity token.
- **Charts and relationships:** neutral axes, readable wire labels, fine grid lines; blue for the
  active trace or cursor; a visible gap and label for missing data; pending-copy coverage distinct
  from confirmed source loss (different line pattern and wording); categorical colours only for
  distinct series; direct labels where possible; patterns/shapes where series could be confused.
- **Categorical palette** (stable assignments): light #005B9C, #017862, #E26922, #B19168, #665D72,
  #A9604F, #00344C; dark #5FA0D6, #3FB39B, #F2884A, #CDB08A, #A598B8, #D08A78, #6AA3BF. Neutral ink
  for chart labels; check each essential mark against its actual background.

### Acceptance checks

- Semantic CSS tokens in React components only. Validate both explicit themes and the system-theme
  fallback.
- Contrast: ≥ 4.5:1 normal text, ≥ 3:1 large text, ≥ 3:1 for a boundary, focus indicator or
  graphical mark needed to understand or operate the UI. Check allowed foreground/background pairs in
  the browser, including selected, hovered, disabled and tinted states. (Functional outline ≈ 3.12:1
  on the light inset, ≈ 4.05:1 on the dark inset.)
- Review Site Overview, Model Relationships, Outputs, Decisions and Replay at desktop and tablet
  widths: a clear first place to look, one dominant action where action is needed, readable states,
  visible keyboard focus. Every added surface or colour must identify a region, encode evidence or
  help an operator act.


---

## Proposed tokens for operator screens

**Owner review, 27 November 2026.** The pump in sample A shows the distinction the walk-list screens need. “Flow” tells the operator what the instrument measures, **6.5** is the reading, and “L/s” supplies its unit. “Transfer enabled” is a command, so it has a different ink from the measured flow. [Desktop sample](generated-screen-samples/transfer.review-1366x768-light.png) · [Phone sample at night](generated-screen-samples/transfer.review-390x844-night.png)

| Decision | Kyubi today | Proposed token or rule | First use | Cost and acceptance check |
|---|---|---|---|---|
| Use one step for pack coverage | The original Languages pilot used 44 px counts. | Supporting text and controls 12 px, term and language labels 14 px, coverage 22 px at weight 350. Use 22 px at weight 600 for the selected language title. | [Revised Languages pilot](https://github.com/joe07leovin/Kyubi/blob/43b115ec/docs/designs/model-languages-pilot.html) | A 56 px pack row holds the language, use, count and meter. Check 20 packs across two columns at 1366 × 768. |
| Give the reading the largest type | [Tokens](kyubi-design-system.md#tokens) resolves body, caption and headings to 14 px. | `--size-reading: clamp(42px, 4.1vw, 60px)`, `--weight-reading: 350`, `--size-reading-label: 16px`, `--size-unit: 12px`. Use Jost for the primary reading with tabular numerals and a line height of 1.1. Keep ordinary table and form copy at the existing body size. | Site › In, set-up readings, Learning | Introduce four tokens. Check a negative value, a decimal, a long unit and a missing reading at 390 px and at desktop width. |
| Distinguish commanded, measured and off | [Tokens](kyubi-design-system.md#tokens) already defines accent, primary text and muted text in each theme. | `--ink-command: var(--accent-primary)`, `--ink-measured: var(--text-primary)`, `--ink-off: var(--text-muted)`. “Open valve” uses command ink. “Valve open” from position feedback uses measured ink. Show “Off” only for a known off state. | Process diagrams, Site › In, machine Relationships | Three aliases, no new palette. Check all three meanings in light and dark, with visible state words in each. |
| Align numbers and keep the unit attached | [Layout and components](kyubi-design-system.md#layout-and-components) defines rows and tables. | Give a group a shared right edge for values and a separate, consistent unit slot. Keep the name, instrument and value adjacent. Use a simple instrument shape for position, level or flow with a text equivalent. | Latest readings, Kept trends, generated plant screens | One reusable reading layout. At phone width, wrap groups before separating a number from its label or unit. |
| Group by process or machine | [Layout and components](kyubi-design-system.md#layout-and-components) uses layered surfaces and hairlines. | `--gap-reading-group: clamp(18px, 3vw, 48px)`, `--gap-reading-row: 8px`, `--inset-reading-group: clamp(14px, 1.5vw, 20px)`. Use one surface per process group and a hairline between its rows. | Site › Kept, Relationships, Languages proposal groups | Three spacing tokens. At 390 px preserve the group labels, reading size and process order. |
| Localise stale data and alarms | [Tokens](kyubi-design-system.md#tokens) assigns amber to stale or uncertain and red to alarm or loss. | Use the existing warning/error colour on a small mark beside the affected item. Show “Stale” plus age for a last-known value, “Unknown” plus a reason for a missing value, and a named condition for an alarm. Disabled actions keep the existing disabled style. | Transfer fault, latest readings, language conflicts | Requires age, reason or condition from the underlying data. Compare the same plant before and after the fault. [Fault sample](generated-screen-samples/transfer-fault.review-1366x768-light.png) |
| Make touch targets usable at the line | [Layout and components](kyubi-design-system.md#layout-and-components) defines button states and spacing. | Propose `--target-touch-min: 44px` for both dimensions of touch actions. The mark inside the hit area may stay small. | Trend picker, language conflict choices, diagram actions | Allow taller rows. Verify a phone user can select the intended item and keyboard focus stays visible. |
| Retain light and midnight for this pilot | [Tokens](kyubi-design-system.md#tokens) already specifies both palettes. | Defer a third dusk palette until a plant trial identifies a lighting condition the two existing modes cannot serve. | All operator screens | A third palette would need independent text, control and alarm contrast checks. |
| Keep alarm priority tied to evidence | [Tokens](kyubi-design-system.md#tokens) distinguishes warning and alarm. | Defer additional severity colours until the engine supplies a priority an operator can act on. Keep process lines and equipment neutral unless a documented state requires attention. | Alarms, Relationships and generated diagrams | Avoids assigning severity from a drawing. Verify a fault remains identifiable without hue. |

**Review together.** Compare normal transfer with the fault at the same size. Ask the operator which machine needs attention before asking for the exact reading. On the two-area plant, ask them to trace the return line and distinguish the manual return valve from the level-controlled inlet. The captures demonstrate the layouts. Operator recognition time still needs a witnessed trial. [Two-area sample](generated-screen-samples/wash-recovery.review-1366x768-light.png)

The sample uses its own trial values. The semantic aliases above are the proposed contract for application screens. The design reference is OpenBridge’s treatment of instruments and illumination. Kyubi supplies its own typefaces, palette, symbols and process relationships. [OpenBridge design](https://www.openbridge.no/design)

### Result for the light ground pilot

Languages and the normal Transfer station demonstrate this proposal. Night stays available through the theme control. Light is the default.

| Existing token | Proposed light value | What changes |
|---|---|---|
| bg-1, bg-2, bg-3 | #fcfbf8 | Page, app bar, rail and groups share warm white. Existing edge-2 (#d0d3d3) separates groups. |
| sel-bg, sel-fg | #eef2f6, #202322 | Selected list rows use a pale tint and a two-pixel accent mark. |
| fg-1, fg-2, fg-3 | #202322, #565b58, #565b58 | Primary and secondary text measure 15.32:1 and 6.69:1 against the ground. |
| blued | #375679 | Selection and the single primary action. Contrast is 7.33:1. |
| signal, gilt, sage | #a33028, #855609, #2f6a55 | Alarm or loss, uncertain or stale, and confirmed. Contrast is 6.74:1, 6.09:1 and 6.12:1. |

Applying these values globally would change the app bar and rail across all screens, plus grouped surfaces on Site, Model, Settings and Home. Those screens would each need a light-mode review of group boundaries, focus, selected rows and meaningful states. This proposal changes the two demonstration screens only.

The [desktop light capture](generated-screen-samples/transfer.review-1366x768-light.png) and [phone light capture](generated-screen-samples/transfer.review-390x844-light.png) show the proposed ground. Desktop and phone night captures accompany them. Mini proof 03e3b7ad passed all 93 browser tests.
