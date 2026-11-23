// Rules › a rule › History (owner-approved docs/designs/v27/rule-history.html): the versions with
// why each was made, two compared in plain words with both replayed on the same sealed readings,
// and going back to an older version as a new version that waits for approval. Built against the
// disposable engine, which keeps no rules: the EXAMPLE rule comes from the screen samples, as the
// other Rules pictures. Small sizes first, light and dark; one primary; nothing scrolls sideways.
import { en } from '../../src/strings/en';
import { AT, ruleCompare, ruleDetail, ruleList } from '../../src/test/samples';
import { login } from '../support/disposable';

const t = en.rules;
const YEAR_MS = 365 * 24 * 3_600_000;
/** The samples' times as of now, keeping their distance. */
function recent(value: unknown): unknown {
  if (typeof value === 'number' && Math.abs(value - AT) < YEAR_MS) { return Date.now() - (AT - value); }
  if (Array.isArray(value)) { return value.map(recent); }
  if (typeof value === 'object' && value !== null) { return Object.fromEntries(Object.entries(value).map(([k, v]) => [k, recent(v)])); }
  return value;
}

function rulesFromSamples() {
  cy.intercept('POST', '/v1/look', (request) => {
    const body: unknown = request.body;
    const operation = typeof body === 'object' && body !== null && 'operation' in body ? body.operation : '';
    if (operation === 'rules') { request.reply({ statusCode: 200, body: recent(ruleList) }); }
    else if (operation === 'rule') { request.reply({ statusCode: 200, body: recent({ ...ruleDetail, proposed: null }) }); }
    else if (operation === 'rule_compare') { request.reply({ statusCode: 200, body: recent(ruleCompare) }); }
    else { request.continue(); }
  });
}

function onePrimaryNoSideways() {
  cy.get('main [data-primary]').filter(':visible').should('have.length', 1);
  cy.document().then((doc) => {
    expect(doc.documentElement.scrollWidth, 'the page scrolls sideways').to.be.at.most(doc.documentElement.clientWidth);
  });
}

describe('Rules › History', () => {
  for (const theme of ['light', 'dark']) {
    for (const [width, height] of [[1280, 720], [1366, 768]] as const) {
      it(`shoots the versions, a comparison and going back, ${theme}, ${String(width)}x${String(height)}`, () => {
        cy.viewport(width, height);
        login('/#/');
        cy.window().then((win) => { win.localStorage.setItem('kyubi.viewer.preferences.v1', JSON.stringify({ theme, askOpen: false, dismissedFault: null })); });
        cy.reload();
        rulesFromSamples();
        const size = `${String(width)}x${String(height)}`;
        cy.visit('/#/rules?rule=oil-hot-press-busy&tab=history');
        cy.get('html').should('have.attr', 'data-theme', theme);
        cy.contains('Not while a work order is open').should('be.visible');
        cy.contains('button', t.goBack(2)).should('be.visible');
        cy.wait(400);
        cy.screenshot(`rule-history.built-${size}-${theme}`, { capture: 'viewport', overwrite: true });
        onePrimaryNoSideways();
        // Two versions compared: plain words, both replayed on the same readings, the lines folded.
        cy.contains('button', t.compare(2, 3)).click();
        cy.contains(t.meansText(7, 2, 3, 3, 2)).should('be.visible');
        cy.get('.compare-lines').should('not.have.attr', 'open');
        cy.wait(400);
        cy.screenshot(`rule-history.built-compare-${size}-${theme}`, { capture: 'viewport', overwrite: true });
        onePrimaryNoSideways();
        cy.contains('summary', t.exactLines(4)).click();
        cy.get('.compare-lines .line[data-change="added"]').should('have.length', 3);
        // Going back: a why first; its Send is the one primary.
        cy.contains('button', t.goBack(2)).click();
        cy.contains('button', t.send).should('be.disabled');
        cy.get('.go-back textarea').type('The shift lead was woken for nothing');
        cy.contains('button', t.send).should('not.be.disabled');
        cy.wait(300);
        cy.screenshot(`rule-history.built-back-${size}-${theme}`, { capture: 'viewport', overwrite: true });
        onePrimaryNoSideways();
      });
    }
  }
});
