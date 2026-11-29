# Kyubi web screens

React with TypeScript (strict), built by Vite into static files that the `kyubi` binary embeds
and its front door serves on the same address. Nothing is fetched from the internet at run
time: no CDN, no outside font, no analytics. It works in a plant with no internet.

## Guides followed

| Guide | How it is enforced |
| --- | --- |
| [Rules of React](https://react.dev/reference/rules) | `eslint-plugin-react-hooks` (recommended rules, including refs and purity) |
| [Google TypeScript Style Guide](https://google.github.io/styleguide/tsguide.html) | `typescript-eslint` `strict-type-checked` and `stylistic-type-checked`; TypeScript `strict`, `noUncheckedIndexedAccess`, `exactOptionalPropertyTypes`; no `any`, no `!`, no `as` outside `src/api/decode.ts` |
| [Bulletproof React](https://github.com/alan2207/bulletproof-react) structure | `src/features/*` never import each other; `src/components`, `src/api` and `src/strings` never import a feature (lint `no-restricted-imports`) |
| Accessibility | `eslint-plugin-jsx-a11y` strict; an accessibility check (`src/test/a11y.ts`) in the component tests |
| Words and numbers | every visible word from `src/strings/en.ts` (`react/jsx-no-literals`); no numbers in code but 0, 1 and -1 (`no-magic-numbers`); colours, type and spacing only as tokens in `src/styles/tokens.css`, taken from the owner's design `docs/designs/kyubi-ui-v26.html` |

## Layout

- `src/api/` the API layer: `types.ts` (the engine's shapes), `decode.ts` (the one checked
  boundary), `client.ts` (the only code that calls the engine). `contract.json` is written by
  the Rust test `web_contract_samples_match` from the engine's own types and decoded by
  `decode.test.ts`, so the page and the engine cannot drift.
- `src/components/` small generic parts: panel, screen header, section switch, expandable table,
  count-free cursor controls (when no total exists), pager, tree node, status
  badge, age, quantity (value and unit), empty state, confirm dialog, banner, navigation,
  flow map/node, list/detail, source cell, discovery strip, detail list and stats. The inventory
  is `docs/designs/kyubi-ui-components.md`; each visual pattern has one implementation.
- `src/app/engine.tsx`: one TanStack Query cache, one entry per exact engine question, shared
  in-flight work and refresh/stale/garbage-collection times from the engine. A transport failure
  hides every previous response; recovery of another question cannot revive cached readings.
  Confirm and correct invalidate all engine views. `src/app/url.ts` owns page state in the URL
  (site, tab, selection and opaque paging cursors). One preferences context remembers theme, Ask open/closed and the latest dismissed fault in this browser profile and front-door origin; no token is put in local storage. Ask starts closed.
- `src/app/registry.tsx` screens and the navigation as data: id, route, engine views, screen.
  Adding a screen adds an entry and its parts.
- `src/features/` one folder per screen: `home`, `site` (Site and Source detail), `model`, `setup` (the set-up Form), `settings`, `rules`, `decisions`, `learning`, `ask-data`, and `auth` for the login. Model opens on the plant; its naming queue has its own tab.
  The naming table (`components/NamingTable.tsx`) is one part, mounted by Model and by the Tag
  names step (`#/setup/tag-names`); look-alike counts come from the engine, never a browser pattern matcher.
  Site draws each source and output as its own box and arrow (`components/SiteFlow.tsx`); a
  source's readings are on its Source detail (Signals) and ask the engine for that source's page.
  The overview joins reviewed package metadata with observed status and storage. Model uses
  the selected schema's owner level, containing node, dictionary requirements/unit symbols, structured mapping/tag bindings and latest sealed values; no source-name parsing in the UI.
  `[site]` in the workspace's complete `screens.toml` names this collector's explicit site;
  without it the screen says “Site not named”. It never guesses the site from a schema field.
- Screen numbers (refresh, page size, stale time) come from the engine (`config/screens.toml`).
- Tests: `src/app/states.test.tsx` (every data panel loading, empty, refused, no answer, full,
  old), `src/app/keyboard.test.tsx` (the six goal steps by keyboard alone),
  `src/features/site/load.test.tsx` (2,000 unsure tags, each page turn timed).

## Checks

```bash
python3 tools/checks.py web
```

Installs exactly the lockfile, then type check, lint, build, component tests (Vitest), the
built-file check (no address outside Kyubi), licences (deny.toml's list plus `licences.toml`)
and `npm audit`, then real-browser axe contrast in both themes, local font loading, preference persistence and one primary action per working screen. Stylelint enforces central colours/pixel values, transform/opacity motion and shared focus-visible outlines; ESLint refuses inline styles, em dashes and index keys. An advisory or another licence needs a dated decision in
`.github/checks.toml`. End to end (Cypress) against a running Kyubi, see
`docs/tutorials/first-slice.md`:

```bash
KYUBI_FRONT_DOOR_TOKEN=... KYUBI_STOP_COMMAND='pkill -f "[k]yubi --config"' npx cypress run
```

Jost headings, Atkinson Hyperlegible Next body and Atkinson Hyperlegible Mono data are shipped locally. Variable faces cover the declared weights; OFL notices and pinned upstream hashes are in `src/fonts/NOTICE.md`, and the build embeds `font-licences.txt`. No runtime font service is used.

Icons are Lucide (`lucide-react` 1.70.0, ISC licence, pinned in package.json and bundled at build; no icon is fetched). Every screen icon goes through `src/components/Icon.tsx` at 16 or 20 px with a 1.5 px stroke; adapter pictures stay package data, drawn by `AdapterIcon` in the same style. `tools/icons.test.ts` refuses any other icon.

The layout-evidence Cypress spec uses the existing Rust fake-engine example (not plant data).
The shared runner starts it in a disposable folder and serves only the reference and local
fonts (never the checkout). From the repository root, after building the page:

```bash
python3 tools/first-slice/check_web.py --spec cypress/e2e/review-layout.cy.ts
```

This captures whole windows at 1440 x 1000 in both themes beside v26, and measures the banners.
The normal web gate runs `design-system.cy.ts` through the same runner. Cypress's pinned
browser is installed by npm when absent; Linux also needs Cypress's normal desktop libraries
and Xvfb. No Node or browser test dependency ships in the Kyubi executable.
