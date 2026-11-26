import contract from '../../src/api/contract.json';
import { machines, ruleDetail, ruleList } from '../../src/test/samples';
import { en } from '../../src/strings/en';
import { login, reviewClock } from '../support/disposable';

const cases = [
  ['home', '/', '[data-flow-node]'],
  ['site', '/site', '.site-overview'],
  ['model-plant', '/model?tab=plant', '.machine-select'],
  ['model-schemas', '/model?tab=schemas', '.machine-select'],
  ['model-drawings', '/model?tab=drawings', '.documents-search'],
  ['site-tags', '/site?tab=tags', '.tags-placement table'],
  ['rules', '/rules', '.rule-list'],
  ['decisions', '/decisions', '.tab-body'],
  ['learning', '/learning', '.tab-body'],
  ['settings', '/settings', '.settings'],
] as const;

function capture(name: string) {
  cy.document().then((doc) => doc.fonts.ready);
  cy.get('.top-bar').should('have.length', 1);
  cy.get('.shell > header').should('have.length', 1);
  cy.get('.page-tabs > .view-tabs').should('have.length.at.most', 1);
  cy.get('#view').should(($view) => {
    const root = $view[0];
    const win = root.ownerDocument.defaultView;
    if (win === null) { throw new Error('Missing document window'); }
    const chrome = root.querySelectorAll('.drop-anywhere > header, .drop-anywhere > nav, .drop-anywhere > .view-tabs, .drop-anywhere > .tab-panel > .view-tabs, .doc-file');
    expect(chrome.length, 'at most one subject row below the app bar').to.be.at.most(1);
    for (const el of Array.from(root.querySelectorAll('*'))) {
      if (el.getClientRects().length && Array.from(el.childNodes).some((n) => n.nodeType === Node.TEXT_NODE && n.textContent?.trim())) {
        expect(win.getComputedStyle(el).fontSize, el.tagName).to.equal('14px');
      }
    }
  });
  cy.screenshot(`compact-header.built-${name}-1366x768-light`, { capture: 'viewport', overwrite: true });
}

describe('Shared compact header', () => {
  beforeEach(() => { cy.viewport(1366, 768); reviewClock(); });
  for (const [name, route, ready] of cases) {
    it(name, () => {
      if (name === 'rules' || name === 'model-plant' || name === 'model-schemas') {
        // The disposable engine has no rule reader and can have an empty plant after the design walk.
        cy.intercept('POST', '/v1/look', (request) => {
          const body: unknown = request.body;
          const operation = typeof body === 'object' && body !== null && 'operation' in body ? body.operation : '';
          if (name === 'model-plant' && operation === 'machines') { request.reply({ body: machines }); }
          else if (name === 'model-schemas' && operation === 'schemas') { request.reply({ body: contract.schemas }); }
          else if (name === 'rules' && operation === 'rules') { request.reply({ body: ruleList }); }
          else if (name === 'rules' && operation === 'rule') { request.reply({ body: ruleDetail }); }
          else { request.continue(); }
        });
      }
      login('/#' + route);
      cy.get(ready).first().should('be.visible');
      capture(name);
    });
  }
  for (const theme of ['light', 'dark']) {
    it(`captures Site Tags for owner comparison in ${theme}`, () => {
      login('/#/site?tab=tags');
      cy.window().then((win) => { win.localStorage.setItem('kyubi.viewer.preferences.v1', JSON.stringify({ theme, askOpen: false, dismissedFault: null })); });
      cy.reload();
      cy.get('html').should('have.attr', 'data-theme', theme);
      cy.get('.tags-placement table').should('be.visible');
      cy.get('.tags-pattern').should('not.have.attr', 'open');
      cy.get('.tags-subject [data-primary]').should('have.length', 1);
      cy.document().then((doc) => doc.fonts.ready);
      cy.screenshot(`site-tags.built-1366x768-${theme}`, { capture: 'viewport', overwrite: true });
    });
  }
  it('puts the opened PLC file directly below the Model tabs', () => {
    login('/#/model?tab=drawings');
    cy.get(`button[aria-label="${en.documents.openOf('LINE-A-program.xml')}"]`).click();
    cy.contains('td', 'press-1').should('be.visible');
    cy.get('.page-tabs button[aria-pressed=true]').should('contain.text', en.model.tabs.drawings);
    capture('model-plc');
  });
});
