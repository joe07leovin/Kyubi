// The cloud walk (docs/reviews/cloud-walk-2026-11-25): the real engine, a local Mosquitto with a
// simulated Sparkplug B edge node sending DDATA only, and a local PostgreSQL output. Nothing is
// stubbed (no cy.intercept). Each step is one test, run in order on one page, with a screenshot.
//   KYUBI_E2E_PROGRAM=<program folder> npx cypress run --config-file cypress.cloud-walk.config.ts
import { defineConfig } from 'cypress';
import { mkdirSync, renameSync, writeFileSync } from 'node:fs';
import type { WalkWorld } from '../tools/e2e-real/cloud-walk.mjs';

const OUT = '../docs/reviews/cloud-walk-2026-11-25';

export default defineConfig({
  allowCypressEnv: false,
  screenshotsFolder: OUT,
  trashAssetsBeforeRuns: false,
  e2e: {
    baseUrl: process.env.KYUBI_WEB_URL ?? 'http://127.0.0.1:9470',
    specPattern: 'cypress/e2e/cloud-walk.walk.cy.ts',
    supportFile: false,
    video: false,
    screenshotOnRunFailure: false,
    testIsolation: false,
    defaultCommandTimeout: 20000,
    viewportWidth: 1280,
    viewportHeight: 900,
    async setupNodeEvents(on) {
      const { start, step, psql } = await import('../tools/e2e-real/cloud-walk.mjs');
      // Cypress checks baseUrl before the first test: the world is made here, once per run.
      let world: WalkWorld | null = await start();
      const results: { step: string; state: string; error: string }[] = [];
      const stop = () => { world?.stop(); world = null; };
      on('task', {
        log: (message: string) => { step(message); return null; },
        freshWorld: () => {
          if (world === null) { throw new Error('the world was stopped'); }
          return { url: world.url, code: world.code, broker: world.broker, database: world.database };
        },
        engineLog: () => world?.log() ?? '',
        psql: (sql: string) => psql(sql),
        // A text record beside the screenshots (test data only).
        save: ({ name, text }: { name: string; text: string }) => {
          mkdirSync(OUT, { recursive: true });
          writeFileSync(`${OUT}/${name}`, text);
          return null;
        },
        record: (r: { step: string; state: string; error: string }) => {
          results.push(r);
          writeFileSync(`${OUT}/results.json`, `${JSON.stringify(results, null, 1)}\n`);
          return null;
        },
      });
      on('after:screenshot', (details) => {
        // Saved flat as NN-step.png, not in a folder per spec.
        mkdirSync(OUT, { recursive: true });
        const name = `${OUT}/${details.name}.png`;
        renameSync(details.path, name);
        return { path: name };
      });
      on('after:run', () => { stop(); });
      // The screenshots are 1280 x 900: the headless window must hold the whole viewport.
      on('before:browser:launch', (browser, options) => {
        if (browser.name === 'electron') {
          options.preferences.width = 1280;
          options.preferences.height = 1000;
        } else if (browser.family === 'chromium') {
          options.args.push('--window-size=1280,1000');
        }
        return options;
      });
    },
  },
});
