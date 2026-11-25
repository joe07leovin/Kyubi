# Kyubi and Nexo design standard (owner-approved 2026-11-23)

Supersedes `kyubi-design-system.md` wherever they differ. Baseline: `web/src/styles/tokens.css` on
main-work/test at 6bfc29de. References: NOMOS Tangente 101 (silver dial, blued-steel hands) for
light; Tangente midnight blue / neomatik 177 (dark dial, silver hands, small orange seconds) for
dark; Orion 301 for sparse markers and open space. The watches give colour roles and proportions;
the exact CSS values are below.

## Layout rules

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

## Surfaces and foreground

| Role | Light | Dark | Use |
|---|---|---|---|
| Primary background | #F7F7F5 | #0B1625 | App canvas, top bar, default fields, routine tables and lists |
| Secondary background | #E7E9E8 | #15253B | Rail, inspector, dialog, a region with a distinct job |
| Tertiary background | #D8DBDD | #1F3554 | One inset in a secondary surface, pressed neutral control, bounded comparison |
| Selected background | #C8D2DD | #2B4A76 | Selected row, node or rail item, with selected ink and an explicit selection cue |
| Primary foreground | #111213 | #EEEAE0 | Titles, values, body, control labels, alert messages |
| Secondary foreground | #46494C | #B9BCC2 | Labels, units, timestamps, helper text, readable diagram wires |
| Tertiary foreground | #46494C | #B9BCC2 | Captions, low-priority metadata (distinguished by size, weight, placement) |
| Selected foreground | #14243D | #EEF2F8 | Labels and values on the selected background |
| Decorative marks | #8A8E92 | #7D8796 | Idle ticks and ornamental rules |
| Page edge | #E3E5E4 | #172638 | Quiet page separators |
| Panel edge | #D0D3D3 | #23374F | Panel boundaries and row separators |
| Inset edge | #BCC1C4 | #2F4A6E | Boundaries within inset surfaces |
| Functional outline | #747A7F | #8295AE | Input/control boundary when needed to identify the control |
| Aperture ground | #E7E9E8 | #08111D | A window one level down from its holder: the map's inline picker and payload panel (owner 2026-11-25) |
| Aperture edge | #BCC1C4 | #050B14 | The aperture's thin inner edge at the top, and its soft inner shade (no drop shadow) |

Surface rule: start with the primary canvas; add a secondary surface only for a region with a
separate job; the tertiary fill only for a small interaction state or a functional inset. Quiet
edges for structure, secondary foreground for lines that carry information, neutral foreground for
readable text (placeholders included). Hierarchy by title/section/label/caption typography.

## Buttons and links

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

## Indicators and alerts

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

## Text, charts and special surfaces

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

## Acceptance checks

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
