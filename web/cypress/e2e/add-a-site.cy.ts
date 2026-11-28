import { en } from '../../src/strings/en';
import { login } from '../support/disposable';

it('opens the Add a site choices from Home and edits the local site', () => {
  cy.viewport(1366, 768);
  login('/#/');
  cy.contains('a', en.setup.newSite).click();
  cy.contains('h2', en.setup.anotherPlant).should('be.visible');
  cy.contains('a', en.setup.editSetup).should('be.visible');
  cy.screenshot('add-a-site.built-entry-1366x768-light', { capture: 'viewport', overwrite: true });
  cy.contains('a', en.setup.editSetup).click();
  cy.get('#site-name').should('be.visible');
  cy.contains('button', 'Water and wastewater').click();
  cy.contains(en.setup.stackTitle).should('be.visible');
  cy.screenshot('add-a-site.built-name-1366x768-light', { capture: 'viewport', overwrite: true });
});
