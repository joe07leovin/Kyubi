// End to end against a real `kyubi run` on the Mitsubishi memory simulator, prepared by
// tools/first-slice/prepare.py. The address, token and stop command come from the
// environment, never from code.
import { execSync } from 'node:child_process';
import { appendFileSync, copyFileSync, existsSync, readFileSync } from 'node:fs';
import { basename, relative } from 'node:path';
import { fileURLToPath } from 'node:url';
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
        if (/^[a-z][a-z0-9-]*\.built-([a-z0-9-]+-)?\d+x\d+-(light|dark)\.png$/.test(name)) {
          // Beside its design: in v27, or a design kept at the top of docs/designs (site-tags.html).
          const design = name.slice(0, name.indexOf('.built-'));
          const top = new URL(`../docs/designs/${design}.html`, import.meta.url);
          const folder = design === 'compact-header' ? '../docs/designs/compact-header/' : existsSync(top) ? '../docs/designs/' : '../docs/designs/v27/';
          const destination = new URL(`${folder}${name}`, import.meta.url);
          copyFileSync(details.path, destination);
          const manifest = process.env.KYUBI_CAPTURE_MANIFEST;
          if (manifest) {
            const designs = fileURLToPath(new URL('../docs/designs/', import.meta.url));
            appendFileSync(manifest, relative(designs, fileURLToPath(destination)) + '\n');
          }
        }
        return {};
      });
      on('task', {
        plantMock: (sample: string) => {
          if (!['transfer', 'transfer-fault', 'wash-recovery'].includes(sample)) {
            throw new Error('Unknown plant sample');
          }
          const directory = new URL('../docs/designs/generated-screen-samples/', import.meta.url);
          const source = readFileSync(new URL(sample + '.html', directory), 'utf8');
          const font = '../../../web/src/fonts/jost/Jost[wght].ttf';
          const css = readFileSync(new URL('samples.css', directory), 'utf8')
            .replace(font, 'data:font/ttf;base64,' + readFileSync(new URL(font, directory)).toString('base64'));
          return source.replace('<link rel="stylesheet" href="samples.css">', () => '<style>' + css + '</style>');
        },
        languageMock: (pilot: boolean) => {
          const source = new URL(pilot ? '../docs/designs/model-languages-pilot.html' : '../docs/designs/model-languages.html', import.meta.url);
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
