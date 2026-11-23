import contract from '../../src/api/contract.json';
import { en } from '../../src/strings/en';
import { at, login } from '../support/disposable';

it('keeps machine Documents and History reachable and explains their availability', () => {
  cy.intercept('POST', '/v1/look', (request) => {
    if (at(request.body, 'operation') === 'measures') { request.reply({ body: { ...contract.measures, machine: contract.machines.page.items[0] } }); }
  });
  login('/#/model?tab=plant&node=machine');
  const t = en.model.machineTabs;
  cy.contains('button', t.now).should('have.attr', 'aria-pressed', 'true');
  cy.contains('button', t.documents).click().should('have.attr', 'aria-pressed', 'true');
  cy.contains(t.unavailable).should('be.visible');
  cy.contains('button', t.history).click().should('have.attr', 'aria-pressed', 'true');
  cy.contains(t.unavailable).should('be.visible');
  cy.contains('button', t.relationships).should('be.visible');
});
