// Layout evidence on the disposable Rust fake engine, never the owner's plant.
// Whole-window and region captures at the same viewport width as the local reference.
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

beforeEach(() => { cy.viewport(1600, 1000); cy.task('fakeTime').then((at) => { if (typeof at !== 'number' || !Number.isFinite(at)) { throw new Error('fixture clock missing'); } cy.clock(at, ['Date']); }); });

describe('review layouts on the fake engine', () => {
  it('Home keeps the local fault, map, site and decision regions', () => {
    login('/#/');
    cy.contains('h1', 'Simulated site');
    cy.get('.flow-column').should('have.length', 2);
    cy.get('aside[aria-label="Ask"]').should('be.visible').contains(en.r2.askMissing);
    cy.get('nav .rail-action svg').should('have.css', 'fill', 'none');
    cy.get('.band').should('have.length', 1);
    cy.get('section[aria-label="Sites"]');
    cy.document().then((doc) => { expect(doc.documentElement.scrollWidth).to.be.at.most(doc.documentElement.clientWidth); });
    cy.screenshot('review2-home', { capture: 'viewport' });
    cy.get('.list-detail').screenshot('review2-home-regions');
    cy.get('[data-flow-node="output:simulated-output"] button').click();
    cy.contains('section[aria-label="simulated-output"]', en.r2.affected);
    cy.get('aside[aria-label="Ask"] button').contains(en.r2.close).click();
    cy.url().should('contain', 'ask=closed');
    cy.reload();
    cy.get('aside[aria-label="Ask"]').should('not.exist');
  });
  it('Sources shows real profile metadata, flow links and source-filtered readings', () => {
    login('/#/sources');
    cy.get('.flow-column').should('have.length', 3);
    cy.get('.wire-broken path').should('have.length', 1);
    cy.get('.wire-testing path').should('have.length', 1);
    cy.contains('td', 'simulated-adapter');
    cy.contains('td', '1.0.0');
    cy.contains(en.r2.reviewed);
    cy.get('section[aria-label="Latest readings"]').should('not.exist');
    cy.document().then((doc) => { expect(doc.documentElement.scrollWidth).to.be.at.most(doc.documentElement.clientWidth); });
    cy.screenshot('review2-sources', { capture: 'viewport' });
    cy.get('header.screen-head').screenshot('review2-sources-header');
    cy.get('section[aria-label="Data flow"]').screenshot('review2-sources-flow');
    cy.get('.discovery-strip').first().screenshot('review2-discovery');
    cy.get('section[aria-label="Connections"]').screenshot('review2-sources-table');
    cy.contains('button', en.r2.install).click();
    cy.contains('pre', 'kyubi adapters install');
    cy.get('section[aria-label="Command help"] button').contains(en.r2.close).click();
    cy.intercept('POST', '/v1/look').as('look');
    cy.get('button[aria-label="Readings from simulated-source"]').click();
    cy.contains('simulated-source D:10');
    cy.get('section[aria-label="Latest readings"]').screenshot('review2-readings');
    cy.url().should('contain', 'row=simulated-source');
    cy.reload();
    cy.contains('simulated-source D:10');
  });
  it('Model fills the selected machine measures and its containing relation', () => {
    login('/#/model');
    cy.contains('button', en.model.tabs.plant).should('have.attr', 'aria-pressed', 'true');
    cy.contains('button', en.model.tabs.naming).click();
    cy.contains('button', en.model.reviewEach).should('be.visible');
    cy.screenshot('review2-naming', { capture: 'viewport' });
    cy.get('.tag-list > li').last().contains('button', /Confirm this and/).click();
    cy.get('[role="dialog"]').contains('button', en.model.confirm).click();
    cy.contains(en.model.done);
    cy.contains('button', en.model.tabs.plant).click();
    cy.get('button[aria-label="Open simulated-site"]').click();
    cy.get('button[aria-label="Open press-1"]').click();
    cy.contains('caption', en.model.measures);
    cy.contains('td', 'degC');
    cy.contains('td', 'reading');
    cy.contains('dt', en.r2.partOf);
    cy.get('section[aria-label="Relations"]').then((relations) => { cy.get('section[aria-label="Context"]').then((context) => { expect(relations[0].getBoundingClientRect().top).to.equal(context[0].getBoundingClientRect().top); }); });
    cy.document().then((doc) => { expect(doc.documentElement.scrollWidth).to.be.at.most(doc.documentElement.clientWidth); });
    cy.screenshot('review2-model', { capture: 'viewport' });
    cy.get('.list-detail').screenshot('review2-model-detail');
    cy.get('button[aria-label="Select temperature-1"]').click();
    cy.get('section[aria-label="temperature-1"] tbody tr').should('have.length', 1);
    cy.reload();
    cy.contains('caption', en.model.measures);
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
    cy.get('button.rail-ask').then((button) => { if (button.attr('aria-pressed') !== 'true') { cy.wrap(button).click(); } });
    cy.get('.ask-pane').should('be.visible');
    cy.screenshot(`review2-v26-${screen}`, { capture: 'viewport' });
  });
}
