// From a fresh box to readings, on the real engine, nothing stubbed: first run, a site, a TLS
// MQTT source with its CA uploaded, points chosen from the set-up draft, a test reading, an
// output, sign, and readings in Site › In (tools/e2e-real, web/cypress/real/walk.mjs).
import { WALK, act, type World } from '../real/play';

const ready = WALK.filter((s) => s.pending === undefined);
const pending = WALK.filter((s) => s.pending !== undefined);

describe('a fresh box to readings, on the real engine', () => {
  let world: World | null = null;
  it('walks every step', () => {
    cy.task<World>('freshWorld', null, { timeout: 180000 }).then((made) => {
      world = made;
      ready.forEach((s, i) => {
        cy.task('log', `${String(i + 1)}/${String(ready.length)} ${s.say}`);
        s.act.forEach((a) => { act(made, a); });
      });
    });
  });
  // Expected-pending: these fail until the named fix lands. They run and fail, said as such;
  // never skipped.
  pending.forEach((s) => {
    it(`${s.say} (EXPECTED-PENDING: ${String(s.pending)})`, () => {
      cy.wrap(null).then(() => {
        if (world === null) { throw new Error('the walk did not start'); }
        const made = world;
        cy.task('log', `pending: ${s.say}`);
        s.act.forEach((a) => { act(made, a); });
      });
    });
  });
});
