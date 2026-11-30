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
          // The tabs sit in the one compact page bar, not in the page.
          cy.get('.top-bar .page-tabs .view-tabs').should('be.visible');
          cy.get('main#view .view-tabs').should('not.exist');
          // Nothing touches the bar: the page's own padding (16px) between the tabs and what follows.
          cy.get('.top-bar .page-tabs .view-tabs').then(($tabs) => {
            const tabs = $tabs[0].getBoundingClientRect();
            const view = $tabs[0].ownerDocument.querySelector('main#view .tab-body');
            // The first thing drawn under the tabs (an element of the page's own window).
            const drawn = view === null ? [] : Array.from(view.querySelectorAll('*')).filter((el) => el.getBoundingClientRect().height > 1);
            expect(drawn.length, `${tab}: something under the tabs`).to.be.greaterThan(0);
            const top = Math.min(...drawn.map((el) => el.getBoundingClientRect().top));
            expect(top - tabs.bottom, `${tab}: space under the tabs`).to.be.at.least(16);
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
