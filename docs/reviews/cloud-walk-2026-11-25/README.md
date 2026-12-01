# Cloud walk, 2026-11-25

Captures of a walk on a fresh box, from first run to typed rows in PostgreSQL, driven by the
repo's Cypress (`web/cypress.cloud-walk.config.ts`) and `tools/e2e-real/cloud-walk.mjs` against the
real engine and the real web screens, with no `cy.intercept`.

- `01` to `20` `.png`: the screen at each of the 20 steps (first run, set-up, source, tags, model,
  output, delivered rows). `20-postgres-plant-model.txt` is the matching PostgreSQL output.
- `results.json`: the pass or fail of each step.
- `upgrade-adapters.txt`: transcript of replacing a stale installed adapter with the bundled one
  (`tools/e2e-real/upgrade-adapters.sh`).
