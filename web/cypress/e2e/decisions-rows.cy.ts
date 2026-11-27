import { login } from '../support/disposable';

describe('Decisions › Names', () => {
  for (const theme of ['light', 'dark']) {
    for (const [width, height] of [[1280, 720], [1366, 768]] as const) {
      it(`shoots Decisions › Names, ${theme}, ${String(width)}x${String(height)}`, () => {
        cy.viewport(width, height);
        login('/#/decisions?filter=names');
        cy.window().then((win) => { win.localStorage.setItem('kyubi.viewer.preferences.v1', JSON.stringify({ theme, askOpen: false, dismissedFault: null })); });
        cy.reload();
        cy.get('html').should('have.attr', 'data-theme', theme);
        cy.get('.tab-body a[href="#/site?tab=tags"]').should('be.visible');
        cy.screenshot(`decisions-names.built-${String(width)}x${String(height)}-${theme}`, { capture: 'viewport', overwrite: true });
      });
    }
  }
});
