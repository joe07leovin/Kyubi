// Model › Ontology on the fake front door (docs/designs/v27/types.html): the definitions as a
// graph with a kind's rules beside it, and the confirmed plant as a graph. The built pictures
// are kept beside the design at the two small screens, light and dark.
import { en } from '../../src/strings/en';
import { login } from '../support/disposable';

const t = en.model.onto;
const SIZES = [[1280, 720], [1366, 768]] as const;
const THEMES = ['light', 'dark'] as const;

function theme(name: (typeof THEMES)[number]) {
  cy.window().then((win) => {
    win.localStorage.setItem('kyubi.viewer.preferences.v1', JSON.stringify({ theme: name, askOpen: false, dismissedFault: null }));
  });
  cy.reload();
  cy.get('html').should('have.attr', 'data-theme', name);
}

function fits() {
  cy.document().then((doc) => {
    expect(doc.documentElement.scrollWidth, 'no sideways page scroll').to.be.at.most(doc.documentElement.clientWidth);
    expect(doc.querySelectorAll('main [data-primary]:not(:disabled)').length).to.be.at.most(1);
  });
}

describe('Model › Ontology', () => {
  it('opens from the Model tabs, selects a kind and shows its rules, then the plant with its relations', () => {
    login('/#/model');
    cy.contains('button', en.model.tabs.ontology).click();
    cy.get('svg[aria-label="' + t.definitionsGraph + '"]').should('be.visible');
    cy.contains('p', t.selectKind).should('be.visible');
    // A kind with a machine, from the fake pack: its rules with units, its machine, the pack.
    cy.get('[role="button"][aria-label^="' + t.kind(1) + ' press"]').click();
    cy.contains('h4', t.effects.must).should('be.visible');
    cy.contains('li', 'temperature').should('contain.text', '°C');
    cy.contains('h4', t.effects.must_not).next().should('contain.text', 'level');
    cy.contains('a', 'press-1').should('have.attr', 'href', '#/model?tab=plant&node=machine');
    cy.contains('li', t.actsOnWords('feeds', 'fed by')).should('be.visible');
    cy.location('hash').should('contain', 'kind=press');
    // Keyboard: a box is reached with Tab and chosen with Enter.
    cy.get('[role="button"][aria-label^="' + t.kind(0) + ' pump"]').focus().type('{enter}');
    cy.location('hash').should('contain', 'kind=pump');
    // The plant: the hall holds the machines; the press's hydraulics under the press.
    cy.contains('button', t.views.plant).click();
    cy.get('svg[aria-label="' + t.plantGraph + '"]').should('be.visible');
    cy.get('[role="button"][aria-label*="press-1"]').click();
    cy.contains('a', t.openInPlant).should('have.attr', 'href', '#/model?tab=plant&node=machine');
    cy.contains('dd', 'hydraulics').should('be.visible');
  });

  for (const name of THEMES) {
    it(`keeps the built pictures beside the design, ${name}`, () => {
      login('/#/model?tab=ontology&kind=press');
      theme(name);
      for (const [width, height] of SIZES) {
        cy.viewport(width, height);
        cy.visit('/#/model?tab=ontology&kind=press');
        cy.get('[role="button"][aria-pressed="true"]').should('contain.text', 'press');
        cy.contains('h4', t.effects.must).should('be.visible');
        fits();
        cy.screenshot(`types.built-${String(width)}x${String(height)}-${name}`, { capture: 'viewport', overwrite: true });
        cy.visit('/#/model?tab=ontology&view=plant&node=machine');
        cy.contains('a', t.openInPlant).should('be.visible');
        fits();
        cy.screenshot(`types.built-plant-${String(width)}x${String(height)}-${name}`, { capture: 'viewport', overwrite: true });
      }
    });
  }
});
