import contract from '../../src/api/contract.json';
import { en } from '../../src/strings/en';
import { login } from '../support/disposable';

it('opens the Add a site choices from Home and edits the local site', () => {
  cy.viewport(1366, 768);
  login('/#/');
  cy.contains('a', en.setup.newSite).click();
  cy.contains('h2', en.setup.anotherPlant).should('be.visible');
  cy.contains('a', en.setup.editSetup).should('be.visible');
  cy.screenshot('add-a-site.built-entry-1366x768-light', { capture: 'viewport', overwrite: true });
  cy.contains('a', en.setup.editSetup).click();
  cy.get('#site-name').should('be.visible');
  cy.contains('button', 'Water and wastewater').click();
  cy.contains(en.setup.stackTitle).should('be.visible');
  cy.screenshot('add-a-site.built-name-1366x768-light', { capture: 'viewport', overwrite: true });
});

it('keeps the setup steps in the walkthrough for a named site with tested connections', () => {
  // Start from the engine contract sample. The draft and discovered tag names are staged for these read-only views.
  const sample = contract.setup_drafts.find((view) => view.draft.sources.length && view.draft.outputs.length);
  if (!sample) { throw new Error('Expected a populated setup contract sample'); }
  const tested = { ok: true, at_ms: 1, cause: null, field: null, preview: [] };
  const draft = { ...sample.draft, signed: null,
    sources: sample.draft.sources.map((source) => ({ ...source, test: tested })),
    outputs: sample.draft.outputs.map((output) => ({ ...output, test: tested })),
  };
  cy.intercept('POST', '/v1/look', (request) => {
    const body: unknown = request.body;
    if (typeof body === 'object' && body !== null && 'operation' in body && body.operation === 'setup_draft') {
      request.reply({ ...sample, draft });
    } else if (typeof body === 'object' && body !== null && 'operation' in body && body.operation === 'tag_pattern') {
      request.reply(contract.tag_pattern);
    }
  });
  cy.viewport(1366, 768);
  login('/#/setup?step=schema');
  for (const [step, part, ready] of [
    ['schema', 'organised', '#schemas-search'], ['sources', 'sources', '#adapters-in-search'],
    ['tags', 'tags', '.tags-subject'], ['outputs', 'outputs', '#adapters-out-search'], ['sign', 'sign', '.rv-group'],
  ] as const) {
    cy.visit(`/#/setup?step=${step}`);
    cy.get(ready).first().should('be.visible');
    cy.location('hash').should('eq', `#/setup?step=${step}`);
    cy.document().then((doc) => doc.fonts.ready);
    cy.screenshot(`add-a-site.built-${part}-1366x768-light`, { capture: 'viewport', overwrite: true });
  }
});

it('previews the paragraph before filling the setup draft', () => {
  const sentence = 'Name this plant East water works and organise it for batch production.';
  const name = 'East water works';
  const plan = { name, template: null, schema: 'isa88', sources: [], outputs: [] };
  cy.intercept('POST', '/v1/set-up/ask/site', { id: 'example-site' }).as('proposal');
  cy.intercept('POST', '/v1/set-up/ask/draft', {
    sentence, state: 'ready', text: JSON.stringify(plan), provider: 'Example', elapsed_ms: 1, problem: null,
  });
  cy.viewport(1366, 768);
  login('/#/setup?step=name');
  cy.contains('button', en.setup.siteAsk.title).click();
  cy.get(`aside[aria-label="${en.setup.siteAsk.title}"] textarea`).type(sentence);
  cy.contains('button', en.setup.siteAsk.draft).click();
  cy.wait('@proposal').its('request.body.sentence').should('eq', sentence);
  cy.contains('aside li', name).should('be.visible');
  cy.get('#site-name').should('not.have.value', name);
  cy.document().then((doc) => doc.fonts.ready);
  cy.screenshot('add-a-site.built-ask-1366x768-light', { capture: 'viewport', overwrite: true });
  cy.contains('button', en.setup.siteAsk.apply).click();
  const marked = (step: 'name' | 'schema') => [en.setup.step[step], en.setup.siteAsk.from].join(' · ');
  cy.contains('.step-list', marked('schema')).should('be.visible');
  login('/#/setup?step=name');
  cy.contains('.step-list', marked('name')).should('be.visible');
  cy.contains('.step-list', marked('schema')).should('be.visible');
  cy.get('#site-name').should('have.value', name);
  cy.contains('button', en.setup.nextTo(en.setup.step.schema)).click();
  cy.location('hash').should('eq', '#/setup?step=schema');
  cy.contains('.step-list', marked('name')).should('not.exist');
  cy.contains('.step-list', marked('schema')).should('be.visible');
  cy.screenshot('add-a-site.built-ask-reviewed-1366x768-light', { capture: 'viewport', overwrite: true });
});
