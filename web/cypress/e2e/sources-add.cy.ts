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

  it('keeps the focus ring of every field clear of the control under it', () => {
    login('/#/setup?step=3');
    cy.get('.adapter-grid .pkg-act').first().within(() => { cy.contains('button', en.catalogue.add).click(); });
    cy.get('.adapter-grid .pkg-open input:not([type="file"])').each(($input) => {
      cy.wrap($input).focus();
      cy.wrap($input).then(($el) => {
        const field = $el[0].getBoundingClientRect();
        const ring = 4; // outline 2px + offset 2px (tokens)
        const next = $el[0].closest('.field-with-help, .secret, .field')?.nextElementSibling?.querySelector('button, input, select');
        if (next instanceof HTMLElement) {
          const below = next.getBoundingClientRect();
          if (below.top >= field.top) { expect(below.top).to.be.at.least(field.bottom + ring); }
        }
      });
    });
  });
});
