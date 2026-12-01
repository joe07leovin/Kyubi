// Ask for a rule, on the simulator: a file attaches through the one document upload, is kept, and
// Ask reads it back with the question.
import { en } from '../../src/strings/en';
import { login } from '../support/disposable';

const t = en.rules.ask;

describe('Ask › attach a file', () => {
  it('keeps the file, lists it and sends it with the question', () => {
    // Ask takes questions once a provider is chosen: a model on this computer needs no key.
    login('/#/settings');
    cy.get('input[name="ask-provider"][value="local"]').check({ force: true });
    cy.contains('button', en.settings.ask.apply).click();
    cy.contains(en.setup.inUse).should('be.visible');
    cy.visit('/#/rules');
    cy.get('#ask-toggle').click();
    cy.get('.ask-files input[type="file"]').selectFile({ contents: Cypress.Buffer.from('pump 1 runs hot'), fileName: 'notes.txt', mimeType: 'text/plain' }, { force: true });
    cy.get(`ul[aria-label="${t.attached}"]`).should('contain.text', 'notes.txt');
    cy.contains(t.uploadFailed('notes.txt')).should('not.exist');
    cy.contains('button', en.notifications.ruleExample).click();
    cy.contains('button', t.start).click();
    cy.contains('Read notes.txt').should('be.visible');
  });
});
