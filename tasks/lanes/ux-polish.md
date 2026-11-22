# UX polish from the owner's first install: icons, rail counts, motion, fonts
Status: BRIEF (owner via reviewer, 2026-11-22)

Branch: main-work/ux-polish, from main. Never push to main. Web only, plus the release workflow.

## Why
The owner's first real install showed: uneven rail icons, a number sitting on the Decisions
icon, the Ask panel jumping in and out, and Segoe instead of Kyubi's fonts.

## Build (one commit each, pushed)
1. Icons: one minimal line set for the rail and screen icons: Kyubi's own drawings on a 24
   grid, round caps and joins, drawn at 16 and 20 px with a 1.25 px stroke at any size
   (non-scaling stroke); one file, offline; recorded in kyubi-ui-components.md. Package icons
   stay package data.
2. No numbers on icons: the Decisions count leaves the icon and becomes quiet text after the
   label ("Decisions 12" in the muted caption style); the full sentence stays for screen readers.
3. Motion: the Ask panel slides and fades in and out (transform and opacity, `--dur-base`,
   `--ease-ui`); dialogs fade in; `prefers-reduced-motion` sets the durations to 0 (tokens).
4. Fonts: Jost and Atkinson Hyperlegible Next/Mono are already bundled; the installed app fell
   back to Segoe because the release workflow never builds the web app, so a release binary
   embeds whatever web/dist is on the build machine (stale or missing). The release builds
   web/dist before the program; a build check fails when dist lacks the three font files or the
   CSS does not reference them.

## Check
Vitest (no rail item renders a count on its icon), lint, the Cypress design-system gate steps,
pictures light and dark at 1280x720 and 1366x768 compared with v27, `tools/affected.py`.

## Decisions taken as the safer option
- Own icon drawings rather than a vendored set: no third-party licence to carry; the style
  follows the v27 designs.
- Counts stay as quiet text (not removed): a waiting decision is worth seeing, not shouting.

## Result
