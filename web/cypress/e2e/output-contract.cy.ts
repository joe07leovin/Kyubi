// What goes where (output mapping): on Site › Out the picked output shows its contract as a
// two-column map, its fit as a tinted line, and a changed line is saved through the engine.
import { en } from '../../src/strings/en';
import { login } from '../support/disposable';

const c = en.contract;

describe('Output contract', () => {
  it('shows the map with both sides and sends a changed line to the engine', () => {
    cy.viewport(1366, 768);
    login('/#/site?tab=out');
    cy.contains('h3', c.title).should('be.visible');
    cy.get('.contract-map [role="row"]').should('have.length.greaterThan', 1);
    cy.get('.contract-fit').should('have.attr', 'data-tone');
    cy.contains('button', c.save).should('not.exist');
    // The first field takes `site`; map it from `area` instead.
    cy.get('.contract-map select').first().select('area');
    cy.contains('button', c.save).click();
    // The engine answers: saved as the next version, or its refusal in plain words.
    cy.get('.contract [role="status"]').should('be.visible');
  });
});
