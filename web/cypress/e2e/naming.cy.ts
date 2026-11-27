// Site › Tags and name checking (owner-approved docs/designs/site-tags.html and
// docs/designs/name-checking.html), built against the disposable fake engine: pictures beside each
// design, light and dark, small sizes first; one primary action; nothing scrolls sideways.
import { en } from '../../src/strings/en';
import { askClaude, AT, ruleDetail, ruleList } from '../../src/test/samples';
import { login } from '../support/disposable';

/** A YEAR around the samples' clock: times there are moved to now, keeping their distance. */
const YEAR_MS = 365 * 24 * 3_600_000;
function recent(value: unknown): unknown {
  if (typeof value === 'number' && Math.abs(value - AT) < YEAR_MS) { return Date.now() - (AT - value); }
  if (Array.isArray(value)) { return value.map(recent); }
  if (typeof value === 'object' && value !== null) { return Object.fromEntries(Object.entries(value).map(([k, v]) => [k, recent(v)])); }
  return value;
}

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
          cy.get('.tags-placement table').should('be.visible');
          cy.wait(500);
          cy.scrollTo('top', { ensureScrollable: false });
          cy.screenshot(`site-tags.built-${part}${size}-${theme}`, { capture: 'viewport', overwrite: true });
        }
        // Fitting tags start ticked. Exclude one and check the count changes with the selection.
        cy.get('.tags-placement').scrollIntoView();
        cy.get('.tags-subject .acts > span').invoke('text').then((label) => {
          const count = Number(label.replace(/[^0-9]/gu, ''));
          expect(count).to.be.greaterThan(0);
          cy.get('.tags-placement tbody input:checkbox:checked:enabled').first().uncheck();
          cy.contains('.tags-subject', en.tags.ticked(count - 1)).should('be.visible');
        });
        cy.get('.tags-placement thead').scrollIntoView();
        cy.wait(300);
        cy.screenshot(`site-tags.built-list-${size}-${theme}`, { capture: 'viewport', overwrite: true });
        cy.get('main .btn').filter(':visible').should('have.length.at.most', 1);
        cy.document().then((doc) => {
          expect(doc.documentElement.scrollWidth, 'the page scrolls sideways').to.be.at.most(doc.documentElement.clientWidth);
        });
        // A rule written on Rules: the list beside it, red, amber and blue lines with their fixes,
        // Save blocked while a name is red. The disposable engine keeps no rules: the EXAMPLE list
        // and an Ask provider come from the screen samples.
        cy.intercept('POST', '/v1/look', (request) => {
          const body: unknown = request.body;
          const operation = typeof body === 'object' && body !== null && 'operation' in body ? body.operation : '';
          if (operation === 'ask_setup') { request.reply({ statusCode: 200, body: askClaude }); }
          // The EXAMPLE rules' times as of now (the samples are dated for the unit tests' clock).
          else if (operation === 'rules') { request.reply({ statusCode: 200, body: recent(ruleList) }); }
          else if (operation === 'rule') { request.reply({ statusCode: 200, body: recent(ruleDetail) }); }
          else { request.continue(); }
        });
        cy.visit('/#/rules');
        cy.contains('main button', new RegExp(`^${en.checking.newRule}$`)).click();
        cy.get('#rule-text').type('When PT-10l is above 6 KPA for 5 min and PT-205 is running, raise an alarm on P-101.');
        cy.get('#rule-text').blur();
        cy.contains('.rule-editor', en.checking.toFix(1)).should('be.visible');
        cy.get('.rule-editor [data-severity="error"]').should('have.length', 1);
        cy.get('.rule-editor [data-severity="warning"]').should('have.length', 1);
        cy.get('.rule-editor [data-severity="info"]').should('have.length', 1);
        cy.contains('.rule-editor button', en.checking.save).should('be.disabled');
        cy.wait(300);
        cy.scrollTo('top', { ensureScrollable: false });
        cy.screenshot(`name-checking.built-${size}-${theme}`, { capture: 'viewport', overwrite: true });
        // The fix, then a real name offered as the word is typed.
        cy.contains('.rule-editor button', en.checking.use('PT-101')).click();
        cy.contains('.rule-editor button', en.checking.save).should('not.be.disabled');
        cy.get('#rule-text').type(' Also pt-1');
        cy.get('.rule-editor [role="listbox"]').should('be.visible').and('contain', 'PT-102');
        cy.wait(300);
        cy.screenshot(`name-checking.built-menu-${size}-${theme}`, { capture: 'viewport', overwrite: true });
        // The same checking in Ask.
        cy.visit('/#/');
        cy.contains('.top-bar button', en.ask).click();
        cy.get('#ask-data-text').type('What was the average pressure on pt-102 last shift and how fast is P-1');
        cy.get('aside [role="listbox"]').should('be.visible').and('contain', 'P-101');
        cy.wait(300);
        cy.screenshot(`name-checking.built-ask-${size}-${theme}`, { capture: 'viewport', overwrite: true });
      });
    }
  }

});
