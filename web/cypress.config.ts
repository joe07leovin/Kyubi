// End to end against a real `kyubi run` on the Mitsubishi memory simulator, prepared by
// tools/first-slice/prepare.py. The address, token and stop command come from the
// environment, never from code.
import { execSync } from 'node:child_process';
import { connect } from 'node:net';
import { appendFileSync, copyFileSync, existsSync, mkdirSync, readFileSync } from 'node:fs';
import { basename, relative } from 'node:path';
import { fileURLToPath } from 'node:url';
import { defineConfig } from 'cypress';

/** Puts the disposable fake engine back as it started, through its own control port (the
 * front_door example), so every spec starts from a known engine whatever ran before it. */
function resetFakeEngine(control: string): Promise<void> {
  const [host = '', port = ''] = control.split(':');
  return new Promise((resolve, reject) => {
    let answer = '';
    const socket = connect(Number(port), host, () => { socket.end('reset\n'); });
    socket.setEncoding('utf8');
    socket.on('data', (chunk: string) => { answer += chunk; });
    socket.on('error', reject);
    socket.on('close', () => { if (answer.trim() === 'ok') { resolve(); } else { reject(new Error(`fake engine reset answered "${answer.trim()}"`)); } });
  });
}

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
    // Keep the pages' own Content-Security-Policy (Cypress strips the whole header by default and
    // keeps only what does not get in its way when this is true): the screens run under the
    // policy they ship with, and a visualiser's "no network" is the browser's, as in production.
    experimentalCspAllowList: true,
    setupNodeEvents(on) {
      on('before:browser:launch', (browser, launch) => {
        if (browser.name === 'electron') { launch.preferences.width = 1600; launch.preferences.height = 1200; }
        return launch;
      });
      // A screenshot named "<design>.built-[<part>-]<size>-<theme>" is the built picture kept beside its
      // design (docs/designs/v27, or docs/designs for a design kept there), so a gate run refreshes the pictures a reviewer compares.
      // Against the disposable fake engine (tools/first-slice/check_web.py), each spec starts from
      // the engine as it started; never from what an earlier spec left. A real engine has no reset.
      const control = process.env.KYUBI_FAKE_CONTROL ?? '';
      if (control !== '') { on('before:spec', () => resetFakeEngine(control)); }
      on('after:screenshot', (details) => {
        const name = basename(details.path);
        if (/^[a-z][a-z0-9-]*\.built-([a-z0-9-]+-)?\d+x\d+-(light|dark)\.png$/.test(name)) {
          // Beside its design: in v27, or a design kept at the top of docs/designs (site-tags.html).
          const design = name.slice(0, name.indexOf('.built-'));
          const top = new URL(`../docs/designs/${design}.html`, import.meta.url);
          const folder = design === 'compact-header' ? '../docs/designs/compact-header/' : design.startsWith('prototype-') ? '../docs/designs/v27/prototype/' : existsSync(top) ? '../docs/designs/' : '../docs/designs/v27/';
          const destination = new URL(`${folder}${name}`, import.meta.url);
          mkdirSync(new URL(folder, import.meta.url), { recursive: true });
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
