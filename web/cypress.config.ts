// End to end against a real `kyubi run` on the Mitsubishi memory simulator, prepared by
// tools/first-slice/prepare.py. The address, token and stop command come from the
// environment, never from code.
import { execSync } from 'node:child_process';
import { defineConfig } from 'cypress';

export default defineConfig({
  e2e: {
    baseUrl: process.env.KYUBI_WEB_URL ?? 'http://127.0.0.1:9470',
    supportFile: false,
    video: false,
    screenshotOnRunFailure: true,
    defaultCommandTimeout: 15000,
    setupNodeEvents(on) {
      on('task', {
        log: (message: string) => { console.info(message); return null; },
        referenceUrl: () => process.env.KYUBI_REFERENCE_URL ?? '',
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
