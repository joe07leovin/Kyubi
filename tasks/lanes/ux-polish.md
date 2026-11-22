# UX polish from the owner's first install: icons, rail counts, motion, fonts
Status: BUILT (owner via reviewer, 2026-11-22)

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
5. Depth (added by the owner): three grounds (page bg-1, panels and cards bg-2, insets and the
   selected thing bg-3) with tonal edges (new --edge-1 for rules on the page); action roles
   (primary blued fill, secondary fg-2 outline, tertiary quiet link; state colours never mark an
   action); a five-step type scale by size and weight (title 24, section 16 medium, label 12
   medium, body 14, caption 12). The style check refuses an ad-hoc colour, size, weight or
   family on those properties, and rem/pt sizes (the hole the trend page and site fit used).

## Check
Vitest (no rail item renders a count on its icon), lint, the Cypress design-system gate steps,
pictures light and dark at 1280x720 and 1366x768 compared with v27, `tools/affected.py`.

## Decisions taken as the safer option
- Own icon drawings rather than a vendored set: no third-party licence to carry; the style
  follows the v27 designs.
- Counts stay as quiet text (not removed): a waiting decision is worth seeing, not shouting.
- Depth supersedes the design system's "fewer cards" rule (owner 2026-11-22): every titled
  panel is a plate on bg-2; still no shadows. The design-system document says so.
- The font cause could not be reproduced on the install itself: the same commit's fake front
  door loads all three faces (below). The release fix and the build-time warning (front door
  built from a web/dist without fonts) close both ways a binary gets stale or missing screens.

## Result

| Item | Commit | What |
|---|---|---|
| Brief | d76c6f2c | this file |
| 1 | d92a55f1 | own line icons, 24 grid, 1.25 non-scaling stroke, 16/20 px |
| 2 | 0a2e8e38 | rail count is quiet text after the label; no badge on any icon |
| 3 | 4c874c4f | Ask panel slides in and out, dialogs rise in, over --dur-base; reduced motion 0 |
| 4 | 7d151113 | release builds web/dist before the program and checks it; dist font check; front-door build warns on a font-less dist |
| 5 | 72018408 | depth: layers, action roles, type scale, token-only style check |

| Check | Result |
|---|---|
| Vitest | 29 files, 193 passed, 4 skipped (incl. no rail item shows a number beside its icon; motion hook; built dist ships the three fonts and the CSS references each) |
| Lint | eslint, stylelint (new kyubi/tokens-only, rem/pt refused), palette test: clean |
| Design-system gate steps (Cypress binary cannot be fetched here; the same assertions run with Playwright against the fake front door) | rail: 0 badges, 0 numbers beside icons; page rgb(246,246,244) vs panel rgb(235,236,235); secondary outline rgb(70,73,76), not the primary rgb(31,60,136); h1 Jost 400 24px; body Atkinson Hyperlegible Next; Ask panel k-slide-in 0.18s |
| Fonts loaded in the built app (document.fonts, every screen, both themes) | Jost, Atkinson Hyperlegible Next, Atkinson Hyperlegible Mono |
| Affected run (head 72018408, 617 s; 5 crates) | fmt, clippy, architecture ok; every unit and integration test passed; the four doctest steps failed with `can't find crate` (the shared build folder lost its libraries mid-run) and pass when rerun (`cargo test --doc` on the same crates: ok); web: only the Cypress binary missing |
| Contrast (axe color-contrast, Home, Site, Model, Rules, Decisions, light and dark, 1280x720) | 0 violations |

Pictures in docs/designs/v27/ux-polish/ (`<screen>.before-*` from origin/main e1d4e5dc's build,
`<screen>.after-*` from this branch; light and dark; after also at 1366x768):

| Screen | Before (light) | After (light) | Before (dark) | After (dark) |
|---|---|---|---|---|
| Home | ![](../../docs/designs/v27/ux-polish/home.before-1280x720-light.png) | ![](../../docs/designs/v27/ux-polish/home.after-1280x720-light.png) | ![](../../docs/designs/v27/ux-polish/home.before-1280x720-dark.png) | ![](../../docs/designs/v27/ux-polish/home.after-1280x720-dark.png) |
| Site | ![](../../docs/designs/v27/ux-polish/site.before-1280x720-light.png) | ![](../../docs/designs/v27/ux-polish/site.after-1280x720-light.png) | ![](../../docs/designs/v27/ux-polish/site.before-1280x720-dark.png) | ![](../../docs/designs/v27/ux-polish/site.after-1280x720-dark.png) |
| Model | ![](../../docs/designs/v27/ux-polish/model.before-1280x720-light.png) | ![](../../docs/designs/v27/ux-polish/model.after-1280x720-light.png) | ![](../../docs/designs/v27/ux-polish/model.before-1280x720-dark.png) | ![](../../docs/designs/v27/ux-polish/model.after-1280x720-dark.png) |
| Rules | ![](../../docs/designs/v27/ux-polish/rules.before-1280x720-light.png) | ![](../../docs/designs/v27/ux-polish/rules.after-1280x720-light.png) | ![](../../docs/designs/v27/ux-polish/rules.before-1280x720-dark.png) | ![](../../docs/designs/v27/ux-polish/rules.after-1280x720-dark.png) |

Compared with v27 (home.html, site.html, model.html, rules.html): same frame, rail, crumb and
regions; v27's numeric badge on Decisions is dropped on purpose (item 2); panels are now
plates on the sub-dial where v27 drew most regions flat on the page (item 5, owner's newer
call). The fake front door has no rules, so Rules shows its empty state.
