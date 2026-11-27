// End to end against a real `kyubi run` on the Mitsubishi memory simulator, prepared by
// tools/first-slice/prepare.py. The address, token and stop command come from the
// environment, never from code.
import { execSync } from 'node:child_process';
import { copyFileSync, existsSync, readFileSync } from 'node:fs';
import { basename } from 'node:path';
import { defineConfig } from 'cypress';

export default defineConfig({
  allowCypressEnv: false,
  e2e: {
    baseUrl: process.env.KYUBI_WEB_URL ?? 'http://127.0.0.1:9470',
    // The real-engine walks start their own Kyubi: cypress.real.config.ts (npm run e2e:real).
    excludeSpecPattern: ['**/*.real.cy.ts', '**/*.walk.cy.ts'],
    supportFile: false,
    video: false,
    screenshotOnRunFailure: true,
    defaultCommandTimeout: 15000,
    setupNodeEvents(on) {
      on('before:browser:launch', (browser, launch) => {
        if (browser.name === 'electron') { launch.preferences.width = 1600; launch.preferences.height = 1200; }
        return launch;
      });
      // A screenshot named "<design>.built-[<part>-]<size>-<theme>" is the built picture kept beside its
      // design (docs/designs/v27, or docs/designs for a design kept there), so a gate run refreshes the pictures a reviewer compares.
      on('after:screenshot', (details) => {
        const name = basename(details.path);
        if (/^[a-z-]+\.built-([a-z0-9-]+-)?\d+x\d+-(light|dark)\.png$/.test(name)) {
          // Beside its design: in v27, or a design kept at the top of docs/designs (site-tags.html).
          const design = name.slice(0, name.indexOf('.built-'));
          const top = new URL(`../docs/designs/${design}.html`, import.meta.url);
          const folder = design === 'compact-header' ? '../docs/designs/compact-header/' : existsSync(top) ? '../docs/designs/' : '../docs/designs/v27/';
          copyFileSync(details.path, new URL(`${folder}${name}`, import.meta.url));
        }
        return {};
      });
      on('task', {
        languageMock: () => {
          const source = new URL('../docs/designs/model-languages.html', import.meta.url);
          let html = readFileSync(source, 'utf8');
          for (const path of [
            '../../web/src/fonts/jost/Jost[wght].ttf',
            '../../web/src/fonts/atkinsonhyperlegiblenext/AtkinsonHyperlegibleNext[wght].ttf',
            '../../web/src/fonts/atkinsonhyperlegiblemono/AtkinsonHyperlegibleMono[wght].ttf',
            'logo/kyubi-light.svg', 'logo/kyubi-dark.svg',
          ]) {
            const mime = path.endsWith('.svg') ? 'image/svg+xml' : 'font/ttf';
            html = html.replace(path, `data:${mime};base64,${readFileSync(new URL(path, source)).toString('base64')}`);
          }
          return html;
        },
        log: (message: string) => { console.info(message); return null; },
        fakeTime: () => Number(process.env.KYUBI_FAKE_TIME_MS ?? Date.now()),
        referenceUrl: () => process.env.KYUBI_REFERENCE_URL ?? '',
        axeSource: () => readFileSync(new URL('./node_modules/axe-core/axe.min.js', import.meta.url), 'utf8'),
        token: () => process.env.KYUBI_FRONT_DOOR_TOKEN ?? '',
        canStopKyubi: () => (process.env.KYUBI_STOP_COMMAND ?? '') !== '',
        stopKyubi: () => {
          execSync(process.env.KYUBI_STOP_COMMAND ?? 'false');
          return null;
        },
      });
    },
  },
});
