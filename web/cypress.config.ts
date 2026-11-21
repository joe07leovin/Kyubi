// End to end against a real `kyubi run` on the Mitsubishi memory simulator, prepared by
// tools/first-slice/prepare.py. The address, token and stop command come from the
// environment, never from code.
import { execSync } from 'node:child_process';
import { copyFileSync, readFileSync } from 'node:fs';
import { basename } from 'node:path';
import { defineConfig } from 'cypress';

export default defineConfig({
  allowCypressEnv: false,
  e2e: {
    baseUrl: process.env.KYUBI_WEB_URL ?? 'http://127.0.0.1:9470',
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
      // design in docs/designs/v27, so a gate run refreshes the pictures a reviewer compares.
      on('after:screenshot', (details) => {
        const name = basename(details.path);
        if (/^[a-z-]+\.built-([a-z0-9-]+-)?\d+x\d+-(light|dark)\.png$/.test(name)) {
          copyFileSync(details.path, new URL(`../docs/designs/v27/${name}`, import.meta.url));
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
