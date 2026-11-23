// Site (owner live, 2026-11-23): page and tab padding from the design system, the flow and
// Machines as plates, Kept always there, nothing wider than the page; light and dark, small sizes.
import { en } from '../../src/strings/en';
import { login } from '../support/disposable';

const t = en.site;

describe('Site tabs', () => {
  for (const theme of ['light', 'dark']) {
    for (const [width, height] of [[1280, 720], [1366, 768]] as const) {
      it(`lays out Overview, In and Kept, ${theme}, ${String(width)}x${String(height)}`, () => {
        cy.viewport(width, height);
        login('/#/');
        cy.window().then((win) => { win.localStorage.setItem('kyubi.viewer.preferences.v1', JSON.stringify({ theme, askOpen: false, dismissedFault: null })); });
        cy.reload();
        for (const tab of ['overview', 'in', 'kept'] as const) {
          cy.visit(`/#/site?tab=${tab}`);
          cy.get('html').should('have.attr', 'data-theme', theme);
          cy.get('.view-tabs').should('be.visible');
          // Nothing touches the tab bar: 24px between the tabs and what follows.
          cy.get('.view-tabs').then(($tabs) => {
            const tabs = $tabs[0].getBoundingClientRect();
            // The first thing drawn under the tabs (an element of the page's own window).
            let below = $tabs[0].nextElementSibling;
            while (below !== null && below.getBoundingClientRect().height === 0) { below = below.nextElementSibling; }
            expect(below, `${tab}: something under the tabs`).not.to.equal(null);
            if (below !== null) {
              expect(below.getBoundingClientRect().top - tabs.bottom, `${tab}: space under the tabs`).to.be.at.least(24);
            }
          });
          cy.document().then((doc) => {
            expect(doc.documentElement.scrollWidth, `${tab} scrolls sideways`).to.be.at.most(doc.documentElement.clientWidth);
          });
          cy.wait(400);
          cy.screenshot(`site-live.${tab}-${String(width)}x${String(height)}-${theme}`, { capture: 'viewport', overwrite: true });
        }
        cy.contains('.view-tabs button', t.tabs.kept).should('exist');
      });
    }
  }
});
