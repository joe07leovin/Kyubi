// Site › Tags and name checking (owner-approved docs/designs/site-tags.html and
// docs/designs/name-checking.html), built against the disposable fake engine: pictures beside each
// design, light and dark, small sizes first; one primary action; nothing scrolls sideways.
import { en } from '../../src/strings/en';
import { askClaude } from '../../src/test/samples';
import { login } from '../support/disposable';

describe('naming screens', () => {
  // Site › Tags and name checking beside their owner-approved designs (docs/designs/site-tags.html,
  // docs/designs/name-checking.html): the simulator's EXAMPLE Dublin site, at the small sizes
  // first, light and dark; during set-up (with the step band) and any day after.
  for (const theme of ['light', 'dark']) {
    for (const [width, height] of [[1280, 720], [1366, 768]] as const) {
      it(`shoots Site › Tags and name checking, ${theme}, ${String(width)}x${String(height)}`, () => {
        cy.viewport(width, height);
        login('/#/site?tab=tags');
        cy.window().then((win) => { win.localStorage.setItem('kyubi.viewer.preferences.v1', JSON.stringify({ theme, askOpen: false, dismissedFault: null })); });
        cy.reload();
        const size = `${String(width)}x${String(height)}`;
        for (const [part, route] of [['', '/#/site?tab=tags'], ['setup-', '/#/site?tab=tags&from=setup']] as const) {
          cy.visit(route);
          cy.get('html').should('have.attr', 'data-theme', theme);
          cy.contains(en.tags.pattern).should('be.visible');
          cy.contains(en.tags.fit(1198)).should('be.visible');
          cy.wait(500);
          cy.scrollTo('top', { ensureScrollable: false });
          cy.screenshot(`site-tags.built-${part}${size}-${theme}`, { capture: 'viewport', overwrite: true });
        }
        // The waiting tags with one selected: the bulk bar.
        cy.contains('h2', en.tags.waiting(1240)).scrollIntoView();
        cy.get('input[type="checkbox"][aria-label^="Select DUB-"]').first().check();
        cy.contains(en.tags.selected(1)).should('be.visible');
        cy.wait(300);
        cy.screenshot(`site-tags.built-list-${size}-${theme}`, { capture: 'viewport', overwrite: true });
        cy.get('main .btn').filter(':visible').should('have.length.at.most', 1);
        cy.document().then((doc) => {
          expect(doc.documentElement.scrollWidth, 'the page scrolls sideways').to.be.at.most(doc.documentElement.clientWidth);
        });
        // A rule typed in Ask on Rules: red, amber and blue lines with their fixes.
        // The disposable engine has no Ask provider; the rule box shows once one is set up.
        cy.intercept('POST', '/v1/look', (request) => {
          const body: unknown = request.body;
          if (typeof body === 'object' && body !== null && 'operation' in body && body.operation === 'ask_setup') { request.reply({ statusCode: 200, body: askClaude }); } else { request.continue(); }
        });
        cy.visit('/#/rules');
        cy.contains('.top-bar button', en.ask).click();
        cy.get('#ask-text').type('When PT-10l is above 6 KPA for 5 min and PT-205 is running, raise an alarm on P-101');
        cy.contains('aside', en.checking.toFix(1)).should('be.visible');
        cy.get('aside [data-severity="error"]').should('have.length', 1);
        cy.get('aside [data-severity="warning"]').should('have.length', 1);
        cy.get('aside [data-severity="info"]').should('have.length', 1);
        cy.contains('aside button', en.rules.ask.start).should('be.disabled');
        cy.wait(300);
        cy.screenshot(`name-checking.built-${size}-${theme}`, { capture: 'viewport', overwrite: true });
        // The fix, then a real name offered as the word is typed.
        cy.contains('aside button', en.checking.use('PT-101')).click();
        cy.contains('aside button', en.rules.ask.start).should('not.be.disabled');
        cy.get('#ask-text').type(' and pt-1');
        cy.get('[role="listbox"]').should('be.visible').and('contain', 'PT-102');
        cy.wait(300);
        cy.screenshot(`name-checking.built-menu-${size}-${theme}`, { capture: 'viewport', overwrite: true });
      });
    }
  }

});
