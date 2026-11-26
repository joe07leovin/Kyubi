// Decisions › Names beside v27 decisions.html, against the disposable fake engine: one header
// row aligned with its columns; a machine with one tag is one row with its reason under the
// name, in plain words; a machine with two or more has a head with its count and one action.
import { en } from '../../src/strings/en';
import { login } from '../support/disposable';

const d = en.decisions;

describe('Decisions › Names rows', () => {
  it('draws a lone tag as one row and a group of many under one head', () => {
    cy.viewport(1366, 768);
    login('/#/decisions?filter=names');
    cy.get('table.decisions').within(() => {
      cy.get('thead tr').should('have.length', 1);
      cy.get('thead tr th[scope="col"]').should('have.length', 4);
      // The simulator's LIC100 has no machine: one row, no head, the reason under its name.
      cy.contains('tr', 'LIC100').within(() => {
        cy.root().should('not.have.class', 'decision-group');
        cy.contains(d.notInPattern('LIC100', 'Machine')).should('be.visible');
      });
      cy.contains(/No known pattern matched/).should('not.exist');
      // press-1 holds many tags: one head with the count and one Confirm for all of them.
      cy.contains('tr.decision-group', 'press-1').within(() => {
        cy.contains(/names$/).should('exist');
        cy.contains('button', /^Confirm \d+ in press-1$/).should('be.visible');
      });
    });
  });

  for (const theme of ['light', 'dark']) {
    for (const [width, height] of [[1280, 720], [1366, 768]] as const) {
      it(`shoots Decisions › Names, ${theme}, ${String(width)}x${String(height)}`, () => {
        cy.viewport(width, height);
        login('/#/decisions?filter=names');
        cy.window().then((win) => { win.localStorage.setItem('kyubi.viewer.preferences.v1', JSON.stringify({ theme, askOpen: false, dismissedFault: null })); });
        cy.reload();
        cy.get('html').should('have.attr', 'data-theme', theme);
        cy.get('table.decisions').should('be.visible');
        cy.screenshot(`decisions.built-names-${String(width)}x${String(height)}-${theme}`, { capture: 'viewport', overwrite: true });
      });
    }
  }
});
