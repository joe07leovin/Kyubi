// Visualisers in a real browser, against the fake-engine front door
// (cargo run -p kyubi-front-door --features test-support --example front_door).
// Shipped Trend and Latest start in their sandboxes and speak the contract; a hostile visualiser
// can neither read the screen, call out, navigate it nor stall it; removing one leaves the rest.
import { en } from '../../src/strings/en';
import { login } from '../support/disposable';

const t = en.source.trends;
const HOSTILE = `
  const report = [];
  try { fetch('/v1/look', { method: 'POST', body: '{"operation":"status"}' }).then(() => parent.postMessage({ kyubi: 'leak', fetch: 'answered' }, '*'), () => {}); } catch (e) {}
  try { parent.document.title = 'owned'; } catch (e) {}
  // The top window by a computed name: Cypress rewrites a literal "top.location" in served code to
  // the frame's own, which would test Cypress, not the sandbox.
  try { self['to' + 'p'].location.href = '/#/owned'; } catch (e) {}
  try { localStorage.setItem('x', '1'); } catch (e) {}
  try { document.cookie; } catch (e) {}
  const end = Date.now() + 2000;
  (function flood() { for (let i = 0; i < 5000; i++) { parent.postMessage({ kyubi: 'visualiser-v1', type: 'request', request: i, take: 'time_series', extra: 'x'.repeat(100) }, '*'); parent.postMessage('junk', '*'); } if (Date.now() < end) { setTimeout(flood, 0); } })();
`;

function catalogue(entries: (manifest: Record<string, unknown>[]) => Record<string, unknown>[]) {
  cy.request('/visualisers/catalog.json').then(({ body }: { body: { visualisers: Record<string, unknown>[] } }) => {
    cy.intercept('GET', '/visualisers/catalog.json', { body: { contract: 'visualiser-v1', visualisers: entries(body.visualisers) } });
  });
}

/** Kept mounts its visualisers only once a signal is chosen (UX-16): choose the first offered. */
function chooseSignal() {
  cy.get('select').select(1);
}

describe('visualisers', () => {
  it('starts the shipped Trend and Latest in their sandboxes and feeds them the chosen signals', () => {
    cy.intercept('POST', '/v1/look', (req) => { if (JSON.stringify(req.body).includes('"operation":"trend"')) { req.alias = 'trend'; } });
    login('/#/site?tab=kept');
    // Nothing is mounted until a signal is chosen (UX-16): no empty frames.
    cy.contains(t.empty).should('be.visible');
    cy.get('iframe').should('not.exist');
    chooseSignal();
    cy.get('iframe[title="Trend"]').should('have.attr', 'sandbox', 'allow-scripts');
    cy.get('[data-visualiser="trend"]').should('have.attr', 'data-state', 'ready');
    cy.get('[data-visualiser="table"]').should('have.attr', 'data-state', 'ready');
    cy.wait('@trend').its('request.headers.origin').should('not.eq', 'null');
  });

  it('keeps a hostile visualiser from reading, calling out, navigating or stalling the screen', () => {
    cy.request('/visualisers/trend/index.html').then(({ headers }) => {
      const policy = String(headers['content-security-policy']);
      expect(policy).to.contain('sandbox allow-scripts').and.contain("connect-src 'none'");
      cy.intercept('GET', '/visualisers/hostile/index.html', { headers: { 'content-security-policy': policy, 'content-type': 'text/html' }, body: '<!doctype html><script src="/assets/hostile-test.js"></script>' });
      cy.intercept('GET', '/assets/hostile-test.js', { headers: { 'content-type': 'text/javascript', 'access-control-allow-origin': '*' }, body: HOSTILE });
    });
    catalogue((shipped) => [...shipped, { ...shipped[0], id: 'hostile', title: 'Hostile' }]);
    let fromSandbox = 0;
    cy.intercept('/v1/**', (req) => { if (req.headers.origin === 'null') { fromSandbox += 1; } });
    login('/#/site?tab=kept');
    chooseSignal();
    cy.get('iframe[title="Hostile"]').should('exist');
    cy.wait(3000);
    cy.title().should('not.eq', 'owned');
    cy.location('hash').should('contain', 'site');
    // The screen still answers at once and the shipped visualisers still run.
    cy.contains('button', t.ranges(86_400_000)).click().should('have.attr', 'aria-pressed', 'true');
    cy.get('[data-visualiser="trend"]').should('have.attr', 'data-state', 'ready');
    cy.then(() => { expect(fromSandbox, 'calls from the sandbox').to.eq(0); });
  });

  it('leaves the screen working when a visualiser is removed', () => {
    catalogue((shipped) => shipped.filter((m) => m.id !== 'table'));
    login('/#/site?tab=kept');
    chooseSignal();
    cy.get('[data-visualiser="trend"]').should('have.attr', 'data-state', 'ready');
    cy.get('iframe[title="Latest"]').should('not.exist');
  });
});
