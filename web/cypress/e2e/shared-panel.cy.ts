import contract from '../../src/api/contract.json';
import { en } from '../../src/strings/en';
import { at, login } from '../support/disposable';

it('shares one panel and keeps an Ask message across a panel switch and navigation', () => {
  cy.intercept('POST', '/v1/look', (request) => {
    if (at(request.body, 'operation') === 'ask_setup') {
      request.reply({ body: { ...contract.ask_setup, ready: true, provider: 'claude', reason: null, key_stored: true } });
    }
  });
  login('/#/site');
  cy.get('body').type('{ctrl}k');
  cy.get('#ask-data-text').should('be.focused').type('How many signals were read?');
  cy.get('#notifications-toggle').click();
  cy.get('aside.ask-panel').should('have.length', 1).and('have.attr', 'aria-label', en.notifications.title);
  cy.get('#ask-toggle').click();
  cy.get('#ask-data-text').should('have.value', 'How many signals were read?');
  cy.get('nav[aria-label="Main"]').contains('a', en.nav.model).click();
  cy.get('#ask-data-text').should('have.value', 'How many signals were read?');
  cy.get('body').type('{esc}');
  cy.get('#ask-toggle').should('be.focused').and('have.attr', 'aria-expanded', 'false');
});
