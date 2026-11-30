import { en } from '../../src/strings/en';
import { knownDraft, login } from '../support/disposable';

describe('Unsaved setup edits', () => {
  // A known set-up draft, whatever another spec left in the same engine (never spec order).
  before(() => { knownDraft(); });
  for (const theme of ['light', 'dark']) {
    it(`keeps the typed site name when navigation is declined in ${theme}`, () => {
      cy.viewport(1366, 768);
      login('/#/setup?step=name');
      cy.window().then((win) => { win.localStorage.setItem('kyubi.viewer.preferences.v1', JSON.stringify({ theme, askOpen: false, dismissedFault: null })); });
      cy.reload();
      cy.get('#site-name').clear().type('Workshop draft');
      cy.contains('[role="status"]', en.unsaved.indicator).should('be.visible');
      cy.on('window:confirm', (message) => {
        expect(message).to.equal(en.unsaved.discard);
        return false;
      });
      cy.get(`a[aria-label="${en.setup.closeName}"]`).click();
      cy.get('#site-name').should('have.value', 'Workshop draft');
      cy.get('nav[aria-label="Main"]').contains('a', en.nav.model).click();
      cy.get('#site-name').should('have.value', 'Workshop draft');
      cy.screenshot(`setup-unsaved.built-1366x768-${theme}`, { capture: 'viewport', overwrite: true });
    });
  }
});
