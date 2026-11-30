// UX review fixes (2026-11-29), in a browser against the fake engine. The simulator holds one
// output (example-uns: its contract broke), so a fault is open: the banner shows on Home and
// Site, lists the held output with its reason, and a dismissed banner stays dismissed until the
// open faults change. No clock waits: each step waits on the page or on the engine's answer.
import { en } from '../../src/strings/en';
import contract from '../../src/api/contract.json';
import { at, login } from '../support/disposable';

const banner = () => cy.get(`section[role="alert"][aria-label="${en.r2.faultTitle}"]`);
const newFault = { ...contract.sources.sources[0], source: 'press-new', state: 'stopped', cause: 'press-new refused the connection' };

/** Once `stop()` is called, every later sources answer carries one more stopped source. */
function sourceStopsLater(): { readonly stop: () => void } {
  let failing = false;
  cy.intercept('POST', '/v1/look', (request) => {
    if (at(request.body, 'operation') !== 'sources') { return; }
    if (!failing) { return; }
    request.continue((reply) => {
      const body: unknown = reply.body;
      const sources: unknown = at(body, 'sources');
      if (typeof body !== 'object' || body === null || !Array.isArray(sources)) { return; }
      reply.send({ ...body, sources: sources.map((source: unknown) => source).concat([newFault]) });
    });
  });
  return { stop: () => { failing = true; } };
}

/** The simulator's own stopped source leads the banner; the new one is under "Show more". */
function bannerCarriesNewFault() {
  banner().should('be.visible').find('button.more-faults').click();
  banner().find('.fault-list').should('contain.text', newFault.source);
}

describe('UX review', () => {
  it('shows the fault banner on Home and Site, never only a passing notice', () => {
    cy.viewport(1366, 768);
    const source = sourceStopsLater();
    login('/#/');
    banner().should('be.visible').then(source.stop);
    // A new fault: the passing notice names it.
    cy.get('.notification-toast').should('contain.text', newFault.source);
    // The notice folds away after its time (an engine setting); the banner stays and carries it.
    cy.get('.notification-toast', { timeout: 60_000 }).should('not.exist');
    bannerCarriesNewFault();
    cy.visit('/#/site');
    banner().should('be.visible');
  });

  it('lists a held output as a fault with the reason it is held', () => {
    cy.viewport(1366, 768);
    login('/#/');
    cy.get('#notifications-toggle').click();
    cy.contains('example-uns').should('be.visible');
    // Held until fixed with its cause, in the panel as on the banner (never "stopped").
    cy.contains(en.r3.heldBecause('')).should('be.visible');
  });

  it('keeps a dismissed banner closed until the open faults change', () => {
    cy.viewport(1366, 768);
    const source = sourceStopsLater();
    login('/#/');
    // Every open fault is known (the held output comes from a second answer) before it is dismissed.
    banner().should('be.visible').find('button.more-faults').click();
    banner().find('.fault-list').should('contain.text', 'example-uns');
    banner().find(`button[aria-label="${en.r3.hideFault}"]`).click();
    banner().should('not.exist');
    cy.reload();
    // The same faults are open again, the held output too, and the banner stays closed.
    cy.get('#notifications-toggle').click();
    cy.get('.notification-list').should('contain.text', 'example-uns');
    banner().should('not.exist');
    cy.get('#notifications-toggle').click().then(source.stop);
    // A source stops: the open faults changed, so the banner is back with the new one.
    bannerCarriesNewFault();
  });

  it('says nothing in green while the view is live', () => {
    cy.viewport(1366, 768);
    login('/#/');
    cy.get('header.top-bar [data-tone="ok"]').should('not.exist');
  });
});
