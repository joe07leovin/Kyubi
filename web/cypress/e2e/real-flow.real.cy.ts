// From a fresh box to readings, on the real engine, nothing stubbed: first run, a site, a TLS
// MQTT source with its CA uploaded, points chosen from the set-up draft, a test reading, an
// output, sign, and readings in Site › In (tools/e2e-real, web/cypress/real/walk.mjs).
import { WALK, act, type World } from '../real/play';

describe('a fresh box to readings, on the real engine', () => {
  it('walks every step', () => {
    cy.task<World>('freshWorld', null, { timeout: 180000 }).then((world) => {
      WALK.forEach((s, i) => {
        cy.task('log', `${String(i + 1)}/${String(WALK.length)} ${s.say}`);
        s.act.forEach((a) => { act(world, a); });
      });
    });
  });
});
