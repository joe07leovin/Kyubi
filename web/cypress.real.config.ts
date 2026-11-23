// The real-engine walks (cypress/e2e/*.real.cy.ts): each spec asks for a fresh world, a new
// `kyubi run` with the first run not done, a local TLS MQTT broker and a Sparkplug publisher
// (tools/e2e-real/launch.mjs). Nothing is stubbed. Run with `npm run e2e:real`; the program
// folder comes from KYUBI_E2E_PROGRAM (tools/e2e-real/README.md).
import { defineConfig } from 'cypress';
import type { World } from '../tools/e2e-real/launch.mjs';

export default defineConfig({
  allowCypressEnv: false,
  e2e: {
    baseUrl: process.env.KYUBI_WEB_URL ?? 'http://127.0.0.1:9470',
    specPattern: 'cypress/e2e/**/*.real.cy.ts',
    supportFile: false,
    video: false,
    screenshotOnRunFailure: true,
    defaultCommandTimeout: 20000,
    viewportWidth: 1366,
    viewportHeight: 900,
    async setupNodeEvents(on) {
      const { start, step, typedAt } = await import('../tools/e2e-real/launch.mjs');
      let world: World | null = null;
      const stop = () => { world?.stop(); world = null; };
      on('task', {
        log: (message: string) => { step(message); return null; },
        freshWorld: async () => {
          stop();
          world = await start();
          return { url: world.url, code: world.code, ca: world.ca, broker: world.broker, webhook: { url: world.webhook.url } };
        },
        engineLog: () => world?.log() ?? '',
        webhookBodies: () => world?.webhook.bodies().length ?? 0,
        webhookTyped: (point: string) => (world === null ? 'no world' : typedAt(world.webhook.bodies(), point)),
      });
      on('after:run', () => { stop(); });
    },
  },
});
