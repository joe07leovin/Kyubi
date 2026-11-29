// UX review fixes (2026-11-29), in a browser against the fake engine. The simulator holds one
// output (example-uns: its contract broke), so a fault is open: the banner shows on Home and
// Site, lists the held output with its reason, and a dismissed banner stays dismissed.
import { en } from '../../src/strings/en';
import { login } from '../support/disposable';

const banner = () => cy.get(`section[role="alert"][aria-label="${en.r2.faultTitle}"]`);

describe('UX review', () => {
  it('shows the fault banner on Home and Site, never only a passing notice', () => {
    cy.viewport(1366, 768);
    login('/#/');
    banner().should('be.visible');
    // The notice in the top bar folds away; the banner stays.
    cy.wait(9000);
    banner().should('be.visible');
    cy.visit('/#/site');
    banner().should('be.visible');
  });

  it('lists a held output as a fault with the reason it is held', () => {
    cy.viewport(1366, 768);
    login('/#/');
    cy.get('#notifications-toggle').click();
    cy.contains('example-uns').should('be.visible');
    cy.contains(en.source.map.heldBecause).should('be.visible');
  });

  it('keeps a dismissed banner closed until the open faults change', () => {
    cy.viewport(1366, 768);
    login('/#/');
    banner().find(`button[aria-label="${en.r3.hideFault}"]`).click();
    banner().should('not.exist');
    cy.reload();
    cy.get('main#view h1').should('be.visible');
    banner().should('not.exist');
  });

  it('says nothing in green while the view is live', () => {
    cy.viewport(1366, 768);
    login('/#/');
    cy.get('header.top-bar [data-tone="ok"]').should('not.exist');
  });
});
