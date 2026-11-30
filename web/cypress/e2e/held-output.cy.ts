// A held output (one that cannot start until its cause is fixed) shows its own state and its
// reason on the Site screen's Out tab and its overview, never "failing" nor "working".
import contract from '../../src/api/contract.json';
import { en } from '../../src/strings/en';
import { at, login } from '../support/disposable';

// In plain words, with the output's name: no versions, ids or settings names (those stay in
// the program's log).
const reason = 'held-lake was signed on an older form: sign it again';
const sample = contract.sources.overview.outputs[0];
const held = { ...sample, id: 'held-lake', state: 'held', cause: reason, at_ms: null, backlog: null, down_since_ms: null };

describe('a held output', () => {
  beforeEach(() => {
    cy.intercept('POST', '/v1/look', (request) => {
      if (at(request.body, 'operation') !== 'sources') { return; }
      request.continue((reply) => {
        const body: unknown = reply.body;
        const overview: unknown = at(body, 'overview');
        const outputs: unknown = at(body, 'overview', 'outputs');
        if (typeof body !== 'object' || body === null || typeof overview !== 'object' || overview === null || !Array.isArray(outputs)) { return; }
        const shown: unknown[] = outputs.map((output: unknown) => output).concat([held]);
        reply.send({ ...body, overview: { ...overview, outputs: shown } });
      });
    });
  });

  it('says it is held, with why, on the Out tab', () => {
    login(`/#/site?tab=out&selected=${encodeURIComponent('output:held-lake')}`);
    cy.get('[data-flow-box="output:held-lake"]').should('have.attr', 'data-state', 'held')
      .and('contain.text', en.site.states.held);
    cy.get('.field-problem').should('contain.text', reason);
  });

  it('counts as held in the site overview', () => {
    login('/#/site?tab=overview');
    cy.contains(en.site.held(1)).should('exist');
  });

  it('is held on Home too, with why, never late', () => {
    login(`/#/?selected=${encodeURIComponent('output:held-lake')}`);
    cy.get('[data-flow-node="output:held-lake"]').should('have.class', 'node-held')
      .and('contain.text', en.r2.flowStates.held)
      .and('contain.text', reason)
      .and('not.contain.text', en.r2.late);
    cy.get('[data-flow-node="output:held-lake"]').closest('.flow-map').should('not.contain.text', 'output held-lake');
  });
});
