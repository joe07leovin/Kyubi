// Decisions › Kinds on the fake front door: each machine's kind proposed from its evidence, with
// why, which evidence decides it and what it goes against; set after asking how it was checked;
// a set kind proposes a site rule for its name's code, confirmed by a person; a set kind reaches
// the SQL output's view per kind. The built pictures are kept beside the Decisions design, light and dark.
import contract from '../../src/api/contract.json';
import { en } from '../../src/strings/en';
import { at, login } from '../support/disposable';

const d = en.decisions;
const r = en.model.rel;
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
  });
}

describe('Decisions › Kinds', () => {
  for (const name of THEMES) {
    it(`keeps the built pictures beside the design, ${name}`, () => {
      login('/#/decisions?filter=kinds');
      theme(name);
      for (const [width, height] of SIZES) {
        cy.viewport(width, height);
        cy.visit('/#/decisions?filter=kinds');
        cy.contains('strong', d.kindsWaiting(2)).should('be.visible');
        fits();
        cy.screenshot(`decisions.built-kinds-${String(width)}x${String(height)}-${name}`, { capture: 'viewport', overwrite: true });
      }
    });
  }

  it('proposes kinds with why, sets them, confirms the site rule one proposes, and the set kind reaches the output view', () => {
    cy.viewport(1280, 720);
    // Model › press-1 is a machine of the plant (as in the machine tabs walk).
    cy.intercept('POST', '/v1/look', (request) => {
      if (at(request.body, 'operation') === 'measures') { request.reply({ body: { ...contract.measures, machine: contract.machines.page.items[0] } }); }
    });
    login('/#/decisions?filter=kinds');
    // The press: the PLC program decides it, against what its name says; the runner-up named.
    cy.get(`button[aria-label="${d.setKindOf('press-1', 'press')}"]`).closest('tr').within(() => {
      cy.contains(d.proposes('press', 92)).should('be.visible');
      cy.contains('LINE-A-program.xml types it PressCtrlX').should('be.visible');
      cy.contains(d.wonBy.documents).should('be.visible');
      cy.contains(d.against(['its name press-1 reads as a pump'])).should('be.visible');
      cy.contains(d.next('hydraulic unit', 41)).should('be.visible');
    });
    // The oil tank: nothing decides it; it says what would, and offers nothing to press.
    cy.contains('tr', 'oil-tank').should('contain.text', d.undecided).and('contain.text', 'tank or vessel: a level signal would decide it').find('button').should('not.exist');
    // Set, after saying how it was checked: the feed pump's own name code becomes a proposed site
    // rule, with where it comes from; a person confirms it.
    const setTo = (machine: string, kind: string) => {
      cy.get(`button[aria-label="${d.setKindOf(machine, kind)}"]`).click();
      cy.get('[role="dialog"]').should('contain.text', d.kindTitle(machine, kind)).within(() => {
        cy.get('#decision-evidence').select('drawing');
        cy.contains('button', en.model.confirm).click();
      });
      cy.contains('p', en.model.done).should('be.visible');
    };
    setTo('feed-pump', 'pump');
    cy.contains('tr', d.kindRule('FEED', 'Pump')).should('contain.text', d.kindRuleFrom(['feed-pump']));
    cy.get(`button[aria-label="${d.confirmRuleOf('FEED', 'Pump')}"]`).click();
    cy.contains(d.ruleDone).should('be.visible');
    cy.contains('tr', d.kindRule('FEED', 'Pump')).should('not.exist');
    setTo('press-1', 'press');
    cy.contains('strong', d.kindsWaiting(0)).should('be.visible');
    // The kind reaches the output: the SQL output keeps a view per kind, and the press is in it.
    cy.visit('/#/model?tab=plant&node=machine&machine=relationships');
    cy.contains('summary', r.database).click();
    cy.contains(r.kindViews('simulated-output', ['plant_kind_press'])).should('be.visible');
    cy.contains(r.inKindView('press-1', 'plant_kind_press')).should('be.visible').scrollIntoView();
    cy.screenshot('decisions.built-kinds-output-1280x720-light', { capture: 'viewport', overwrite: true });
  });
});
