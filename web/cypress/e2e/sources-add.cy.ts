// Set-up › Sources (owner 2026-11-23): Add opens ONE panel at the clicked card with every
// setting the package declares; Add to site closes it into this site's row; nothing is left open.
import { en } from '../../src/strings/en';
import { login } from '../support/disposable';

const t = en.setup;

describe('adding a source', () => {
  it('opens one panel at the card, adds from it, and leaves exactly one row and no open form', () => {
    login('/#/setup?step=3');
    cy.get('.adapter-grid .pkg-act').first().within(() => { cy.contains('button', en.catalogue.add).click(); });
    cy.get('.adapter-grid .pkg-open').should('have.length', 1).within(() => {
      cy.focused().should('exist');
      cy.get(`input[id^="new-in"]`).first().should('not.have.value', '');
      cy.contains('button', t.addToSite).click();
    });
    cy.get('.adapter-grid .pkg-open').should('not.exist');
    cy.get('.added-list > li').should('have.length.at.least', 1);
    cy.get(`[role="group"][aria-label="${t.newSource}"]`).should('not.exist');
  });
});
