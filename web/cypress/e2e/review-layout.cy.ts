// Layout evidence on the disposable Rust fake engine, never the owner's plant.
// Capture the main region as an element: no clipping or repeated sticky rail from stitching.
import { manyUnsure } from '../../src/test/samples';
import { en } from '../../src/strings/en';

function login(path: string) {
  cy.visit(path);
  cy.task('token').then((token) => {
    if (typeof token !== 'string' || token === '') { throw new Error('disposable test token missing'); }
    cy.get('input').type(token, { log: false });
  });
  cy.contains('button', en.login.submit).click();
  cy.get('nav[aria-label="Main"]').should('be.visible');
}

beforeEach(() => { cy.viewport(1280, 1000); });

describe('review layouts on the fake engine', () => {
  it('Home keeps the local fault, map, site and decision regions', () => {
    login('/#/');
    cy.contains(en.home.sourcesSummary(1, 2));
    cy.get('.home-layout > .column').should('have.length', 2);
    cy.get('.viewing-as, .ask-region').should('not.have.attr', 'open');
    cy.document().then((doc) => { expect(doc.documentElement.scrollWidth).to.be.at.most(doc.documentElement.clientWidth); });
    cy.get('main').screenshot('review1-home');
  });
  it('Sources shows the flow and keeps readings behind each row', () => {
    login('/#/sources');
    cy.get('.data-flow section').should('have.length', 3);
    cy.get('section[aria-label="Latest readings"]').should('not.exist');
    cy.get('main').screenshot('review1-sources');
    cy.get('button[aria-label="Readings from simulated-source"]').click();
    cy.contains('simulated-source D:10');
    cy.get('main').screenshot('review1-readings');
  });
  it('Model keeps Plant first and groups naming with the engine cohort', () => {
    login('/#/model');
    cy.contains('button', en.model.tabs.plant).should('have.attr', 'aria-pressed', 'true');
    cy.contains('button', en.model.tabs.naming).click();
    cy.get('button').contains(en.model.reviewEach).should('be.visible');
    cy.get('main').screenshot('review1-naming');
    cy.get('.tag-list > li').last().contains('button', /Confirm this and/).click();
    cy.get('[role="dialog"]').contains('button', en.model.confirm).click();
    cy.contains(en.model.done);
    cy.contains('button', en.model.tabs.plant).click();
    cy.get('button[aria-label="Open simulated-site"]').click();
    cy.get('button[aria-label="Open press-1"]').click();
    cy.contains('caption', en.model.measures);
    cy.contains(en.model.measuresMissing);
    cy.document().then((doc) => { expect(doc.documentElement.scrollWidth).to.be.at.most(doc.documentElement.clientWidth); });
    cy.get('main').screenshot('review1-model');
  });
  it('pages 2,000 naming suggestions within the unchanged one-second bound', () => {
    const total = 2000;
    const page = 100;
    const budget = 1000;
    const reply = manyUnsure(total);
    cy.intercept('POST', '/v1/look', (request) => {
      const body: unknown = request.body;
      if (typeof body === 'object' && body !== null && 'operation' in body && body.operation === 'unsure') {
        const answer = reply({ ...body });
        request.reply({ statusCode: answer.status, body: answer.body });
      }
    });
    login('/#/model/naming');
    cy.contains('.tag-name', 'TT0000');
    const turns: number[] = [];
    for (let index = 1; index < total / page; index += 1) {
      let started = 0;
      cy.then(() => { started = performance.now(); });
      cy.contains('button', en.pager.next).click();
      cy.contains('.tag-name', `TT${String(index * page).padStart(4, '0')}`);
      cy.then(() => {
        const elapsed = performance.now() - started;
        turns.push(elapsed);
        expect(elapsed).to.be.lessThan(budget);
      });
      cy.get('.tag-list > li').should('have.length', 1);
    }
    cy.then(() => cy.task('log', `2,000 browser tags: ${String(turns.length)} turns, mean ${String(Math.round(turns.reduce((sum, value) => sum + value, 0) / turns.length))} ms, slowest ${String(Math.round(Math.max(...turns)))} ms`));
  });

});

// Prototype is served locally by the review runner. Its sample data is design evidence,
// never an engine answer, and its remote font requests are blocked for an offline comparison.
for (const screen of ['home', 'sources', 'model']) {
  it(`v26 reference: ${screen}`, () => {
    cy.intercept({ url: /^https:\/\// }, { statusCode: 204 });
    cy.task('referenceUrl').then((reference) => {
      if (typeof reference !== 'string' || reference === '') { throw new Error('local reference address missing'); }
      cy.visit(`${reference}/kyubi-ui-v26.html#${screen}`);
    });
    cy.get('body').should('be.visible');
    cy.get('main').screenshot(`review1-v26-${screen}`);
  });
}
